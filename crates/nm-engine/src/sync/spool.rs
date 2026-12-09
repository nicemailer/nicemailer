//! Sends the spool to the server (`plan-imap.md`, phase 5; `modele de
//! donnees.md`, section 6; the database side is `nm-store`, `spool.rs`).
//!
//! Runs on the work connection, before each pass, and at once when a
//! command queued actions (`Syncer::wake`). Each round claims the actions
//! that can run (the first of each message, due), groups them, and sends
//! each group in one command:
//!
//! - moves with the same source and target folders: one `UID MOVE` (or,
//!   without `MOVE`, `UID COPY`, `\Deleted`, `UID EXPUNGE`), whose
//!   `COPYUID` gives the new UID of each message;
//! - flags with the same folder, flag and value: one `UID STORE … .SILENT`.
//!
//! How each action ends:
//!
//! | What happened | Action |
//! | --- | --- |
//! | The server did it | `done`, with the new UID of a moved message when known |
//! | The source UID is gone (moved or deleted elsewhere, or a move already done before a crash) | `done`: not a failure. The message is looked for in the target by `Message-ID` |
//! | The server refused (`NO`: folder missing, quota) | `reverted`: the local change is undone, `ActionReverted` |
//! | Connection lost, time limit | tried again later (30 s to 1 h, 8 times at most) |
//! | A keyword in a folder that keeps none (`PERMANENTFLAGS` without `\*`) | `done` without sending: the tag stays local |
//!
//! Folders are opened with `SELECT` here (the synchronization uses
//! `EXAMINE`): the spool is the one part of NiceMailer that writes on the
//! server.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::time::{Duration, Instant};

use nm_api::Event;
use nm_proto::imap::{ImapError, MailboxName, SearchKey, Session, StoreOp, UidSet, Uids};
use nm_store::ChangeSet;
use nm_store::spool::{Action, ActionKind};

use super::pass::PassError;
use super::{Control, SyncHost, read, write};

/// Actions claimed per round.
const ROUND: u32 = 500;
/// Minimum interval between full-table scans of `pending_action` to purge
/// finished actions older than 7 days.
const PURGE_EVERY: Duration = Duration::from_secs(3600);

/// How one action ended.
#[derive(Debug)]
enum Outcome {
    Done(Option<u32>),
    Retry(String),
    Revert(String),
}

/// What a run did.
#[derive(Debug, Default)]
pub(crate) struct SpoolReport {
    pub done: u64,
    pub reverted: u64,
    pub retried: u64,
}

