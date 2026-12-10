//! The synchronization of the IMAP accounts, server to database
//! (`plan-imap.md`, phase 4; `modele de donnees.md`, section 5).
//!
//! # Who does what
//!
//! - [`Syncer`] (this file) starts one *worker* per IMAP account of
//!   `accounts.toml`, restarts it when the account's settings change, stops
//!   it when the account goes away.
//! - A worker has two connections to the server, each on a thread of its
//!   own (`account.rs`):
//!   - the **work connection** synchronizes the folders in passes
//!     (`pass.rs`), then waits on the Inbox with IDLE: new mail is seen at
//!     once, the other folders are checked every `sync.poll_interval_secs`;
//!   - the **body connection** downloads the bodies (`bodies.rs`), Inbox
//!     first, newest first, so that 200,000 bodies to download never delay
//!     the arrival of a mail. A body the user opens goes first.
//!
//!   - the **sender** (`send.rs`), for an account with `[smtp]`, sends
//!     the mails queued by `send_draft` and copies them to Sent, with
//!     connections of its own (`reponse.md`).
//!
//!   With `sync.max_connections = 1`, both jobs share the work connection.
//!   So they do whenever the body connection has no session: before it
//!   logs in, while it waits for the pace of the logins (after a block
//!   of the server), after a failure, after a sleep of the Mac that it did
//!   not survive. Otherwise new mail would come in with
//!   its headers alone and stay "(body not downloaded)" for as long as the
//!   wait (up to an hour), even when opened ([`Control::work_fetches_bodies`]).
//!   The plan had a third connection for IDLE alone: the work connection
//!   leaves IDLE in a few milliseconds when it has something to do, so a
//!   third would only cost one of the few connections servers allow.
//! - What the workers find goes to the database through `nm-store`
//!   (`sync.rs`), whose functions talk to no server; the daemon gives the
//!   workers the store and emits the events ([`SyncHost`]).
//!
//! # Read-only accounts (`read_only = true`)
//!
//! On a normal account, local actions (moves, flags, drafts, sends) are
//! replayed to the server by the spool (`spool.rs`), `drafts.rs`, and
//! `send.rs`. On a `read_only = true` account, the session forbids all
//! writing IMAP commands (`Session::forbid_writes`), every folder is opened
//! with `EXAMINE`, and every fetch is a `PEEK`, so synchronization cannot
//! alter the server even by mistake.
//!
//! # Threads
//!
//! Each connection runs on an OS thread with its own single-threaded tokio
//! runtime: the network is asynchronous (IDLE waits for the server and a
//! stop signal at once), and the database calls are plain blocking calls,
//! short (a batch of 100 headers), without blocking the daemon's runtime.

mod account;
mod bodies;
mod clock;
pub mod config_sync;
mod drafts;
mod pace;
mod pass;
mod send;
mod spool;
pub mod verify;

use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::thread::JoinHandle;

use nm_api::{AccountSync, Event};
use nm_store::raw::RawStore;
use nm_store::{ChangeSet, Store, StoreError};
use tokio::sync::Notify;

use crate::config::AccountConfig;
use crate::secrets::Secrets;

/// What the workers need from the daemon: the store, and the events.
///
/// Rust note: a *trait object* (`Arc<dyn SyncHost>`) hides the daemon's own
/// types from the engine: `nm-engine` does not depend on `nm-daemon`, the
/// daemon implements this trait for its shared state.
pub trait SyncHost: Send + Sync + 'static {
    /// Runs `f` on the writing store, and emits the events of the
    /// `ChangeSet` it returns while the store's lock is still held, so that
    /// their order is the order of the writes.
    fn write(&self, f: &mut dyn FnMut(&mut Store) -> Result<ChangeSet, StoreError>) -> Result<(), StoreError>;
    /// Runs `f` on a reading connection.
    fn read(&self, f: &mut dyn FnMut(&Store) -> Result<(), StoreError>) -> Result<(), StoreError>;
    /// A sequenced event that does not come from a write (`AccountError`,
    /// `AccountChanged`).
    fn event(&self, event: Event);
    /// A transient event (`SyncProgress`): not numbered, not replayed.
    fn transient(&self, event: Event);
    fn raw(&self) -> &RawStore;
    /// Records why the worker of `account_id` cannot connect (`Some`: a
    /// refused login, a refused OAuth2 refresh token, `oauth2.md`, section
    /// 6, a server out of reach), or that it connects again (`None`), so
    /// that `list_accounts` gives it: the Preferences show it on the
    /// account, and the app offers "Sign in again" from that answer.
    /// Returns whether the engine's record changed. The worker announces
    /// the change itself (`AccountError`, `AccountChanged`).
    fn worker_error(&self, account_id: i64, error: Option<crate::WorkerError>) -> bool;
}

