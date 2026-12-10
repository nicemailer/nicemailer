//! The sending of an AI agent, confirmed by the user in the app
//! (`specifications/mcp.md`, sections 6 and 17).
//!
//! An agent's `send_draft` queues nothing: the draft is frozen and a
//! request waits (`nm_store::send_requests`); the core emits
//! `SendConfirmationRequested`, the app asks the user, and only the app may
//! answer (`confirm_send`, `rights.rs`, `APP_ONLY`). Accepted, the draft
//! follows the ordinary sending, undo delay included, which only a person
//! can use (`cancel_send`). Refused or expired, it stays in Drafts.
//!
//! Why: a mail is hostile content read by a model that has tools
//! (`architecture.md`, section 9). Without this step, an instruction hidden
//! in a mail would be enough to send the user's data anywhere.

use std::sync::Arc;
use std::time::{Duration, Instant};

use nm_api::{ConfirmSendParams, ConfirmationView, Items, SendDraftParams, SendDraftResult, SendRequestParams, SendRequestView, RpcError, error_code, reason};
use nm_core::Source;
use nm_store::send_requests::Accept;
use serde_json::json;

use crate::drafts::{USER_AGENT, fake_delivery, sendable, writer};
use crate::{Core, store_error, sync, with_reader, with_store};

/// The most send requests of the agents waiting for the user at once
/// (`mcp.md`, section 4): a constant of the core, not a setting.
const MAX_PENDING: i64 = 3;

