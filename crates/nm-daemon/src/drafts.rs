//! Replies and their sending, on the socket (`specifications/reponse.md`,
//! section 11). The rules are in `nm-core` (`compose.rs`) and `nm-store`
//! (`drafts.rs`); this module adds what only the core knows: the account
//! of `accounts.toml` the mail belongs to (its addresses, whether it has an
//! SMTP server), the undo delay, and waking the account's sender.
//!
//! # Sending from another account
//!
//! Any draft can be sent from any account that can send (`list_senders`,
//! `update_draft` with `from`; `reponse.md`, section 4 ter). A reply to, or
//! a forward of, a mail of an account that cannot send (an archive account,
//! an IMAP account without `[smtp]` or read-only) starts from the first
//! account that can, by preference one the mail was sent to
//! (`compose::choose_sender`). The draft stays in the mail's account (its
//! conversation, its Drafts folder); the account that sends queues the
//! mail, sends it with its SMTP server and keeps it in its Sent folder.
//!
//! The app, the TUI and the CLI may send; the web server is refused in v1.
//! An agent (MCP) only asks: its `send_draft` becomes a request that the
//! user accepts or refuses in the app (`send_requests.rs`,
//! `architecture.md`, section 9).
//!
//! # The UI tests
//!
//! With `NICEMAILER_FAKE_NETWORK` (the UI scenarios, `scripts/ui-test.sh`,
//! or trying the reply on a real mailbox), an account the file does not
//! declare (the fake mail of `make seed`, an archive account imported from
//! mbox) replies from its own address, and its mails "leave" without any network:
//! once the undo delay is over, the core records them as accepted, exactly
//! as after a real SMTP server (`fake_delivery`). Nothing ever leaves the
//! machine.

use std::sync::Arc;

use nm_api::reason;
use nm_api::{
    AddDraftAttachmentParams, AddDraftAttachmentResult, AddressView, ColorView, ComposeFormatsResult, CreateDraftParams, CreateDraftResult,
    DraftIdParams, DraftKind, DraftView, FontView, HtmlToTextParams, HtmlToTextResult, ListSendersResult, SizeView, ParseAddressesParams, ParseAddressesResult, RemoveDraftAttachmentParams, RpcError, SendDraftParams, SendDraftResult,
    SenderView, SuggestRecipientsParams, SuggestRecipientsResult, UpdateDraftParams, UpdateDraftResult, error_code,
};
use nm_core::Source;
use nm_core::compose::Mailbox;
use nm_store::drafts::{DraftEdit, Identities, Sender, Sending};

use crate::{Core, sync, with_reader, with_store};

/// What the core knows of the account of a mail, from `accounts.toml`.
pub(crate) struct Sendable {
    pub(crate) identities: Identities,
    /// A fake account of the UI tests (see the header of this file).
    pub(crate) fake: bool,
}

pub fn fake_network() -> bool {
    std::env::var_os("NICEMAILER_FAKE_NETWORK").is_some()
}