/// `host.write` returning a value: `f` gives the value and the changes.
///
/// Rust note: the closure given to `write` is `FnMut`, called once here;
/// the value it produces is moved out through an `Option` the closure
/// borrows.
pub(crate) fn write<T>(
    host: &dyn SyncHost,
    f: impl FnOnce(&mut Store) -> Result<(T, ChangeSet), StoreError>,
) -> Result<T, StoreError> {
    let mut f = Some(f);
    let mut out = None;
    host.write(&mut |s| {
        let f = f.take().expect("called once");
        let (v, changes) = f(s)?;
        out = Some(v);
        Ok(changes)
    })?;
    Ok(out.expect("write ran"))
}

/// `host.read` returning a value.
pub(crate) fn read<T>(host: &dyn SyncHost, f: impl FnOnce(&Store) -> Result<T, StoreError>) -> Result<T, StoreError> {
    let mut f = Some(f);
    let mut out = None;
    host.read(&mut |s| {
        out = Some((f.take().expect("called once"))(s)?);
        Ok(())
    })?;
    Ok(out.expect("read ran"))
}

/// How long the core waits for its workers when it stops: a little more
/// than the send of the configuration outbox at the stop
/// (`config_sync.rs`, `FLUSH_MAX`), so that a change made just before
/// quitting reaches the other Macs. A worker that stops at once costs
/// nothing more.
pub const STOP_WAIT: std::time::Duration = std::time::Duration::from_secs(config_sync::FLUSH_MAX.as_secs() + 1);

/// One IMAP account to synchronize.
#[derive(Debug, Clone, PartialEq)]
pub struct AccountSpec {
    /// Its key in `accounts.toml`.
    pub key: String,
    pub account_id: i64,
    pub config: AccountConfig,
    /// The pace of the configuration sync, `[config_sync]` of
    /// `config.toml`: the same for every account, copied here so that a
    /// change restarts the workers like any change of their settings.
    pub config_sync: crate::config::ConfigSyncSettings,
}

/// Signals between the daemon and the threads of one worker.
#[derive(Default)]
pub(crate) struct Control {
    /// The worker must end (account removed, changed, core stopping).
    stop: AtomicBool,
    /// Whether the worker should flush its config-sync outbox on stop: true
    /// on core shutdown (`stop_all`), false when stopping because the account
    /// was removed or its sharing settings changed (`apply`, `stop_and_join`).
    flush_on_stop: AtomicBool,
    /// A pass is asked for now (`sync_now`).
    now: AtomicBool,
    /// The configuration sync is asked for now (`sync_now` or
    /// `config_sync_now`): a read whatever the `STATUS`, the outbox whatever
    /// its timers. Apart from `now`, which the pass takes.
    config_now: AtomicBool,
    /// A local change entered `config_sync_outbox`: wake IDLE to recompute
    /// `ConfigSync::until_due` without running a mail pass.
    config_wake: AtomicBool,
    /// Something changed that may unblock a worker waiting without retry
    /// (a password saved after an authentication failure).
    kick: AtomicBool,
    /// Wakes the work connection: stop, now, kick.
    work: Notify,
    /// Wakes the body connection: stop, new messages, a body asked for.
    bodies: Notify,
    /// Wakes the sender: stop, a mail queued or cancelled (`send.rs`).
    send: Notify,
    /// The body queue must be read again: a pass brought new messages.
    reload: AtomicBool,
    /// A command queued actions in the spool: send them now.
    spool: AtomicBool,
    /// Bodies the user is waiting for (a message opened), first served.
    priority: Mutex<VecDeque<i64>>,
    /// Bodies stored this run whose size differs from the `RFC822.SIZE`
    /// the server announced (`bodies.rs`): counted by both connections of
    /// the account, shown by `sync_status` (`bodies_size_differs`).
    ///
    /// Rust note: an atomic, not a `Mutex<u64>`: two threads add to it and
    /// read it, and a single number needs no lock around it.
    pub(crate) size_differs: AtomicU64,
    /// The server cuts connections left idle: the body connection is closed
    /// and the work connection fetches the bodies (`pace.rs`).
    pub(crate) one_connection: AtomicBool,
    /// The body connection holds a logged-in session. Never set with
    /// `sync.max_connections = 1`, which has no body connection.
    pub(crate) body_session: AtomicBool,
    /// The work connection left bodies after a whole slice of them: a body
    /// connection that died with a sleep of the Mac logs in again
    /// (`account.rs`, "Sleep of the Mac"). Fewer bodies are not worth a
    /// login.
    pub(crate) backlog: AtomicBool,
    /// A new password was saved: the pause after a refusal ends.
    pub(crate) password_saved: AtomicBool,
}

