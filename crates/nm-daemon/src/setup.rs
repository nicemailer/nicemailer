//! Creating, renaming and removing an IMAP account (`plan-imap.md`, phase
//! 7; `import-initial.md`; `configuration.md`, sections 5 and 6).
//!
//! These commands carry a password, or delete mail: only a human's client
//! (app, CLI, TUI) may call them, never an agent (`configuration.md`,
//! section 6). No lock of the core is held while the server answers.
//!
//! `add_account`, in this order, so that the worker that `accounts.toml`
//! starts finds everything ready:
//! 1. log in; list the folders; in a mailbox whose settings other Macs
//!    share already (folder `nicemailer-sync`), read them first: their
//!    roles choose the folders (`synchronisation-configuration.md`,
//!    section 7, "Ajout d'un compte"); create those the roles need;
//! 2. read the boundary of the screening and the recipients of Sent;
//! 3. database: the account, the roles, the shared settings applied, the
//!    boundary, the correspondents' decisions (never over a decision
//!    received), the server-side archiving queued;
//! 4. the password in the Keychain, bound to this server;
//! 5. `accounts.toml`, read again and written atomically; then applied at
//!    once (the worker starts, sends the archiving, then synchronizes).
//!
//! An account created read-only (only looked at) gets the steps it skipped
//! later, from `activate_account`.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

use nm_api::reason;
use nm_api::{
    AcceptCorrespondentsParams, AcceptCorrespondentsResult, ActivateAccountParams, ActivateAccountResult, AddAccountParams, AddAccountResult, ArchiveCount,
    CountArchiveParams, DiscoverAccountParams, DiscoveryReport, PrepareActivationParams, RemoveAccountParams, RenameAccountParams, RpcError,
    SetFolderRolesParams, SmtpTestReport, TestAccountParams, TestAccountReport, TestSmtpParams, UpdateAccountParams, UpdateAccountResult, error_code,
};
use nm_core::{FolderRole, Source};
use nm_engine::config_write::{self, NewAccount, NewServer};
use nm_engine::providers::Existing;
use nm_engine::secrets::{Binding, Credential};
use nm_engine::setup;
use nm_store::setup::{ArchiveCriteria, RoleAssignment};

use crate::{Core, with_store};

/// Only a person's client (`rights.rs`, the one definition).
use crate::rights::human;

/// A failure of the IMAP server, its answer cited as it is.
fn server(e: impl std::fmt::Display) -> RpcError {
    RpcError::new(error_code::SERVER, reason::IMAP_FAILED.with("server_text", e.to_string()))
}

/// An IMAP failure of the creation methods, whose reason tells a client
/// which field to correct (`error_code::SERVER`): the password
/// (`imap_auth_refused`), the server (`imap_unreachable`), or neither
/// (`imap_failed`).
fn imap_failure(e: nm_proto::imap::ImapError) -> RpcError {
    use nm_proto::imap::ImapError as E;
    let why = match &e {
        E::AuthFailed(_) => reason::IMAP_AUTH_REFUSED,
        E::Connect(_) | E::Tls(_) | E::Timeout(_) | E::Closed | E::Bye(_) | E::Io(_) => reason::IMAP_UNREACHABLE,
        _ => reason::IMAP_FAILED,
    };
    RpcError::new(error_code::SERVER, why.with("server_text", e.to_string()))
}

/// A mistake of the client's program (`invalid_params`), `e` its detail.
fn invalid(e: impl std::fmt::Display) -> RpcError {
    RpcError::invalid(e)
}

