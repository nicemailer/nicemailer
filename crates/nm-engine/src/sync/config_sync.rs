//! The configuration sync between Macs, on the server side
//! (`synchronisation-configuration.md`, section 7): the folder
//! `nicemailer-sync` is read, the local changes are written to it as
//! updates, and the updates are compacted into a stock.
//!
//! # Where it runs
//!
//! On the **work connection** of the account (`account.rs`), between two
//! passes: a read is one `STATUS` when nothing changed, and an update is a
//! single small `APPEND`. The worker wakes for it at the earliest of
//! [`ConfigSync::until_due`]: the next read (`config_sync.poll_interval_secs`),
//! the send of the outbox, a compaction. Such a wake runs no pass of the
//! mail.
//!
//! # What lives where
//!
//! - The format, the merge and the checks: `nm-sync`, no network, no
//!   database.
//! - The outbox, the application of received entries, the authors and the
//!   state of the reads: `nm-store` (`config_sync.rs`).
//! - Here: the IMAP commands and their order, so that a connection cut at
//!   any point loses nothing (each step is safe to repeat, section 5).
//!
//! # The send
//!
//! The spec put the send in the spool, as an action `push_config`. The
//! outbox already is a persistent queue, one per account, that holds every
//! change until it is sent: a spool action on top would be a second queue
//! to keep in step with the first. The send runs from the outbox alone,
//! with the same guarantees: an entry leaves the outbox only once its
//! update is on the server and its date checked.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use nm_api::Event;
use nm_core::FolderRole;
use nm_proto::imap::{BodyRange, FetchItems, ImapError, MailboxName, MailboxStatus, Namespace, Session, StoreOp, UidSet, Uids};
use nm_store::ChangeSet;
use nm_store::config_sync::{OutboxRow, SyncState};
use nm_sync::check::{self, Reason};
use nm_sync::document::section;
use nm_sync::merge::merge;
use nm_sync::message::{self, Unreadable};
use nm_sync::split::split;
use nm_sync::{Document, Kind, Subject};
use serde_json::{Value, json};

use super::pass::PassError;
use super::{SyncHost, clock, read, unix_now, write};
use crate::config::ConfigSyncSettings;

/// The name of the folder, at the top of the personal namespace (section 4,
/// "Le dossier").
pub(crate) const FOLDER: &str = "nicemailer-sync";

// A message of the folder fits in one response of the IMAP client
// (`ConfigSync::fetch`): checked when the code is compiled.
const _: () = assert!(message::MAX_MESSAGE_BYTES < nm_proto::imap::MAX_RESPONSE as usize);

/// The longest the send at the stop of the core may take: the core does
/// not wait longer to stop for a slow server (plan, question 3).
pub(crate) const FLUSH_MAX: Duration = Duration::from_secs(5);

/// The random wait before a compaction: two Macs that read the same folder
/// at the same time rarely compact together (section 7, "Compaction").
const COMPACT_JITTER_SECS: u64 = 60;

/// Initial and maximum retry backoff after `clock_ahead`, an append whose
/// message vanished before check, or a non-fatal server error. Prevents
/// tight 1-second spin loops against the IMAP server.
const RETRY_BASE: Duration = Duration::from_secs(30);
const RETRY_MAX: Duration = Duration::from_secs(300);

/// The date written in a subject: now, by this Mac's clock. Tests only:
/// `NICEMAILER_TEST_CLOCK_AHEAD=<seconds>` puts it that far ahead, as a Mac
/// whose clock is wrong would (section 5, "Mac en avance").
fn created_now() -> i64 {
    let ahead = std::env::var("NICEMAILER_TEST_CLOCK_AHEAD").ok().and_then(|v| v.parse::<i64>().ok()).unwrap_or(0);
    unix_now() + ahead
}

/// The random wait before a compaction. Tests only:
/// `NICEMAILER_TEST_COMPACT_AT_ONCE` makes it zero.
fn compaction_wait() -> Duration {
    if std::env::var_os("NICEMAILER_TEST_COMPACT_AT_ONCE").is_some() {
        return Duration::ZERO;
    }
    Duration::from_secs(rand::random_range(0..=COMPACT_JITTER_SECS))
}

/// The problems recorded in `config_sync_state.problem`, shown by the app.
pub(crate) mod problem {
    /// The folder is gone from the server: stopped for this account.
    pub const FOLDER_GONE: &str = "folder_gone";
    /// The server's clock is behind this Mac's: updates are refused.
    pub const CLOCK_AHEAD: &str = "clock_ahead";
    /// A message of a newer format: no compaction until an update.
    pub const FORMAT_NEWER: &str = "format_newer";
    /// The stock would pass its size limit: no compaction.
    pub const STOCK_TOO_BIG: &str = "stock_too_big";
}

/// One message of the folder, from its header alone.
struct Listed {
    uid: u32,
    /// `None` if the server omitted `INTERNALDATE` (or sent an unsolicited
    /// flag-only `FETCH`): such a message is never treated as date `0` or
    /// deleted as future-dated by compaction.
    internal_date: Option<i64>,
    size: u32,
    /// Ours and readable, or why not.
    header: Result<(Subject, u32), Unreadable>,
}

/// What a listing of the folder learnt, kept in `config_sync_state.status`
/// with the `STATUS`: a read whose `STATUS` did not change still knows
/// whether a compaction is due.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
struct Seen {
    updates: u64,
    oldest_update: Option<i64>,
    newer_format: bool,
}

/// The sync of one account, held by its work connection.
pub(crate) struct ConfigSync {
    key: String,
    account_id: i64,
    author: String,
    settings: ConfigSyncSettings,
    /// On the continuous clock (`clock::now`): when the folder was last
    /// read; `None`: never by this worker.
    last_read: Option<Duration>,
    /// When a compaction is due, after its random wait.
    compact_at: Option<Duration>,
    /// Earliest moment to retry after `clock_ahead`, missing `APPEND`
    /// check, or a non-fatal error; avoids 1-second spin loops.
    retry_at: Option<Duration>,
    retry_delay: Duration,
    /// UIDs whose header looked valid but whose body was unreadable, so
    /// an aged unreadable update does not trigger compaction forever.
    unreadable_uids: BTreeSet<u32>,
    /// The folder was given the role `config` by this worker.
    marked: bool,
    /// Stopped until the account's settings change: folder gone.
    stopped: bool,
}