impl Control {
    pub(crate) fn stopped(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }

    pub(crate) fn flush_on_stop(&self) -> bool {
        self.flush_on_stop.load(Ordering::SeqCst)
    }

    fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
        // `notify_one` keeps a permit when nobody waits yet: the signal is
        // never lost between a check and the wait that follows it.
        self.work.notify_one();
        self.bodies.notify_one();
        self.send.notify_one();
    }

    fn stop_with_flush(&self) {
        self.flush_on_stop.store(true, Ordering::SeqCst);
        self.stop();
    }

    /// Whether the work connection fetches the bodies now: one connection
    /// only (configured or learnt), or a body connection without session.
    /// A body wanted then must wake the work connection, not only the
    /// body one, which may be waiting for a login for many minutes.
    pub(crate) fn work_fetches_bodies(&self) -> bool {
        self.one_connection.load(Ordering::SeqCst) || !self.body_session.load(Ordering::SeqCst)
    }

    /// Takes the "now" request, if any.
    pub(crate) fn take_now(&self) -> bool {
        self.now.swap(false, Ordering::SeqCst)
    }

    pub(crate) fn config_now_pending(&self) -> bool {
        self.config_now.load(Ordering::SeqCst)
    }

    pub(crate) fn take_config_now(&self) -> bool {
        self.config_now.swap(false, Ordering::SeqCst)
    }

    pub(crate) fn restore_config_now(&self) {
        self.config_now.store(true, Ordering::SeqCst);
    }

    pub(crate) fn take_config_wake(&self) -> bool {
        self.config_wake.swap(false, Ordering::SeqCst)
    }

    /// Whether a pass is asked for, without taking the request.
    pub(crate) fn now_pending(&self) -> bool {
        self.now.load(Ordering::SeqCst)
    }

    pub(crate) fn take_kick(&self) -> bool {
        self.kick.swap(false, Ordering::SeqCst)
    }

    pub(crate) fn has_now(&self) -> bool {
        self.now.load(Ordering::SeqCst)
    }

    pub(crate) fn has_kick(&self) -> bool {
        self.kick.load(Ordering::SeqCst)
    }

    pub(crate) fn has_priority(&self) -> bool {
        !self.priority.lock().unwrap().is_empty()
    }
}

/// A running worker.
struct Worker {
    spec: AccountSpec,
    control: Arc<Control>,
    status: Arc<Mutex<AccountSync>>,
    threads: Vec<JoinHandle<()>>,
}

/// The workers of every IMAP account.
pub struct Syncer {
    host: Arc<dyn SyncHost>,
    secrets: Arc<dyn Secrets>,
    /// The OAuth2 state: access tokens in memory, renewals (`oauth2.rs`).
    oauth: Arc<crate::oauth2::Oauth>,
    /// Serializes [`apply`](Self::apply) calls without holding `workers`
    /// across database reads and OS thread spawns.
    apply_lock: Mutex<()>,
    workers: Mutex<BTreeMap<String, Worker>>,
    /// Threads of stopped workers that did not finish before a timeout or
    /// were removed by `apply`, keyed by `account_id`: a new worker for the
    /// same account waits for them, and [`stop_all`](Self::stop_all) joins
    /// them rather than detaching live writers.
    draining: Mutex<BTreeMap<i64, Vec<JoinHandle<()>>>>,
    /// The user's addresses, lowercase: those of every IMAP account and
    /// its identities, whatever the account that receives (`apply`).
    /// Read by each pass of each worker: mail from one of them is never
    /// screened (`reception.rs`). Shared and not part of [`AccountSpec`]:
    /// an identity added to one account would otherwise restart every
    /// worker, a login each.
    own: Own,
}