/// Sends every action that can run now. `keywords`: whether each folder
/// keeps keywords, learnt at its `SELECT`, for the synchronization
/// (`pass.rs`), which must not erase local tags of a folder that keeps none.
pub(crate) async fn run(
    s: &mut Session,
    host: &dyn SyncHost,
    account_id: i64,
    control: &Control,
    keywords: &mut HashMap<String, bool>,
    last_purge: &mut Option<Instant>,
) -> Result<SpoolReport, PassError> {
    let mut report = SpoolReport::default();
    // Searched on a reading connection, then deleted in short batches: the
    // store's write lock is never held during the search, which reads the
    // whole table (`Store::spool_purgeable`). Throttled to once an hour so
    // frequent wakes do not rescan `pending_action`.
    if last_purge.is_none_or(|t| t.elapsed() >= PURGE_EVERY) {
        let ended = read(host, |st| st.spool_purgeable())?;
        for batch in ended.chunks(nm_store::spool::PURGE_BATCH) {
            if control.stopped() {
                return Err(PassError::Stopped);
            }
            write(host, |st| Ok((st.spool_purge_ids(batch)?, ChangeSet::default())))?;
        }
        *last_purge = Some(Instant::now());
    }
    initial_archive(s, host, account_id, control, &mut report).await?;
    // The copies of the drafts in Drafts (`drafts.rs`).
    super::drafts::run(s, host, account_id, control, &mut report).await?;
    loop {
        if control.stopped() {
            return Err(PassError::Stopped);
        }
        let actions = write(host, |st| Ok((st.spool_claim(account_id, ROUND)?, ChangeSet::default())))?;
        if actions.is_empty() {
            return Ok(report);
        }
        let mut outcomes: Vec<(i64, Outcome)> = Vec::new();
        let result = send(s, &actions, control, keywords, &mut outcomes).await;
        // Claimed but not ended (connection broke or worker stopped in the
        // middle): requeue cleanly so nothing stays stuck `running`.
        let ended: BTreeSet<i64> = outcomes.iter().map(|(id, _)| *id).collect();
        let unfinished_reason = match &result {
            Err(PassError::Stopped) => Some("worker stopped".to_string()),
            Err(e) => Some(e.to_string()),
            Ok(()) => None,
        };
        if let Some(reason) = unfinished_reason {
            for a in &actions {
                if !ended.contains(&a.id) {
                    outcomes.push((a.id, Outcome::Retry(reason.clone())));
                }
            }
        }
        for (_, o) in &outcomes {
            match o {
                Outcome::Done(_) => report.done += 1,
                Outcome::Retry(_) => report.retried += 1,
                Outcome::Revert(_) => report.reverted += 1,
            }
        }
        write(host, |st| {
            let mut all = ChangeSet::default();
            for (id, o) in &outcomes {
                let c = match o {
                    Outcome::Done(uid) => st.spool_done(*id, *uid)?,
                    Outcome::Retry(e) => st.spool_retry(*id, e)?,
                    Outcome::Revert(e) => st.spool_revert(*id, nm_api::reason::SERVER_REFUSED_CHANGE.with("server_text", e.as_str()))?,
                };
                merge(&mut all, c);
            }
            Ok(((), all))
        })?;
        if let Err(e) = result {
            return Err(e);
        }
    }
}

/// Sends the actions of one round, group by group; records how each ended.
/// An error is one that ends the session (or stops the worker): the caller
/// retries the rest.
async fn send(
    s: &mut Session,
    actions: &[Action],
    control: &Control,
    keywords: &mut HashMap<String, bool>,
    outcomes: &mut Vec<(i64, Outcome)>,
) -> Result<(), PassError> {
    let mut moves: BTreeMap<(String, String), Vec<&Action>> = BTreeMap::new();
    let mut flags: BTreeMap<(String, String, bool), Vec<&Action>> = BTreeMap::new();
    for a in actions {
        match &a.kind {
            ActionKind::Move { from_path, to_path, .. } => moves.entry((from_path.clone(), to_path.clone())).or_default().push(a),
            ActionKind::SetFlag { path, flag, set, .. } => flags.entry((path.clone(), flag.clone(), *set)).or_default().push(a),
        }
    }
    // Track the live `UIDVALIDITY` observed when a folder is `SELECT`ed during
    // this round so `flag_group` can skip re-selecting an already-selected
    // mailbox while still enforcing UIDVALIDITY checks.
    let mut selected_uv: HashMap<String, Option<u32>> = HashMap::new();
    for ((from, to), group) in moves {
        if control.stopped() {
            return Err(PassError::Stopped);
        }
        move_group(s, &from, &to, &group, keywords, &mut selected_uv, outcomes).await?;
    }
    for ((path, flag, set), group) in flags {
        if control.stopped() {
            return Err(PassError::Stopped);
        }
        flag_group(s, &path, &flag, set, &group, keywords, &mut selected_uv, outcomes).await?;
    }
    Ok(())
}

/// What a refusal of the server means for the actions: `Err` for an error
/// that ends the session, else the outcome of every action of the group.
fn refusal(e: ImapError) -> Result<Outcome, ImapError> {
    match e {
        e if e.is_fatal() => Err(e),
        // The server said no for good: the target folder does not exist,
        // the quota is exceeded, the command is not possible here.
        e @ (ImapError::No { .. } | ImapError::Bad { .. } | ImapError::Unsupported(_)) => Ok(Outcome::Revert(e.to_string())),
        e => Ok(Outcome::Retry(e.to_string())),
    }
}