impl ConfigSync {
    /// The sync of the account, if its settings turn it on. Off, a sync
    /// left from before is turned off in the database (section 7,
    /// "Désactivation"): its outbox and pending entries go.
    pub(crate) fn start(host: &dyn SyncHost, key: &str, account_id: i64, cfg: &crate::config::AccountConfig, settings: &ConfigSyncSettings) -> Option<ConfigSync> {
        let author = cfg.config_sync_author.clone().filter(|_| cfg.config_sync && !cfg.read_only);
        let Some(author) = author else {
            if cfg.config_sync && cfg.read_only {
                eprintln!("config sync {key}: the account is read-only, its settings are not shared");
            }
            let on = read(host, |st| st.config_sync_state(account_id)).ok().flatten().is_some();
            if on {
                let r = write(host, |st| Ok((st.config_sync_disable(account_id)?, ChangeSet { accounts: [account_id].into(), ..ChangeSet::default() })));
                if let Err(e) = r {
                    eprintln!("config sync {key}: cannot turn it off: {e}");
                }
            }
            return None;
        };
        Some(ConfigSync {
            key: key.to_string(),
            account_id,
            author,
            settings: settings.clone(),
            last_read: None,
            compact_at: None,
            retry_at: None,
            retry_delay: RETRY_BASE,
            unreadable_uids: BTreeSet::new(),
            marked: false,
            stopped: false,
        })
    }

    /// Schedules a backoff before retrying after a non-fatal error or
    /// `clock_ahead`.
    pub(crate) fn note_error(&mut self) {
        self.retry_at = Some(clock::now() + self.retry_delay);
        self.retry_delay = (self.retry_delay * 2).min(RETRY_MAX);
    }

    fn clear_retry(&mut self) {
        self.retry_at = None;
        self.retry_delay = RETRY_BASE;
    }

    /// How long until the next thing to do: a read, the send of the
    /// outbox, a compaction. Zero when one is due.
    pub(crate) fn until_due(&self, host: &dyn SyncHost) -> Duration {
        if self.stopped {
            return Duration::MAX;
        }
        let now = clock::now();
        if let Some(retry) = self.retry_at
            && now < retry
        {
            return retry.saturating_sub(now);
        }
        let poll = Duration::from_secs(self.settings.poll_interval_secs);
        let mut until = self.last_read.map_or(Duration::ZERO, |t| (t + poll).saturating_sub(now));
        if let Some(at) = self.compact_at {
            until = until.min(at.saturating_sub(now));
        }
        if let Some(due) = self.push_due(host) {
            until = until.min(Duration::from_secs(due.saturating_sub(unix_now()).max(0) as u64));
        }
        until
    }

    /// When the outbox is to be sent, in Unix seconds: `push_delay_secs`
    /// after the last change, at the latest `push_max_delay_secs` after
    /// the first (section 7, "Écriture des updates"). `None`: empty.
    fn push_due(&self, host: &dyn SyncHost) -> Option<i64> {
        let o = read(host, |st| st.config_sync_outbox_status(self.account_id)).ok()?;
        if o.count == 0 {
            return None;
        }
        // The dates of the outbox are those of the changes, by this Mac's
        // clock, and may be ahead of it by a second per change in a burst
        // (`max(now, previous + 1)`): never later than the max delay.
        let quiet = o.last.unwrap_or(0).saturating_add(self.settings.push_delay_secs as i64);
        let latest = o.first.unwrap_or(0).saturating_add(self.settings.push_max_delay_secs as i64);
        Some(quiet.min(latest).min(unix_now() + self.settings.push_max_delay_secs as i64))
    }

    /// Does what is due. `force`: `sync_now`, everything now (a read
    /// whatever the `STATUS`, the outbox whatever its timers). `after_pass`:
    /// the mail was just synchronized, the entries waiting for a
    /// conversation or a folder are tried again.
    pub(crate) async fn tick(&mut self, s: &mut Session, host: &dyn SyncHost, namespace: Option<&Namespace>, force: bool, after_pass: bool) -> Result<(), PassError> {
        if self.stopped {
            return Ok(());
        }
        if after_pass {
            self.apply_pending(host)?;
        }
        let now = clock::now();
        if !force
            && let Some(retry) = self.retry_at
            && now < retry
        {
            return Ok(());
        }
        let poll = Duration::from_secs(self.settings.poll_interval_secs);
        let read_due = force || self.last_read.is_none_or(|t| now >= t + poll);
        let push_due = self.push_due(host).is_some_and(|due| force || due <= unix_now());
        let compact_due = self.compact_at.is_some_and(|t| now >= t);
        if !(read_due || push_due || compact_due) {
            return Ok(());
        }
        // Clear any elapsed retry window before this attempt; a new failure or
        // `clock_ahead` sets it again below.
        self.retry_at = None;
        // Activation (section 7): the state row, and the user's past
        // choices in the outbox, for the first stock.
        let state = match read(host, |st| st.config_sync_state(self.account_id))? {
            Some(st) => st,
            None => {
                write(host, |st| Ok((st.config_sync_enable(self.account_id)?, ChangeSet::default())))?;
                read(host, |st| st.config_sync_state(self.account_id))?.unwrap_or_default()
            }
        };
        let path = self.folder_path(host, namespace)?;
        let first = state.uidvalidity.is_none();
        let Some(status) = self.status_or_create(s, host, &path, first).await? else { return Ok(()) };
        if !self.marked {
            // Its role hides it from the folder lists: announced.
            let delimiter = namespace.and_then(|n| n.delimiter).map(String::from);
            write(host, |st| Ok(((), st.config_sync_folder(self.account_id, &path, delimiter.as_deref())?)))?;
            self.marked = true;
        }
        let mut seen = None;
        if read_due || first {
            seen = Some(self.read(s, host, &path, &state, &status, force).await?);
            self.last_read = Some(clock::now());
        }
        if first {
            // The first write of a mailbox is a stock, whatever the number
            // of local entries (section 7, "Activation").
            self.compact(s, host, &path, true).await?;
            return Ok(());
        }
        if let Some(seen) = seen {
            self.plan_compaction(seen);
        }
        if push_due {
            self.push(s, host, &path).await?;
        }
        if self.compact_at.is_some_and(|t| clock::now() >= t) {
            self.compact_at = None;
            self.compact(s, host, &path, false).await?;
        }
        if self.retry_at.is_none() {
            self.retry_delay = RETRY_BASE;
        }
        Ok(())
    }

