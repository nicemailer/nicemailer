//! Downloading the bodies (`plan-imap.md`, section 2, "Corps"; phase 3,
//! `docs/ingestion.md`).
//!
//! Every message first enters the database with its headers alone
//! (`pass.rs`). Its body comes here, in this order:
//!
//! 1. the bodies the user is waiting for (a message opened,
//!    [`super::Syncer::prioritize`]);
//! 2. the Inbox, the most recent first;
//! 3. the other folders, the most recent first.
//!
//! Each body is streamed from the server into the raw store
//! (`RawWriter`), parsed from its plain copy, then completed in the
//! database (`Inserter::complete`) in batches: up to 20 bodies, 16 MB or
//! 2 seconds, after one `RawStore::barrier` per batch, so that a row never
//! references a file not yet on stable storage.
//!
//! A body whose size differs from what the server announced is stored
//! all the same (`stockage-brut.md`, section 5, step 2). Exchange Online
//! (Outlook, Microsoft 365) announces an `RFC822.SIZE` other than the
//! bytes it sends for almost every mail (13,156 bytes sent for 46,376
//! announced): refusing them left every real mail of such an account
//! without body. The check caught nothing else: the IMAP framing already
//! catches a truncated body. A body fetched whole comes as a literal
//! `{N}` that gives its own length, and a connection cut inside it is an
//! error, not a short body; a body fetched in pieces ends at the first
//! short piece, whatever the size announced
//! (`nm_proto::imap::Session::fetch_body`). The difference is logged and
//! counted in `sync_status` (`bodies_size_differs`).

use std::collections::{BTreeSet, VecDeque};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use nm_api::Event;
use nm_core::Source;
use nm_proto::imap::{MailboxName, Session};
use nm_store::ingest::{ParsedMessage, parse};
use nm_store::insert::{Body, Inserter};
use nm_store::raw::Written;
use nm_store::sync::MissingBody;
use nm_store::{ChangeSet, StoreError};

use super::pass::PassError;
use super::{Control, SyncHost, read, write};

/// A batch of bodies is written when it has this many…
const BATCH_BODIES: usize = 20;
/// …or this many bytes…
const BATCH_BYTES: u64 = 16 << 20;
/// …or is this old.
const BATCH_AGE: Duration = Duration::from_secs(2);

/// A body downloaded and parsed, waiting for its batch to be written.
struct Done {
    id: i64,
    written: Written,
    parsed: ParsedMessage,
    /// Keeps the raw file from the garbage collector until committed.
    _pin: nm_store::raw::Pin,
}

/// The body queue of an account, kept across connections.
pub(crate) struct Bodies {
    queue: VecDeque<MissingBody>,
    /// The queue must be read again from the database (start, or a pass
    /// brought new messages, which may go before the queue's rest).
    stale: bool,
    pending: Vec<Done>,
    pending_bytes: u64,
    oldest: Option<Instant>,
    /// Messages whose body fetch got a non-fatal server refusal (`NO`/`BAD`)
    /// on this session: skipped in the background queue until the next session
    /// so a single poison message cannot cause an infinite reconnect loop.
    skipped: BTreeSet<i64>,
    /// Bodies completed since the queue was read, for the progress.
    done: u64,
}

impl Bodies {
    pub(crate) fn new() -> Bodies {
        Bodies {
            queue: VecDeque::new(),
            stale: true,
            pending: Vec::new(),
            pending_bytes: 0,
            oldest: None,
            skipped: BTreeSet::new(),
            done: 0,
        }
    }

    /// A new session: the queue is read again from the database, and any
    /// messages skipped on the previous session may be tried again.
    pub(crate) fn new_session(&mut self) {
        self.skipped.clear();
        self.stale = true;
    }

    /// The queue is read again from the database before the next body:
    /// the other connection of the account may have fetched some of it
    /// (`account.rs`, `Shared::body_turn`).
    pub(crate) fn reread(&mut self) {
        self.stale = true;
    }

