//! The Drafts folder of the server: the copies of the drafts written in
//! NiceMailer (`brouillons.md`, sections 5 and 6; the database side is
//! `nm-store`, `draft_copies.rs`).
//!
//! Runs on the work connection with the rest of the spool. For a new
//! version of a draft:
//!
//! 1. the draft may have been sent or abandoned since: its copies are
//!    removed instead;
//! 2. the last copy NiceMailer wrote (`previous_uid`) is looked for: gone,
//!    the draft was deleted or sent elsewhere. Found in Sent: sent, the
//!    draft goes. Otherwise its text, changed here, is written again as a
//!    new copy (no text is ever lost);
//! 3. `APPEND` of the new version, `\Draft \Seen`; its UID from
//!    `APPENDUID`, or by its `Message-ID`;
//! 4. every other copy of the same `Message-ID` is removed: the previous
//!    version, and one a crash between 3 and 4 left. Replayed, the action
//!    leaves exactly one copy.
//!
//! A draft sent or abandoned: every copy of its `Message-ID` is removed.

use nm_proto::imap::{ImapError, MailboxName, SearchKey, Session, StoreOp, UidSet, Uids};
use nm_store::ChangeSet;
use nm_store::draft_copies::DraftWork;

use super::pass::PassError;
use super::spool::SpoolReport;
use super::{Control, SyncHost, read, unix_now, write};

/// How a piece of work ended.
enum Ended {
    Done,
    /// The server refused for good (no such folder…): given up, the draft
    /// stays here.
    Refused(String),
}

/// Errors during a draft copy operation: distinguishes IMAP protocol errors
/// (where fatal ones end the session) from local storage/database errors
/// (which must retry locally without tearing down a healthy IMAP connection).
enum DraftErr {
    Imap(ImapError),
    Local(String),
}

impl From<ImapError> for DraftErr {
    fn from(e: ImapError) -> Self {
        DraftErr::Imap(e)
    }
}

/// Runs the work of the Drafts folder due on this account.
pub(crate) async fn run(
    s: &mut Session,
    host: &dyn SyncHost,
    account_id: i64,
    control: &Control,
    report: &mut SpoolReport,
) -> Result<(), PassError> {
    let work = write(host, |st| Ok((st.draft_work_claim(account_id)?, ChangeSet::default())))?;
    let mut pending = work.into_iter();
    while let Some(w) = pending.next() {
        if control.stopped() {
            // Requeue this and all remaining claimed items so shutdown does
            // not leave them stuck in `running`.
            write(host, |st| {
                st.draft_work_retry(w.action_id(), "worker stopped")?;
                for rest in pending.by_ref() {
                    st.draft_work_retry(rest.action_id(), "worker stopped")?;
                }
                Ok(((), ChangeSet::default()))
            })?;
            return Err(PassError::Stopped);
        }
        let id = w.action_id();
        let result = match &w {
            DraftWork::Append { .. } => append(s, host, &w).await,
            DraftWork::Remove { message_id_hdr, drafts_path, .. } => remove(s, host, id, drafts_path, message_id_hdr).await,
        };
        match result {
            Ok(Ended::Done) => report.done += 1,
            Ok(Ended::Refused(e)) => {
                eprintln!("drafts: refused by the server: {e}");
                write(host, |st| Ok((st.draft_work_done(id, Some(&e))?, ChangeSet::default())))?;
                report.reverted += 1;
            }
            Err(DraftErr::Imap(e)) if e.is_fatal() => {
                // The connection is gone: this one and the rest again later.
                let msg = e.to_string();
                write(host, |st| {
                    st.draft_work_retry(id, &msg)?;
                    for rest in pending.by_ref() {
                        st.draft_work_retry(rest.action_id(), &msg)?;
                    }
                    Ok(((), ChangeSet::default()))
                })?;
                report.retried += 1;
                return Err(e.into());
            }
            Err(DraftErr::Imap(e @ (ImapError::No { .. } | ImapError::Bad { .. } | ImapError::Unsupported(_)))) => {
                let msg = e.to_string();
                eprintln!("drafts: refused by the server: {msg}");
                write(host, |st| Ok((st.draft_work_done(id, Some(&msg))?, ChangeSet::default())))?;
                report.reverted += 1;
            }
            Err(DraftErr::Imap(e)) => {
                let msg = e.to_string();
                write(host, |st| Ok((st.draft_work_retry(id, &msg)?, ChangeSet::default())))?;
                report.retried += 1;
            }
            Err(DraftErr::Local(msg)) => {
                // Local raw store or database error: retry later without
                // dropping the IMAP session.
                eprintln!("drafts: local error: {msg}");
                write(host, |st| Ok((st.draft_work_retry(id, &msg)?, ChangeSet::default())))?;
                report.retried += 1;
            }
        }
    }
    Ok(())
}