/// The account of `account_id` as `accounts.toml` declares it, if it can
/// send: an IMAP account of the file, with `[smtp]`, not read-only.
pub(crate) async fn sendable(core: &Arc<Core>, account_id: i64) -> Result<Sendable, RpcError> {
    if fake_network() {
        let declared = {
            let engine = core.engine.lock().unwrap();
            engine.config().accounts.keys().any(|key| engine.account_id(key) == Some(account_id))
        };
        if !declared {
            let addr: Option<String> = with_reader(core, move |s| {
                Ok(s.conn()
                    .query_row("SELECT address FROM account WHERE id = ?1", [account_id], |r| r.get(0))
                    .ok()
                    .flatten())
            })
            .await?;
            if let Some(addr) = addr {
                return Ok(Sendable { identities: Identities { list: vec![Mailbox::new(&addr, None)], ..Default::default() }, fake: true });
            }
        }
    }
    let engine = core.engine.lock().unwrap();
    let found = engine.config().accounts.iter().find(|(key, _)| engine.account_id(key) == Some(account_id));
    let Some((key, cfg)) = found else {
        return Err(RpcError::new(error_code::CANNOT_SEND, reason::MAIL_NOT_IN_ACCOUNT));
    };
    if cfg.read_only {
        return Err(RpcError::new(error_code::CANNOT_SEND, reason::ACCOUNT_READ_ONLY_SEND));
    }
    if cfg.smtp.is_none() {
        return Err(RpcError::new(error_code::CANNOT_SEND, reason::NO_SMTP_SERVER.with("account", key.as_str())));
    }
    let main_name = cfg.display_name.as_deref();
    let list = std::iter::once(Mailbox::new(&cfg.email, main_name))
        .chain(cfg.identities.iter().map(|i| Mailbox::new(&i.email, i.name.as_deref().or(main_name))))
        .collect();
    // The signatures, by address (`configuration.md`, section 6,
    // "Signatures"): the drafts of each address start with its own.
    let signatures = std::iter::once((&cfg.email, &cfg.signature))
        .chain(cfg.identities.iter().map(|i| (&i.email, &i.signature)))
        .filter_map(|(addr, sig)| sig.clone().map(|s| (addr.to_lowercase(), s)))
        .collect();
    Ok(Sendable { identities: Identities { list, signatures }, fake: false })
}

/// An account that can send, for `list_senders` and the choice of the
/// account that sends a reply.
struct Candidate {
    account_id: i64,
    key: String,
    sendable: Sendable,
}

/// Every account that can send, in display order (`account.position`):
/// those of `accounts.toml` with `[smtp]`, not read-only; with the fake
/// network, the accounts the file does not declare too (the fake mail of
/// `seed` is such an account, disabled since the file lacks it). Outside
/// the fake network a disabled account (its key left the file) never
/// sends: `sendable` does not find it in the file.
async fn senders(core: &Arc<Core>) -> Result<Vec<Candidate>, RpcError> {
    let rows: Vec<(i64, String)> = with_reader(core, |s| {
        Ok(s
            .conn()
            .prepare("SELECT id, config_key FROM account ORDER BY position, id")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<_, _>>()?)
    })
    .await?;
    let mut out = Vec::new();
    for (account_id, key) in rows {
        if let Ok(sendable) = sendable(core, account_id).await {
            out.push(Candidate { account_id, key, sendable });
        }
    }
    Ok(out)
}

/// Every address `accounts.toml` declares, lowercase: each account's own
/// and its identities. What the database cannot know, and what tells the
/// user's own mails from the rest (`get_thread`, which adds the archive
/// accounts' addresses it holds itself).
pub(crate) fn declared_addresses(core: &Arc<Core>) -> Vec<String> {
    let engine = core.engine.lock().unwrap();
    declared_of(&engine)
}

/// `declared_addresses` of an engine already locked (`reload_config`, which
/// holds the store then the engine).
pub(crate) fn declared_of(engine: &nm_engine::Engine) -> Vec<String> {
    engine
        .config()
        .accounts
        .values()
        .flat_map(|a| std::iter::once(a.email.to_lowercase()).chain(a.identities.iter().map(|i| i.email.to_lowercase())))
        .collect()
}

/// The identities `accounts.toml` declares, lowercase: the addresses of
/// `[[accounts.<key>.identities]]`, without the accounts' main addresses.
/// The aliases the list and the reader name (`Store::set_own_addresses`,
/// `alias.rs` in nm-store).
pub(crate) fn identities_of(engine: &nm_engine::Engine) -> Vec<String> {
    engine.config().accounts.values().flat_map(|a| a.identities.iter().map(|i| i.email.to_lowercase())).collect()
}