/// The user's addresses, shared by the workers (see [`Syncer`]).
///
/// Rust note: `RwLock` lets many threads read at once, and one write at a
/// time; the passes read, `apply` writes, rarely. The inner `Arc` makes a
/// pass's copy cheap: cloning it copies a pointer, not the list.
pub(crate) type Own = Arc<RwLock<Arc<Vec<String>>>>;

impl Syncer {
    pub fn new(host: Arc<dyn SyncHost>, secrets: Arc<dyn Secrets>, oauth: Arc<crate::oauth2::Oauth>) -> Syncer {
        Syncer {
            host,
            secrets,
            oauth,
            apply_lock: Mutex::new(()),
            workers: Mutex::new(BTreeMap::new()),
            draining: Mutex::new(BTreeMap::new()),
            own: Own::default(),
        }
    }

    /// Brings the workers in line with the accounts of the file: starts
    /// those of new accounts, restarts those whose settings changed (a new
    /// server, a new user), stops those of accounts gone. Quick: it does
    /// not wait for a stopped worker to end; the new worker of a changed
    /// account waits for it instead, so that two workers never write the
    /// same account at once.
    ///
    /// The user's addresses are those of every account of the file, with
    /// its identities: they apply from the next pass of each worker.
    pub fn apply(&self, accounts: Vec<AccountSpec>) {
        let _applying = self.apply_lock.lock().unwrap();
        *self.own.write().unwrap() = Arc::new(own_addresses(&accounts));
        let mut previous: BTreeMap<i64, Vec<JoinHandle<()>>> = BTreeMap::new();
        let to_start: Vec<AccountSpec>;
        {
            let mut workers = self.workers.lock().unwrap();
            let keys: Vec<String> = workers.keys().cloned().collect();
            for key in keys {
                let keep = accounts.iter().any(|a| a.key == key && workers[&key].spec == *a);
                if !keep {
                    let w = workers.remove(&key).expect("listed");
                    w.control.stop();
                    previous.entry(w.spec.account_id).or_default().extend(w.threads);
                }
            }
            to_start = accounts.into_iter().filter(|spec| !workers.contains_key(&spec.key)).collect();
        }
        // Pull in any threads left over from an earlier removal or timed-out
        // `stop_and_join` of the same account_id (including across renames),
        // and reap already-finished handles of other accounts.
        {
            let mut draining = self.draining.lock().unwrap();
            for spec in &to_start {
                if let Some(handles) = draining.remove(&spec.account_id) {
                    previous.entry(spec.account_id).or_default().extend(handles);
                }
            }
            draining.retain(|_, handles| {
                let mut still = Vec::new();
                for t in std::mem::take(handles) {
                    if t.is_finished() {
                        let _ = t.join();
                    } else {
                        still.push(t);
                    }
                }
                *handles = still;
                !handles.is_empty()
            });
        }
        // Spawn new workers outside `self.workers` so `status()`, `wake()`,
        // and `prioritize()` never block on database reads or thread creation.
        let mut started = Vec::with_capacity(to_start.len());
        for spec in to_start {
            let wait = previous.remove(&spec.account_id).unwrap_or_default();
            let w = account::start(spec.clone(), self.host.clone(), self.secrets.clone(), self.oauth.clone(), self.own.clone(), wait);
            started.push((spec.key, w));
        }
        if !started.is_empty() {
            let mut workers = self.workers.lock().unwrap();
            for (key, w) in started {
                workers.insert(key, w);
            }
        }
        // Keep handles of removed accounts tracked in `draining` so `stop_all`
        // or a later re-add can still join them.
        if !previous.is_empty() {
            let mut draining = self.draining.lock().unwrap();
            for (id, handles) in previous {
                draining.entry(id).or_default().extend(handles);
            }
        }
    }

    /// A password was saved, or the file changed: workers stopped by an
    /// authentication failure or a missing password try again.
    pub fn kick(&self) {
        for w in self.workers.lock().unwrap().values() {
            w.control.kick.store(true, Ordering::SeqCst);
            w.control.work.notify_one();
            w.control.bodies.notify_one();
        }
    }

    /// A new IMAP password was saved for `account_id`: the pause its
    /// worker took after a refusal ends (`pace.rs`). The database is
    /// updated by the caller (`login_password_changed`).
    pub fn password_saved(&self, account_id: i64) {
        for w in self.workers.lock().unwrap().values() {
            if w.spec.account_id == account_id {
                w.control.password_saved.store(true, Ordering::SeqCst);
                w.control.kick.store(true, Ordering::SeqCst);
                w.control.work.notify_one();
                w.control.bodies.notify_one();
            }
        }
    }