    /// Downloads bodies until none is left (`Ok(false)`), `deadline`
    /// passes (`Ok(true)`: some are left), or the worker must stop.
    pub(crate) async fn run(
        &mut self,
        s: &mut Session,
        host: &dyn SyncHost,
        account_id: i64,
        control: &Control,
        deadline: Option<Instant>,
    ) -> Result<bool, PassError> {
        let mut last_progress = Instant::now();
        loop {
            if control.stopped() {
                self.flush(host)?;
                return Err(PassError::Stopped);
            }
            if deadline.is_some_and(|d| Instant::now() >= d) {
                self.flush(host)?;
                return Ok(true);
            }
            if control.reload.swap(false, Ordering::SeqCst) {
                self.stale = true;
            }
            if self.batch_due() {
                self.flush(host)?;
            }
            let Some((next, is_priority)) = self.next(host, account_id, control)? else {
                self.flush(host)?;
                // The end said, whatever the time since the last progress:
                // the app then stops showing the download at once.
                if self.done > 0 {
                    host.transient(Event::SyncProgress { account_id, folder_id: None, stage: "bodies".into(), done: self.done, total: self.done });
                }
                return Ok(false);
            };
            if self.pending.iter().any(|d| d.id == next.id) {
                if is_priority {
                    self.flush(host)?;
                }
                continue;
            }
            // Always compare against the session's live selected mailbox rather
            // than caching a folder id: on a shared work connection, `spool`,
            // `pass`, and `wait` select other folders between slices, and a
            // failed `EXAMINE` resets `Session` to Authenticated.
            let mailbox = MailboxName::new(&next.path);
            let already_selected = s.selected().is_some_and(|(m, _)| {
                m.name == mailbox.name
                    || (m.name.eq_ignore_ascii_case("INBOX") && mailbox.name.eq_ignore_ascii_case("INBOX"))
            });
            if !already_selected {
                // Read-only: fetching a body never changes the folder.
                match s.examine(&mailbox, None).await {
                    Ok(_) => {}
                    Err(e) if e.is_fatal() => {
                        let _ = self.flush(host);
                        return Err(e.into());
                    }
                    Err(_) => {
                        // The folder cannot be opened now (gone?): its
                        // bodies wait for the next reading of the queue.
                        self.queue.retain(|b| b.folder_id != next.folder_id);
                        continue;
                    }
                }
            }
            // An unknown size: fetched in pieces, whatever its size.
            let announced = next.size.and_then(|n| u32::try_from(n).ok());
            let mut w = match host.raw().writer(true) {
                Ok(w) => w,
                Err(e) => {
                    let _ = self.flush(host);
                    return Err(io(e));
                }
            };
            let got = match s.fetch_body(next.uid, announced.unwrap_or(u32::MAX), &mut |piece: &[u8]| w.write(piece)).await {
                Ok(got) => got,
                Err(e) if e.is_fatal() => {
                    let _ = self.flush(host);
                    return Err(e.into());
                }
                Err(e) => {
                    // Non-fatal refusal on one message (`NO`/`BAD`): skip it
                    // for this session instead of disconnecting and entering
                    // a reconnect loop across both connections.
                    eprintln!("sync: body of message {} (uid {} in {}): {e}; skipped for this session", next.id, next.uid, next.path);
                    self.skipped.insert(next.id);
                    continue;
                }
            };
            match got {
                Err(e) => {
                    let _ = self.flush(host);
                    return Err(io(e));
                }
                // Gone from the server meanwhile: the next pass deletes it.
                Ok(None) => continue,
                Ok(Some(_)) => {}
            }
            // The size is compared here, for the log and the count, and
            // not given to `finish`, which would refuse the body (see the
            // top of this file).
            if let Some(n) = announced
                && u64::from(n) != w.size()
            {
                eprintln!("sync: body of message {}: {} bytes received, {n} announced (stored all the same)", next.id, w.size());
                control.size_differs.fetch_add(1, Ordering::SeqCst);
            }
            let finished = match w.finish(None) {
                Ok(f) => f,
                Err(e) => {
                    let _ = self.flush(host);
                    return Err(io(e));
                }
            };
            let parsed = match &finished.plain {
                Some(plain) => parse(plain),
                None => ParsedMessage::default(),
            };
            self.pending_bytes += finished.written.size;
            self.oldest.get_or_insert_with(Instant::now);
            // Rust note: `finished.pin` is kept inside `Done` so the raw store
            // GC cannot remove the file before `flush` commits its SQLite row.
            self.pending.push(Done { id: next.id, written: finished.written, parsed, _pin: finished.pin });
            self.done += 1;
            if is_priority {
                // Flush right away when a person opened this message instead
                // of holding it up to `BATCH_AGE` (2 s).
                self.flush(host)?;
            }
            if last_progress.elapsed() >= Duration::from_millis(500) {
                last_progress = Instant::now();
                let total = self.done + self.queue.len() as u64;
                host.transient(Event::SyncProgress { account_id, folder_id: None, stage: "bodies".into(), done: self.done, total });
            }
        }
    }

    fn batch_due(&self) -> bool {
        self.pending.len() >= BATCH_BODIES
            || self.pending_bytes >= BATCH_BYTES
            || self.oldest.is_some_and(|t| t.elapsed() >= BATCH_AGE)
    }

    /// The next body to download: one the user waits for (`true`), else the
    /// queue (`false`), read again from the database when stale or empty.
    fn next(&mut self, host: &dyn SyncHost, account_id: i64, control: &Control) -> Result<Option<(MissingBody, bool)>, PassError> {
        loop {
            let wanted = control.priority.lock().unwrap().pop_front();
            let Some(id) = wanted else { break };
            if let Some((acc, b)) = read(host, |st| st.missing_body(id))?
                && acc == account_id
            {
                // Remove from the background queue so opening a message does
                // not download its body a second time when the queue reaches it.
                self.queue.retain(|q| q.id != b.id);
                return Ok(Some((b, true)));
            }
        }
        // Read again when marked stale (start, a pass brought new mail);
        // an empty queue then means no body is missing, until the next
        // pass marks it stale again.
        if self.stale {
            self.queue = read(host, |st| st.bodies_missing(account_id))?.into();
            self.stale = false;
            self.done = 0;
        }
        while let Some(b) = self.queue.pop_front() {
            if !self.skipped.contains(&b.id) {
                return Ok(Some((b, false)));
            }
        }
        Ok(None)
    }

    /// Writes the bodies downloaded: their files flushed to stable
    /// storage first, then their rows in one transaction.
    fn flush(&mut self, host: &dyn SyncHost) -> Result<(), PassError> {
        if self.pending.is_empty() {
            return Ok(());
        }
        host.raw().barrier().map_err(io)?;
        let pending = std::mem::take(&mut self.pending);
        self.pending_bytes = 0;
        self.oldest = None;
        write(host, |st| {
            let mut ins = Inserter::new(Source::Imap, None);
            let mut changes = ChangeSet::default();
            let tx = st.transaction()?;
            for d in &pending {
                if let Err(e) = ins.complete(&tx, d.id, Body { written: &d.written, parsed: &d.parsed }, &mut changes) {
                    ins.abandon();
                    return Err(e);
                }
            }
            ins.commit(tx, &mut changes)?;
            Ok(((), changes))
        })?;
        Ok(())
    }
}

fn io(e: std::io::Error) -> PassError {
    PassError::Store(StoreError::Io(format!("raw store: {e}")))
}