/// The addresses of an account, lowercase: its address and identities in
/// `accounts.toml`, else its address in the database (an archive account).
/// Never recipients of a reply to one of its mails.
async fn own_addresses(core: &Arc<Core>, account_id: i64) -> Result<Vec<String>, RpcError> {
    let declared: Option<Vec<String>> = {
        let engine = core.engine.lock().unwrap();
        engine.config().accounts.iter().find(|(key, _)| engine.account_id(key) == Some(account_id)).map(|(_, a)| {
            std::iter::once(a.email.to_lowercase()).chain(a.identities.iter().map(|i| i.email.to_lowercase())).collect()
        })
    };
    if let Some(own) = declared {
        return Ok(own);
    }
    let addr: Option<String> = with_reader(core, move |s| {
        Ok(s.conn().query_row("SELECT address FROM account WHERE id = ?1", [account_id], |r| r.get(0)).ok().flatten())
    })
    .await?;
    Ok(addr.map(|a| vec![a.to_lowercase()]).unwrap_or_default())
}

/// Who may send a reply to, or a forward of, a mail of `account_id`: that
/// account when it can; else every account that can (`reponse.md`,
/// section 4 ter). None: the reason the mail's account cannot, and that no
/// other account can either.
async fn sending_for(core: &Arc<Core>, account_id: i64) -> Result<Sending, RpcError> {
    match sendable(core, account_id).await {
        Ok(s) => return Ok(Sending::own_account(account_id, s.identities)),
        Err(e) if e.code == error_code::CANNOT_SEND => {}
        Err(e) => return Err(e),
    }
    let senders: Vec<Sender> =
        senders(core).await?.into_iter().map(|c| Sender { account_id: c.account_id, identities: c.sendable.identities }).collect();
    if senders.is_empty() {
        // Why the mail's own account cannot matters less than what to
        // do: give an account an SMTP server.
        return Err(RpcError::new(error_code::CANNOT_SEND, reason::NO_ACCOUNT_CAN_SEND));
    }
    Ok(Sending { own: own_addresses(core, account_id).await?, senders })
}

/// `list_senders`: the addresses a draft can be sent from, account by
/// account, main address first.
pub async fn list_senders(core: &Arc<Core>) -> Result<ListSendersResult, RpcError> {
    let items = senders(core)
        .await?
        .into_iter()
        .flat_map(|c| {
            let (account_id, key) = (c.account_id, c.key);
            c.sendable.identities.list.into_iter().map(move |m| SenderView { account_id, account: key.clone(), addr: m.addr, name: m.name })
        })
        .collect();
    Ok(ListSendersResult { items })
}

/// Only a person's client (`rights.rs`, the one definition).
use crate::rights::human;

/// Who may start a draft: a human's client, or an AI agent
/// (`mcp.md`, section 4: it prepares drafts, the user reviews them).
fn author(source: Source) -> Result<(), RpcError> {
    match source {
        Source::Mcp => Ok(()),
        s => human(s),
    }
}

/// Who may change the draft `id`: a human's client any draft, an AI agent
/// only the drafts it started (`draft.created_by = 'mcp'`, `mcp.md`,
/// section 4). The user's drafts stay readable to the agent, never
/// rewritten by it: an agent that read a hostile mail must not change what
/// the user is writing.
///
/// Checked before the change, outside its transaction: `created_by` never
/// changes once the row is written, so there is no window for a race.
pub(crate) async fn writer(core: &Arc<Core>, source: Source, id: i64) -> Result<(), RpcError> {
    if source != Source::Mcp {
        return human(source);
    }
    let created_by: Option<String> = with_reader(core, move |s| {
        Ok(s.conn().query_row("SELECT created_by FROM draft WHERE id = ?1", [id], |r| r.get(0)).ok())
    })
    .await?;
    match created_by.as_deref() {
        None => Err(RpcError::not_found(format!("draft {id}"))),
        Some(by) => agent_may_change(id, by),
    }
}

/// The rule of [`writer`] for an agent, from the draft's `created_by`.
fn agent_may_change(id: i64, created_by: &str) -> Result<(), RpcError> {
    if created_by == Source::Mcp.as_str() {
        Ok(())
    } else {
        Err(RpcError::new(
            error_code::FORBIDDEN,
            reason::DRAFT_BY_USER.with("draft", id),
        ))
    }
}

