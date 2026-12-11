//! The send requests of AI agents (`specifications/mcp.md`, sections 6 and
//! 17): an agent's `send_draft` queues nothing. The draft is frozen
//! (`awaiting_confirmation`) and a row of `send_request` waits for the
//! user's decision in the app: sent, refused, or expired.
//!
//! Why the draft is frozen: the user confirms the mail they read in the
//! confirmation window. Were the agent (or anyone) able to change it
//! meanwhile, the text confirmed could differ from the text sent.
//!
//! The row stays once the request is decided, and once the draft is sent
//! and gone, so that the agent can ask what became of its mail
//! (`get_send_request`). When accepted, the row holds the `action_id` of the
//! queued `pending_action` created in the same transaction, and the lifecycle
//! transitions (`delivered`, `cancelled`, `failed`) are recorded on the row
//! itself so purging `pending_action` or editing/discarding the draft later
//! never changes the reported outcome.
//!
//! Every step writes its line of `audit_log`, on the draft (entity `draft`,
//! version 27): `send_request` (the agent), `send_confirm` and
//! `send_refuse` (the app), `send_expire` (the core).

use std::collections::HashSet;

use nm_api::{ConfirmationView, SendRequestView, Why, reason};
use nm_core::{AfterSend, Source};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde_json::{Value, json};

use crate::drafts::{AWAITING_CONFIRMATION, draft_view, editable, queue_send_in_tx, save_body, validate_sendable};
use crate::{ChangeSet, Result, Store, StoreError};

/// A row of `send_request`.
#[derive(Debug, Clone, PartialEq)]
pub struct SendRequest {
    pub id: i64,
    pub draft_id: i64,
    pub revision: i64,
    pub after_send: Option<String>,
    /// `pending`, `accepted`, `delivered`, `refused`, `expired`, `failed` or
    /// `cancelled`.
    pub state: String,
    /// The `pending_action.id` queued when accepted, if any.
    pub action_id: Option<i64>,
    /// Why it failed (`{"reason": …}` and the values of its sentence).
    pub reason: Option<Value>,
    pub date_created: i64,
    pub date_expires: i64,
    pub date_decided: Option<i64>,
}

/// Outcome of [`Store::accept_send_request`]: either queued for sending
/// (after the undo delay), or closed (`expired` or `failed`) without sending.
#[derive(Debug)]
pub enum AcceptOutcome {
    /// Queued for sending, due at `send_at` (Unix seconds).
    Sent { send_at: i64, changes: ChangeSet },
    /// Not sent: the request expired, its draft disappeared, the account can
    /// no longer send, or building the MIME message failed. Its events are in
    /// the change set.
    Closed(ChangeSet),
}

/// The `why` of a request whose draft is gone.
fn draft_gone(draft_id: i64) -> (Value, String) {
    let why = reason::NOT_FOUND.with("detail", format!("draft {draft_id}"));
    (why.data(), why.message())
}

fn draft_exists(conn: &Connection, id: i64) -> Result<bool> {
    Ok(conn.query_row("SELECT EXISTS (SELECT 1 FROM draft WHERE id = ?1)", [id], |r| r.get(0))?)
}

const COLUMNS: &str = "id, draft_id, revision, after_send, state, action_id, reason, date_created, date_expires, date_decided";

fn row(r: &rusqlite::Row) -> rusqlite::Result<SendRequest> {
    let reason: Option<String> = r.get(6)?;
    Ok(SendRequest {
        id: r.get(0)?,
        draft_id: r.get(1)?,
        revision: r.get(2)?,
        after_send: r.get(3)?,
        state: r.get(4)?,
        action_id: r.get(5)?,
        reason: reason.and_then(|s| serde_json::from_str(&s).ok()),
        date_created: r.get(7)?,
        date_expires: r.get(8)?,
        date_decided: r.get(9)?,
    })
}

fn request(conn: &Connection, id: i64) -> Result<SendRequest> {
    conn.query_row(&format!("SELECT {COLUMNS} FROM send_request WHERE id = ?1"), [id], row)
        .optional()?
        .ok_or_else(|| StoreError::NotFound(format!("send request {id}")))
}