    /// The send at the stop of the core: what waits in the outbox goes
    /// now, within [`FLUSH_MAX`], so that a change made just before
    /// quitting reaches the other Macs without waiting for the next start.
    ///
    /// Returns `true` if `s` is still synchronized and safe for `LOGOUT`, or
    /// `false` if [`FLUSH_MAX`] cancelled an in-flight IMAP command (the
    /// caller then drops `s` instead of blocking up to 90 s in `logout`).
    ///
    /// Rust note: `tokio::time::timeout` drops the inner future when the
    /// deadline passes, cancelling any in-flight `await` cleanly.
    pub(crate) async fn flush(&mut self, s: &mut Session, host: &dyn SyncHost, namespace: Option<&Namespace>) -> bool {
        if self.stopped || self.push_due(host).is_none() {
            return true;
        }
        let r = tokio::time::timeout(FLUSH_MAX, async {
            let path = self.folder_path(host, namespace)?;
            if read(host, |st| st.config_sync_state(self.account_id))?.and_then(|st| st.uidvalidity).is_none() {
                // Never read: the activation, not a flush, writes first.
                return Ok(());
            }
            self.push(s, host, &path).await
        })
        .await;
        match r {
            Ok(Ok(())) => true,
            Ok(Err(e)) => {
                eprintln!("config sync {}: send at stop: {e}", self.key);
                true
            }
            Err(_) => {
                eprintln!("config sync {}: send at stop: no answer within {} s, sent at the next start", self.key, FLUSH_MAX.as_secs());
                false
            }
        }
    }

    fn apply_pending(&self, host: &dyn SyncHost) -> Result<(), PassError> {
        let applied = write(host, |st| {
            let mut a = st.apply_config_sync_pending(self.account_id)?;
            let changes = std::mem::take(&mut a.changes);
            Ok((a, changes))
        })?;
        if applied.applied > 0 {
            eprintln!("config sync {}: {} waiting entries applied", self.key, applied.applied);
        }
        Ok(())
    }

    /// The folder's path: the one with the role `config`, or
    /// `nicemailer-sync` under the prefix of the personal namespace.
    fn folder_path(&self, host: &dyn SyncHost, namespace: Option<&Namespace>) -> Result<String, PassError> {
        if let Some(p) = read(host, |st| st.config_sync_folder_path(self.account_id))? {
            return Ok(p);
        }
        Ok(format!("{}{FOLDER}", namespace.map(|n| n.prefix.as_str()).unwrap_or("")))
    }

    /// `STATUS` of the folder. A folder missing is created at the
    /// activation only (`first`); later, it means someone deleted it to
    /// stop the sync on every Mac: this worker stops, without creating it
    /// again (section 7, "Désactivation").
    async fn status_or_create(&mut self, s: &mut Session, host: &dyn SyncHost, path: &str, first: bool) -> Result<Option<MailboxStatus>, PassError> {
        let name = MailboxName::new(path);
        match s.status(&name).await {
            Ok(st) => {
                let current = read(host, |st| st.config_sync_state(self.account_id))?.and_then(|st| st.problem);
                if current.as_deref() == Some(problem::FOLDER_GONE) {
                    self.set_problem(host, None)?;
                }
                Ok(Some(st))
            }
            Err(e) if e.is_fatal() => Err(e.into()),
            Err(ImapError::No { .. }) if first => {
                match s.create(&name).await {
                    Ok(()) => eprintln!("config sync {}: folder {path} created", self.key),
                    Err(e) if e.is_fatal() => return Err(e.into()),
                    // Created by another Mac in the meantime: fine.
                    Err(ImapError::No { .. }) => {}
                    Err(e) => return Err(e.into()),
                }
                Ok(Some(s.status(&name).await?))
            }
            Err(e @ ImapError::No { .. }) => {
                // Distinguish a genuinely deleted folder from a transient server
                // `NO` (`[UNAVAILABLE]`, `[INUSE]`, `[LIMIT]`, …): confirm via
                // `LIST` unless the server already reported `[NONEXISTENT]`.
                let nonexistent = matches!(&e, ImapError::No { code: Some(c), .. } if c.eq_ignore_ascii_case("NONEXISTENT"));
                let gone = if nonexistent {
                    true
                } else {
                    match s.list().await {
                        Ok(found) => !found.iter().any(|f| f.name.name == path),
                        Err(le) if le.is_fatal() => return Err(le.into()),
                        Err(_) => false,
                    }
                };
                if gone {
                    eprintln!("config sync {}: folder {path} gone from the server: the sync of this account stops", self.key);
                    self.set_problem(host, Some(problem::FOLDER_GONE))?;
                    self.stopped = true;
                    return Ok(None);
                }
                Err(e.into())
            }
            Err(e) => Err(e.into()),
        }
    }

    fn set_problem(&self, host: &dyn SyncHost, p: Option<&str>) -> Result<(), PassError> {
        let account = self.account_id;
        let changed = write(host, |st| Ok((st.config_sync_set_problem(account, p)?, ChangeSet::default())))?;
        if changed {
            host.event(Event::ConfigSyncChanged { account_id: account });
        }
        Ok(())
    }

    /// Records UIDs we just wrote into `config_sync_state.applied`, so the
    /// next poll does not re-download our own stock or updates.
    fn mark_applied(&self, host: &dyn SyncHost, uids: &[u32]) -> Result<(), PassError> {
        if uids.is_empty() {
            return Ok(());
        }
        let account = self.account_id;
        let Some(state) = read(host, |st| st.config_sync_state(account))? else { return Ok(()) };
        let Some(uidvalidity) = state.uidvalidity else { return Ok(()) };
        let mut applied = state.applied;
        applied.extend_from_slice(uids);
        let status = state.status.unwrap_or_else(|| json!({}));
        write(host, |st| Ok((st.config_sync_save_read(account, uidvalidity, &applied, &status)?, ChangeSet::default())))?;
        Ok(())
    }