async fn move_group(
    s: &mut Session,
    from: &str,
    to: &str,
    group: &[&Action],
    keywords: &mut HashMap<String, bool>,
    selected_uv: &mut HashMap<String, Option<u32>>,
    outcomes: &mut Vec<(i64, Outcome)>,
) -> Result<(), ImapError> {
    let sel = match s.select(&MailboxName::new(from), None).await {
        Ok(sel) => sel,
        Err(e) => {
            let o = refusal(e)?;
            return match o {
                // Transient failure (e.g. UNAVAILABLE): retry later, never
                // mark the moves done via `find_in_target`.
                Outcome::Retry(_) => {
                    for a in group {
                        outcomes.push((a.id, clone(&o)));
                    }
                    Ok(())
                }
                // Permanent refusal (source folder gone): if a message is
                // already in the target (moved before a crash or elsewhere),
                // mark it done with its target UID; otherwise revert with the
                // server's refusal rather than silently dropping it.
                Outcome::Revert(reason) => find_in_target_or_revert(s, to, group, &reason, outcomes).await,
                Outcome::Done(_) => Ok(()),
            };
        }
    };
    let any_kw = sel.permanent_flags.iter().any(|f| f == "\\*");
    keywords.insert(from.to_string(), any_kw);
    selected_uv.insert(from.to_string(), sel.uid_validity);
    // The source UID of each action; found by `Message-ID` when unknown.
    // Rust note: `Vec<&Action>` per UID handles the rare case where two
    // queued actions resolve to the same UID so neither is silently dropped.
    let mut by_uid: BTreeMap<u32, Vec<&Action>> = BTreeMap::new();
    let mut gone: Vec<&Action> = Vec::new();
    for a in group {
        let ActionKind::Move { from_uid, from_uidvalidity, .. } = &a.kind else { continue };
        // RFC 3501 §2.3.1.1: never use a cached UID if the folder's
        // UIDVALIDITY changed on the server. Requeue so `pass::run` (which
        // runs immediately after `spool::run`) resyncs and purges stale UIDs.
        if let (Some(_), Some(expected)) = (from_uid, from_uidvalidity)
            && sel.uid_validity != Some(*expected)
        {
            outcomes.push((a.id, Outcome::Retry("folder UIDVALIDITY changed; resyncing first".into())));
            continue;
        }
        let uid = match from_uid {
            Some(u) => Some(*u),
            None => match &a.message_id_hdr {
                Some(id) => match s.uid_search(&SearchKey::Header("Message-ID".into(), format!("<{id}>"))).await {
                    Ok(found) => one(found),
                    Err(e) => {
                        let o = refusal(e)?;
                        outcomes.push((a.id, o));
                        continue;
                    }
                },
                None => None,
            },
        };
        match uid {
            Some(u) => by_uid.entry(u).or_default().push(a),
            None => gone.push(a),
        }
    }
    // Which are still there: the others were moved or deleted elsewhere,
    // or by this very action before a crash.
    let present: BTreeSet<u32> = if by_uid.is_empty() {
        BTreeSet::new()
    } else {
        match s.uid_search(&SearchKey::Uid(UidSet::from_uids(by_uid.keys().copied()))).await {
            Ok(found) => found.into_iter().collect(),
            Err(e) => {
                let o = refusal(e)?;
                for actions in by_uid.values() {
                    for a in actions {
                        outcomes.push((a.id, clone(&o)));
                    }
                }
                return Ok(());
            }
        }
    };
    for (uid, actions) in &by_uid {
        if !present.contains(uid) {
            gone.extend(actions.iter().copied());
        }
    }
    if !present.is_empty() {
        match s.uid_move(&Uids::Set(UidSet::from_uids(present.iter().copied())), &MailboxName::new(to)).await {
            Ok(r) => {
                crash_point();
                let new: HashMap<u32, u32> = r.copy_uids.map(|c| c.pairs.into_iter().collect()).unwrap_or_default();
                for uid in &present {
                    for a in &by_uid[uid] {
                        outcomes.push((a.id, Outcome::Done(new.get(uid).copied())));
                    }
                }
            }
            Err(e) => {
                let o = refusal(e)?;
                // Refused: maybe because a message went meanwhile (another
                // Mac moved it between the search and the move). Those are
                // not failures; only the ones still here are.
                let still: BTreeSet<u32> = if matches!(o, Outcome::Revert(_)) {
                    match s.uid_search(&SearchKey::Uid(UidSet::from_uids(present.iter().copied()))).await {
                        Ok(found) => found.into_iter().collect(),
                        Err(se) if se.is_fatal() => return Err(se),
                        Err(_) => present.clone(),
                    }
                } else {
                    present.clone()
                };
                for uid in &present {
                    if still.contains(uid) {
                        for a in &by_uid[uid] {
                            outcomes.push((a.id, clone(&o)));
                        }
                    } else {
                        gone.extend(by_uid[uid].iter().copied());
                    }
                }
            }
        }
    }
    if !gone.is_empty() {
        find_in_target(s, to, &gone, outcomes).await?;
    }
    Ok(())
}

