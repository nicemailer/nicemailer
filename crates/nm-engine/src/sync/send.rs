//! The sender of one account: the mails queued by `send_draft`, sent
//! through the account's SMTP server, then copied to its Sent folder
//! (`specifications/reponse.md`, sections 7 and 9; the database side is
//! `nm-store`, `drafts.rs`).
//!
//! # Its own thread
//!
//! The sender is a third thread of the account's worker, with its own
//! connections: an SMTP one for each mail, and an IMAP one for the copy in
//! Sent. It never waits for the synchronization, which may be in the
//! middle of downloading 200,000 bodies, and the synchronization never
//! waits for it.
//!
//! ```text
//! ┌─▶ claim the due mails ─▶ for each: SMTP ─▶ accepted ─▶ copy in Sent ─┐
//! └── sleep until the next one is due, or until woken (send_draft, stop) ◀┘
//! ```
//!
//! A mail is due once its undo delay has passed (`date_run_after`): the
//! sender sleeps until then, and is woken when a mail is queued or
//! cancelled, to look at its queue again.
//!
//! # Failures
//!
//! | What happened | What follows |
//! | --- | --- |
//! | The server accepted | the mail in Sent, the conversation filed (`send_accepted`), then the copy |
//! | Network, time limit, `4xx` | tried again later, 30 s doubled, 8 times (`send_retry`) |
//! | Login refused, `5xx`, too large, no recipient accepted, no password | the draft goes back to the user (`send_failed`, `SendFailed`) |
//! | Some recipients refused | sent to the others, `SendPartial` |
//! | The copy in Sent fails | tried again later; the mail is sent whatever happens |
//!
//! # Never twice
//!
//! Just before telling the server the message is complete, the sender
//! records it (`data_sent`). A mail whose sending was interrupted after
//! that point (connection lost while waiting for the answer, core stopped)
//! may have left: before sending it again, the sender looks for its
//! `Message-ID` in the Sent folder of the server. This covers the
//! providers that copy to Sent themselves; elsewhere, a crash between the
//! server's acceptance and NiceMailer's record can still send it twice
//! (`brouillons.md`, "Double envoi").

use std::time::Duration;

use nm_core::compose;
use nm_proto::imap::{ImapError, MailboxName, SearchKey, Security, ServerSpec, Session, Timeouts};
use nm_proto::smtp::{Client, SmtpError};
use nm_store::ChangeSet;
use nm_store::drafts::{SendJob, SendPhase};

use super::{AccountSpec, Control, SyncHost, read, unix_now, write};
use crate::config;
use crate::probe::imap_spec;
use crate::secrets::{self, Refusal, Secrets};

/// Longest sleep without a mail due: the sender looks at its queue at
/// least this often, in case a wake-up was missed.
const IDLE_CHECK: Duration = Duration::from_secs(600);
/// How long the copy made by the provider itself is looked for in Sent
/// before the row is left to the synchronization: 3 tries, 2 s apart.
const PROVIDER_COPY_TRIES: u32 = 3;
const PROVIDER_COPY_WAIT: Duration = Duration::from_secs(2);

/// What the sender needs.
pub(super) struct Sender<'a> {
    pub spec: &'a AccountSpec,
    pub host: &'a dyn SyncHost,
    pub secrets: &'a dyn Secrets,
    /// The OAuth2 state: access tokens and renewals (`oauth2.rs`).
    pub oauth: &'a crate::oauth2::Oauth,
    /// The user's addresses across every account (`Syncer::apply`).
    pub own: &'a super::Own,
    pub control: &'a Control,
}

/// Logs in with XOAUTH2, renewing the token once and retrying once if the
/// server refuses one the core believed valid (`specifications/oauth2.md`,
/// section 6).
async fn login_oauth2(s: &mut nm_proto::imap::Session, sx: &Sender<'_>, username: &str) -> Result<(), ImapError> {
    let cfg = &sx.spec.config;
    let t = sx.oauth.access_token(&sx.spec.key, cfg, sx.secrets).await.map_err(imap_token_error)?;
    match s.login_oauth2(username, &t).await {
        Ok(()) => Ok(()),
        Err(e) if matches!(e, ImapError::AuthFailed(_)) => {
            let t = sx.oauth.access_token_forced(&sx.spec.key, cfg, sx.secrets).await.map_err(imap_token_error)?;
            s.login_oauth2(username, &t).await
        }
        Err(e) => Err(e),
    }
}