/// The recipients of a draft as a line of the log keeps them: addresses
/// only (`drafts.rs`, the agent's draft lines).
fn recipients(view: &nm_api::DraftView) -> Value {
    let addrs = |l: &[nm_api::AddressView]| l.iter().map(|a| a.addr.clone()).collect::<Vec<_>>();
    json!({"to": addrs(&view.to), "cc": addrs(&view.cc), "bcc": addrs(&view.bcc)})
}

/// A line of `audit_log` on the draft of a request.
fn audit(tx: &Transaction, source: Source, draft_id: i64, action: &str, detail: Value) -> Result<()> {
    tx.execute(
        "INSERT INTO audit_log (created_by, entity, entity_id, action, detail) VALUES (?1, 'draft', ?2, ?3, ?4)",
        params![source.as_str(), draft_id, action, detail.to_string()],
    )?;
    Ok(())
}

/// Closes the pending request `r`: its state, the draft editable again
/// (still in Drafts), its line of the log, its event.
///
/// `why` is the `data` of the error (`{"reason": …}` and its values) and
/// its English sentence, as the contract carries them.
fn close(tx: &Transaction, r: &SendRequest, state: &str, why: Option<(&Value, &str)>, source: Source, changes: &mut ChangeSet) -> Result<()> {
    let reason = why.map(|(data, message)| {
        let mut d = data.clone();
        d["message"] = json!(message);
        d.to_string()
    });
    tx.execute(
        "UPDATE send_request SET state = ?2, reason = ?3, date_decided = unixepoch(), decided_by = ?4 WHERE id = ?1",
        params![r.id, state, reason, source.as_str()],
    )?;
    tx.execute(
        "UPDATE draft SET state = 'editing', date_modified = unixepoch(), modified_by = ?2 WHERE id = ?1 AND state = ?3",
        params![r.draft_id, source.as_str(), AWAITING_CONFIRMATION],
    )?;
    let action = match state {
        "refused" => "send_refuse",
        "expired" => "send_expire",
        _ => "send_fail",
    };
    let mut detail = json!({"request_id": r.id});
    if let Some((data, _)) = why {
        detail["why"] = data.clone();
    }
    audit(tx, source, r.draft_id, action, detail)?;
    changes.send_resolved.push((r.id, state.to_string()));
    Ok(())
}

impl Store {
    /// An AI agent asks to send the draft `id` (`mcp.md`, section 6): the
    /// draft is validated (at least one recipient, attachment blobs present)
    /// so an unsendable draft never opens a confirmation window, the body is
    /// saved as for any sending, then the draft is frozen and a request is
    /// opened, due to expire `timeout_secs` from now. Nothing is queued.
    ///
    /// Refused, changing nothing: a draft that cannot change
    /// (`refuse_frozen`), a stale revision, an unsendable draft, and a
    /// request beyond `max_pending` of the agents waiting at once (`mcp.md`,
    /// section 4; counted here, in the transaction, so two requests at once
    /// cannot both pass).
    #[allow(clippy::too_many_arguments)]
    pub fn request_send(
        &mut self,
        id: i64,
        revision: i64,
        body: &str,
        body_format: Option<&str>,
        after_send: Option<AfterSend>,
        timeout_secs: i64,
        max_pending: i64,
        source: Source,
    ) -> Result<(i64, ChangeSet)> {
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let pending: i64 =
            tx.query_row("SELECT count(*) FROM send_request WHERE state = 'pending' AND created_by = ?1", [source.as_str()], |r| r.get(0))?;
        if pending >= max_pending {
            return Err(StoreError::RateLimited(reason::AGENT_SENDS_WAITING.with("count", pending)));
        }
        let rev = editable(&tx, id, revision)?;
        validate_sendable(&tx, id, self.outgoing.as_ref())?;
        let rev = save_body(&tx, id, rev, body, body_format, source)?;
        if let Some(choice) = after_send {
            tx.execute("UPDATE draft SET after_send = ?2 WHERE id = ?1", params![id, choice.as_str()])?;
        }
        tx.execute(
            "UPDATE draft SET state = ?2, date_modified = unixepoch(), modified_by = ?3 WHERE id = ?1",
            params![id, AWAITING_CONFIRMATION, source.as_str()],
        )?;
        let after: Option<String> = tx.query_row("SELECT after_send FROM draft WHERE id = ?1", [id], |r| r.get(0))?;
        tx.execute(
            "INSERT INTO send_request (draft_id, revision, after_send, date_expires, created_by)
             VALUES (?1, ?2, ?3, unixepoch() + ?4, ?5)",
            params![id, rev, after, timeout_secs, source.as_str()],
        )?;
        let request_id = tx.last_insert_rowid();
        let view = draft_view(&tx, id)?;
        audit(&tx, source, id, "send_request", json!({"request_id": request_id, "subject": view.subject, "recipients": recipients(&view)}))?;
        tx.commit()?;
        let mut changes = ChangeSet::default();
        changes.send_requested.push(request_id);
        Ok((request_id, changes))
    }