async fn append(s: &mut Session, host: &dyn SyncHost, w: &DraftWork) -> Result<Ended, DraftErr> {
    let DraftWork::Append { action_id, draft_id, raw_hash, message_id_hdr, previous_uid, drafts_path, sent_path, .. } = w else {
        return Ok(Ended::Done);
    };
    let (action_id, draft_id) = (*action_id, *draft_id);
    let drafts = MailboxName::new(drafts_path);
    // 1. Sent or abandoned meanwhile: its copies go.
    if !read(host, |st| st.draft_exists(draft_id)).unwrap_or(true) {
        remove_copies(s, drafts_path, message_id_hdr, None).await?;
        let _ = write(host, |st| Ok((st.draft_work_done(action_id, Some("draft gone: copies removed"))?, ChangeSet::default())));
        return Ok(Ended::Done);
    }
    // 2. The last copy written: still there?
    if let Some(uid) = previous_uid {
        s.select(&drafts, None).await?;
        let there = !s.uid_search(&SearchKey::Uid(UidSet::from_uids([*uid]))).await?.is_empty();
        if !there && let Some(sent) = sent_path {
            // Checking Sent is best-effort: a missing or unselectable Sent
            // folder (non-fatal IMAP error) must not abort appending the draft.
            match s.examine(&MailboxName::new(sent), None).await {
                Ok(_) => match s.uid_search(&header(message_id_hdr)).await {
                    Ok(found) if !found.is_empty() => {
                        eprintln!("drafts: {message_id_hdr} was sent elsewhere: the draft goes");
                        write(host, |st| Ok(((), st.draft_sent_elsewhere(action_id, draft_id)?)))
                            .map_err(|e| DraftErr::Local(e.to_string()))?;
                        return Ok(Ended::Done);
                    }
                    Ok(_) => {}
                    Err(e) if e.is_fatal() => return Err(e.into()),
                    Err(e) => eprintln!("drafts: checking Sent ({sent}) failed: {e}; continuing"),
                },
                Err(e) if e.is_fatal() => return Err(e.into()),
                Err(e) => eprintln!("drafts: opening Sent ({sent}) failed: {e}; continuing"),
            }
        }
        if !there {
            eprintln!("drafts: the copy of {message_id_hdr} went elsewhere; changed here since: written again");
        }
    }
    // 3. The new version.
    let mime = host.raw().read(raw_hash).map_err(|e| DraftErr::Local(format!("raw file of the draft: {e}")))?;
    let appended = match s.append(&drafts, &["\\Draft", "\\Seen"], Some(unix_now()), mime).await {
        Ok(a) => a,
        Err(e @ (ImapError::No { .. } | ImapError::Bad { .. })) => return Ok(Ended::Refused(e.to_string())),
        Err(e) => return Err(e.into()),
    };
    // Its UID: given by the server, else the latest of its Message-ID.
    s.select(&drafts, None).await?;
    let uid = match appended {
        Some(a) => Some(a.uid),
        None => s.uid_search(&header(message_id_hdr)).await?.into_iter().max(),
    };
    // 4. The other copies go. When `uid` is known, remove every copy of this
    // Message-ID except `uid`. Without UIDPLUS, if server indexing lag made
    // `UID SEARCH` miss the newly appended draft (`uid == None`), we MUST NOT
    // call `remove_copies(..., None)` — that could delete the newly appended
    // copy itself once indexed. Remove only `previous_uid` if we know it.
    match uid {
        Some(keep) => remove_copies(s, drafts_path, message_id_hdr, Some(keep)).await?,
        None => {
            if let Some(prev) = *previous_uid {
                remove_uid(s, drafts_path, prev).await?;
            }
        }
    }
    write(host, |st| Ok(((), st.draft_appended(action_id, uid)?))).map_err(|e| DraftErr::Local(e.to_string()))?;
    Ok(Ended::Done)
}