/// `prepare_draft`: what `r`, `R`, `f` or `c` opens, computed on a
/// connection of the read pool, without writing anything (`reponse.md`,
/// section 5): the draft already started to the mail (`reused`), or the
/// one the core proposes, `id` 0, which no row holds yet. The client
/// writes it with `create_draft` when there is something to keep (the
/// first pause of typing, a file, the sending).
///
/// Why: `create_draft` waits for the store's write lock, which the
/// synchronization takes batch after batch; during the import of an
/// account, the reply screen took ten seconds to open. A read never waits
/// for a write (SQLite in WAL mode).
pub async fn prepare(core: &Arc<Core>, p: CreateDraftParams, source: Source) -> Result<CreateDraftResult, RpcError> {
    human(source)?;
    let fake = fake_network();
    if p.kind == DraftKind::New {
        let (account_id, s) = new_mail_account(core, p.account).await?;
        let draft = with_reader(core, move |st| st.prepare_new_draft(account_id, &s.identities, p.body.as_deref())).await?;
        return Ok(CreateDraftResult { draft, reused: false, warning: None });
    }
    let (reply_to, account_id) = mail_account(core, p.reply_to).await?;
    // Resuming or discarding an existing draft needs no SMTP server: return
    // it directly before checking `sending_for`.
    if p.kind != DraftKind::Forward
        && let Some(draft) = with_reader(core, move |st| st.find_existing_draft(reply_to)).await?
    {
        return Ok(CreateDraftResult { draft, reused: true, warning: None });
    }
    let sending = sending_for(core, account_id).await?;
    let raw = core.raw.clone();
    let result = with_reader(core, move |st| match p.kind {
        DraftKind::Forward => st.prepare_forward_draft(reply_to, &sending, &p.quote_header, p.body.as_deref(), &raw, fake),
        kind => st
            .prepare_reply_draft(reply_to, kind == DraftKind::ReplySender, &sending, &p.quote_header, p.body.as_deref(), fake)
            .map(|(d, reused)| (d, reused, Vec::new())),
    })
    .await;
    finish(core, account_id, reply_to, result)
}

/// `create_draft`: a reply (to all, `r`, or to the sender, `R`), a forward
/// (`f`) or a new mail (`c`); for a reply or a forward, the one already
/// started to the same mail if any. The app calls it at the first save of
/// a draft `prepare_draft` proposed, with the text typed in `body`.
pub async fn create(core: &Arc<Core>, p: CreateDraftParams, source: Source) -> Result<CreateDraftResult, RpcError> {
    author(source)?;
    let result = create_any(core, p, source).await?;
    // The reply already started to this mail is given back (one reply per
    // mail): an agent may not take over the user's.
    if source == Source::Mcp && result.reused {
        let id = result.draft.id;
        writer(core, source, id).await.map_err(|_| {
            RpcError::new(
                error_code::FORBIDDEN,
                reason::REPLY_STARTED_BY_USER.with("draft", id),
            )
        })?;
    }
    Ok(result)
}

/// [`create`], once the source is allowed.
async fn create_any(core: &Arc<Core>, p: CreateDraftParams, source: Source) -> Result<CreateDraftResult, RpcError> {
    // A first save in the formatted mode: the draft is written, then its
    // body saved as HTML in one more revision. The rules that write a
    // draft (the quotation, the recipients) stay those of a text draft.
    if p.body_format.as_deref() == Some("html")
        && let Some(html) = p.body.clone()
    {
        let mut result =
            Box::pin(create_any(core, CreateDraftParams { body: Some(String::new()), body_format: None, ..p }, source)).await?;
        let (id, revision) = (result.draft.id, result.draft.revision);
        let edit = DraftEdit { body: Some(html), body_format: Some("html".into()), ..DraftEdit::default() };
        result.draft = with_store(core, move |s| {
            s.edit_draft(id, revision, &edit, source)?;
            s.get_draft(id)
        })
        .await?;
        return Ok(result);
    }
    if p.kind == DraftKind::New {
        let (account_id, s) = new_mail_account(core, p.account).await?;
        let draft = with_store(core, move |st| st.create_new_draft(account_id, &s.identities, p.body.as_deref(), source)).await?;
        return Ok(CreateDraftResult { draft, reused: false, warning: None });
    }
    let (reply_to, account_id) = mail_account(core, p.reply_to).await?;
    let sending = sending_for(core, account_id).await?;
    let raw = core.raw.clone();
    let result = with_store(core, move |st| match p.kind {
        DraftKind::Forward => st.create_forward_draft(reply_to, &sending, &p.quote_header, p.body.as_deref(), &raw, source),
        kind => st
            .create_reply_draft(reply_to, kind == DraftKind::ReplySender, &sending, &p.quote_header, p.body.as_deref(), source)
            .map(|(d, reused)| (d, reused, Vec::new())),
    })
    .await;
    finish(core, account_id, reply_to, result)
}