    /// `sync_now`: a pass now, for one account or every one. `false`: no
    /// such account is synchronized.
    pub fn sync_now(&self, key: Option<&str>) -> bool {
        let workers = self.workers.lock().unwrap();
        let mut found = false;
        for (k, w) in workers.iter() {
            if key.is_none_or(|key| key == k) {
                w.control.now.store(true, Ordering::SeqCst);
                w.control.config_now.store(true, Ordering::SeqCst);
                w.control.kick.store(true, Ordering::SeqCst);
                w.control.work.notify_one();
                found = true;
            }
        }
        found
    }

    /// Reads the folder `nicemailer-sync` of `key` now, without a pass of
    /// the mail: after an author is accepted again, whose entries the whole
    /// folder read again brings (`synchronisation-configuration.md`,
    /// section 8). Returns whether the account has a worker.
    pub fn config_sync_now(&self, key: &str) -> bool {
        let workers = self.workers.lock().unwrap();
        let Some(w) = workers.get(key) else { return false };
        w.control.config_now.store(true, Ordering::SeqCst);
        w.control.kick.store(true, Ordering::SeqCst);
        w.control.work.notify_one();
        true
    }

    /// Wakes workers that share settings so their idle timer recomputes
    /// `push_delay_secs` / `push_max_delay_secs` after a local change that
    /// did not queue a spool action (title, tag, group, screening without
    /// Inbox mail). Runs no mail pass.
    pub fn wake_config_sync(&self) {
        for w in self.workers.lock().unwrap().values() {
            if w.spec.config.config_sync && !w.spec.config.read_only {
                w.control.config_wake.store(true, Ordering::SeqCst);
                w.control.work.notify_one();
            }
        }
    }

    /// Commands queued actions for these accounts: their workers send them
    /// now, leaving IDLE (`spool.rs`).
    pub fn wake(&self, account_ids: &std::collections::BTreeSet<i64>) {
        if account_ids.is_empty() {
            return;
        }
        for w in self.workers.lock().unwrap().values() {
            if account_ids.contains(&w.spec.account_id) {
                w.control.spool.store(true, Ordering::SeqCst);
                w.control.work.notify_one();
            }
        }
    }

    /// Mails were queued for sending, or a send cancelled, on these
    /// accounts: their senders look at their queue again (`send.rs`).
    pub fn wake_send(&self, account_ids: &std::collections::BTreeSet<i64>) {
        if account_ids.is_empty() {
            return;
        }
        for w in self.workers.lock().unwrap().values() {
            if account_ids.contains(&w.spec.account_id) {
                w.control.send.notify_one();
            }
        }
    }

    /// Bodies were reset to be downloaded again (a raw file damaged): the
    /// body connections of these accounts read their queue again.
    pub fn refetch(&self, account_ids: &std::collections::BTreeSet<i64>) {
        for w in self.workers.lock().unwrap().values() {
            if account_ids.contains(&w.spec.account_id) {
                w.control.reload.store(true, Ordering::SeqCst);
                w.control.bodies.notify_one();
                if w.control.work_fetches_bodies() {
                    w.control.work.notify_one();
                }
            }
        }
    }

    /// The bodies of `message_ids` of `account_id` are wanted now (the user
    /// opened them): first in line on the body connection.
    pub fn prioritize(&self, account_id: i64, message_ids: &[i64]) {
        if message_ids.is_empty() {
            return;
        }
        for w in self.workers.lock().unwrap().values() {
            if w.spec.account_id == account_id {
                let mut q = w.control.priority.lock().unwrap();
                for id in message_ids {
                    if !q.contains(id) {
                        q.push_back(*id);
                    }
                }
                drop(q);
                w.control.bodies.notify_one();
                // When the work connection fetches the bodies (one
                // connection, or the body connection without session):
                // wake it from IDLE, or from the wait of a polled account.
                if w.control.work_fetches_bodies() {
                    w.control.work.notify_one();
                }
            }
        }
    }

    /// The state of each worker, by key; the daemon adds the counters of
    /// the database (`sync_status`).
    pub fn status(&self) -> Vec<AccountSync> {
        self.workers.lock().unwrap().values().map(|w| w.status.lock().unwrap().clone()).collect()
    }