/// A value the user gave that cannot be used: its reason.
fn refused(why: impl Into<nm_api::Why>) -> RpcError {
    RpcError::new(error_code::INVALID_PARAMS, why)
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// The account's own addresses, lowercase.
fn own(email: &str, identities: &[String]) -> Vec<String> {
    std::iter::once(email).chain(identities.iter().map(String::as_str)).map(|a| a.trim().to_lowercase()).collect()
}

/// With `oauth: {flow}`, the IMAP server the client names must be one the
/// token may go to: a host of the compiled provider table, in TLS
/// (`oauth2.md`, section 7, "Serveurs autorisés"). Checked before any
/// connection: without it, a client could make the core send the flow's
/// access token, valid one hour for the whole mailbox, to any server that
/// announces `AUTH=XOAUTH2`.
fn oauth_server_allowed(oauth: Option<&nm_api::OauthFlow>, imap: &nm_api::ImapParams) -> Result<(), RpcError> {
    if oauth.is_none() {
        return Ok(());
    }
    if nm_engine::oauth2::provider_for_imap(&imap.host).is_none()
        || matches!(setup::spec_of(imap).map_err(invalid)?.security, nm_proto::imap::Security::None)
    {
        return Err(refused(reason::OAUTH2_UNKNOWN_SERVER.with("host", imap.host.as_str())));
    }
    Ok(())
}

/// `test_account`: the server tried, nothing written anywhere.
pub async fn test_account(core: &Arc<Core>, p: TestAccountParams, source: Source) -> Result<TestAccountReport, RpcError> {
    human(source)?;
    let spec = setup::spec_of(&p.imap).map_err(invalid)?;
    let user = setup::username_of(&p.imap, &p.email);
    let import = core.engine.lock().unwrap().config().import.clone();
    oauth_server_allowed(p.oauth.as_ref(), &p.imap)?;
    // `oauth: {flow}` replaces the password: the tokens stay in the core,
    // attached to the flow (`specifications/oauth2.md`, section 8).
    let tokens = match &p.oauth {
        Some(o) => Some(core.oauth.take_flow(&o.flow, &p.email).map_err(|w| RpcError::new(error_code::SERVER, w))?),
        None => None,
    };
    let cred = match &tokens {
        Some(t) => nm_engine::probe::Cred::Token(&t.access_token),
        None => nm_engine::probe::Cred::Password(&p.password),
    };
    setup::test_account(&spec, &user, cred, &own(&p.email, &p.identities), &import, now()).await.map_err(imap_failure)
}

/// `discover_account`: the servers of an address, from the database of
/// providers and the MX of its domain (`docs/accounts.md`, "Finding the
/// servers"). Nothing is written, no mail server is contacted.
pub async fn discover_account(core: &Arc<Core>, p: DiscoverAccountParams, source: Source) -> Result<DiscoveryReport, RpcError> {
    human(source)?;
    if let Some(imap) = &p.imap {
        setup::spec_of(imap).map_err(invalid)?;
    }
    // Every account the core has, for the key proposed: those of the
    // database (IMAP, disabled ones too, and archives), as `list_accounts`
    // gives them, and those of the file the database has not seen yet.
    let rows = crate::with_reader(core, |s| s.list_account_rows()).await?;
    let existing: Vec<Existing> = {
        let engine = core.engine.lock().unwrap();
        let mut v: Vec<Existing> =
            engine.account_views(rows).into_iter().map(|a| Existing { key: a.key, email: a.email }).collect();
        for (key, a) in &engine.config().accounts {
            if !v.iter().any(|e| &e.key == key) {
                v.push(Existing { key: key.clone(), email: Some(a.email.clone()) });
            }
        }
        v
    };
    if nm_engine::providers::split_address(&p.email).is_err() {
        return Err(refused(reason::ADDRESS_INVALID.with("address", p.email.as_str())));
    }
    nm_engine::discover::discover(&p.email, &existing, p.imap.as_ref(), core.oauth.client_id().is_some()).await.map_err(invalid)
}

/// `test_smtp`: the candidates tried in order, the first that works
/// chosen. The IMAP password goes only to a server of the IMAP server's
/// organization (`nm_engine::discover::test_smtp`).
pub async fn test_smtp(core: &Arc<Core>, p: TestSmtpParams, source: Source) -> Result<SmtpTestReport, RpcError> {
    human(source)?;
    for c in &p.candidates {
        setup::spec_of(&c.server).map_err(invalid)?;
    }
    if p.smtp_password.as_deref() == Some("") {
        return Err(refused(reason::SMTP_PASSWORD_EMPTY));
    }
    let token = match &p.oauth {
        Some(o) => Some(core.oauth.take_flow(&o.flow, &p.email).map_err(|w| RpcError::new(error_code::SERVER, w))?.access_token),
        None => None,
    };
    Ok(nm_engine::discover::test_smtp(&p.email, &p.imap, &p.password, p.smtp_password.as_deref(), token.as_ref(), &p.candidates).await)
}

/// The `security` of `accounts.toml` from the client's word, checked.
fn security_of(p: &nm_api::ImapParams) -> Result<nm_engine::config::Security, RpcError> {
    Ok(match setup::spec_of(p).map_err(invalid)?.security {
        nm_proto::imap::Security::Tls => nm_engine::config::Security::Tls,
        nm_proto::imap::Security::Starttls => nm_engine::config::Security::Starttls,
        nm_proto::imap::Security::None => nm_engine::config::Security::None,
    })
}

/// `count_archive`: the exact count of the import screen.
pub async fn count_archive(core: &Arc<Core>, p: CountArchiveParams, source: Source) -> Result<ArchiveCount, RpcError> {
    human(source)?;
    let spec = setup::spec_of(&p.imap).map_err(invalid)?;
    let user = setup::username_of(&p.imap, &p.email);
    for d in [&p.read_before, &p.unread_before].into_iter().flatten() {
        setup::parse_day(d).ok_or_else(|| refused(reason::DATE_INVALID.with("date", d.as_str())))?;
    }
    oauth_server_allowed(p.oauth.as_ref(), &p.imap)?;
    // `oauth: {flow}` replaces the password, as in `test_account`.
    let tokens = match &p.oauth {
        Some(o) => Some(core.oauth.take_flow(&o.flow, &p.email).map_err(|w| RpcError::new(error_code::SERVER, w))?),
        None => None,
    };
    let cred = match &tokens {
        Some(t) => nm_engine::probe::Cred::Token(&t.access_token),
        None => nm_engine::probe::Cred::Password(&p.password),
    };
    let mut s = setup::open(&spec, &user, cred).await.map_err(imap_failure)?;
    s.forbid_writes();
    let n = setup::count_archive(&mut s, p.uidnext, p.read_before.as_deref(), p.unread_before.as_deref()).await.map_err(imap_failure)?;
    s.logout().await;
    Ok(n)
}

/// The folder of each workflow role (`setup::plan_roles`), from the
/// server's folders.
fn roles_for(
    chosen: &BTreeMap<FolderRole, String>,
    entries: &[nm_proto::imap::ListEntry],
    namespace: Option<&nm_proto::imap::Namespace>,
) -> BTreeMap<FolderRole, String> {
    let proposed = nm_engine::folders::propose_roles(entries, namespace);
    let pairs: Vec<(&str, Option<&str>)> =
        entries.iter().zip(&proposed).map(|(e, r)| (e.name.name.as_str(), r.as_ref().map(|(r, _)| *r))).collect();
    setup::plan_roles(chosen, &pairs, namespace.map(|n| n.prefix.as_str()).unwrap_or(""))
}

/// `add_account`.
pub async fn add_account(core: &Arc<Core>, p: AddAccountParams, source: Source) -> Result<AddAccountResult, RpcError> {
    human(source)?;
    config_write::check_key(&p.key).map_err(invalid)?;
    // With `oauth: {flow}`, no password is asked: the flow's tokens are
    // stored in the Keychain instead (`specifications/oauth2.md`, section 8).
    if p.oauth.is_none() && p.password.is_empty() {
        return Err(refused(reason::PASSWORD_EMPTY));
    }
    if p.oauth.is_some() && p.smtp_password.is_some() {
        return Err(refused(reason::INVALID_PARAMS.with("detail", "an OAuth2 account has no SMTP password: the same token is used")));
    }
    oauth_server_allowed(p.oauth.as_ref(), &p.imap)?;
    // The flow must have succeeded, for this address.
    let tokens = match &p.oauth {
        Some(o) => Some(core.oauth.take_flow(&o.flow, &p.email).map_err(|w| RpcError::new(error_code::SERVER, w))?),
        None => None,
    };
    let (config_path, secrets, import) = {
        let engine = core.engine.lock().unwrap();
        if engine.config().accounts.contains_key(&p.key) {
            return Err(refused(reason::ACCOUNT_EXISTS.with("account", p.key.as_str())));
        }
        (engine.accounts_path(), engine.secrets(), engine.config().import.clone())
    };
    for d in [&p.archive_read_before, &p.archive_unread_before].into_iter().flatten() {
        setup::parse_day(d).ok_or_else(|| refused(reason::DATE_INVALID.with("date", d.as_str())))?;
    }
    if p.read_only && (p.archive_read_before.is_some() || p.archive_unread_before.is_some()) {
        return Err(refused(reason::READ_ONLY_ARCHIVES_NOTHING));
    }
    if p.read_only && p.config_sync {
        return Err(refused(reason::CONFIG_SYNC_READ_ONLY));
    }
    let author = p.config_sync_author.as_deref().map(str::trim).filter(|a| !a.is_empty()).map(String::from);
    if let Some(a) = &author
        && !nm_engine::config::valid_sync_author(a)
    {
        return Err(refused(reason::CONFIG_SYNC_AUTHOR_INVALID.with("author", a.as_str())));
    }
    if p.config_sync && author.is_none() {
        return Err(refused(reason::CONFIG_SYNC_AUTHOR_MISSING));
    }
    let spec = setup::spec_of(&p.imap).map_err(invalid)?;
    let user = setup::username_of(&p.imap, &p.email);
    let own = own(&p.email, &[]);
    // Checked before anything is done: a wrong SMTP server must not leave
    // an account half created.
    let smtp = match &p.smtp {
        Some(s) => Some(NewServer {
            host: s.host.clone(),
            port: s.port,
            security: security_of(s)?,
            username: setup::username_of(s, &p.email),
            ca_file: s.ca_file.clone(),
        }),
        None => None,
    };
    let smtp_password = match (&p.smtp_password, &smtp) {
        (None, _) => None,
        (Some(pw), _) if pw.is_empty() => return Err(refused(reason::SMTP_PASSWORD_EMPTY)),
        (Some(_), None) => return Err(refused(reason::SMTP_PASSWORD_WITHOUT_SERVER)),
        (Some(pw), Some(s)) => Some(Credential {
            binding: Binding::with_ca_file(&s.host, &s.username, s.ca_file.as_deref().map(std::path::Path::new)),
            secret: nm_engine::config::SecretString::new(pw.clone()),
        }),
    };

    // 1 and 2: the server.
    let cred = match &tokens {
        Some(t) => nm_engine::probe::Cred::Token(&t.access_token),
        None => nm_engine::probe::Cred::Password(&p.password),
    };
    let mut s = setup::open(&spec, &user, cred).await.map_err(imap_failure)?;
    if p.read_only {
        s.forbid_writes();
    }
    let namespace = s.namespace().await.ok().and_then(|n| n.personal.into_iter().next());
    let entries = s.list().await.map_err(server)?;
    // Settings other Macs share already: read before anything is created,
    // so that their roles choose the folders. A read-only account never
    // shares (it would write to the server).
    let prefix = namespace.as_ref().map(|n| n.prefix.clone()).unwrap_or_default();
    let shared_path = if p.read_only {
        None
    } else {
        let selectable = entries.iter().filter(|e| e.selectable()).map(|e| e.name.name.as_str());
        nm_engine::sync::config_sync::find_folder(selectable, &prefix)
    };
    if shared_path.is_some() && author.is_none() {
        s.logout().await;
        return Err(refused(reason::CONFIG_SYNC_AUTHOR_MISSING));
    }
    let received = match &shared_path {
        Some(path) => Some(nm_engine::sync::config_sync::read_folder(&mut s, path, &p.key).await.map_err(server)?),
        None => None,
    };
    let sharing = author.is_some() && (p.config_sync || received.is_some());
    // The user's choices win over the roles received, which win over the
    // proposals: the screen showed the received ones as its defaults.
    let received_roles = received.as_ref().map(|r| r.roles()).unwrap_or_default();
    let shown = roles_for(&received_roles, &entries, namespace.as_ref());
    let mut chosen = received_roles;
    chosen.extend(p.roles.clone());
    let mut roles = roles_for(&chosen, &entries, namespace.as_ref());
    let created = if p.read_only {
        // Nothing created: the roles without folder stay unassigned.
        let existing: BTreeSet<String> = entries.iter().map(|e| e.name.name.clone()).collect();
        roles.retain(|r, path| *r == FolderRole::Inbox || existing.contains(path));
        Vec::new()
    } else {
        let paths: Vec<String> = roles.values().cloned().collect();
        setup::create_folders(&mut s, &paths).await.map_err(server)?
    };
    let inbox_status = s.status(&nm_proto::imap::MailboxName::inbox()).await.map_err(server)?;
    let boundary = p.uidnext.unwrap_or_else(|| inbox_status.uid_next.unwrap_or(1));
    let inbox_uidvalidity = inbox_status.uid_validity;
    let recipients = if p.correspondents && let Some(sent) = roles.get(&FolderRole::Sent) {
        setup::sent_recipients(&mut s, sent, &own).await.map_err(server)?
    } else {
        Vec::new()
    };
    s.logout().await;

    // 3: the database.
    let delimiter: BTreeMap<String, Option<String>> = entries.iter().map(|e| (e.name.name.clone(), e.delimiter.map(String::from))).collect();
    let default_delim = entries.iter().find_map(|e| e.delimiter).map(String::from);
    // The app sends every role, changed or not. A role left as the screen
    // showed it (the one received, or the proposal) is the core's choice,
    // dated 0: it is not published, and a role received wins over it. A
    // role the user changed is theirs, and published
    // (`synchronisation-configuration.md`, section 5, "Dates").
    let (kept, changed): (Vec<RoleAssignment>, Vec<RoleAssignment>) = roles
        .iter()
        .map(|(role, path)| RoleAssignment {
            path: path.clone(),
            delimiter: delimiter.get(path).cloned().unwrap_or_else(|| default_delim.clone()),
            role: Some(*role),
        })
        .partition(|a| a.role.and_then(|r| shown.get(&r)) == Some(&a.path));
    let archive_to = roles.get(&FolderRole::Archive).cloned().unwrap_or_default();
    let archive = (p.archive_read_before.is_some() || p.archive_unread_before.is_some()).then(|| ArchiveCriteria {
        from_path: "INBOX".into(),
        to_path: archive_to,
        from_uidvalidity: inbox_uidvalidity,
        boundary,
        read_before: p.archive_read_before.clone(),
        unread_before: p.archive_unread_before.clone(),
        batch_size: import.batch_size as u32,
    });
    let key = p.key.clone();
    let own2 = own.clone();
    let mark_correspondents = p.correspondents;
    let config_delimiter = shared_path.as_ref().and_then(|p| delimiter.get(p).cloned()).flatten();
    let shared = received.zip(shared_path.clone()).zip(author.clone());
    let (account_id, correspondents, shared_applied) = with_store(core, move |st| {
        let id = st.prepare_imap_account(&key, source)?;
        st.set_folder_roles(id, &kept, Source::Core)?;
        // Apply the shared settings **before** the user's explicit role
        // overrides (`changed`), so a user override gets `max(now, remote + 1)`
        // and wins even if a peer's clock is slightly ahead. Also before the
        // correspondents and the first screening: a sender another Mac decided
        // is never put in the Quarantine here, nor accepted automatically over
        // that decision. The read is recorded, so that the worker does not
        // read the same messages again, nor write a first stock.
        let mut applied = 0;
        if let Some(((r, path), author)) = &shared {
            st.config_sync_enable(id)?;
            st.config_sync_folder(id, path, config_delimiter.as_deref())?;
            applied = st.apply_config_sync(id, &r.document, author)?.applied as u64;
            st.config_sync_save_read(id, r.uidvalidity, &r.uids, &r.status)?;
            if r.newer_format {
                st.config_sync_set_problem(id, Some("format_newer"))?;
            }
        }
        st.set_folder_roles(id, &changed, source)?;
        let inbox: i64 = st.conn().query_row("SELECT id FROM folder WHERE account_id = ?1 AND role = 'inbox'", [id], |r| r.get(0))?;
        st.set_screening_start(inbox, boundary)?;
        let n = st.add_correspondents(&recipients, &own2)?;
        if mark_correspondents {
            st.mark_correspondents_accepted(id)?;
        }
        if let Some(c) = &archive {
            st.queue_initial_archive(id, c, source)?;
        }
        Ok((id, n, applied))
    })
    .await?;

    // 4: the secret, for this server: the password, or the OAuth2 entry
    // (the flow's refresh token) of the flow, stored in the same Keychain
    // item, bound to this server and user name. Saved before the file, so
    // that the worker the file starts finds it.
    let key = p.key.clone();
    let secrets2 = secrets.clone();
    let oauth2 = core.oauth.clone();
    let (flow, email2, host2, user2, ca2, password2) = (
        p.oauth.as_ref().map(|o| o.flow.clone()),
        p.email.clone(),
        p.imap.host.clone(),
        user.clone(),
        p.imap.ca_file.clone(),
        p.password.clone(),
    );
    tokio::task::spawn_blocking(move || -> Result<(), String> {
        match &flow {
            Some(flow) => {
                oauth2.store_flow(&key, &email2, &host2, &user2, secrets2.as_ref(), flow).map_err(|w| w.message())?;
            }
            None => {
                let credential = Credential {
                    binding: Binding::with_ca_file(&host2, &user2, ca2.as_deref().map(std::path::Path::new)),
                    secret: nm_engine::config::SecretString::new(password2),
                };
                secrets2.set_imap(&key, &credential)?;
            }
        }
        match &smtp_password {
            Some(c) => secrets2.set_smtp(&key, c),
            None => Ok(()),
        }
    })
    .await
    .map_err(|e| RpcError::internal(e))?
    .map_err(|e| RpcError::new(error_code::SECRETS, reason::KEYCHAIN.with("system_text", e)))?;

    // 5: the file, then applied.
    let new = NewAccount {
        key: p.key.clone(),
        email: p.email.clone(),
        display_name: p.display_name.clone(),
        host: p.imap.host.clone(),
        port: p.imap.port,
        security: security_of(&p.imap)?,
        username: user,
        ca_file: p.imap.ca_file.clone(),
        read_only: p.read_only,
        auth: p.oauth.as_ref().map(|_| "oauth2".to_string()),
        smtp,
        config_sync_author: author.clone().filter(|_| sharing),
    };
    write_file(core, move |t| config_write::add_account(t, &new), &config_path).await?;
    Ok(AddAccountResult {
        account_id,
        created,
        roles: roles.into_iter().collect(),
        correspondents,
        archive_queued: p.archive_read_before.is_some() || p.archive_unread_before.is_some(),
        config_sync: sharing,
        shared_applied,
    })
}

/// Writes the file with `change`, then applies it at once (the watch
/// would too, a moment later; reading the same text twice does nothing).
async fn write_file(
    core: &Arc<Core>,
    change: impl FnOnce(&str) -> Result<String, String> + Send + 'static,
    path: &std::path::Path,
) -> Result<(), RpcError> {
    let path = path.to_path_buf();
    let core2 = core.clone();
    tokio::task::spawn_blocking(move || -> Result<(), String> {
        config_write::update(&path, change)?;
        crate::reload_config(&core2);
        Ok(())
    })
    .await
    .map_err(|e| RpcError::internal(e))?
    .map_err(|e| RpcError::internal(e))
}

/// `set_folder_roles`: the roles of an existing account changed; the
/// folders named that the server lacks are created if asked.
pub async fn set_folder_roles(core: &Arc<Core>, p: SetFolderRolesParams, source: Source) -> Result<Vec<String>, RpcError> {
    human(source)?;
    let (secrets, account, id) = {
        let engine = core.engine.lock().unwrap();
        let account = engine.config().accounts.get(&p.account).cloned().ok_or_else(|| RpcError::new(error_code::NOT_FOUND, reason::ACCOUNT_UNKNOWN.with("account", p.account.as_str())))?;
        let id = engine.account_id(&p.account).ok_or_else(|| RpcError::new(error_code::NOT_FOUND, reason::ACCOUNT_UNKNOWN.with("account", p.account.as_str())))?;
        (engine.secrets(), account, id)
    };
    let key = p.account.clone();
    let acc = account.clone();
    let password = tokio::task::spawn_blocking(move || nm_engine::secrets::imap_password(secrets.as_ref(), &key, &acc))
        .await
        .map_err(|e| RpcError::internal(e))?
        .map_err(|r| RpcError::new(error_code::ACCOUNT_NOT_READY, r.why(&p.account, &account)))?;
    let spec = nm_engine::probe::imap_spec(&account);
    let mut s = setup::open(&spec, &account.imap.username, nm_engine::probe::Cred::Password(password.expose())).await.map_err(server)?;
    let entries = s.list().await.map_err(server)?;
    let existing: BTreeSet<String> = entries.iter().map(|e| e.name.name.clone()).collect();
    let paths: Vec<String> = p.roles.values().cloned().collect();
    let missing: Vec<&String> = paths.iter().filter(|x| !existing.contains(*x)).collect();
    let created = if p.create_missing {
        setup::create_folders(&mut s, &paths).await.map_err(server)?
    } else if let Some(m) = missing.first() {
        return Err(refused(reason::SERVER_FOLDER_MISSING.with("folder", m.as_str())));
    } else {
        Vec::new()
    };
    s.logout().await;
    let delimiter = entries.iter().find_map(|e| e.delimiter).map(String::from);
    let assignments: Vec<RoleAssignment> =
        p.roles.iter().map(|(r, path)| RoleAssignment { path: path.clone(), delimiter: delimiter.clone(), role: Some(*r) }).collect();
    let core2 = core.clone();
    with_store(core, move |st| {
        let changes = st.set_folder_roles(id, &assignments, source)?;
        core2.events.lock().unwrap().emit(&changes);
        Ok(())
    })
    .await?;
    if let Some(syncer) = core.syncer.get() {
        syncer.sync_now(Some(&p.account));
    }
    Ok(created)
}

/// A read-only account of the file, its id and its password from the
/// Keychain: what `prepare_activation` and `activate_account` start from.
async fn read_only_account(
    core: &Arc<Core>,
    key: &str,
) -> Result<(nm_engine::config::AccountConfig, i64, nm_engine::config::SecretString), RpcError> {
    let (secrets, account, id) = {
        let engine = core.engine.lock().unwrap();
        let missing = || RpcError::new(error_code::NOT_FOUND, reason::ACCOUNT_UNKNOWN.with("account", key));
        let account = engine.config().accounts.get(key).cloned().ok_or_else(missing)?;
        let id = engine.account_id(key).ok_or_else(missing)?;
        (engine.secrets(), account, id)
    };
    if !account.read_only {
        return Err(refused(reason::ACCOUNT_SET_UP.with("account", key)));
    }
    let (k, acc) = (key.to_string(), account.clone());
    let password = tokio::task::spawn_blocking(move || nm_engine::secrets::imap_password(secrets.as_ref(), &k, &acc))
        .await
        .map_err(|e| RpcError::internal(e))?
        .map_err(|r| RpcError::new(error_code::ACCOUNT_NOT_READY, r.why(key, &account)))?;
    Ok((account, id, password))
}

/// The account's own addresses: its address and its identities.
fn own_of(account: &nm_engine::config::AccountConfig) -> Vec<String> {
    let identities: Vec<String> = account.identities.iter().map(|i| i.email.clone()).collect();
    own(&account.email, &identities)
}

/// `prepare_activation`: the report of `test_account` for a read-only
/// account, its password taken from the Keychain. Nothing is written: the
/// connection is read-only too.
pub async fn prepare_activation(core: &Arc<Core>, p: PrepareActivationParams, source: Source) -> Result<TestAccountReport, RpcError> {
    human(source)?;
    let (account, _, password) = read_only_account(core, &p.account).await?;
    let spec = nm_engine::probe::imap_spec(&account);
    setup::test_account(&spec, &account.imap.username, nm_engine::probe::Cred::Password(password.expose()), &own_of(&account), &account.import, now())
        .await
        .map_err(imap_failure)
}

/// `activate_account`: a read-only account made writable, with the steps
/// of `add_account` that read-only skipped (`docs/accounts.md`, "Looking
/// first"). In this order, for the same reason: the worker that the file
/// restarts writable finds everything ready.
/// 1. log in; create the folders the roles need; read the boundary again
///    and the recipients of Sent;
/// 2. database: the roles, the boundary set again (the mails that came
///    while the account was looked at are not screened: they are already
///    there, `import-initial.md`, section 1), the correspondents, the
///    archiving queued;
/// 3. `read_only` removed from `accounts.toml`, applied at once: the
///    read-only worker stops, a writable one starts, sends the archiving,
///    then synchronizes.
///
/// A failure before step 3 leaves the account read-only: the folders
/// created stay (asked again, they are found), and the call can be made
/// again.
pub async fn activate_account(core: &Arc<Core>, p: ActivateAccountParams, source: Source) -> Result<ActivateAccountResult, RpcError> {
    human(source)?;
    for d in [&p.archive_read_before, &p.archive_unread_before].into_iter().flatten() {
        setup::parse_day(d).ok_or_else(|| refused(reason::DATE_INVALID.with("date", d.as_str())))?;
    }
    let (account, id, password) = read_only_account(core, &p.account).await?;
    let config_path = core.engine.lock().unwrap().accounts_path();
    let own = own_of(&account);

    // 1: the server.
    let spec = nm_engine::probe::imap_spec(&account);
    let mut s = setup::open(&spec, &account.imap.username, nm_engine::probe::Cred::Password(password.expose())).await.map_err(imap_failure)?;
    let namespace = s.namespace().await.ok().and_then(|n| n.personal.into_iter().next());
    let entries = s.list().await.map_err(server)?;
    let roles = roles_for(&p.roles, &entries, namespace.as_ref());
    let paths: Vec<String> = roles.values().cloned().collect();
    let created = setup::create_folders(&mut s, &paths).await.map_err(server)?;
    let inbox_status = s.status(&nm_proto::imap::MailboxName::inbox()).await.map_err(server)?;
    let boundary = p.uidnext.unwrap_or_else(|| inbox_status.uid_next.unwrap_or(1));
    let inbox_uidvalidity = inbox_status.uid_validity;
    let recipients = match (p.correspondents, roles.get(&FolderRole::Sent)) {
        (true, Some(sent)) => setup::sent_recipients(&mut s, sent, &own).await.map_err(server)?,
        _ => Vec::new(),
    };
    s.logout().await;

    // 2: the database.
    let delimiter: BTreeMap<String, Option<String>> = entries.iter().map(|e| (e.name.name.clone(), e.delimiter.map(String::from))).collect();
    let default_delim = entries.iter().find_map(|e| e.delimiter).map(String::from);
    let assignments: Vec<RoleAssignment> = roles
        .iter()
        .map(|(role, path)| RoleAssignment {
            path: path.clone(),
            delimiter: delimiter.get(path).cloned().unwrap_or_else(|| default_delim.clone()),
            role: Some(*role),
        })
        .collect();
    let archive = (p.archive_read_before.is_some() || p.archive_unread_before.is_some()).then(|| ArchiveCriteria {
        from_path: "INBOX".into(),
        to_path: roles.get(&FolderRole::Archive).cloned().unwrap_or_default(),
        from_uidvalidity: inbox_uidvalidity,
        boundary,
        read_before: p.archive_read_before.clone(),
        unread_before: p.archive_unread_before.clone(),
        batch_size: account.import.batch_size as u32,
    });
    let core2 = core.clone();
    let mark_correspondents = p.correspondents;
    let correspondents = with_store(core, move |st| {
        let changes = st.set_folder_roles(id, &assignments, source)?;
        core2.events.lock().unwrap().emit(&changes);
        let inbox: i64 = st.conn().query_row("SELECT id FROM folder WHERE account_id = ?1 AND role = 'inbox'", [id], |r| r.get(0))?;
        st.reset_screening_start(inbox, boundary)?;
        let n = st.add_correspondents(&recipients, &own)?;
        if mark_correspondents {
            st.mark_correspondents_accepted(id)?;
        }
        if let Some(c) = &archive {
            st.queue_initial_archive(id, c, source)?;
        }
        Ok(n)
    })
    .await?;

    // 3: the file, then applied.
    let key = p.account.clone();
    write_file(core, move |t| config_write::clear_read_only(t, &key), &config_path).await?;
    Ok(ActivateAccountResult {
        created,
        roles: roles.into_iter().collect(),
        correspondents,
        archive_queued: p.archive_read_before.is_some() || p.archive_unread_before.is_some(),
    })
}

/// `accept_correspondents`: accepts every recipient of the account's Sent
/// folder that has no screening decision yet (`import-initial.md`, section 4).
///
/// Lets the user run the correspondents step after adding or activating an
/// account (for example when they unchecked it during setup, or after writing
/// to more people):
/// - for an active IMAP account, opens a read-only IMAP session (`EXAMINE`)
///   with the account's saved credential (password or OAuth2) to read all
///   Sent recipients even if the initial sync has not finished downloading
///   Sent locally yet, and merges in any Sent recipients already in SQLite;
/// - for an archive account (`kind = 'archive'`, no IMAP server), reads the
///   Sent recipients straight from SQLite.
///
/// Existing decisions and tombstones (removed decisions) are never modified
/// (`Store::add_correspondents`).
pub async fn accept_correspondents(core: &Arc<Core>, p: AcceptCorrespondentsParams, source: Source) -> Result<AcceptCorrespondentsResult, RpcError> {
    human(source)?;
    let (secrets, imap_account, imap_id) = {
        let engine = core.engine.lock().unwrap();
        let acc = engine.config().accounts.get(&p.account).cloned();
        let id = engine.account_id(&p.account);
        (engine.secrets(), acc, id)
    };

    // Case 1: an IMAP account from `accounts.toml`.
    if let Some(account) = imap_account {
        let Some(id) = imap_id else {
            return Err(RpcError::new(error_code::NOT_FOUND, reason::ACCOUNT_UNKNOWN.with("account", p.account.as_str())));
        };
        let own = own_of(&account);
        let sent_path = with_store(core, move |st| st.sent_folder_path(id)).await?;
        let spec = nm_engine::probe::imap_spec(&account);
        let user = account.imap.username.as_str();

        // Rust note: inner `async fn` ties the lifetime of `cred` to the
        // returned future (closures cannot express that borrow relationship).
        async fn fetch_sent(
            spec: &nm_proto::imap::ServerSpec,
            user: &str,
            cred: nm_engine::probe::Cred<'_>,
            sent_path: Option<&str>,
            own: &[String],
        ) -> Result<Vec<String>, nm_proto::imap::ImapError> {
            let mut s = setup::open(spec, user, cred).await?;
            // Read-only session: never mutates the server.
            s.forbid_writes();
            let path = match sent_path {
                Some(p) => Some(p.to_string()),
                None => {
                    let namespace = s.namespace().await.ok().and_then(|n| n.personal.into_iter().next());
                    let entries = s.list().await?;
                    nm_engine::folders::propose_roles(&entries, namespace.as_ref())
                        .into_iter()
                        .zip(&entries)
                        .find(|(r, _)| matches!(r, Some(("sent", _))))
                        .map(|(_, e)| e.name.name.clone())
                }
            };
            let recipients = match path {
                Some(ref p) => setup::sent_recipients(&mut s, p, own).await?,
                None => Vec::new(),
            };
            s.logout().await;
            Ok(recipients)
        }

        let imap_recipients = if account.auth == nm_engine::config::AuthMethod::Oauth2 {
            let token_error = |e: nm_engine::oauth2::TokenError| {
                let code = if e.is_temporary() { error_code::SERVER } else { error_code::ACCOUNT_NOT_READY };
                RpcError::new(code, e.why())
            };
            let token = core.oauth.access_token(&p.account, &account, secrets.as_ref()).await.map_err(token_error)?;
            match fetch_sent(&spec, user, nm_engine::probe::Cred::Token(&token), sent_path.as_deref(), &own).await {
                Err(nm_proto::imap::ImapError::AuthFailed(_)) => {
                    let token = core.oauth.access_token_forced(&p.account, &account, secrets.as_ref()).await.map_err(token_error)?;
                    fetch_sent(&spec, user, nm_engine::probe::Cred::Token(&token), sent_path.as_deref(), &own)
                        .await
                        .map_err(imap_failure)?
                }
                r => r.map_err(imap_failure)?,
            }
        } else {
            let key = p.account.clone();
            let acc = account.clone();
            let password = tokio::task::spawn_blocking(move || nm_engine::secrets::imap_password(secrets.as_ref(), &key, &acc))
                .await
                .map_err(|e| RpcError::internal(e))?
                .map_err(|r| RpcError::new(error_code::ACCOUNT_NOT_READY, r.why(&p.account, &account)))?;
            fetch_sent(&spec, user, nm_engine::probe::Cred::Password(password.expose()), sent_path.as_deref(), &own)
                .await
                .map_err(imap_failure)?
        };

        let result = with_store(core, move |st| {
            let mut all: BTreeSet<String> = imap_recipients.into_iter().collect();
            for addr in st.sent_recipients_of(id, &own)? {
                all.insert(addr);
            }
            let list: Vec<String> = all.into_iter().collect();
            let total = list.len() as u64;
            let correspondents = st.add_correspondents(&list, &own)?;
            st.mark_correspondents_accepted(id)?;
            Ok(AcceptCorrespondentsResult { correspondents, total })
        })
        .await?;
        core.events.lock().unwrap().push(nm_api::Event::AccountChanged { account_id: id });
        return Ok(result);
    }

    // Case 2: an archive account (mbox import, stored locally with no server).
    let key = p.account.clone();
    let res = with_store(core, move |st| {
        let Some((id, address)) = st.enabled_archive_account(&key)? else {
            return Ok(None);
        };
        let own: Vec<String> = address.into_iter().map(|a| a.trim().to_lowercase()).filter(|a| !a.is_empty()).collect();
        let list = st.sent_recipients_of(id, &own)?;
        let total = list.len() as u64;
        let correspondents = st.add_correspondents(&list, &own)?;
        st.mark_correspondents_accepted(id)?;
        Ok(Some((id, AcceptCorrespondentsResult { correspondents, total })))
    })
    .await?;
    match res {
        Some((id, result)) => {
            core.events.lock().unwrap().push(nm_api::Event::AccountChanged { account_id: id });
            Ok(result)
        }
        None => Err(RpcError::new(error_code::NOT_FOUND, reason::ACCOUNT_UNKNOWN.with("account", p.account.as_str()))),
    }
}

/// `rename_account`: the database, the Keychain, then the file: the file
/// read next finds the account under its new key, data and password
/// included (`configuration.md`, section 6).
pub async fn rename_account(core: &Arc<Core>, p: RenameAccountParams, source: Source) -> Result<(), RpcError> {
    human(source)?;
    config_write::check_key(&p.to).map_err(invalid)?;
    let (path, secrets) = {
        let engine = core.engine.lock().unwrap();
        let cfg = engine.config();
        if !cfg.accounts.contains_key(&p.from) && !cfg.inactive_accounts.contains_key(&p.from) {
            return Err(RpcError::new(error_code::NOT_FOUND, reason::ACCOUNT_UNKNOWN.with("account", p.from.as_str())));
        }
        if cfg.accounts.contains_key(&p.to) || cfg.inactive_accounts.contains_key(&p.to) {
            return Err(refused(reason::ACCOUNT_EXISTS.with("account", p.to.as_str())));
        }
        (engine.accounts_path(), engine.secrets())
    };
    if let Some(syncer) = core.syncer.get() {
        syncer.stop_and_join_async(&p.from, Duration::from_secs(5)).await;
    }
    let (from, to) = (p.from.clone(), p.to.clone());
    with_store(core, move |st| st.rename_account(&from, &to, source)).await?;
    let (from, to) = (p.from.clone(), p.to.clone());
    tokio::task::spawn_blocking(move || -> Result<(), String> {
        if let Some(c) = secrets.imap(&from)? {
            secrets.set_imap(&to, &c)?;
            secrets.remove_imap(&from)?;
        } else if let Some(c) = secrets.oauth(&from)? {
            secrets.set_oauth(&to, &c)?;
            secrets.remove_imap(&from)?;
        }
        // The SMTP password saved apart follows the account too.
        if let Some(c) = secrets.smtp(&from)? {
            secrets.set_smtp(&to, &c)?;
            secrets.remove_smtp(&from)?;
        }
        Ok(())
    })
    .await
    .map_err(|e| RpcError::internal(e))?
    .map_err(|e| RpcError::new(error_code::SECRETS, reason::KEYCHAIN.with("system_text", e)))?;
    core.oauth.rename_account(&p.from, &p.to);
    let (from, to) = (p.from.clone(), p.to.clone());
    write_file(core, move |t| config_write::rename_account(t, &from, &to), &path).await
}

/// `update_account`: updates an account's display name, key and/or active
/// state in `accounts.toml` (`docs/accounts.md`). Deactivating comments out
/// its `[accounts.<key>.imap]` and `[accounts.<key>.smtp]` sections and stops
/// its worker; activating uncomments them and restarts synchronization.
pub async fn update_account(core: &Arc<Core>, p: UpdateAccountParams, source: Source) -> Result<UpdateAccountResult, RpcError> {
    human(source)?;
    let rename_to = p.new_key.as_deref().map(str::trim).filter(|k| !k.is_empty() && *k != p.account).map(String::from);
    if let Some(ref to) = rename_to {
        config_write::check_key(to).map_err(invalid)?;
    }
    let (path, secrets, was_active, sync_author, sharing_now, write_sync) = {
        let engine = core.engine.lock().unwrap();
        let cfg = engine.config();
        let active_now = cfg.accounts.contains_key(&p.account);
        let account = cfg.accounts.get(&p.account);
        let inactive = cfg.inactive_accounts.get(&p.account);
        if !active_now && inactive.is_none() {
            return Err(RpcError::new(error_code::NOT_FOUND, reason::ACCOUNT_UNKNOWN.with("account", p.account.as_str())));
        }
        if let Some(ref to) = rename_to
            && (cfg.accounts.contains_key(to) || cfg.inactive_accounts.contains_key(to))
        {
            return Err(refused(reason::ACCOUNT_EXISTS.with("account", to.as_str())));
        }
        let read_only = account.is_some_and(|a| a.read_only) || inactive.is_some_and(|a| a.read_only);
        let existing_author = account
            .and_then(|a| a.config_sync_author.clone())
            .or_else(|| inactive.and_then(|a| a.config_sync_author.clone()));
        let sharing_now = account.is_some_and(|a| a.config_sync) || inactive.is_some_and(|a| a.config_sync);
        // Sharing the settings (`synchronisation-configuration.md`, section
        // 7, "Activation"): the worker, restarted by the file, does the rest.
        let given = match p.config_sync_author.as_deref() {
            Some(raw) => {
                let trimmed = raw.trim();
                if trimmed.is_empty() {
                    return Err(refused(reason::CONFIG_SYNC_AUTHOR_INVALID.with("author", raw)));
                }
                if !nm_engine::config::valid_sync_author(trimmed) {
                    return Err(refused(reason::CONFIG_SYNC_AUTHOR_INVALID.with("author", trimmed)));
                }
                Some(trimmed.to_string())
            }
            None => None,
        };
        let author = given.clone().or(existing_author);
        if p.config_sync == Some(true) {
            if read_only {
                return Err(refused(reason::CONFIG_SYNC_READ_ONLY));
            }
            match &author {
                None => return Err(refused(reason::CONFIG_SYNC_AUTHOR_MISSING)),
                Some(a) if !nm_engine::config::valid_sync_author(a) => {
                    return Err(refused(reason::CONFIG_SYNC_AUTHOR_INVALID.with("author", a.as_str())));
                }
                Some(_) => {}
            }
        }
        let write_sync = match p.config_sync {
            Some(on) => Some(on),
            // Updating `config_sync_author` alone on an already-sharing account.
            None if given.is_some() && sharing_now => Some(true),
            None => None,
        };
        check_addresses(cfg, &p)?;
        (engine.accounts_path(), engine.secrets(), active_now, author, sharing_now, write_sync)
    };
    // The addresses as the file will hold them: trimmed, the address in
    // lowercase as the file is read, blank names and signatures dropped.
    let identities: Option<Vec<config_write::IdentityEdit>> = p.identities.as_ref().map(|ids| {
        ids.iter()
            .map(|i| config_write::IdentityEdit {
                email: i.email.trim().to_lowercase(),
                name: i.name.as_deref().map(str::trim).filter(|n| !n.is_empty()).map(String::from),
                signature: i.signature.clone(),
            })
            .collect()
    });
    let signature = p.signature.clone();
    let color: Option<String> = match p.color.as_deref() {
        None => None,
        Some(raw) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                Some(String::new())
            } else {
                match nm_engine::theme::hex_color(trimmed) {
                    Some(c) => Some(c),
                    None => return Err(refused(reason::ACCOUNT_COLOR_INVALID.with("color", trimmed))),
                }
            }
        }
    };

    // Validate the file edit before touching the database or Keychain so a
    // failure (for example activating an account with no commented IMAP
    // section) leaves nothing half-changed.
    let current_text = std::fs::read_to_string(&path).unwrap_or_default();
    let final_key = rename_to.clone().unwrap_or_else(|| p.account.clone());
    let edit = move |t: &str, key: &str, display_name: Option<&str>, new_key: Option<&str>, active: Option<bool>| -> Result<String, String> {
        let e = config_write::AccountEdit {
            display_name,
            new_key,
            active,
            signature: signature.as_deref(),
            identities: identities.as_deref(),
            color: color.as_deref(),
        };
        let t = config_write::update_account_with(t, key, &e)?;
        match write_sync {
            Some(on) => config_write::set_config_sync(&t, &final_key, if on { sync_author.as_deref() } else { None }),
            None => Ok(t),
        }
    };
    edit(&current_text, &p.account, p.display_name.as_deref(), rename_to.as_deref(), p.active).map_err(invalid)?;

    let final_active = p.active.unwrap_or(was_active);
    if (rename_to.is_some() || (was_active && !final_active))
        && let Some(syncer) = core.syncer.get()
    {
        syncer.stop_and_join_async(&p.account, Duration::from_secs(5)).await;
    }
    if was_active && !final_active {
        // A deactivated account has no worker to run `ConfigSync::start` and
        // clean up `config_sync_state`: disable it here so triggers stop
        // filling `config_sync_outbox` for it.
        let key_now = p.account.clone();
        with_store(core, move |st| {
            if let Some(row) = st.list_account_rows()?.into_iter().find(|r| r.config_key == key_now) {
                st.config_sync_disable(row.id)?;
            }
            Ok(())
        })
        .await?;
    }
    if let Some(ref to) = rename_to {
        let (from, to2) = (p.account.clone(), to.clone());
        with_store(core, move |st| st.rename_account(&from, &to2, source)).await?;
        let (from, to2) = (p.account.clone(), to.clone());
        tokio::task::spawn_blocking(move || -> Result<(), String> {
            if let Some(c) = secrets.imap(&from)? {
                secrets.set_imap(&to2, &c)?;
                secrets.remove_imap(&from)?;
            } else if let Some(c) = secrets.oauth(&from)? {
                secrets.set_oauth(&to2, &c)?;
                secrets.remove_imap(&from)?;
            }
            if let Some(c) = secrets.smtp(&from)? {
                secrets.set_smtp(&to2, &c)?;
                secrets.remove_smtp(&from)?;
            }
            Ok(())
        })
        .await
        .map_err(|e| RpcError::internal(e))?
        .map_err(|e| RpcError::new(error_code::SECRETS, reason::KEYCHAIN.with("system_text", e)))?;
        core.oauth.rename_account(&p.account, to);
    }

    let (key, display_name, new_key, active) = (p.account.clone(), p.display_name.clone(), rename_to.clone(), p.active);
    write_file(core, move |t| edit(t, &key, display_name.as_deref(), new_key.as_deref(), active), &path).await?;
    Ok(UpdateAccountResult {
        key: rename_to.unwrap_or(p.account),
        active: final_active,
        config_sync: write_sync.unwrap_or(sharing_now),
    })
}

