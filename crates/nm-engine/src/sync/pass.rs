//! One pass over the folders of an account (`modele de donnees.md`,
//! section 5; `nm-store`, `sync.rs`, "A pass, in three steps").
//!
//! 1. **List** the folders (`LIST`, with `LIST-STATUS` when the server has
//!    it, else one `STATUS` per role folder), and keep the database in
//!    line (new, renamed, missing folders).
//! 2. **Which folders changed**: the counters of `STATUS` against those of
//!    the database. A folder whose `UIDVALIDITY`, `UIDNEXT`, message count
//!    and `HIGHESTMODSEQ` are unchanged is not opened at all: a pass over
//!    twelve quiet folders costs one command.
//! 3. **Discovery** of each folder that changed, with the best the server
//!    offers:
//!    - QRESYNC: `EXAMINE … (QRESYNC (uidvalidity modseq))` gives the
//!      UIDs expunged and the flags changed since the last pass, in one
//!      command;
//!    - CONDSTORE alone: flags by `UID FETCH 1:* (FLAGS) (CHANGEDSINCE m)`,
//!      expunges by comparing `UID SEARCH ALL` with the database;
//!    - neither: expunges by `UID SEARCH ALL`; flags by `UID FETCH 1:*
//!      (FLAGS)`, about 40 bytes a message, done for the Inbox at every
//!      pass and for the other folders at each `poll_interval_secs` (open
//!      question 2 of the plan: to be measured on real servers).
//! 4. **Arrivals**: the headers of the new UIDs, in batches of 100, moves
//!    made elsewhere recognized against the expunges of step 3.
//! 5. **End** of each folder: flags, expunges, new state, one transaction.
//!
//! Every folder is opened with `EXAMINE`: read-only (see `mod.rs`).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::time::Instant;

use nm_api::Event;
use nm_proto::imap::{FetchItems, ImapError, ListEntry, MailboxName, MailboxStatus, Namespace, QresyncParams, SearchKey, Session, UidSet, Uids};
use nm_store::ingest::parse_headers;
use nm_store::insert::Inserter;
use nm_store::reception::Reception;
use nm_store::sync::{Arrival, FlagUpdate, FolderState, ListedFolder, ServerFlags, SyncFolder};
use nm_store::StoreError;

use super::{SyncHost, read, write};
use crate::folders::propose_roles;

/// Headers fetched per command, and inserted per transaction: a few
/// hundred kilobytes, and the store's lock held for a few milliseconds.
const HEADER_BATCH: usize = 100;

/// Why a pass stopped.
#[derive(Debug)]
pub(crate) enum PassError {
    /// The server or the connection. Fatal ones end the session.
    Imap(ImapError),
    Store(StoreError),
    /// The worker was asked to stop.
    Stopped,
}

impl From<ImapError> for PassError {
    fn from(e: ImapError) -> Self {
        PassError::Imap(e)
    }
}

impl From<StoreError> for PassError {
    fn from(e: StoreError) -> Self {
        PassError::Store(e)
    }
}

impl std::fmt::Display for PassError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PassError::Imap(e) => write!(f, "{e}"),
            PassError::Store(e) => write!(f, "database: {e}"),
            PassError::Stopped => write!(f, "stopped"),
        }
    }
}

/// How the server is followed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    Qresync,
    Condstore,
    None,
}

impl Mode {
    pub(crate) fn of(s: &Session) -> Mode {
        if s.qresync() {
            Mode::Qresync
        } else if s.condstore() {
            Mode::Condstore
        } else {
            Mode::None
        }
    }

    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Mode::Qresync => "qresync",
            Mode::Condstore => "condstore",
            Mode::None => "none",
        }
    }
}

/// What a pass needs that outlives it.
pub(crate) struct Ctx<'a> {
    pub host: &'a dyn SyncHost,
    pub account_id: i64,
    pub control: &'a super::Control,
    /// The address ids of the account, kept from one pass to the next.
    pub inserter: &'a mut Inserter,
    /// The personal namespace (for the role proposal).
    pub namespace: Option<Namespace>,
    /// Whether each folder keeps keywords, by path, as its last `SELECT`
    /// by the spool said (`spool.rs`). A folder that keeps none keeps its
    /// tags locally: the server's empty list must not erase them.
    pub keywords: &'a HashMap<String, bool>,
    /// The user's own addresses, lowercase (the account's and its
    /// identities): their mail is not screened.
    pub own: &'a [String],
    /// The `authserv_id` of `accounts.toml`, which wins over the detection.
    pub authserv_config: Option<&'a str>,
    /// When the detection of the `authserv-id` was last tried: at most once
    /// an hour while none is found (`authentification-expediteur.md`).
    pub detect_tried: &'a mut Option<Instant>,
    /// `read_only = true`: the screening runs dry.
    pub read_only: bool,
}