    /// The headers of every message of the selected folder.
    async fn list(s: &mut Session, messages: u32) -> Result<Vec<Listed>, ImapError> {
        if messages == 0 {
            // `UID FETCH 1:*` on an empty folder is an error on some
            // servers.
            return Ok(Vec::new());
        }
        let items = FetchItems { internal_date: true, size: true, header: true, ..FetchItems::default() };
        let got = s.uid_fetch(&Uids::From(1), &items).await?;
        Ok(got
            .into_iter()
            .filter_map(|f| {
                // Skip unsolicited flag-only `FETCH` responses that carry
                // neither header nor size.
                if f.header.is_none() && f.internal_date.is_none() && f.size.is_none() {
                    return None;
                }
                Some(Listed {
                    uid: f.uid?,
                    internal_date: f.internal_date,
                    size: f.size.unwrap_or(0),
                    header: f.header.as_deref().map_or(Err(Unreadable::NotMime), message::read_header),
                })
            })
            .collect())
    }

    /// Downloads and reads one message; `None` when it vanished. In one
    /// response: a message of the folder is at most
    /// [`message::MAX_MESSAGE_BYTES`] (about 11 MB), below the largest
    /// response the client keeps (`MAX_RESPONSE`, 16 MiB). No chunks, and
    /// so no callback held across the network wait: the future can move
    /// between threads, as the daemon's `add_account` needs.
    async fn fetch(s: &mut Session, l: &Listed) -> Result<Option<Result<message::Message, Unreadable>>, ImapError> {
        if l.size as usize > message::MAX_MESSAGE_BYTES {
            return Ok(Some(Err(Unreadable::TooBig)));
        }
        let items = FetchItems { body: Some(BodyRange::Whole), ..FetchItems::default() };
        let got = match s.uid_fetch(&Uids::Set(UidSet::from_uids([l.uid])), &items).await {
            Ok(got) => got,
            // Under-reported `RFC822.SIZE` on a message exceeding `MAX_RESPONSE`:
            // treat as `TooBig` instead of wedging every future read.
            Err(ImapError::Malformed { detail, .. }) if detail.contains("larger than") => {
                return Ok(Some(Err(Unreadable::TooBig)));
            }
            Err(e) => return Err(e),
        };
        Ok(got.into_iter().find(|f| f.uid == Some(l.uid) && f.body.is_some()).and_then(|f| f.body).map(|raw| message::read(&raw)))
    }

    /// The read (section 7, "Lecture"): the messages never applied are
    /// downloaded, checked one by one, merged, and applied in one
    /// transaction.
    async fn read(&mut self, s: &mut Session, host: &dyn SyncHost, path: &str, state: &SyncState, status: &MailboxStatus, force: bool) -> Result<Seen, PassError> {
        let uidvalidity = status.uid_validity.unwrap_or(0);
        let same_folder = state.uidvalidity == Some(uidvalidity);
        let saved = state.status.as_ref();
        // RFC 3501 §6.3.10: `STATUS` on the currently selected mailbox may
        // return cached state on servers like Dovecot (non-IDLE sessions can
        // still have `nicemailer-sync` selected), so bypass the cache then.
        let selected_here = s.selected().is_some_and(|(m, _)| m.name == path);
        let unchanged = !selected_here
            && same_folder
            && saved.is_some_and(|v| {
                v["uidnext"] == json!(status.uid_next) && v["messages"] == json!(status.messages) && v["highestmodseq"] == json!(status.highest_modseq)
            });
        if unchanged && !force {
            return Ok(seen_of(saved));
        }
        let selected = s.examine(&MailboxName::new(path), None).await?;
        let listed = Self::list(s, selected.exists).await?;
        // A new UIDVALIDITY: the UIDs mean other messages, all are read
        // again, which is harmless (section 5).
        let applied: BTreeSet<u32> = if same_folder { state.applied.iter().copied().collect() } else { BTreeSet::new() };
        if !same_folder {
            self.unreadable_uids.clear();
        }
        let present: BTreeSet<u32> = listed.iter().map(|l| l.uid).collect();
        self.unreadable_uids.retain(|u| present.contains(u));
        let mut now_applied: Vec<u32> = Vec::new();
        let mut incoming = Document::new();
        let mut seen = Seen::default();
        for l in &listed {
            if matches!(&l.header, Err(Unreadable::NotOurs)) {
                // Not ours: left alone, never logged.
                continue;
            }
            if applied.contains(&l.uid) {
                if !self.unreadable_uids.contains(&l.uid)
                    && let (Ok((subject, format)), Some(internal)) = (&l.header, l.internal_date)
                {
                    seen.count(subject, *format, internal);
                }
                now_applied.push(l.uid);
                continue;
            }
            let Some(internal) = l.internal_date else {
                eprintln!("config sync {}: message {} has no INTERNALDATE, ignored", self.key, l.uid);
                self.unreadable_uids.insert(l.uid);
                now_applied.push(l.uid);
                continue;
            };
            let m = match &l.header {
                Err(why) => Err(why.clone()),
                Ok(_) => match Self::fetch(s, l).await? {
                    None => continue,
                    Some(m) => m,
                },
            };
            // Read once: an unreadable message is logged, then not read
            // again, and never deleted (section 9).
            now_applied.push(l.uid);
            let m = match m {
                Ok(m) => m,
                Err(why) => {
                    eprintln!("config sync {}: message {} unreadable, ignored: {why}", self.key, l.uid);
                    self.unreadable_uids.insert(l.uid);
                    continue;
                }
            };
            seen.count(&m.subject, m.format, internal);
            if let Some(doc) = accepted(m, l.uid, internal, &self.key) {
                merge(&mut incoming, &doc);
            }
        }
        if !incoming.is_empty() {
            let (account, own) = (self.account_id, self.author.clone());
            let applied = write(host, |st| {
                let mut a = st.apply_config_sync(account, &incoming, &own)?;
                let mut changes = std::mem::take(&mut a.changes);
                let p = st.apply_config_sync_pending(account)?;
                super::spool::merge(&mut changes, p.changes);
                Ok((a, changes))
            })?;
            if applied.applied + applied.refused + applied.pending > 0 {
                eprintln!(
                    "config sync {}: {} applied, {} of refused authors, {} waiting",
                    self.key, applied.applied, applied.refused, applied.pending
                );
            }
            for name in &applied.new_authors {
                eprintln!("config sync {}: new author: {name}", self.key);
                host.event(Event::ConfigSyncNewAuthor { account_id: self.account_id, author: name.clone() });
            }
            if !applied.new_authors.is_empty() {
                host.event(Event::ConfigSyncChanged { account_id: self.account_id });
            }
        }
        let status_json = status_json(status, &seen);
        let account = self.account_id;
        write(host, |st| Ok((st.config_sync_save_read(account, uidvalidity, &now_applied, &status_json)?, ChangeSet::default())))?;
        // A newer format only limits this Mac: said once, cleared when
        // the messages of that format are gone (compacted by a newer Mac).
        let current = read(host, |st| st.config_sync_state(account))?.and_then(|st| st.problem);
        if seen.newer_format {
            if current.is_none() {
                eprintln!("config sync {}: a message has a newer format: no compaction until NiceMailer is updated", self.key);
                self.set_problem(host, Some(problem::FORMAT_NEWER))?;
            }
        } else if current.as_deref() == Some(problem::FORMAT_NEWER) {
            self.set_problem(host, None)?;
        }
        Ok(seen)
    }