    /// A row of `send_request`.
    pub fn send_request(&self, id: i64) -> Result<SendRequest> {
        request(&self.conn, id)
    }

    /// Where the request `id` stands, for the agent (`get_send_request`):
    /// terminal states (`delivered`, `cancelled`, `refused`, `expired`,
    /// `failed`) live directly on `send_request`; while `accepted`, the exact
    /// queued `pending_action` (`action_id`) is checked.
    pub fn send_request_view(&self, id: i64) -> Result<SendRequestView> {
        let r = request(&self.conn, id)?;
        let mut view = SendRequestView {
            request_id: r.id,
            draft_id: r.draft_id,
            outcome: if r.state == "delivered" { "sent".into() } else { r.state.clone() },
            delivered: r.state == "delivered",
            why: None,
            message: None,
            created: r.date_created,
            expires: r.date_expires,
            decided: r.date_decided,
        };
        if let Some(reason) = &r.reason {
            view.message = reason["message"].as_str().map(str::to_string);
            let mut why = reason.clone();
            if let Some(o) = why.as_object_mut() {
                o.remove("message");
            }
            view.why = Some(why);
        }
        if r.state != "accepted" {
            return Ok(view);
        }
        // Still in flight (`accepted`): look up the exact `pending_action`
        // created when this request was confirmed, never another send of the
        // same draft.
        let action: Option<(String, Option<String>, bool)> = match r.action_id {
            Some(aid) => self
                .conn
                .query_row(
                    "SELECT state, last_error, coalesce(json_extract(payload, '$.phase'), '') = 'append'
                       FROM pending_action WHERE id = ?1",
                    [aid],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                )
                .optional()?,
            None => None,
        };
        match action {
            Some((state, _, accepted)) if state == "queued" || state == "running" => {
                view.outcome = "sent".into();
                view.delivered = accepted;
            }
            Some((state, _, _)) if state == "done" => {
                view.outcome = "sent".into();
                view.delivered = true;
            }
            Some((state, _, _)) if state == "cancelled" => view.outcome = "cancelled".into(),
            Some((_, error, _)) => {
                view.outcome = "failed".into();
                view.message = error;
            }
            // No `pending_action` row found for an `accepted` request (e.g. a
            // legacy row whose action was purged): infer from draft presence.
            None => {
                let draft_present: bool = draft_exists(&self.conn, r.draft_id)?;
                if draft_present {
                    view.outcome = "cancelled".into();
                } else {
                    view.outcome = "sent".into();
                    view.delivered = true;
                }
            }
        }
        Ok(view)
    }