/// Server counters observed for the Inbox during a pass, used by
/// `account::wait` to notice mail that arrived between discovery and the
/// `EXAMINE INBOX` that starts IDLE.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct InboxSnapshot {
    pub uidvalidity: Option<u32>,
    pub uidnext: Option<u32>,
    pub highest_modseq: Option<u64>,
    pub exists: Option<u32>,
}

/// What a pass did.
#[derive(Debug, Default)]
pub(crate) struct PassReport {
    /// New rows (not counting moves).
    pub inserted: u64,
    pub moved: u64,
    pub deleted: u64,
    pub folders_synced: u64,
    /// New mails the screening moved out of the Inbox.
    pub screened: u64,
    /// Role folders the server no longer lists.
    pub missing: Vec<String>,
    /// Problems with one folder, which did not stop the pass.
    pub problems: Vec<String>,
    /// Server counters seen for the Inbox during this pass (`None` when the
    /// Inbox was skipped or failed, so IDLE does not spin).
    pub inbox_snapshot: Option<InboxSnapshot>,
}

/// What discovery found in one folder.
struct Work {
    folder: SyncFolder,
    uidvalidity: u32,
    uidnext: Option<u32>,
    modseq: Option<u64>,
    exists: u32,
    new_uids: Vec<u32>,
    flags: Vec<FlagUpdate>,
    /// Whether its new mail is announced (`MessageArrived`): not during the
    /// first synchronization of the folder.
    announce: bool,
}