/// The account a new mail is sent from: the account of the view, if it
/// can send; else the first that can.
async fn new_mail_account(core: &Arc<Core>, account: Option<i64>) -> Result<(i64, Sendable), RpcError> {
    let chosen = match account {
        Some(a) => sendable(core, a).await.ok().map(|s| (a, s)),
        None => None,
    };
    match chosen {
        Some(c) => Ok(c),
        None => default_account(core).await,
    }
}

/// The mail answered or forwarded, and its account.
async fn mail_account(core: &Arc<Core>, reply_to: Option<i64>) -> Result<(i64, i64), RpcError> {
    let Some(reply_to) = reply_to else {
        return Err(RpcError::invalid("reply_to: the mail answered or forwarded"));
    };
    let account: Option<i64> = with_reader(core, move |s| {
        Ok(s.conn().query_row("SELECT account_id FROM message WHERE id = ?1", [reply_to], |r| r.get(0)).ok())
    })
    .await?;
    match account {
        Some(account_id) => Ok((reply_to, account_id)),
        None => Err(RpcError::not_found(format!("message {reply_to}"))),
    }
}

/// The result of `prepare_draft` or `create_draft` for a reply or a
/// forward. A body not downloaded yet is asked for first: the user is
/// waiting for it.
fn finish(
    core: &Arc<Core>,
    account_id: i64,
    reply_to: i64,
    result: Result<(DraftView, bool, Vec<String>), RpcError>,
) -> Result<CreateDraftResult, RpcError> {
    if let Err(e) = &result
        && e.code == error_code::BODY_PENDING
    {
        sync::prioritize(core, vec![(account_id, reply_to)]);
    }
    let (draft, reused, missing) = result?;
    let warning = (!missing.is_empty()).then(|| format!("not forwarded (not downloaded): {}", missing.join(", ")));
    Ok(CreateDraftResult { draft, reused, warning })
}

/// The account a new mail is sent from when the client names none, or
/// one that cannot send: the first account that can, in display order
/// (with the fake network, of the UI tests, any account of the database).
async fn default_account(core: &Arc<Core>) -> Result<(i64, Sendable), RpcError> {
    match senders(core).await?.into_iter().next() {
        Some(c) => Ok((c.account_id, c.sendable)),
        None => Err(RpcError::new(error_code::CANNOT_SEND, reason::NO_ACCOUNT_CAN_SEND)),
    }
}

/// `open_draft`: the latest version of a draft. (v1: nothing to mark, the
/// draft is never sent to the server while open; `brouillons.md`.)
pub async fn open(core: &Arc<Core>, p: DraftIdParams) -> Result<DraftView, RpcError> {
    with_reader(core, move |s| s.get_draft(p.id)).await
}