/// The addresses `update_account` is given, checked before anything is
/// written (`configuration.md`, section 6, "Identités"): each identity an
/// address, none the main address of the account, none twice, none an
/// address of another account (a mail sent to it would belong to two
/// accounts, and a reply could not tell which one sends); each signature
/// within [`nm_engine::config::SIGNATURE_MAX_CHARS`].
fn check_addresses(cfg: &nm_engine::config::Config, p: &UpdateAccountParams) -> Result<(), RpcError> {
    use nm_engine::config::SIGNATURE_MAX_CHARS;
    let too_long = |s: &Option<String>| s.as_ref().is_some_and(|s| s.chars().count() > SIGNATURE_MAX_CHARS);
    let long = || refused(reason::SIGNATURE_TOO_LONG.with("max", SIGNATURE_MAX_CHARS.to_string()));
    if too_long(&p.signature) {
        return Err(long());
    }
    let Some(ids) = &p.identities else { return Ok(()) };
    // Every address of the file, with the account it belongs to; the
    // identities of this account are being replaced, so they do not count.
    let mut taken: Vec<(String, String)> = Vec::new();
    let mut add = |key: &str, email: &str, identities: &[nm_engine::config::Identity]| {
        taken.push((email.to_lowercase(), key.to_string()));
        if key != p.account {
            taken.extend(identities.iter().map(|i| (i.email.to_lowercase(), key.to_string())));
        }
    };
    for (key, a) in &cfg.accounts {
        add(key, &a.email, &a.identities);
    }
    for (key, a) in &cfg.inactive_accounts {
        add(key, &a.email, &a.identities);
    }
    let mut seen: Vec<String> = Vec::new();
    for i in ids {
        let email = i.email.trim().to_lowercase();
        if !nm_engine::config::valid_email(&email) {
            return Err(refused(reason::IDENTITY_INVALID.with("address", i.email.trim())));
        }
        if let Some((_, key)) = taken.iter().find(|(addr, _)| *addr == email) {
            return Err(refused(reason::IDENTITY_DUPLICATE.with("address", email.as_str()).with("account", key.as_str())));
        }
        if seen.contains(&email) {
            return Err(refused(reason::IDENTITY_DUPLICATE.with("address", email.as_str()).with("account", p.account.as_str())));
        }
        if too_long(&i.signature) {
            return Err(long());
        }
        seen.push(email);
    }
    Ok(())
}