/// A draft sent or abandoned: its copies leave the server, then the action
/// is recorded as done.
///
/// `Ended::Done` only counts the action in the pass's report: each kind of
/// work records its own end in the store (`append` does it through
/// `draft_appended`, `draft_work_done` or `draft_sent_elsewhere`). Without
/// `draft_work_done` here, the action stayed `running` once its copies were
/// gone: `spool_requeue_running` queued it again at every start of the core,
/// it ran again (finding nothing to remove), and, never ended, it was never
/// purged either.
async fn remove(s: &mut Session, host: &dyn SyncHost, action_id: i64, drafts_path: &str, message_id: &str) -> Result<Ended, DraftErr> {
    remove_copies(s, drafts_path, message_id, None).await?;
    write(host, |st| Ok((st.draft_work_done(action_id, None)?, ChangeSet::default()))).map_err(|e| DraftErr::Local(e.to_string()))?;
    Ok(Ended::Done)
}

/// Removes a single known UID from Drafts (used when a server without UIDPLUS
/// has not yet indexed a freshly appended draft, so only the previous copy is
/// removed safely).
async fn remove_uid(s: &mut Session, drafts_path: &str, uid: u32) -> Result<(), ImapError> {
    let drafts = MailboxName::new(drafts_path);
    if s.selected().is_none_or(|(m, read_only)| m.name != drafts.name || read_only) {
        s.select(&drafts, None).await?;
    }
    let set = Uids::Set(UidSet::from_uids([uid]));
    s.uid_store(&set, StoreOp::Add, &["\\Deleted"], true, None).await?;
    match s.uid_expunge(&set).await {
        Ok(()) | Err(ImapError::Unsupported(_)) => Ok(()),
        Err(e) => Err(e),
    }
}

/// Removes from Drafts every copy of `message_id`, except `keep`. Only in
/// Drafts, and only that `Message-ID`: nothing else can be touched.
async fn remove_copies(s: &mut Session, drafts_path: &str, message_id: &str, keep: Option<u32>) -> Result<(), ImapError> {
    let drafts = MailboxName::new(drafts_path);
    if s.selected().is_none_or(|(m, read_only)| m.name != drafts.name || read_only) {
        s.select(&drafts, None).await?;
    }
    let found: Vec<u32> = s.uid_search(&header(message_id)).await?.into_iter().filter(|u| Some(*u) != keep).collect();
    if found.is_empty() {
        return Ok(());
    }
    let set = Uids::Set(UidSet::from_uids(found.iter().copied()));
    s.uid_store(&set, StoreOp::Add, &["\\Deleted"], true, None).await?;
    match s.uid_expunge(&set).await {
        Ok(()) => Ok(()),
        // Without UIDPLUS, `EXPUNGE` would also remove what the phone
        // marked deleted: the copies stay marked, and go at its next one.
        Err(ImapError::Unsupported(_)) => Ok(()),
        Err(e) => Err(e),
    }
}

fn header(message_id: &str) -> SearchKey {
    SearchKey::Header("Message-ID".into(), format!("<{message_id}>"))
}