    /// The account of a key, if synchronized.
    pub fn spec(&self, key: &str) -> Option<AccountSpec> {
        self.workers.lock().unwrap().get(key).map(|w| w.spec.clone())
    }

    /// Stops the worker of `key` and waits for its threads, at most `wait`:
    /// before its account's data is deleted, nothing may still write it.
    /// Returns `true` if every thread exited within `wait`; any threads still
    /// running are kept in `draining` rather than detached.
    pub fn stop_and_join(&self, key: &str, wait: std::time::Duration) -> bool {
        let Some(w) = self.workers.lock().unwrap().remove(key) else { return true };
        w.control.stop();
        let deadline = std::time::Instant::now() + wait;
        let mut remaining = Vec::new();
        for t in w.threads {
            while !t.is_finished() && std::time::Instant::now() < deadline {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            if t.is_finished() {
                let _ = t.join();
            } else {
                remaining.push(t);
            }
        }
        let all_done = remaining.is_empty();
        if !all_done {
            self.draining.lock().unwrap().entry(w.spec.account_id).or_default().extend(remaining);
        }
        all_done
    }

    /// Async counterpart of [`stop_and_join`](Self::stop_and_join): yields to
    /// the tokio runtime while waiting so RPC handler threads are not blocked.
    pub async fn stop_and_join_async(&self, key: &str, wait: std::time::Duration) -> bool {
        let Some(w) = self.workers.lock().unwrap().remove(key) else { return true };
        w.control.stop();
        let deadline = std::time::Instant::now() + wait;
        let mut remaining = Vec::new();
        for t in w.threads {
            while !t.is_finished() && std::time::Instant::now() < deadline {
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
            if t.is_finished() {
                let _ = t.join();
            } else {
                remaining.push(t);
            }
        }
        let all_done = remaining.is_empty();
        if !all_done {
            self.draining.lock().unwrap().entry(w.spec.account_id).or_default().extend(remaining);
        }
        all_done
    }

    /// Stops every worker and waits for them, at most `wait` (core
    /// stopping). A transaction in progress ends; the rest stops at the
    /// next point where a worker checks its signal.
    pub fn stop_all(&self, wait: std::time::Duration) {
        let workers: Vec<Worker> = std::mem::take(&mut *self.workers.lock().unwrap()).into_values().collect();
        for w in &workers {
            w.control.stop_with_flush();
        }
        let mut threads: Vec<JoinHandle<()>> = workers.into_iter().flat_map(|w| w.threads).collect();
        threads.extend(std::mem::take(&mut *self.draining.lock().unwrap()).into_values().flatten());
        let deadline = std::time::Instant::now() + wait;
        for t in threads {
            while !t.is_finished() && std::time::Instant::now() < deadline {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            if t.is_finished() {
                let _ = t.join();
            }
        }
    }
}

/// Current time, Unix seconds.
pub(crate) fn unix_now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// The user's addresses: the main address and the identities of every
/// account, lowercase, sorted, each once.
fn own_addresses(accounts: &[AccountSpec]) -> Vec<String> {
    let mut own: Vec<String> = accounts
        .iter()
        .flat_map(|a| std::iter::once(&a.config.email).chain(a.config.identities.iter().map(|i| &i.email)))
        .map(|e| e.trim().to_lowercase())
        .filter(|e| !e.is_empty())
        .collect();
    own.sort();
    own.dedup();
    own
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every account's addresses count for every account: a mail from the
    /// user's bertes account to their Outlook one is the user's own mail.
    #[test]
    fn the_own_addresses_are_those_of_every_account() {
        let text = "[accounts.bertes]\nemail = \"Acelin@Bertes.example\"\n[accounts.bertes.imap]\nhost = \"imap.bertes.example\"\n\
                    [[accounts.bertes.identities]]\nemail = \"contact@bertes.example\"\n\
                    [accounts.outlook]\nemail = \"acelin@outlook.example\"\n[accounts.outlook.imap]\nhost = \"imap.outlook.example\"\n\
                    [[accounts.outlook.identities]]\nemail = \"acelin@bertes.example\"\n";
        let accounts = crate::config::parse_accounts(text).unwrap();
        let specs: Vec<AccountSpec> =
            accounts.into_iter().enumerate().map(|(i, (key, config))| AccountSpec { key, account_id: i as i64 + 1, config, config_sync: Default::default() }).collect();
        assert_eq!(own_addresses(&specs), ["acelin@bertes.example", "acelin@outlook.example", "contact@bertes.example"]);
    }
}