/// `remove_account`: the worker stopped and waited for, the file, the
/// data, the password.
pub async fn remove_account(core: &Arc<Core>, p: RemoveAccountParams, source: Source) -> Result<(), RpcError> {
    human(source)?;
    let (path, secrets) = {
        let engine = core.engine.lock().unwrap();
        if !engine.config().accounts.contains_key(&p.account) {
            return Err(RpcError::new(error_code::NOT_FOUND, reason::ACCOUNT_UNKNOWN.with("account", p.account.as_str())));
        }
        (engine.accounts_path(), engine.secrets())
    };
    if let Some(syncer) = core.syncer.get() {
        syncer.stop_and_join_async(&p.account, Duration::from_secs(5)).await;
    }
    let key = p.account.clone();
    write_file(core, move |t| config_write::remove_account(t, &key), &path).await?;
    let key = p.account.clone();
    let core2 = core.clone();
    with_store(core, move |st| {
        let changes = st.remove_account(&key, source)?;
        core2.events.lock().unwrap().emit(&changes);
        Ok(())
    })
    .await?;
    core.oauth.forget_account(&p.account);
    let key = p.account.clone();
    tokio::task::spawn_blocking(move || secrets.remove_imap(&key).and_then(|()| secrets.remove_smtp(&key)))
        .await
        .map_err(|e| RpcError::internal(e))?
        .map_err(|e| RpcError::new(error_code::SECRETS, reason::KEYCHAIN.with("system_text", e)))
}