/// The seconds an agent's request waits for the user: `mcp.confirm_timeout_minutes`,
/// or less for a test (`NICEMAILER_TEST_CONFIRM_TIMEOUT_SECS`, which may only
/// shorten it).
fn timeout_secs(core: &Core) -> i64 {
    let configured = core.engine.lock().unwrap().config().mcp.confirm_timeout_minutes as i64 * 60;
    match std::env::var("NICEMAILER_TEST_CONFIRM_TIMEOUT_SECS").ok().and_then(|v| v.parse::<i64>().ok()) {
        Some(t) if t > 0 => t.min(configured),
        _ => configured,
    }
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// `send_draft` from an AI agent: its own draft only, within its budget,
/// from an account that can send (checked now, so that the user is not
/// asked about a mail that cannot leave), then the request.
pub async fn request(core: &Arc<Core>, p: SendDraftParams) -> Result<SendDraftResult, RpcError> {
    writer(core, Source::Mcp, p.id).await?;
    let id = p.id;
    let account: i64 = with_reader(core, move |s| s.get_draft(id)).await?.send_account_id;
    sendable(core, account).await?;
    if let Err(refused) = core.agent_filing.take(crate::limits::FilingCost::Send, Instant::now()) {
        let secs = refused.retry_after.as_secs_f64().ceil().max(1.0) as u64;
        let why = reason::AGENT_RATE_LIMITED.with("limit", refused.limit).with("retry_after", secs);
        // The refusal in the History, on the draft (`mcp.md`, section 17).
        let logged = why.clone();
        let _ = with_store(core, move |s| s.send_rate_limited(id, &logged, Source::Mcp)).await;
        return Err(RpcError::new(error_code::RATE_LIMITED, why));
    }
    let timeout = timeout_secs(core);
    let core2 = core.clone();
    let request_id = with_store(core, move |s| {
        let (request_id, changes) =
            s.request_send(p.id, p.revision, &p.body, p.body_format.as_deref(), p.after_send, timeout, MAX_PENDING, Source::Mcp)?;
        core2.events.lock().unwrap().emit(&changes);
        Ok(request_id)
    })
    .await?;
    Ok(SendDraftResult { send_at: None, request_id: Some(request_id) })
}

/// `get_send_request`: where a request stands. For the agent, and the
/// people's clients.
pub async fn get(core: &Arc<Core>, p: SendRequestParams) -> Result<SendRequestView, RpcError> {
    with_reader(core, move |s| s.send_request_view(p.request_id)).await
}

/// `list_pending_confirmations`: what the app asks the user about.
pub async fn pending(core: &Arc<Core>) -> Result<Items<ConfirmationView>, RpcError> {
    let as_of = core.events.lock().unwrap().position();
    let items = with_reader(core, |s| s.pending_confirmations()).await?;
    Ok(Items { items, as_of })
}

/// `confirm_send`, the app only (`rights.rs`): refused, the draft back in
/// Drafts; accepted, sent as the app sends, after the undo delay. A request
/// past its time is expired rather than sent. A sending that cannot start
/// (the account can no longer send) fails the request, the draft kept.
pub async fn confirm(core: &Arc<Core>, p: ConfirmSendParams, source: Source) -> Result<SendRequestView, RpcError> {
    crate::rights::app(source)?;
    let request_id = p.request_id;
    if !p.accept {
        let core2 = core.clone();
        with_store(core, move |s| {
            let changes = s.refuse_send_request(request_id, source)?;
            core2.events.lock().unwrap().emit(&changes);
            Ok(())
        })
        .await?;
        return get(core, SendRequestParams { request_id }).await;
    }
    // The account that sends, checked as `send_draft` checks it.
    let draft_id = with_reader(core, move |s| Ok(s.send_request(request_id)?.draft_id)).await?;
    let account = with_reader(core, move |s| s.get_draft(draft_id)).await.map(|d| d.send_account_id);
    let can = match account {
        Ok(a) => sendable(core, a).await.map(|s| (a, s)),
        Err(e) => Err(e),
    };
    let delay = core.engine.lock().unwrap().config().compose.undo_send_seconds;
    let core2 = core.clone();
    let can_send = can.as_ref().map(|_| ()).map_err(|e| (e.data.clone().unwrap_or_else(|| json!({"reason": "internal"})), e.message.clone()));
    let sent_at = with_store(core, move |s| {
        let (draft_id, revision, body, body_format, after_send) = match s.begin_accept(request_id, now(), source)? {
            Accept::Closed(changes) => {
                core2.events.lock().unwrap().emit(&changes);
                return Ok(None);
            }
            Accept::Send { draft_id, revision, body, body_format, after_send } => (draft_id, revision, body, body_format, after_send),
        };
        let failed = |s: &mut nm_store::Store, data: serde_json::Value, message: String| -> Result<Option<i64>, nm_store::StoreError> {
            let changes = s.fail_send_request(request_id, &data, &message)?;
            core2.events.lock().unwrap().emit(&changes);
            Ok(None)
        };
        if let Err((data, message)) = can_send {
            return failed(s, data, message);
        }
        match s.send_draft(draft_id, revision, &body, Some(&body_format), after_send, delay, USER_AGENT, source) {
            Ok((at, mut changes)) => {
                changes.send_resolved.push((request_id, "sent".into()));
                core2.events.lock().unwrap().emit(&changes);
                sync::wake(&core2, &changes);
                Ok(Some(at))
            }
            Err(e) => {
                let e = store_error(e);
                failed(s, e.data.clone().unwrap_or_else(|| json!({"reason": "internal"})), e.message)
            }
        }
    })
    .await?;
    if let (Some(at), Ok((account, s))) = (sent_at, can)
        && s.fake
    {
        fake_delivery(core.clone(), account, s.identities.own(), at);
    }
    get(core, SendRequestParams { request_id }).await
}

/// The requests past their time expire: at start, then every 30 seconds
/// (`NICEMAILER_TEST_EXPIRY_TICK_MS` for the tests), whether or not a
/// client is connected. A restart does not cancel a request: it stays
/// pending in the database until its decision or its time.
pub fn spawn_expiry(core: Arc<Core>) {
    let tick = std::env::var("NICEMAILER_TEST_EXPIRY_TICK_MS")
        .ok()
        .and_then(|v| v.parse().ok())
        .map(Duration::from_millis)
        .unwrap_or(Duration::from_secs(30));
    tokio::spawn(async move {
        loop {
            let core2 = core.clone();
            let _ = with_store(&core, move |s| {
                let changes = s.expire_send_requests(now())?;
                core2.events.lock().unwrap().emit(&changes);
                Ok(())
            })
            .await;
            tokio::time::sleep(tick).await;
        }
    });
}