/// A token that could not be had, as an IMAP error: a temporary failure
/// of the token endpoint (network, `5xx`) is one of the connection, tried
/// again later; only a refusal (sign in again, admin consent) is a refused
/// login.
fn imap_token_error(e: crate::oauth2::TokenError) -> ImapError {
    if e.is_temporary() { ImapError::Io(e.why().message()) } else { ImapError::AuthFailed(e.why().message()) }
}

/// How a step ended.
enum Step {
    /// Go on with the next step (the copy in Sent).
    Next,
    /// Finished (done, failed for good, or queued again).
    End,
}

/// The loop of the sender's thread.
pub(super) async fn run(sx: Sender<'_>) {
    // Defense-in-depth: never open real SMTP/IMAP connections when tests run
    // under `NICEMAILER_FAKE_NETWORK`.
    if std::env::var_os("NICEMAILER_FAKE_NETWORK").is_some() {
        return;
    }
    let account_id = sx.spec.account_id;
    loop {
        if sx.control.stopped() {
            return;
        }
        let jobs = match write(sx.host, |st| Ok((st.send_claim(account_id)?, ChangeSet::default()))) {
            Ok(j) => j,
            Err(e) => {
                eprintln!("send {}: {e}", sx.spec.key);
                Vec::new()
            }
        };
        for job in jobs {
            // A job claimed when the core stops stays `running`: queued
            // again at the next start, and replayed safely.
            if sx.control.stopped() {
                return;
            }
            send_one(&sx, job).await;
        }
        let next = read(sx.host, |st| st.send_next_due(account_id)).ok().flatten();
        let wait = match next {
            // A quarter of a second more than the delay: the database
            // counts in whole seconds.
            Some(t) => Duration::from_secs((t - unix_now()).max(0) as u64) + Duration::from_millis(250),
            None => IDLE_CHECK,
        };
        tokio::select! {
            // Continuous clock so Mac sleep counts toward retry/undo delays.
            _ = super::clock::sleep(wait.min(IDLE_CHECK)) => {}
            _ = sx.control.send.notified() => {}
        }
    }
}

async fn send_one(sx: &Sender<'_>, job: SendJob) {
    let step = match job.phase {
        SendPhase::Smtp if job.smtp_accepted => {
            // SMTP already returned 250 OK in an earlier attempt, but local
            // persistence failed: finish recording locally without ever
            // sending a second copy over SMTP.
            accepted(sx, &job, &job.smtp_refused)
        }
        SendPhase::Smtp => smtp(sx, &job).await,
        SendPhase::Append => Step::Next,
    };
    if let Step::Next = step {
        copy_to_sent(sx, job).await;
    }
}