/// One pass. `full`: also compare every flag on a server without
/// CONDSTORE (at each poll interval, and on `sync_now`).
pub(crate) async fn run(s: &mut Session, ctx: &mut Ctx<'_>, full: bool) -> Result<PassReport, PassError> {
    let mode = Mode::of(s);
    let mut report = PassReport::default();

    // 1. The folders.
    let listed: Vec<(ListEntry, Option<MailboxStatus>)> = if s.capabilities().has("LIST-STATUS") {
        s.list_with_status().await?
    } else {
        s.list().await?.into_iter().map(|e| (e, None)).collect()
    };
    let entries: Vec<ListEntry> = listed.iter().map(|(e, _)| e.clone()).collect();
    let roles = propose_roles(&entries, ctx.namespace.as_ref());
    let mut statuses: HashMap<String, MailboxStatus> = HashMap::new();
    let mut folders_listed = Vec::new();
    for ((e, st), role) in listed.into_iter().zip(roles) {
        if !e.selectable() {
            continue;
        }
        // A name whose modified UTF-7 does not come back the same once
        // decoded and encoded again cannot be opened by its stored path:
        // skipped (rare: a server writing non-canonical names).
        if MailboxName::new(&e.name.name).raw != e.name.raw {
            report.problems.push(format!("folder {:?}: name not in canonical modified UTF-7, skipped", e.name.name));
            continue;
        }
        if let Some(st) = st {
            statuses.insert(e.name.name.clone(), st);
        }
        folders_listed.push(ListedFolder {
            uidvalidity: statuses.get(&e.name.name).and_then(|s| s.uid_validity),
            path: e.name.name,
            delimiter: e.delimiter.map(String::from),
            proposed_role: role.map(|(r, _)| r),
        });
    }
    let account_id = ctx.account_id;
    let (mut folders, change) = write(ctx.host, |st| {
        let (f, c, changes) = st.sync_folder_list(account_id, &folders_listed)?;
        Ok(((f, c), changes))
    })?;
    // Counted once the store's write lock is released: step 2 compares
    // these counts with the server's (`Store::fill_message_counts`).
    read(ctx.host, |st| st.fill_message_counts(&mut folders))?;
    report.missing = change.missing;
    // Without LIST-STATUS: one STATUS per folder to synchronize.
    for f in &folders {
        if !statuses.contains_key(&f.path) {
            match s.status(&MailboxName::new(&f.path)).await {
                Ok(st) => {
                    statuses.insert(f.path.clone(), st);
                }
                Err(e) if e.is_fatal() => return Err(e.into()),
                Err(e) => report.problems.push(format!("{}: {e}", f.path)),
            }
        }
    }

    // 2. Which changed. The folder selected on this session (the Inbox,
    // watched by IDLE) is always opened: a server may answer the STATUS of
    // the mailbox a session has selected with what that session already
    // knows, not with its current state (Dovecot does: measured).
    let selected = s.selected().map(|(m, _)| m.name.clone());
    // The initial import archives old Inbox mail on the server first: the
    // Inbox waits, so that each mail is fetched once, in its final folder
    // (`import-initial.md`, section 6).
    let archiving = read(ctx.host, |st| st.pending_initial_archive(account_id))?;
    // Seed the Inbox snapshot from STATUS if the Inbox was not skipped for
    // initial archiving; discovery below overwrites it with the fresher
    // EXAMINE counters when the Inbox is opened.
    if !archiving
        && let Some(inbox) = folders.iter().find(|f| f.role == "inbox")
        && let Some(st) = statuses.get(&inbox.path)
    {
        report.inbox_snapshot = Some(InboxSnapshot {
            uidvalidity: st.uid_validity,
            uidnext: st.uid_next,
            highest_modseq: st.highest_modseq,
            exists: st.messages,
        });
    }
    let changed: Vec<SyncFolder> = folders
        .into_iter()
        .filter(|f| {
            // A folder that returned `[NOMODSEQ]` on a CONDSTORE/QRESYNC server
            // has `synced == true` and `highestmodseq == None`: compare its
            // flags on full passes (and every Inbox pass), just like `Mode::None`.
            let folder_no_modseq = mode != Mode::None && f.synced && f.highestmodseq.is_none();
            let flags_compare = (mode == Mode::None || folder_no_modseq) && (full || f.role == "inbox");
            if archiving && f.role == "inbox" {
                return false;
            }
            if selected.as_deref().is_some_and(|sel| sel == f.path || (sel.eq_ignore_ascii_case("INBOX") && f.path.eq_ignore_ascii_case("INBOX"))) {
                return true;
            }
            match statuses.get(&f.path) {
                None => true,
                Some(st) => {
                    flags_compare
                        || f.uidnext.is_none()
                        || st.uid_validity != f.uidvalidity
                        || st.uid_next != f.uidnext
                        || st.messages != Some(f.messages)
                        || (mode != Mode::None && st.highest_modseq.is_some() && st.highest_modseq != f.highestmodseq)
                }
            }
        })
        .collect();

    // 3. Discovery.
    let mut works: Vec<Work> = Vec::new();
    let mut deletions: BTreeMap<i64, BTreeSet<u32>> = BTreeMap::new();
    let mut any_folder_failed = false;
    for f in changed {
        if ctx.control.stopped() {
            return Err(PassError::Stopped);
        }
        let is_inbox = f.role == "inbox";
        match discover(s, ctx, mode, f, full, &mut report).await {
            Ok(Some((work, gone))) => {
                if is_inbox {
                    report.inbox_snapshot = Some(InboxSnapshot {
                        uidvalidity: Some(work.uidvalidity),
                        uidnext: work.uidnext,
                        highest_modseq: work.modseq,
                        exists: Some(work.exists),
                    });
                }
                deletions.insert(work.folder.id, gone);
                works.push(work);
            }
            Ok(None) => {
                any_folder_failed = true;
                if is_inbox {
                    report.inbox_snapshot = None;
                }
            }
            Err(PassError::Imap(e)) if !e.is_fatal() => {
                any_folder_failed = true;
                if is_inbox {
                    report.inbox_snapshot = None;
                }
                report.problems.push(e.to_string());
            }
            Err(e) => return Err(e),
        }
    }

    // The account's `authserv-id`: the file's, else the one detected.
    let mut authserv: Option<String> = match ctx.authserv_config {
        Some(id) => Some(id.to_string()),
        None => read(ctx.host, |st| st.account_authserv_id(account_id))?,
    };

    // 4. Arrivals.
    let mut failed_arrivals: BTreeSet<i64> = BTreeSet::new();
    for w in &works {
        if w.new_uids.is_empty() {
            continue;
        }
        let name = MailboxName::new(&w.folder.path);
        if let Err(e) = s.examine(&name, None).await {
            if e.is_fatal() {
                return Err(e.into());
            }
            report.problems.push(format!("{}: {e}", w.folder.path));
            failed_arrivals.insert(w.folder.id);
            any_folder_failed = true;
            if w.folder.role == "inbox" {
                report.inbox_snapshot = None;
            }
            continue;
        }
        if w.folder.role == "inbox"
            && authserv.is_none()
            && ctx.detect_tried.is_none_or(|t| t.elapsed() >= std::time::Duration::from_secs(3600))
        {
            *ctx.detect_tried = Some(Instant::now());
            if let Some(id) = detect_authserv(s, ctx.host, w).await? {
                write(ctx.host, |st| Ok(((), {
                    st.set_account_authserv_id(account_id, &id)?;
                    nm_store::ChangeSet::default()
                })))?;
                report.problems.push(format!("authserv-id detected: {id}"));
                authserv = Some(id);
            }
        }
        // Addresses met by a first synchronization were in the mailbox
        // before NiceMailer (`import-initial.md`, section 7).
        ctx.inserter.set_imported_from(if w.announce { None } else { Some("imap_initial") });
        let rc = Reception {
            role: &w.folder.role,
            announce: w.announce,
            keywords_local: ctx.keywords.get(&w.folder.path) == Some(&false),
            authserv_id: authserv.as_deref(),
            own: ctx.own,
            screen_from_uid: if w.folder.role == "inbox" { w.folder.screening_start } else { None },
            dry_run: ctx.read_only,
        };
        let items = FetchItems { flags: true, internal_date: true, size: true, modseq: mode != Mode::None, header: true, ..FetchItems::default() };
        let total = w.new_uids.len() as u64;
        let mut done = 0u64;
        let mut last_progress = Instant::now();
        // Said at once, before the first batch: the app shows the import
        // from its start (`docs/sync.md`, "Progress"), and the first batch
        // of a slow server may take seconds.
        if total > 0 {
            ctx.host.transient(Event::SyncProgress { account_id, folder_id: Some(w.folder.id), stage: "headers".into(), done, total });
        }
        let mut folder_ok = true;
        for chunk in w.new_uids.chunks(HEADER_BATCH) {
            if ctx.control.stopped() {
                return Err(PassError::Stopped);
            }
            let fetched = match s.uid_fetch(&Uids::Set(UidSet::from_uids(chunk.iter().copied())), &items).await {
                Ok(f) => f,
                Err(e) if e.is_fatal() => return Err(e.into()),
                Err(e) => {
                    report.problems.push(format!("{}: {e}", w.folder.path));
                    failed_arrivals.insert(w.folder.id);
                    any_folder_failed = true;
                    if w.folder.role == "inbox" {
                        report.inbox_snapshot = None;
                    }
                    folder_ok = false;
                    break;
                }
            };
            // Parsed before taking the store's lock.
            let mut batch: Vec<Arrival> = fetched
                .into_iter()
                .filter_map(|f| {
                    let uid = f.uid?;
                    Some(Arrival {
                        uid,
                        flags: ServerFlags::parse(f.flags.as_deref().unwrap_or(&[])),
                        // A server without INTERNALDATE: the Date header, else 0.
                        date_received: f.internal_date.unwrap_or(0),
                        size: f.size.map(u64::from),
                        modseq: f.modseq,
                        headers: parse_headers(f.header.as_deref().unwrap_or(b"")),
                    })
                })
                .collect();
            for a in &mut batch {
                if a.date_received == 0 {
                    a.date_received = a.headers.date_sent.unwrap_or(0);
                }
            }
            batch.sort_by_key(|a| a.uid);
            let folder_id = w.folder.id;
            let inserter = &mut *ctx.inserter;
            let deletions = &mut deletions;
            let got = write(ctx.host, |st| st.insert_arrivals(inserter, account_id, folder_id, &batch, deletions, &rc))?;
            report.screened += got.screened as u64;
            report.inserted += got.inserted as u64;
            report.moved += got.moved as u64;
            done += chunk.len() as u64;
            if last_progress.elapsed().as_millis() >= 250 || done == total {
                last_progress = Instant::now();
                ctx.host.transient(Event::SyncProgress { account_id, folder_id: Some(folder_id), stage: "headers".into(), done, total });
            }
        }
        let _ = folder_ok;
    }

    // 5. End of each folder.
    for w in works {
        // Never advance uidnext/modseq for a folder whose arrivals failed in
        // step 4: on QRESYNC servers that would skip its messages permanently.
        if failed_arrivals.contains(&w.folder.id) {
            continue;
        }
        let gone = deletions.remove(&w.folder.id).unwrap_or_default();
        // If another folder failed discovery or arrivals in this pass, a
        // message moved into that folder has not been matched out of `gone`
        // yet: defer finalizing folders that still have pending deletions so
        // cross-folder moves are never turned into deletions.
        if any_folder_failed && !gone.is_empty() {
            continue;
        }
        let state = FolderState { uidvalidity: w.uidvalidity, uidnext: w.uidnext, highestmodseq: w.modseq };
        let folder_id = w.folder.id;
        let keywords_local = ctx.keywords.get(&w.folder.path) == Some(&false);
        let n = write(ctx.host, |st| st.finish_folder_counted(folder_id, &w.flags, &gone, state, keywords_local).map(|(c, n)| (n, c)))?;
        report.deleted += n as u64;
        report.folders_synced += 1;
    }
    // What the server said on its own during the pass is in the database
    // now, or will be at the next pass: dropped, not kept in memory.
    s.take_unsolicited();
    Ok(report)
}