/// `update_draft`: what changed since the last save, the body at each pause,
/// the recipients and the subject when edited.
pub async fn update(core: &Arc<Core>, p: UpdateDraftParams, source: Source) -> Result<UpdateDraftResult, RpcError> {
    writer(core, source, p.id).await?;
    let list = |l: Option<Vec<AddressView>>| l.map(|l| l.into_iter().map(|a| Mailbox { addr: a.addr, name: a.name }).collect());
    // The sender: an address of an account that can send, now; its name
    // is the one `accounts.toml` gives it.
    // The signatures of the old and the new sender, when it changes.
    let mut signatures: Option<(Option<String>, Option<String>)> = None;
    let from = match p.from {
        Some(f) => {
            let s = sendable(core, f.account_id).await?;
            let new_signature = s.identities.signature(&f.addr).map(String::from);
            let Some(m) = s.identities.list.into_iter().find(|m| m.addr.eq_ignore_ascii_case(f.addr.trim())) else {
                return Err(RpcError::new(error_code::INVALID_PARAMS, reason::NOT_OWN_ADDRESS.with("address", f.addr.as_str())));
            };
            let id = p.id;
            let before = with_reader(core, move |s| s.get_draft(id)).await?;
            if !before.from.addr.eq_ignore_ascii_case(&m.addr) {
                // The old address may no longer send (its account changed
                // meanwhile): then its signature is unknown, and none is
                // replaced.
                let old_signature = sendable(core, before.send_account_id)
                    .await
                    .ok()
                    .and_then(|s| s.identities.signature(&before.from.addr).map(String::from));
                signatures = Some((old_signature, new_signature));
            }
            Some((f.account_id, m))
        }
        None => None,
    };
    let edit = DraftEdit {
        body: p.body,
        subject: p.subject,
        to: list(p.to),
        cc: list(p.cc),
        bcc: list(p.bcc),
        from,
        body_format: p.body_format,
        after_send: p.after_send,
    };
    // A new mail whose sender changed account moves to that account: its
    // row of Drafts and its copy on the old server go (`edit_draft_changes`).
    let core2 = core.clone();
    let revision = with_store(core, move |s| {
        let (revision, changes) = s.edit_draft_changes(p.id, p.revision, &edit, source)?;
        core2.events.lock().unwrap().emit(&changes);
        sync::wake(&core2, &changes);
        Ok(revision)
    })
    .await?;
    let signature = match signatures {
        Some((old, new)) => {
            let id = p.id;
            let saved = with_reader(core, move |s| s.get_draft(id)).await?;
            signature_change(&saved.body, &saved.body_format, old.as_deref(), new.as_deref())
        }
        None => None,
    };
    Ok(UpdateDraftResult { revision, signature })
}

/// The change of signature of a draft whose sender changed
/// (`nm_core::signature::change`), measured in the text the editor
/// counts: the body in text only; formatted, the text of its blocks
/// (`mail_html::ai_view`), where the quotation has no `>` to be found by,
/// so a signature is replaced or removed there, never inserted.
fn signature_change(body: &str, format: &str, old: Option<&str>, new: Option<&str>) -> Option<nm_api::TextChangeView> {
    let html = format == "html";
    let view;
    let text = if html {
        view = nm_store::mail_html::ai_view(body).view;
        view.as_str()
    } else {
        body
    };
    let c = nm_core::signature::change(text, old, new, !html)?;
    let r = c.utf16_range(text);
    Some(nm_api::TextChangeView { start: r.start, end: r.end, text: c.text })
}

/// `add_draft_attachment`: the file the app put in `incoming.noindex`,
/// taken by the core (`nm_store::outgoing`).
pub async fn add_attachment(core: &Arc<Core>, p: AddDraftAttachmentParams, source: Source) -> Result<AddDraftAttachmentResult, RpcError> {
    writer(core, source, p.id).await?;
    let (revision, attachment, warning) = with_store(core, move |s| {
        let (revision, mut attachment, warning) =
            s.add_draft_attachment(p.id, p.revision, &p.staged, &p.filename, p.mime_type.as_deref(), source)?;
        // Where the file came from, for the confirmation of an agent's
        // sending (`mcp.md`, section 17): shown, never read.
        if let Some(origin) = p.origin.as_deref().filter(|o| !o.is_empty()) {
            s.set_attachment_origin(attachment.id, origin)?;
            attachment.origin = Some(origin.to_string());
        }
        Ok((revision, attachment, warning))
    })
    .await?;
    Ok(AddDraftAttachmentResult { revision, attachment, warning })
}