/// Phase `smtp`: the mail to the server.
async fn smtp(sx: &Sender<'_>, job: &SendJob) -> Step {
    let cfg = &sx.spec.config;
    let key = &sx.spec.key;
    if job.data_sent {
        // It may have left already ("Never twice").
        match find_in_sent(sx, &job.message_id_hdr).await {
            Ok(Some(_)) => {
                eprintln!("send {key}: {} found in Sent, not sent again", job.message_id_hdr);
                return accepted(sx, job, &[]);
            }
            Ok(None) => {}
            Err(e) => return retry(sx, job, &format!("checking Sent before sending again: {e}")),
        }
    }
    let Some(smtp) = cfg.smtp.as_ref() else {
        return failed(sx, job, Refusal::NoSmtp.why(key, cfg));
    };
    let oauth2 = cfg.auth == crate::config::AuthMethod::Oauth2;
    // A token is sent only to a server of the account's provider, in the
    // compiled table, using the system trust store (`specifications/oauth2.md`,
    // section 7).
    if oauth2 && (!crate::oauth2::smtp_host_allowed(&cfg.imap.host, &smtp.host) || smtp.ca_file.is_some()) {
        return failed(sx, job, nm_api::reason::OAUTH2_UNKNOWN_SERVER.with("host", smtp.host.as_str()));
    }
    let password = match if oauth2 {
        match sx.oauth.access_token(key, cfg, sx.secrets).await {
            Ok(t) => Ok(t),
            Err(e) if e.is_temporary() => return retry(sx, job, &e.why().message()),
            Err(e) => return failed(sx, job, e.why()),
        }
    } else {
        secrets::smtp_password(sx.secrets, key, cfg, nm_store::auth::organizational_domain)
    } {
        Ok(p) => p,
        Err(r @ Refusal::Unavailable(_)) => return retry(sx, job, &r.message(key, cfg)),
        Err(r) => return failed(sx, job, r.why(key, cfg)),
    };
    // The forced renewal below refused for good (sign in again, admin
    // consent): the message fails with that reason, not as a refusal of
    // the SMTP server. A temporary failure of the renewal is a connection
    // error (`SmtpError::Io`), and the message is tried again later.
    let mut token_refused: Option<nm_api::Why> = None;
    let result = async {
        let mut c = Client::connect(&smtp_spec(smtp), Timeouts::default()).await?;
        if oauth2 {
            match c.login_oauth2(&smtp.username, &password).await {
                Ok(()) => {}
                // A token refused though the core believed it valid:
                // renew once, retry once.
                Err(e) if matches!(e, SmtpError::Auth(_)) => {
                    let t = match sx.oauth.access_token_forced(key, cfg, sx.secrets).await {
                        Ok(t) => t,
                        Err(t) if t.is_temporary() => return Err(SmtpError::Io(t.why().message())),
                        Err(t) => {
                            let why = t.why();
                            let text = why.message();
                            token_refused = Some(why);
                            return Err(SmtpError::Auth(text));
                        }
                    };
                    c.login_oauth2(&smtp.username, &t).await?;
                }
                Err(e) => return Err(e),
            }
        } else {
            c.login(&smtp.username, &password).await?;
        }
        let action = job.action_id;
        let sent = c
            .send(&job.from, &job.rcpt, &job.mime, || {
                if let Err(e) = write(sx.host, |st| Ok((st.send_data_started(action)?, ChangeSet::default()))) {
                    eprintln!("send {key}: {e}");
                }
            })
            .await?;
        c.quit().await;
        Ok::<_, SmtpError>(sent)
    }
    .await;
    if let (Err(_), Some(why)) = (&result, token_refused) {
        return failed(sx, job, why);
    }
    match result {
        Ok(sent) => {
            let refused: Vec<String> = sent.refused.iter().map(|r| format!("{} ({} {})", r.addr, r.code, r.text)).collect();
            if !refused.is_empty() {
                eprintln!("send {key}: refused by the server: {}", refused.join(", "));
            }
            accepted(sx, job, &refused)
        }
        // SMTP AUTH disabled for the tenant or the mailbox
        // (`535 5.7.139 … SmtpClientAuthentication is disabled …`): the
        // account stays usable for reading, without sending
        // (`specifications/oauth2.md`, section 11).
        Err(SmtpError::Auth(t)) if t.to_lowercase().contains("smtpclientauthentication is disabled") => {
            failed(sx, job, nm_api::Why::from(nm_api::reason::SMTP_AUTH_DISABLED))
        }
        Err(e) if e.is_permanent() => failed(sx, job, nm_api::reason::SMTP_REFUSED.with("server_text", e.to_string())),
        Err(e) => retry(sx, job, &e.to_string()),
    }
}

/// The server has the mail: its raw file, then the database.
fn accepted(sx: &Sender<'_>, job: &SendJob, refused: &[String]) -> Step {
    let raw = sx.host.raw();
    // The copy the user keeps, with its `Bcc` (`SendJob::copy`). Keep the
    // GC `Pin` alive until after `send_accepted` commits its SQLite row.
    let (written, _pin) = match raw.write_pinned(&job.copy).and_then(|wp| raw.barrier().map(|()| wp)) {
        Ok(wp) => wp,
        Err(e) => {
            // The mail already left via SMTP! Record `smtp_accepted` before
            // requeueing so the retry finishes local persistence instead of
            // sending a duplicate email on servers without auto-copy to Sent.
            eprintln!("send {}: the mail left but could not be stored: {e}", sx.spec.key);
            let _ = write(sx.host, |st| Ok((st.send_smtp_accepted(job.action_id, refused)?, ChangeSet::default())));
            return retry(sx, job, &format!("storing the sent mail: {e}"));
        }
    };
    // Use the user's addresses across every account so mail sent to another
    // of the user's own addresses never gets a correspondent decision.
    let all_own = sx.own.read().unwrap().clone();
    let fallback_own;
    let own_slice: &[String] = if all_own.is_empty() {
        fallback_own = own(&sx.spec.config);
        &fallback_own
    } else {
        &all_own
    };
    match sx.host.write(&mut |st| st.send_accepted(job.action_id, &written, refused, own_slice)) {
        Ok(()) => {
            // The filing of the conversation queued moves in the spool:
            // the work connection sends them now, leaving IDLE.
            sx.control.spool.store(true, std::sync::atomic::Ordering::SeqCst);
            sx.control.work.notify_one();
            Step::Next
        }
        Err(e) => {
            // Record `smtp_accepted` and retry so the job never stays stuck
            // in `running` and never re-sends over SMTP.
            eprintln!("send {}: recording accepted mail failed: {e}", sx.spec.key);
            let _ = write(sx.host, |st| Ok((st.send_smtp_accepted(job.action_id, refused)?, ChangeSet::default())));
            retry(sx, job, &format!("recording sent mail: {e}"))
        }
    }
}