/// Messages no longer in their source: done, with their UID in the target
/// if found there by `Message-ID` (`modele de donnees.md`, section 6,
/// "Message disparu du serveur").
async fn find_in_target(s: &mut Session, to: &str, group: &[&Action], outcomes: &mut Vec<(i64, Outcome)>) -> Result<(), ImapError> {
    let opened = match s.examine(&MailboxName::new(to), None).await {
        Ok(_) => true,
        Err(e) if e.is_fatal() => return Err(e),
        Err(_) => false,
    };
    for a in group {
        let uid = match (&a.message_id_hdr, opened) {
            (Some(id), true) => match s.uid_search(&SearchKey::Header("Message-ID".into(), format!("<{id}>"))).await {
                Ok(found) => one(found),
                Err(e) if e.is_fatal() => return Err(e),
                Err(_) => None,
            },
            _ => None,
        };
        outcomes.push((a.id, Outcome::Done(uid)));
    }
    Ok(())
}

/// Variant of [`find_in_target`] used when `SELECT` on the source folder was
/// permanently refused: if a message is already in the target, mark it done
/// with its target UID; otherwise revert with the source refusal reason.
async fn find_in_target_or_revert(
    s: &mut Session,
    to: &str,
    group: &[&Action],
    reason: &str,
    outcomes: &mut Vec<(i64, Outcome)>,
) -> Result<(), ImapError> {
    let opened = match s.examine(&MailboxName::new(to), None).await {
        Ok(_) => true,
        Err(e) if e.is_fatal() => return Err(e),
        Err(_) => false,
    };
    for a in group {
        let uid = match (&a.message_id_hdr, opened) {
            (Some(id), true) => match s.uid_search(&SearchKey::Header("Message-ID".into(), format!("<{id}>"))).await {
                Ok(found) => one(found),
                Err(e) if e.is_fatal() => return Err(e),
                Err(_) => None,
            },
            _ => None,
        };
        match uid {
            Some(u) => outcomes.push((a.id, Outcome::Done(Some(u)))),
            None => outcomes.push((a.id, Outcome::Revert(reason.to_string()))),
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn flag_group(
    s: &mut Session,
    path: &str,
    flag: &str,
    set: bool,
    group: &[&Action],
    keywords: &mut HashMap<String, bool>,
    selected_uv: &mut HashMap<String, Option<u32>>,
    outcomes: &mut Vec<(i64, Outcome)>,
) -> Result<(), ImapError> {
    let selected_here = s.selected().is_some_and(|(m, read_only)| m.name == path && !read_only) && selected_uv.contains_key(path);
    let current_uv = if !selected_here {
        match s.select(&MailboxName::new(path), None).await {
            Ok(sel) => {
                let any = sel.permanent_flags.iter().any(|f| f == "\\*");
                keywords.insert(path.to_string(), any);
                selected_uv.insert(path.to_string(), sel.uid_validity);
                sel.uid_validity
            }
            Err(e) => {
                let o = refusal(e)?;
                for a in group {
                    outcomes.push((a.id, clone(&o)));
                }
                return Ok(());
            }
        }
    } else {
        selected_uv.get(path).copied().flatten()
    };
    // A keyword in a folder that keeps none: the tag stays local.
    if !flag.starts_with('\\') && keywords.get(path) == Some(&false) {
        for a in group {
            outcomes.push((a.id, Outcome::Done(None)));
        }
        return Ok(());
    }
    // Check UIDVALIDITY per action before sending `UID STORE` so a UIDVALIDITY
    // change on the server can never toggle flags on the wrong messages.
    let mut valid_actions: Vec<&Action> = Vec::with_capacity(group.len());
    let mut uids: Vec<u32> = Vec::with_capacity(group.len());
    for a in group {
        let ActionKind::SetFlag { uid, uidvalidity, .. } = &a.kind else { continue };
        if let Some(expected) = uidvalidity
            && current_uv != Some(*expected)
        {
            outcomes.push((a.id, Outcome::Retry("folder UIDVALIDITY changed; resyncing first".into())));
            continue;
        }
        valid_actions.push(a);
        uids.push(*uid);
    }
    if uids.is_empty() {
        return Ok(());
    }
    let op = if set { StoreOp::Add } else { StoreOp::Remove };
    // A UID gone meanwhile is ignored by the server: the change of a
    // message deleted elsewhere is done, as it should be.
    match s.uid_store(&Uids::Set(UidSet::from_uids(uids)), op, &[flag], true, None).await {
        Ok(_) => {
            for a in &valid_actions {
                outcomes.push((a.id, Outcome::Done(None)));
            }
        }
        Err(e) => {
            let o = refusal(e)?;
            for a in &valid_actions {
                outcomes.push((a.id, clone(&o)));
            }
        }
    }
    Ok(())
}

/// The single UID of a search, if exactly one.
fn one(found: Vec<u32>) -> Option<u32> {
    match found[..] {
        [u] => Some(u),
        _ => None,
    }
}

fn clone(o: &Outcome) -> Outcome {
    match o {
        Outcome::Done(u) => Outcome::Done(*u),
        Outcome::Retry(e) => Outcome::Retry(e.clone()),
        Outcome::Revert(e) => Outcome::Revert(e.clone()),
    }
}

/// Merges the changes of one write into those of a batch.
pub(crate) fn merge(into: &mut ChangeSet, from: ChangeSet) {
    into.announced = into.merged_announced(&from);
    into.messages.extend(from.messages);
    for t in from.threads {
        if !into.threads.iter().any(|(id, _)| *id == t.0) {
            into.threads.push(t);
        }
    }
    into.folders.extend(from.folders);
    into.accounts.extend(from.accounts);
    into.arrived.extend(from.arrived);
    into.spooled.extend(from.spooled);
    into.reverted.extend(from.reverted);
}

/// Tests only: `NICEMAILER_TEST_CRASH_AFTER_MOVE` makes the core die right
/// after the server moved messages, before the actions are marked done,
/// as a crash or a power cut would (`plan-imap.md`, phase 5: "plantage
/// simulé entre le MOVE et le passage à done").
fn crash_point() {
    if std::env::var_os("NICEMAILER_TEST_CRASH_AFTER_MOVE").is_some() {
        eprintln!("spool: NICEMAILER_TEST_CRASH_AFTER_MOVE: stopping right after the MOVE");
        std::process::abort();
    }
}

/// The archiving of the initial import (`import-initial.md`, section 6):
/// the Inbox's old mail moved to Archive on the server, by batches of
/// `import.batch_size`, before the Inbox is synchronized. Replayable: after
/// an interruption, the search no longer finds the mails moved already.
async fn initial_archive(
    s: &mut Session,
    host: &dyn SyncHost,
    account_id: i64,
    control: &Control,
    report: &mut SpoolReport,
) -> Result<(), PassError> {
    let actions = write(host, |st| Ok((st.spool_claim_account(account_id)?, ChangeSet::default())))?;
    let mut pending = actions.into_iter();
    while let Some(a) = pending.next() {
        if control.stopped() {
            write(host, |st| {
                st.initial_archive_retry(a.id, "worker stopped")?;
                for rest in pending.by_ref() {
                    st.initial_archive_retry(rest.id, "worker stopped")?;
                }
                Ok(((), ChangeSet::default()))
            })?;
            return Err(PassError::Stopped);
        }
        let c = &a.criteria;
        let result: Result<u64, PassError> = async {
            let sel = s.select(&MailboxName::new(&c.from_path), None).await?;
            // Verify UIDVALIDITY before running the boundary-scoped search and
            // `UID MOVE` so a UIDVALIDITY reset cannot archive unrelated mail.
            if let Some(expected) = c.from_uidvalidity
                && sel.uid_validity != Some(expected)
            {
                return Err(PassError::Imap(ImapError::No {
                    command: "SELECT",
                    code: None,
                    text: "folder UIDVALIDITY changed before initial archiving".into(),
                }));
            }
            let (read, unread) =
                crate::setup::archive_uids(s, c.boundary, c.read_before.as_deref(), c.unread_before.as_deref()).await?;
            let mut uids: Vec<u32> = read.into_iter().chain(unread).collect();
            uids.sort_unstable();
            uids.dedup();
            let sel2 = s.select(&MailboxName::new(&c.from_path), None).await?;
            if sel2.uid_validity != sel.uid_validity {
                return Err(PassError::Imap(ImapError::No {
                    command: "SELECT",
                    code: None,
                    text: "folder UIDVALIDITY changed during initial archiving".into(),
                }));
            }
            // Said from 0, then after each batch: the Inbox stays empty
            // until the archiving ends, and a large one takes minutes; the
            // app says what it waits for (`docs/sync.md`, "Progress").
            // Nothing is said when there is nothing to move.
            let total = uids.len() as u64;
            let progress = |done: u64| {
                if total > 0 {
                    host.transient(Event::SyncProgress { account_id, folder_id: None, stage: "archiving".into(), done, total });
                }
            };
            progress(0);
            let mut moved = 0u64;
            for chunk in uids.chunks(c.batch_size.max(1) as usize) {
                if control.stopped() {
                    return Err(PassError::Stopped);
                }
                s.uid_move(&Uids::Set(UidSet::from_uids(chunk.iter().copied())), &MailboxName::new(&c.to_path)).await?;
                moved += chunk.len() as u64;
                progress(moved);
                archive_crash_point();
            }
            Ok(moved)
        }
        .await;
        match result {
            Ok(moved) => {
                write(host, |st| Ok(((), {
                    st.initial_archive_done(a.id, moved)?;
                    ChangeSet::default()
                })))?;
                eprintln!("spool: initial archiving: {moved} mails moved to {}", c.to_path);
                report.done += 1;
            }
            Err(PassError::Stopped) => {
                write(host, |st| {
                    st.initial_archive_retry(a.id, "worker stopped")?;
                    for rest in pending.by_ref() {
                        st.initial_archive_retry(rest.id, "worker stopped")?;
                    }
                    Ok(((), ChangeSet::default()))
                })?;
                return Err(PassError::Stopped);
            }
            Err(PassError::Imap(e)) if e.is_fatal() => {
                let msg = e.to_string();
                write(host, |st| {
                    st.initial_archive_retry(a.id, &msg)?;
                    for rest in pending.by_ref() {
                        st.initial_archive_retry(rest.id, &msg)?;
                    }
                    Ok(((), ChangeSet::default()))
                })?;
                report.retried += 1;
                return Err(e.into());
            }
            Err(PassError::Imap(e)) => {
                let o = refusal(e)?;
                write(host, |st| Ok(((), {
                    match &o {
                        Outcome::Revert(r) => st.initial_archive_failed(a.id, r)?,
                        Outcome::Retry(r) => st.initial_archive_retry(a.id, r)?,
                        Outcome::Done(_) => {}
                    }
                    ChangeSet::default()
                })))?;
                match o {
                    Outcome::Revert(_) => report.reverted += 1,
                    Outcome::Retry(_) => report.retried += 1,
                    Outcome::Done(_) => {}
                }
            }
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

/// Tests only: `NICEMAILER_TEST_CRASH_DURING_ARCHIVE` makes the core die
/// after the first batch of the initial archiving, as a crash would.
fn archive_crash_point() {
    if std::env::var_os("NICEMAILER_TEST_CRASH_DURING_ARCHIVE").is_some() {
        eprintln!("spool: NICEMAILER_TEST_CRASH_DURING_ARCHIVE: stopping after a batch");
        std::process::abort();
    }
}