    /// After a read: a compaction is planned, after a random wait, when the
    /// updates are too many or too old (section 7, "Compaction").
    fn plan_compaction(&mut self, seen: Seen) {
        if seen.newer_format || self.compact_at.is_some() {
            return;
        }
        let too_many = seen.updates > self.settings.compact_max_updates;
        let max_age = self.settings.compact_max_age_days as i64 * 86_400;
        let too_old = seen.oldest_update.is_some_and(|t| unix_now() - t > max_age);
        if too_many || too_old {
            let wait = compaction_wait();
            eprintln!("config sync {}: {} updates, compaction in {} s", self.key, seen.updates, wait.as_secs());
            self.compact_at = Some(clock::now() + wait);
        }
    }

    /// The send of the outbox (section 7, "Écriture des updates").
    async fn push(&mut self, s: &mut Session, host: &dyn SyncHost, path: &str) -> Result<(), PassError> {
        let account = self.account_id;
        // 1. The current value of each entry of the outbox.
        let outgoing = write(host, |st| Ok((st.config_sync_outgoing(account)?, ChangeSet::default())))?;
        if outgoing.document.is_empty() {
            return Ok(());
        }
        // 2. Pieces of 100 entries at most. An entry too big for an update
        // alone cannot exist with the checks of the clients; if one did,
        // it is dropped rather than blocking every send after it.
        let mut doc = outgoing.document;
        let pieces = loop {
            match split(&doc, nm_sync::UPDATE_MAX_ENTRIES, nm_sync::UPDATE_MAX_BYTES) {
                Ok(p) => break p,
                Err(too_big) => {
                    eprintln!("config sync {}: entry {} too big for an update, not sent", self.key, too_big.0);
                    doc.remove_entry(&too_big.0);
                }
            }
        };
        // 3. One APPEND each, then the check of its date by the server.
        let name = MailboxName::new(path);
        let mut appended_uids = Vec::with_capacity(pieces.len());
        for piece in &pieces {
            let subject = Subject::new(created_now(), Kind::Update, &self.author);
            let Some(uid) = self.append_checked(s, host, &name, &subject, piece).await? else {
                // The other Macs would refuse it: the entries stay in the
                // outbox, sent again later after a backoff (section 5, "Mac en avance").
                return Ok(());
            };
            appended_uids.push(uid);
        }
        // 4. Out of the outbox, unless changed since step 1, and record our
        // own UIDs so the next poll does not re-download them.
        self.mark_applied(host, &appended_uids)?;
        let sent = write(host, |st| Ok((st.config_sync_sent(account, &outgoing.rows)?, ChangeSet::default())))?;
        eprintln!("config sync {}: {} entries sent in {} update(s)", self.key, sent, pieces.len());
        Ok(())
    }

    /// `APPEND` of one message, then the check of its `INTERNALDATE`: the
    /// date the other Macs compare its dates with. Ahead of it, the message
    /// is deleted, retry backoff is scheduled, and `None` is returned.
    async fn append_checked(&mut self, s: &mut Session, host: &dyn SyncHost, name: &MailboxName, subject: &Subject, doc: &Document) -> Result<Option<u32>, PassError> {
        let before = if s.capabilities().has("UIDPLUS") {
            None
        } else if s.selected().is_some_and(|(m, _)| m.name == name.name) {
            s.examine(name, None).await?.uid_next
        } else {
            s.status(name).await?.uid_next
        };
        let raw = message::build(subject, doc);
        let appended = s.append(name, &["\\Seen"], None, raw).await?;
        s.select(name, None).await?;
        let (uid, fetched_internal) = match appended {
            Some(a) => (Some(a.uid), None),
            // Without UIDPLUS: the new messages from the UIDNEXT seen
            // before, and among them the one with this subject. No
            // `SEARCH HEADER`, whose support varies (section 7, "Lecture").
            None => {
                let items = FetchItems { internal_date: true, header: true, ..FetchItems::default() };
                let got = s.uid_fetch(&Uids::From(before.unwrap_or(1)), &items).await?;
                got.into_iter()
                    .filter(|f| f.header.as_deref().and_then(|h| message::read_header(h).ok()).is_some_and(|(sj, _)| sj == *subject))
                    .filter_map(|f| Some((f.uid?, f.internal_date)))
                    .max_by_key(|(uid, _)| *uid)
                    .map_or((None, None), |(u, d)| (Some(u), d))
            }
        };
        let Some(uid) = uid else {
            // Not found again (deleted at once by another client): its
            // entries stay in the outbox, sent again after a backoff.
            self.note_error();
            return Ok(None);
        };
        let internal = match fetched_internal {
            Some(d) => d,
            None => {
                let got = s.uid_fetch(&Uids::Set(UidSet::from_uids([uid])), &FetchItems { internal_date: true, ..FetchItems::default() }).await?;
                let Some(d) = got.into_iter().find(|f| f.uid == Some(uid) && f.internal_date.is_some()).and_then(|f| f.internal_date) else {
                    self.note_error();
                    return Ok(None);
                };
                d
            }
        };
        let mut probe = doc.clone();
        let future = check::subject_in_future(subject, internal)
            || check::check(&mut probe, check::not_after(internal)).iter().any(|r| r.reason == Reason::Future);
        if future {
            eprintln!(
                "config sync {}: this Mac's clock is ahead of the server's ({} s): {subject} deleted, sent again later",
                self.key,
                subject.created_at - internal
            );
            self.delete(s, host, &[uid]).await?;
            self.set_problem(host, Some(problem::CLOCK_AHEAD))?;
            self.note_error();
            return Ok(None);
        }
        let current = read(host, |st| st.config_sync_state(self.account_id))?.and_then(|st| st.problem);
        if current.as_deref() == Some(problem::CLOCK_AHEAD) {
            self.set_problem(host, None)?;
        }
        self.clear_retry();
        Ok(Some(uid))
    }