fn retry(sx: &Sender<'_>, job: &SendJob, error: &str) -> Step {
    eprintln!("send {}: {error}; new attempt later", sx.spec.key);
    if let Err(e) = sx.host.write(&mut |st| st.send_retry(job.action_id, error)) {
        eprintln!("send {}: {e}", sx.spec.key);
    }
    Step::End
}

fn failed(sx: &Sender<'_>, job: &SendJob, why: nm_api::Why) -> Step {
    eprintln!("send {}: not sent: {why}", sx.spec.key);
    if let Err(e) = sx.host.write(&mut |st| st.send_failed(job.action_id, why.clone())) {
        eprintln!("send {}: {e}", sx.spec.key);
    }
    Step::End
}

/// Phase `append`: the copy in the Sent folder of the server (`reponse.md`,
/// section 9), or, for a provider that makes it itself, its UID.
async fn copy_to_sent(sx: &Sender<'_>, job: SendJob) {
    let key = &sx.spec.key;
    let account_id = sx.spec.account_id;
    let action_id = job.action_id;
    let sent = match read(sx.host, |st| st.sent_folder(account_id)) {
        Ok(Some((_, path))) => path,
        Ok(None) => {
            if let Err(e) = sx.host.write(&mut |st| st.send_copied(action_id, None)) {
                let _ = retry(sx, &job, &format!("finalizing send without Sent folder: {e}"));
            } else {
                sx.control.spool.store(true, std::sync::atomic::Ordering::SeqCst);
                sx.control.work.notify_one();
            }
            return;
        }
        Err(e) => {
            let _ = retry(sx, &job, &format!("reading Sent folder: {e}"));
            return;
        }
    };
    // Destructure so `job.copy` can be moved straight into `s.append` without
    // cloning potentially tens of megabytes.
    let SendJob { phase, copy, message_id_hdr, data_sent, .. } = job;
    let result = async {
        let mut s = imap_session(sx).await?;
        let gmail = s.capabilities().has("X-GM-EXT-1");
        let smtp_host = sx.spec.config.smtp.as_ref().map(|s| s.host.as_str()).unwrap_or("");
        let mailbox = MailboxName::new(&sent);
        let uid = if compose::must_copy_to_sent(sx.spec.config.save_sent.rule(), smtp_host, gmail) {
            // Replayed (a crash after the APPEND), or found on the server
            // before sending again: the copy may be there already.
            let replay = phase == SendPhase::Append || data_sent;
            let found = if replay { search(&mut s, &mailbox, &message_id_hdr).await? } else { None };
            match found {
                Some(uid) => Some(uid),
                None => match s.append(&mailbox, &["\\Seen"], Some(unix_now()), copy).await {
                    Ok(a) => a.map(|a| a.uid),
                    // Refused (no such folder, quota): the mail is sent,
                    // and stays without copy on the server.
                    Err(e @ (ImapError::No { .. } | ImapError::Bad { .. })) => {
                        eprintln!("send {key}: the copy in Sent was refused: {e}");
                        None
                    }
                    Err(e) => return Err(e),
                },
            }
        } else {
            // The provider makes the copy: its UID, once it shows.
            let mut uid = None;
            for i in 0..PROVIDER_COPY_TRIES {
                if i > 0 {
                    tokio::time::sleep(PROVIDER_COPY_WAIT).await;
                }
                uid = search(&mut s, &mailbox, &message_id_hdr).await?;
                if uid.is_some() {
                    break;
                }
            }
            uid
        };
        let _ = tokio::time::timeout(Duration::from_secs(2), s.logout()).await;
        Ok::<_, ImapError>(uid)
    }
    .await;
    match result {
        Ok(uid) => {
            if let Err(e) = sx.host.write(&mut |st| st.send_copied(action_id, uid)) {
                eprintln!("send {key}: recording copy in Sent failed: {e}");
                let _ = sx.host.write(&mut |st| st.send_retry(action_id, &format!("recording copy in Sent: {e}")));
            } else {
                // `send_copied` may have applied `file_after_copy` and queued
                // a move in the spool: wake the work connection now.
                sx.control.spool.store(true, std::sync::atomic::Ordering::SeqCst);
                sx.control.work.notify_one();
            }
        }
        // Do not retry a refused IMAP login 8 times: retrying bad credentials
        // can lock the mailbox on strict providers. The mail is already sent;
        // finalize without a server copy UID (the next sync will attach it if
        // the provider made one).
        Err(e @ ImapError::AuthFailed(_)) => {
            eprintln!("send {key}: IMAP login refused while copying to Sent: {e}; not retrying");
            if let Err(db_e) = sx.host.write(&mut |st| st.send_copied(action_id, None)) {
                eprintln!("send {key}: recording send without Sent copy failed: {db_e}");
            } else {
                sx.control.spool.store(true, std::sync::atomic::Ordering::SeqCst);
                sx.control.work.notify_one();
            }
        }
        Err(e) => {
            eprintln!("send {key}: copy in Sent: {e}; new attempt later");
            if let Err(db_e) = sx.host.write(&mut |st| st.send_retry(action_id, &format!("copy in Sent: {e}"))) {
                eprintln!("send {key}: {db_e}");
            }
        }
    }
}