    /// The requests waiting for the user, oldest first, with the mail as
    /// it would leave (`list_pending_confirmations`): the draft, its plain
    /// text when formatted (`mail_html::to_text`), the key of the account
    /// that sends it, and the recipients the user never wrote to
    /// (`address.written_to`).
    pub fn pending_confirmations(&self) -> Result<Vec<ConfirmationView>> {
        let rows: Vec<SendRequest> = self
            .conn
            .prepare(&format!("SELECT {COLUMNS} FROM send_request WHERE state = 'pending' ORDER BY id"))?
            .query_map([], row)?
            .collect::<std::result::Result<_, _>>()?;
        let mut out = Vec::with_capacity(rows.len());
        for r in rows {
            // A draft gone meanwhile (its account removed): nothing to show.
            let Ok(draft) = draft_view(&self.conn, r.draft_id) else { continue };
            let account: String = self
                .conn
                .query_row("SELECT config_key FROM account WHERE id = ?1", [draft.send_account_id], |row| row.get(0))
                .optional()?
                .unwrap_or_default();
            // Plain text for a formatted draft, computed offline in the core
            // so the app never hands untrusted HTML to WebKit.
            let body_text = (draft.body_format == "html").then(|| crate::mail_html::to_text(&draft.body).0);
            let mut never_written = Vec::new();
            let mut seen = HashSet::new();
            for a in draft.to.iter().chain(&draft.cc).chain(&draft.bcc) {
                let written: bool = self
                    .conn
                    .query_row("SELECT written_to FROM address WHERE addr = ?1 COLLATE NOCASE", [&a.addr], |row| row.get(0))
                    .optional()?
                    .unwrap_or(false);
                if !written && seen.insert(a.addr.to_lowercase()) {
                    never_written.push(a.addr.clone());
                }
            }
            out.push(ConfirmationView {
                request_id: r.id,
                created: r.date_created,
                expires: r.date_expires,
                account,
                draft,
                body_text,
                never_written,
            });
        }
        Ok(out)
    }

    /// The user refuses the request `id`: the draft is editable again, in
    /// Drafts. Refused when it is no longer pending.
    pub fn refuse_send_request(&mut self, id: i64, source: Source) -> Result<ChangeSet> {
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let r = request(&tx, id)?;
        if r.state != "pending" {
            return Err(StoreError::Invalid(reason::SEND_REQUEST_CLOSED.with("state", r.state)));
        }
        let mut changes = ChangeSet::default();
        close(&tx, &r, "refused", None, source, &mut changes)?;
        tx.commit()?;
        Ok(changes)
    }

    /// The user accepts the request `id`, at `now`: in a single transaction,
    /// either closes it as `expired`/`failed` (past expiry, draft gone,
    /// `can_send` refused, or MIME build failed), or queues the draft for
    /// sending (with `delay_secs`) and records `accepted` + `action_id`
    /// atomically so a crash can never leave an accepted request without its
    /// queued send.
    ///
    /// `error_info` maps a [`StoreError`] from queuing the send into the
    /// structured `(data, message)` pair stored in `send_request.reason`.
    #[allow(clippy::too_many_arguments)]
    pub fn accept_send_request(
        &mut self,
        id: i64,
        now: i64,
        delay_secs: u64,
        user_agent: &str,
        can_send: std::result::Result<(), (&Value, &str)>,
        error_info: impl FnOnce(StoreError) -> (Value, String),
        source: Source,
    ) -> Result<AcceptOutcome> {
        let mut tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let r = request(&tx, id)?;
        if r.state != "pending" {
            return Err(StoreError::Invalid(reason::SEND_REQUEST_CLOSED.with("state", r.state)));
        }
        if r.date_expires <= now || !draft_exists(&tx, r.draft_id)? {
            let mut changes = ChangeSet::default();
            if r.date_expires <= now {
                close(&tx, &r, "expired", None, Source::Core, &mut changes)?;
            } else {
                let (data, message) = draft_gone(r.draft_id);
                close(&tx, &r, "failed", Some((&data, &message)), Source::Core, &mut changes)?;
            }
            tx.commit()?;
            return Ok(AcceptOutcome::Closed(changes));
        }
        if let Err((data, message)) = can_send {
            let mut changes = ChangeSet::default();
            close(&tx, &r, "failed", Some((data, message)), Source::Core, &mut changes)?;
            tx.commit()?;
            return Ok(AcceptOutcome::Closed(changes));
        }
        let (body, body_format): (String, String) =
            tx.query_row("SELECT body, body_format FROM draft WHERE id = ?1", [r.draft_id], |row| Ok((row.get(0)?, row.get(1)?)))?;
        let after_send = r.after_send.as_deref().and_then(AfterSend::parse);
        // Rust note: a SQLite savepoint lets us roll back just the queuing
        // attempt if `queue_send_in_tx` fails, while keeping the outer
        // transaction open to record the failure cleanly in one commit.
        let queued = {
            let sp = tx.savepoint()?;
            sp.execute(
                "UPDATE draft SET state = 'editing', date_modified = unixepoch(), modified_by = ?2 WHERE id = ?1",
                params![r.draft_id, source.as_str()],
            )?;
            match queue_send_in_tx(
                &sp,
                self.outgoing.as_ref(),
                r.draft_id,
                r.revision,
                &body,
                Some(&body_format),
                after_send,
                delay_secs,
                user_agent,
                source,
            ) {
                Ok(ok) => {
                    sp.commit()?;
                    Ok(ok)
                }
                Err(e) => {
                    // Dropping `sp` without commit rolls back the savepoint.
                    drop(sp);
                    Err(e)
                }
            }
        };
        match queued {
            Ok((send_at, action_id, mut changes)) => {
                tx.execute(
                    "UPDATE send_request SET state = 'accepted', action_id = ?2, date_decided = ?3, decided_by = ?4 WHERE id = ?1",
                    params![id, action_id, now, source.as_str()],
                )?;
                audit(&tx, source, r.draft_id, "send_confirm", json!({"request_id": id}))?;
                changes.send_resolved.push((id, "sent".into()));
                tx.commit()?;
                Ok(AcceptOutcome::Sent { send_at, changes })
            }
            Err(e) => {
                let (data, message) = error_info(e);
                let mut changes = ChangeSet::default();
                close(&tx, &r, "failed", Some((&data, &message)), Source::Core, &mut changes)?;
                tx.commit()?;
                Ok(AcceptOutcome::Closed(changes))
            }
        }
    }