    /// Deletes messages of the selected folder (opened with `SELECT`). On
    /// Gmail an expunge only takes the label away and the message stays in
    /// All Mail: they go to the trash instead.
    async fn delete(&self, s: &mut Session, host: &dyn SyncHost, uids: &[u32]) -> Result<(), PassError> {
        if uids.is_empty() {
            return Ok(());
        }
        let set = Uids::Set(UidSet::from_uids(uids.iter().copied()));
        if s.capabilities().has("X-GM-EXT-1")
            && let Some(trash) = read(host, |st| st.trash_path(self.account_id))?
        {
            s.uid_move(&set, &MailboxName::new(&trash)).await?;
            return Ok(());
        }
        s.uid_store(&set, StoreOp::Add, &["\\Deleted"], true, None).await?;
        if s.capabilities().has("UIDPLUS") {
            s.uid_expunge(&set).await?;
        } else {
            // Expunges every message flagged `\Deleted` in the folder: in
            // this folder, only NiceMailer deletes.
            s.expunge().await?;
        }
        Ok(())
    }

    /// The compaction (section 7, "Compaction"). `with_local`: the
    /// activation, which adds the user's local choices to the stock.
    async fn compact(&mut self, s: &mut Session, host: &dyn SyncHost, path: &str, with_local: bool) -> Result<(), PassError> {
        let name = MailboxName::new(path);
        let selected = s.select(&name, None).await?;
        let listed = Self::list(s, selected.exists).await?;
        let updates = listed
            .iter()
            .filter(|l| !self.unreadable_uids.contains(&l.uid) && matches!(&l.header, Ok((sj, _)) if sj.kind == Kind::Update))
            .count() as u64;
        let oldest = listed
            .iter()
            .filter(|l| !self.unreadable_uids.contains(&l.uid) && matches!(&l.header, Ok((sj, _)) if sj.kind == Kind::Update))
            .filter_map(|l| l.internal_date)
            .min();
        let max_age = self.settings.compact_max_age_days as i64 * 86_400;
        let due = updates > self.settings.compact_max_updates || oldest.is_some_and(|t| unix_now() - t > max_age);
        if !with_local && !due {
            // Another Mac compacted during the random wait.
            return Ok(());
        }
        // Pre-scan headers before downloading any large stock: if any message
        // has a newer format, abort compaction immediately (section 9).
        if listed.iter().any(|l| matches!(&l.header, Ok((_, format)) if *format > nm_sync::FORMAT)) {
            self.set_problem(host, Some(problem::FORMAT_NEWER))?;
            return Ok(());
        }
        // 1. Every stock and update, with its UID.
        let mut merged = Document::new();
        let mut read_uids: Vec<u32> = Vec::new();
        let mut compacted_an_update = false;
        for l in &listed {
            let Ok((_, _)) = &l.header else { continue };
            let Some(internal) = l.internal_date else { continue };
            let Some(m) = Self::fetch(s, l).await? else { continue };
            let Ok(m) = m else {
                self.unreadable_uids.insert(l.uid);
                continue;
            };
            // A message refused for a date in the future goes with the
            // others, its entries left out.
            read_uids.push(l.uid);
            if m.subject.kind == Kind::Update {
                compacted_an_update = true;
            }
            if check::subject_in_future(&m.subject, internal) {
                continue;
            }
            let mut doc = m.document;
            // Stamp author before structural checks so an update's embedded
            // author is always replaced by its subject's author (section 4).
            doc.stamp_author(&m.subject.author, m.subject.kind == Kind::Update);
            // 2. The structural checks only: the entries of refused
            // authors, and the rules this Mac does not apply, stay in the
            // stock, which is everybody's.
            check::check(&mut doc, check::not_after(internal));
            merge(&mut merged, &doc);
        }
        let mut rows: Vec<OutboxRow> = Vec::new();
        if with_local {
            let account = self.account_id;
            let outgoing = write(host, |st| Ok((st.config_sync_outgoing(account)?, ChangeSet::default())))?;
            let mut local = outgoing.document;
            local.stamp_author(&self.author, true);
            merge(&mut merged, &local);
            rows = outgoing.rows;
        }
        // Skip only if there is nothing to fold (zero messages, or a single
        // stock with no updates and no local activation data). A single aged
        // update IS compacted into a stock so it does not trigger again.
        if !with_local && rows.is_empty() && (read_uids.is_empty() || (read_uids.len() == 1 && !compacted_an_update)) {
            return Ok(());
        }
        if merged.to_json().len() > nm_sync::STOCK_MAX_BYTES {
            eprintln!("config sync {}: the stock would pass {} bytes: no compaction", self.key, nm_sync::STOCK_MAX_BYTES);
            self.set_problem(host, Some(problem::STOCK_TOO_BIG))?;
            return Ok(());
        }
        // 3. The new stock, checked like an update.
        let subject = Subject::new(created_now(), Kind::Stock, &self.author);
        let Some(stock_uid) = self.append_checked(s, host, &name, &subject, &merged).await? else {
            return Ok(());
        };
        // Clear `stock_too_big` if a previous compaction had hit the cap.
        let current = read(host, |st| st.config_sync_state(self.account_id))?.and_then(|st| st.problem);
        if current.as_deref() == Some(problem::STOCK_TOO_BIG) {
            self.set_problem(host, None)?;
        }
        self.mark_applied(host, &[stock_uid])?;
        // 4. Only what step 1 read: an update put there in the meantime
        // stays an update.
        self.delete(s, host, &read_uids).await?;
        if !rows.is_empty() {
            let account = self.account_id;
            write(host, |st| Ok((st.config_sync_sent(account, &rows)?, ChangeSet::default())))?;
        }
        eprintln!("config sync {}: {} message(s) compacted into {subject}", self.key, read_uids.len());
        Ok(())
    }
}