pub async fn remove_attachment(core: &Arc<Core>, p: RemoveDraftAttachmentParams, source: Source) -> Result<UpdateDraftResult, RpcError> {
    writer(core, source, p.id).await?;
    let revision = with_store(core, move |s| s.remove_draft_attachment(p.id, p.revision, p.attachment_id, source)).await?;
    Ok(UpdateDraftResult { revision, signature: None })
}

/// `compose_formats`: the lists of `nm_core::formats`, and the mode a
/// draft starts in (`compose.format`).
pub fn compose_formats(core: &Arc<Core>) -> ComposeFormatsResult {
    use nm_core::formats::{COLORS, FONTS, SIZES};
    let default_format = core.engine.lock().unwrap().config().compose.format.to_string();
    ComposeFormatsResult {
        fonts: FONTS.iter().map(|f| FontView { name: f.name.into(), stack: f.stack.into() }).collect(),
        sizes: SIZES.iter().map(|s| SizeView { key: s.key.into(), css: s.css.into() }).collect(),
        colors: COLORS.iter().map(|c| ColorView { key: c.key.into(), hex: c.hex.into() }).collect(),
        default_format,
    }
}

/// `html_to_text`: the text a formatted draft becomes in text only, the
/// same as its text part when sent (`nm_store::mail_html`).
pub fn html_to_text(p: HtmlToTextParams) -> Result<HtmlToTextResult, RpcError> {
    if p.html.len() > nm_store::mail_html::MAX_HTML_BYTES {
        return Err(RpcError::new(error_code::INVALID_PARAMS, reason::FORMATTED_TEXT_TOO_BIG));
    }
    let (text, formatted) = nm_store::mail_html::to_text(&p.html);
    Ok(HtmlToTextResult { text, formatted })
}

/// `parse_addresses`: a pure function of the text (`compose::parse_address_list`),
/// on the socket so that the app does not repeat the rule.
pub fn parse_addresses(p: ParseAddressesParams) -> ParseAddressesResult {
    let (addresses, invalid) = nm_core::compose::parse_address_list(&p.text);
    ParseAddressesResult { addresses: addresses.into_iter().map(|m| AddressView { addr: m.addr, name: m.name }).collect(), invalid }
}

/// `suggest_recipients`: the addresses of every account of `accounts.toml`
/// are left out (one does not write to oneself).
pub async fn suggest(core: &Arc<Core>, p: SuggestRecipientsParams) -> Result<SuggestRecipientsResult, RpcError> {
    let own: Vec<String> = {
        let engine = core.engine.lock().unwrap();
        engine
            .config()
            .accounts
            .values()
            .flat_map(|a| std::iter::once(a.email.clone()).chain(a.identities.iter().map(|i| i.email.clone())))
            .map(|a| a.to_lowercase())
            .collect()
    };
    let limit = p.limit.clamp(1, 50);
    let items = with_reader(core, move |s| s.suggest_recipients(&p.query, limit, &own)).await?;
    Ok(SuggestRecipientsResult { items })
}

pub async fn discard(core: &Arc<Core>, p: DraftIdParams, source: Source) -> Result<DraftView, RpcError> {
    writer(core, source, p.id).await?;
    let core2 = core.clone();
    with_store(core, move |s| {
        let (view, changes) = s.discard_draft(p.id, source)?;
        core2.events.lock().unwrap().emit(&changes);
        sync::wake(&core2, &changes);
        Ok(view)
    })
    .await
}

/// `close_draft`: the reply was left (Escape). If it changed since its last
/// copy, it becomes the row of Drafts, and goes to the server's Drafts
/// (`nm-store`, `draft_copies.rs`).
pub async fn close(core: &Arc<Core>, p: DraftIdParams, source: Source) -> Result<(), RpcError> {
    writer(core, source, p.id).await?;
    let core2 = core.clone();
    with_store(core, move |s| close_now(&core2, s, p.id, source)).await
}