/// The UID of the mail of this `Message-ID` in the Sent folder of the
/// server, if it is there.
async fn find_in_sent(sx: &Sender<'_>, message_id: &str) -> Result<Option<u32>, ImapError> {
    let account_id = sx.spec.account_id;
    let Ok(Some((_, path))) = read(sx.host, |st| st.sent_folder(account_id)) else { return Ok(None) };
    let mut s = imap_session(sx).await?;
    let uid = search(&mut s, &MailboxName::new(&path), message_id).await?;
    s.logout().await;
    Ok(uid)
}

async fn search(s: &mut Session, mailbox: &MailboxName, message_id: &str) -> Result<Option<u32>, ImapError> {
    s.examine(mailbox, None).await?;
    let uids = s.uid_search(&SearchKey::Header("Message-ID".into(), format!("<{message_id}>"))).await?;
    Ok(uids.into_iter().max())
}

/// An IMAP session of the account, logged in.
async fn imap_session(sx: &Sender<'_>) -> Result<Session, ImapError> {
    let cfg = &sx.spec.config;
    let mut s = Session::connect(&imap_spec(cfg), Timeouts::default()).await?;
    s.set_trace_label(&format!("{}/send", sx.spec.key));
    if cfg.auth == crate::config::AuthMethod::Oauth2 {
        login_oauth2(&mut s, sx, &cfg.imap.username).await?;
    } else {
        let password = secrets::imap_password(sx.secrets, &sx.spec.key, cfg).map_err(|r| ImapError::AuthFailed(r.message(&sx.spec.key, cfg)))?;
        s.login(&cfg.imap.username, &password).await?;
    }
    Ok(s)
}

fn smtp_spec(smtp: &config::ServerConfig) -> ServerSpec {
    ServerSpec {
        host: smtp.host.clone(),
        port: smtp.port,
        security: match smtp.security {
            config::Security::Tls => Security::Tls,
            config::Security::Starttls => Security::Starttls,
            config::Security::None => Security::None,
        },
        ca_file: smtp.ca_file.clone(),
    }
}

/// The account's own addresses, lowercase.
pub(crate) fn own(cfg: &config::AccountConfig) -> Vec<String> {
    std::iter::once(cfg.email.to_lowercase()).chain(cfg.identities.iter().map(|i| i.email.to_lowercase())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::oauth2::TokenError;

    /// A token endpoint that does not answer must not fail the copy in Sent
    /// for good: only a refusal of the refresh token is a refused login.
    #[test]
    fn only_a_refused_token_is_a_refused_login() {
        assert!(matches!(imap_token_error(TokenError::Temporary("HTTP 503".into())), ImapError::Io(_)));
        let reauth = TokenError::Reauth(nm_api::reason::OAUTH_REAUTH_NEEDED.with("account", "k"));
        assert!(matches!(imap_token_error(reauth), ImapError::AuthFailed(t) if t.contains("signed in again")));
        // And the connection error it becomes is not a permanent one for
        // SMTP either.
        assert!(!SmtpError::Io("HTTP 503".into()).is_permanent());
    }
}