/// The folder among the names the server listed: `nicemailer-sync` under
/// the prefix of the personal namespace, at the very top, or under
/// `INBOX.` / `INBOX/` for servers that omit `NAMESPACE`.
///
/// Rust note: `impl IntoIterator<Item = &'a str>` accepts slices, vectors
/// or map iterators without forcing the caller to allocate a `Vec`.
pub fn find_folder<'a>(names: impl IntoIterator<Item = &'a str>, prefix: &str) -> Option<String> {
    let wanted = format!("{prefix}{FOLDER}");
    let names: Vec<&str> = names.into_iter().collect();
    let inbox_dot = format!("INBOX.{FOLDER}");
    let inbox_slash = format!("INBOX/{FOLDER}");
    names
        .iter()
        .find(|n| **n == wanted)
        .or_else(|| names.iter().find(|n| **n == FOLDER))
        .or_else(|| if prefix.is_empty() { names.iter().find(|n| **n == inbox_dot || **n == inbox_slash) } else { None })
        .map(|n| n.to_string())
}

/// What a reading of the whole folder found, before the account exists in
/// the database (`test_account`, `add_account`).
#[derive(Debug, Clone, Default)]
pub struct Received {
    /// Every readable stock and update, checked and merged, ready for
    /// `Store::apply_config_sync`.
    pub document: Document,
    /// The authors of the messages, by name.
    pub authors: BTreeSet<String>,
    pub newer_format: bool,
    pub uidvalidity: u32,
    /// The UIDs read, for `config_sync_state`: the worker does not read
    /// them again.
    pub uids: Vec<u32>,
    /// The `STATUS` and what the listing learnt, as the worker keeps them.
    pub status: Value,
}

impl Received {
    /// The workflow roles the other Macs set, as `role → path`: they come
    /// first in the plan of the folders (`setup::plan_roles`), so that a
    /// new Mac creates no workflow folder twice.
    pub fn roles(&self) -> BTreeMap<FolderRole, String> {
        let mut out = BTreeMap::new();
        if let Some(Value::Object(roles)) = self.document.section(section::FOLDER_ROLES) {
            for (role, entry) in roles {
                if let (Some(role), Some(path)) = (FolderRole::parse(role), entry["value"]["path"].as_str())
                    && role != FolderRole::Inbox
                {
                    out.insert(role, path.to_string());
                }
            }
        }
        out
    }
}

/// Reads every message of the folder, with nothing in the database yet:
/// `STATUS`, `EXAMINE`, the headers, then each stock and update. Writes
/// nothing on the server. `key`: the account, for the log.
pub async fn read_folder(s: &mut Session, path: &str, key: &str) -> Result<Received, ImapError> {
    let name = MailboxName::new(path);
    let status = s.status(&name).await?;
    let selected = s.examine(&name, None).await?;
    let listed = ConfigSync::list(s, selected.exists).await?;
    let mut out = Received { uidvalidity: status.uid_validity.unwrap_or(0), ..Received::default() };
    let mut seen = Seen::default();
    for l in &listed {
        if matches!(&l.header, Err(Unreadable::NotOurs)) {
            continue;
        }
        out.uids.push(l.uid);
        if l.header.is_err() {
            continue;
        }
        let Some(internal) = l.internal_date else {
            eprintln!("config sync {key}: message {} has no INTERNALDATE, ignored", l.uid);
            continue;
        };
        let Some(m) = ConfigSync::fetch(s, l).await? else { continue };
        match m {
            Ok(m) => {
                seen.count(&m.subject, m.format, internal);
                out.authors.insert(m.subject.author.clone());
                if let Some(doc) = accepted(m, l.uid, internal, key) {
                    merge(&mut out.document, &doc);
                }
            }
            Err(why) => eprintln!("config sync {key}: message {} unreadable, ignored: {why}", l.uid),
        }
    }
    out.newer_format = seen.newer_format;
    out.status = status_json(&status, &seen);
    Ok(out)
}

/// A message read, checked for this Mac (section 9): its document, or
/// `None` when the whole message is refused (a subject in the future).
fn accepted(m: message::Message, uid: u32, internal_date: i64, key: &str) -> Option<Document> {
    if check::subject_in_future(&m.subject, internal_date) {
        eprintln!("config sync {key}: message {uid} ({}) dated in the future, refused", m.subject);
        return None;
    }
    let mut doc = m.document;
    // Stamp author before structural checks so an update's embedded author
    // is overwritten by its subject's author before `check` runs (section 4).
    doc.stamp_author(&m.subject.author, m.subject.kind == Kind::Update);
    for r in check::check(&mut doc, check::not_after(internal_date)) {
        eprintln!("config sync {key}: {}: entry refused: {r}", m.subject);
    }
    for r in check::refuse(&mut doc) {
        eprintln!("config sync {key}: {}: entry not applied here: {r}", m.subject);
    }
    Some(doc)
}

/// What the worker keeps of a read in `config_sync_state.status`.
fn status_json(status: &MailboxStatus, seen: &Seen) -> Value {
    json!({
        "uidnext": status.uid_next,
        "messages": status.messages,
        "highestmodseq": status.highest_modseq,
        "updates": seen.updates,
        "oldest_update": seen.oldest_update,
        "newer_format": seen.newer_format,
    })
}

impl Seen {
    /// Counts one message of ours in the listing.
    fn count(&mut self, subject: &Subject, format: u32, internal_date: i64) {
        if subject.kind == Kind::Update {
            self.updates += 1;
            self.oldest_update = Some(self.oldest_update.map_or(internal_date, |o| o.min(internal_date)));
        }
        if format > nm_sync::FORMAT {
            self.newer_format = true;
        }
    }
}