    /// The pending requests due at `now` expire: refused, the drafts
    /// editable again (`mcp.md`, section 6, step 5). Those whose draft is
    /// gone fail, so that they no longer count among the agent's waiting
    /// mails. Run by the core at start and every 30 seconds.
    pub fn expire_send_requests(&mut self, now: i64) -> Result<ChangeSet> {
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let due: Vec<SendRequest> = tx
            .prepare(&format!(
                "SELECT {COLUMNS} FROM send_request
                  WHERE state = 'pending' AND (date_expires <= ?1 OR NOT EXISTS (SELECT 1 FROM draft d WHERE d.id = draft_id))
                  ORDER BY id"
            ))?
            .query_map([now], row)?
            .collect::<std::result::Result<_, _>>()?;
        let mut changes = ChangeSet::default();
        for r in &due {
            if draft_exists(&tx, r.draft_id)? {
                close(&tx, r, "expired", None, Source::Core, &mut changes)?;
            } else {
                let (data, message) = draft_gone(r.draft_id);
                close(&tx, r, "failed", Some((&data, &message)), Source::Core, &mut changes)?;
            }
        }
        tx.commit()?;
        Ok(changes)
    }

    /// The agent was refused a sending for its rate (`mcp.md`, section 4):
    /// a line of the log on the draft, so that the History shows it.
    pub fn send_rate_limited(&mut self, draft_id: i64, why: &Why, source: Source) -> Result<()> {
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let exists: bool = tx.query_row("SELECT EXISTS (SELECT 1 FROM draft WHERE id = ?1)", [draft_id], |r| r.get(0))?;
        if exists {
            audit(&tx, source, draft_id, "send_rate_limited", why.data())?;
        }
        tx.commit()?;
        Ok(())
    }

    /// The path an attachment was taken from (`draft_attachment.origin_path`),
    /// kept for the confirmation window; display only.
    pub fn set_attachment_origin(&mut self, attachment_id: i64, origin: &str) -> Result<()> {
        self.conn.execute("UPDATE draft_attachment SET origin_path = ?2 WHERE id = ?1", params![attachment_id, origin])?;
        Ok(())
    }
}