/// Step 3 for one folder: what vanished (returned apart, to fill the
/// deletions of the pass), which flags changed, which UIDs are new.
/// `None` if the folder could not be opened.
async fn discover(
    s: &mut Session,
    ctx: &mut Ctx<'_>,
    mode: Mode,
    mut f: SyncFolder,
    full: bool,
    report: &mut PassReport,
) -> Result<Option<(Work, BTreeSet<u32>)>, PassError> {
    let name = MailboxName::new(&f.path);
    let qresync = match (mode, f.uidvalidity, f.highestmodseq) {
        (Mode::Qresync, Some(uv), Some(m)) => Some(QresyncParams { uid_validity: uv, modseq: m, known_uids: None }),
        _ => None,
    };
    let sel = match s.examine(&name, qresync.as_ref()).await {
        Ok(sel) => sel,
        Err(e) if e.is_fatal() => return Err(e.into()),
        Err(e) => {
            report.problems.push(format!("{}: {e}", f.path));
            return Ok(None);
        }
    };
    let Some(uv) = sel.uid_validity else {
        report.problems.push(format!("{}: the server gives no UIDVALIDITY, folder skipped", f.path));
        return Ok(None);
    };
    let host = ctx.host;
    let mut announce = f.synced;
    let mut reset = false;
    if f.uidvalidity.is_some_and(|old| old != uv) {
        // The UIDs of the folder name other messages now: start again.
        let folder_id = f.id;
        let n = write(host, |st| st.purge_folder(folder_id, uv))?;
        report.problems.push(format!("{}: UIDVALIDITY changed, its {n} messages dropped, the folder is fetched again", f.path));
        f.uidnext = None;
        f.highestmodseq = None;
        f.screening_start = None;
        f.messages = 0;
        announce = false;
        reset = true;
    }
    let folder_id = f.id;
    // The Inbox's screening boundary, the first time (provisional until the
    // account creation of phase 7): what is there now was there before
    // NiceMailer, and is not screened; what comes next is.
    let boundary = if f.role == "inbox" && f.screening_start.is_none() { sel.uid_next } else { None };
    write(host, |st| Ok(((), {
        st.start_folder(folder_id, uv)?;
        if let Some(b) = boundary {
            st.set_screening_start(folder_id, b)?;
        }
        nm_store::ChangeSet::default()
    })))?;
    if boundary.is_some() {
        f.screening_start = boundary;
    }
    let modseq = if mode != Mode::None && !sel.no_modseq { sel.highest_modseq } else { None };
    let flags_compare = (mode == Mode::None || sel.no_modseq) && (full || f.role == "inbox");

    let mut gone = BTreeSet::new();
    let mut flags = Vec::new();
    let new_uids: Vec<u32> = if qresync.is_some() && !reset && mode == Mode::Qresync && !sel.no_modseq {
        if !sel.vanished.is_empty() {
            // A server may answer VANISHED (EARLIER) with a huge range such as
            // `1:UIDNEXT`. Expanding it blindly would allocate gigabytes; when
            // it exceeds 1024 UIDs, intersect with the UIDs we actually hold.
            if sel.vanished.len() <= 1024 {
                gone.extend(sel.vanished.iter());
            } else {
                for uid in read(host, |st| st.known_uids(folder_id))? {
                    if sel.vanished.contains(uid) {
                        gone.insert(uid);
                    }
                }
            }
        }
        flags.extend(sel.changed.iter().filter_map(|c| {
            Some(FlagUpdate { uid: c.uid?, flags: ServerFlags::parse(c.flags.as_deref()?), modseq: c.modseq })
        }));
        let from = f.uidnext.unwrap_or(1);
        if sel.uid_next.is_some_and(|n| n <= from) || sel.exists == 0 {
            Vec::new()
        } else {
            let found = s.uid_search(&SearchKey::Uid(UidSet::from_ranges([(from, u32::MAX)]))).await?;
            let mut v: Vec<u32> = found.into_iter().filter(|u| *u >= from).collect();
            v.sort_unstable();
            v
        }
    } else if flags_compare && !reset {
        // Compare UIDs and flags with what the database has.
        let known = read(host, |st| st.known_messages(folder_id))?;
        let known: BTreeMap<u32, ServerFlags> = known.into_iter().map(|k| (k.uid, k.flags)).collect();
        let mut server: BTreeSet<u32> = BTreeSet::new();
        if sel.exists > 0 {
            // UIDs and flags in one command.
            let items = FetchItems { flags: true, ..FetchItems::default() };
            for m in s.uid_fetch(&Uids::From(1), &items).await? {
                let Some(uid) = m.uid else { continue };
                server.insert(uid);
                let sf = ServerFlags::parse(m.flags.as_deref().unwrap_or(&[]));
                if known.get(&uid).is_some_and(|k| *k != sf) {
                    flags.push(FlagUpdate { uid, flags: sf, modseq: None });
                }
            }
        }
        gone.extend(known.keys().filter(|u| !server.contains(u)));
        server.iter().filter(|u| !known.contains_key(u)).copied().collect()
    } else {
        // No full flag comparison needed (CONDSTORE or non-full non-Inbox pass
        // or fresh folder): read only UIDs, skipping the `message_keyword` join.
        let known: BTreeSet<u32> = read(host, |st| st.known_uids(folder_id))?.into_iter().collect();
        let mut server: BTreeSet<u32> = BTreeSet::new();
        if sel.exists > 0 {
            server.extend(s.uid_search(&SearchKey::All).await?);
            if mode == Mode::Condstore
                && !reset
                && let (Some(old), false) = (f.highestmodseq, sel.no_modseq)
            {
                let items = FetchItems { flags: true, modseq: true, changed_since: Some(old), ..FetchItems::default() };
                for m in s.uid_fetch(&Uids::From(1), &items).await? {
                    let Some(uid) = m.uid else { continue };
                    if let Some(fl) = &m.flags {
                        flags.push(FlagUpdate { uid, flags: ServerFlags::parse(fl), modseq: m.modseq });
                    }
                }
            }
        }
        gone.extend(known.iter().filter(|u| !server.contains(u)).copied());
        server.iter().filter(|u| !known.contains(u)).copied().collect()
    };
    // The UIDs a move of the spool takes away, not sent yet: the server
    // still has them here, the database already has the message in its
    // new folder. Not new mail.
    let leaving = read(host, |st| st.pending_source_uids(folder_id))?;
    let new_uids: Vec<u32> = new_uids.into_iter().filter(|u| !leaving.contains(u)).collect();
    let uidnext = sel.uid_next.or_else(|| new_uids.last().map(|u| u + 1)).or(f.uidnext);
    Ok(Some((Work { folder: f, uidvalidity: uv, uidnext, modseq, exists: sel.exists, new_uids, flags, announce }, gone)))
}

/// Detects the account's `authserv-id` from the first `Authentication-Results`
/// of the 50 most recent mails of the Inbox (the highest UIDs), the Inbox
/// being selected (`authentification-expediteur.md`, "Détection").
async fn detect_authserv(s: &mut Session, host: &dyn SyncHost, w: &Work) -> Result<Option<String>, PassError> {
    let folder_id = w.folder.id;
    let mut uids: BTreeSet<u32> = w.new_uids.iter().rev().take(50).copied().collect();
    if uids.len() < 50 {
        uids.extend(read(host, |st| st.top_uids(folder_id, 50))?);
    }
    let uids: Vec<u32> = uids.into_iter().rev().take(50).collect();
    if uids.is_empty() {
        return Ok(None);
    }
    let items = FetchItems { header: true, ..FetchItems::default() };
    let fetched = s.uid_fetch(&Uids::Set(UidSet::from_uids(uids.iter().copied())), &items).await?;
    let firsts: Vec<Option<String>> = fetched
        .iter()
        .map(|f| nm_store::auth::first_authserv_id(&parse_headers(f.header.as_deref().unwrap_or(b"")).auth_results))
        .collect();
    Ok(nm_store::auth::detect_authserv_id(&firsts))
}