/// What a listing learnt, back from `config_sync_state.status`.
fn seen_of(status: Option<&Value>) -> Seen {
    let Some(v) = status else { return Seen::default() };
    Seen {
        updates: v["updates"].as_u64().unwrap_or(0),
        oldest_update: v["oldest_update"].as_i64(),
        newer_format: v["newer_format"].as_bool().unwrap_or(false),
    }
}

// --------------------------------------------------------------------
// Verification
// --------------------------------------------------------------------

/// Differences listed at most; `differences_count` counts them all.
const VERIFY_LIST_MAX: usize = 100;

/// `nicemailer config-sync verify <account>`: reads the whole folder on a
/// connection of its own, read-only, checks and merges it as a reception
/// does, and compares it with the database, both ways
/// (`Store::config_sync_compare`). Changes nothing. Run while a Mac writes,
/// it may see an update this Mac has not read yet (`not_applied`): the
/// tests run it once both sides are idle.
///
/// Blocking: it builds its own runtime, like the workers and the
/// verification of the mail (`verify.rs`).
pub fn verify_blocking(
    spec: &super::AccountSpec,
    secrets: std::sync::Arc<dyn crate::secrets::Secrets>,
    oauth: std::sync::Arc<crate::oauth2::Oauth>,
    host: std::sync::Arc<dyn SyncHost>,
) -> Result<nm_api::ConfigSyncVerifyReport, String> {
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
    rt.block_on(verify(spec, secrets.as_ref(), &oauth, host.as_ref()))
}

async fn verify(
    spec: &super::AccountSpec,
    secrets: &dyn crate::secrets::Secrets,
    oauth: &crate::oauth2::Oauth,
    host: &dyn SyncHost,
) -> Result<nm_api::ConfigSyncVerifyReport, String> {
    let started = std::time::Instant::now();
    let account = spec.account_id;
    let Some(path) = read(host, |st| st.config_sync_folder_path(account)).map_err(|e| e.to_string())? else {
        return Err("the folder nicemailer-sync was not found or created yet: wait for the first read".into());
    };
    let mut s = Session::connect(&crate::probe::imap_spec(&spec.config), nm_proto::imap::Timeouts::default())
        .await
        .map_err(|e| e.to_string())?;
    s.set_trace_label(&format!("{}/config-verify", spec.key));
    s.forbid_writes();
    super::verify::login(&mut s, spec, secrets, oauth).await?;
    let received = read_folder(&mut s, &path, &spec.key).await.map_err(|e| format!("{path}: {e}"))?;
    s.logout().await;
    // `read_folder` stamped each update's entries with the author of its
    // subject. This Mac's own entries are compared like the others'. The
    // comparison writes in a transaction it rolls back: through `write`,
    // which holds the store's lock, not a reader.
    let document = received.document;
    let compared = write(host, |st| Ok((st.config_sync_compare(account, &document)?, ChangeSet::default()))).map_err(|e| e.to_string())?;
    let unexplained = compared.differences.iter().filter(|d| d.why == "not_applied" || d.why == "not_sent").count();
    let count = compared.differences.len();
    let mut differences = compared.differences;
    differences.truncate(VERIFY_LIST_MAX);
    Ok(nm_api::ConfigSyncVerifyReport {
        account: spec.key.clone(),
        ok: unexplained == 0,
        server_entries: compared.server_entries as u64,
        local_entries: compared.local_entries as u64,
        differences,
        differences_count: count as u64,
        seconds: started.elapsed().as_secs_f64(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_listing_learnt_survives_its_json() {
        let seen = Seen { updates: 12, oldest_update: Some(1_765_000_000), newer_format: true };
        let v = json!({"uidnext": 4, "updates": seen.updates, "oldest_update": seen.oldest_update, "newer_format": seen.newer_format});
        assert_eq!(seen_of(Some(&v)), seen);
        assert_eq!(seen_of(None), Seen::default());
    }

    #[test]
    fn find_folder_matches_prefix_top_and_inbox_fallback() {
        assert_eq!(find_folder(["INBOX", "INBOX.nicemailer-sync"], "INBOX.").as_deref(), Some("INBOX.nicemailer-sync"));
        assert_eq!(find_folder(["INBOX", "nicemailer-sync"], "").as_deref(), Some("nicemailer-sync"));
        assert_eq!(find_folder(["INBOX", "INBOX.nicemailer-sync"], "").as_deref(), Some("INBOX.nicemailer-sync"));
        assert_eq!(find_folder(["INBOX", "INBOX/nicemailer-sync"], "").as_deref(), Some("INBOX/nicemailer-sync"));
        assert_eq!(find_folder(["INBOX", "Archive"], "").as_deref(), None);
    }

    #[test]
    fn accepted_stamps_update_author_before_check() {
        // An update carrying a bogus empty `"author"` inside its JSON must get
        // its subject's author before `check::check` runs (section 4).
        let doc = Document::from_json(br#"{"tags":{"client":{"value":{"name":"Client"},"at":100,"by":"app","author":""}}}"#).unwrap();
        let m = message::Message { subject: Subject::new(100, Kind::Update, "bob"), format: 1, document: doc };
        let got = accepted(m, 1, 100, "perso").unwrap();
        let entry = got.entry(&nm_sync::document::EntryPath::new(section::TAGS, "client")).unwrap();
        assert_eq!(entry["author"], "bob");
    }

    #[test]
    fn retry_backoff_grows_and_caps_until_due() {
        let mut c = ConfigSync {
            key: "perso".into(),
            account_id: 1,
            author: "bob".into(),
            settings: ConfigSyncSettings::default(),
            last_read: Some(clock::now()),
            compact_at: None,
            retry_at: None,
            retry_delay: RETRY_BASE,
            unreadable_uids: BTreeSet::new(),
            marked: false,
            stopped: false,
        };
        c.note_error();
        assert_eq!(c.retry_delay, RETRY_BASE * 2);
        assert!(c.retry_at.unwrap() > clock::now());
        for _ in 0..10 {
            c.note_error();
        }
        assert_eq!(c.retry_delay, RETRY_MAX);
        c.clear_retry();
        assert!(c.retry_at.is_none());
        assert_eq!(c.retry_delay, RETRY_BASE);
    }
}