/// Closes a draft with the store's lock held: its MIME message in the raw
/// store, then the row of Drafts and the copy queued. Also used at start
/// for the drafts left open by a stop or a crash.
pub fn close_now(core: &Core, s: &mut nm_store::Store, id: i64, source: Source) -> Result<(), nm_store::StoreError> {
    // A new mail left empty is not worth a place in Drafts.
    if s.drop_if_blank(id)? {
        return Ok(());
    }
    let Some(mime) = s.draft_to_close(id, USER_AGENT)? else { return Ok(()) };
    let written = core.raw.write(&mime).and_then(|w| core.raw.barrier().map(|()| w)).map_err(|e| nm_store::StoreError::Io(e.to_string()))?;
    let changes = s.close_draft(id, &written, &mime, source)?;
    core.events.lock().unwrap().emit(&changes);
    sync::wake(core, &changes);
    Ok(())
}

/// The `User-Agent` of the mails and drafts written by NiceMailer.
pub const USER_AGENT: &str = concat!("NiceMailer/", env!("CARGO_PKG_VERSION"));

/// `send_draft`: queued, due after `compose.undo_send_seconds`; the
/// account's sender is woken to sleep until then.
///
/// An AI agent's `send_draft` queues nothing: it asks the user
/// (`send_requests.rs`, `mcp.md`, section 6).
pub async fn send(core: &Arc<Core>, p: SendDraftParams, source: Source) -> Result<SendDraftResult, RpcError> {
    if source == Source::Mcp {
        return crate::send_requests::request(core, p).await;
    }
    human(source)?;
    let id = p.id;
    // The account that sends, which may not be the draft's own.
    let account: i64 = with_reader(core, move |s| s.get_draft(id)).await?.send_account_id;
    // Checked again now: the file may have changed since the draft began.
    let s = sendable(core, account).await?;
    let delay = core.engine.lock().unwrap().config().compose.undo_send_seconds;
    let ua = USER_AGENT;
    let core2 = core.clone();
    let send_at = with_store(core, move |s| {
        let (at, changes) = s.send_draft(p.id, p.revision, &p.body, p.body_format.as_deref(), p.after_send, delay, ua, source)?;
        core2.events.lock().unwrap().emit(&changes);
        sync::wake(&core2, &changes);
        Ok(at)
    })
    .await?;
    if s.fake {
        fake_delivery(core.clone(), account, s.identities.own(), send_at);
    }
    Ok(SendDraftResult { send_at: Some(send_at), request_id: None })
}

/// The UI tests: once due, the mails of a fake account are recorded as
/// accepted by a server that does not exist, and copied to nowhere.
pub(crate) fn fake_delivery(core: Arc<Core>, account_id: i64, own: Vec<String>, send_at: i64) {
    tokio::spawn(async move {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
        tokio::time::sleep(std::time::Duration::from_millis(((send_at - now).max(0) * 1000 + 300) as u64)).await;
        let _ = tokio::task::spawn_blocking(move || {
            let mut store = core.lock_store("fake delivery");
            let Ok(jobs) = store.send_claim(account_id) else { return };
            for job in jobs {
                let Ok(written) = core.raw.write(&job.copy) else { continue };
                if let Ok(changes) = store.send_accepted(job.action_id, &written, &[], &own) {
                    core.events.lock().unwrap().emit(&changes);
                }
                if let Ok(changes) = store.send_copied(job.action_id, None) {
                    core.events.lock().unwrap().emit(&changes);
                }
            }
        })
        .await;
    });
}

/// `cancel_send`: the draft editable again, if the mail has not started
/// leaving.
pub async fn cancel(core: &Arc<Core>, p: DraftIdParams, source: Source) -> Result<DraftView, RpcError> {
    human(source)?;
    let core2 = core.clone();
    with_store(core, move |s| {
        let (view, changes) = s.cancel_send(p.id, source)?;
        core2.events.lock().unwrap().emit(&changes);
        sync::wake(&core2, &changes);
        Ok(view)
    })
    .await
}
