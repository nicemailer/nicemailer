//! Asynchronous client of the core's socket (`specifications/tui.md`,
//! section 5.2), shared by the TUI (`nm-tui`) and, from phase 7 of that plan,
//! the CLI. It does what the synchronous `Client` of `nm-cli` does — connect
//! to the socket of a data directory, verify the core's code signature before
//! anything is sent, `hello`, typed calls — but on tokio, with several calls
//! in flight on one connection and the core's events pushed to a bounded
//! channel while the caller is busy drawing.
//!
//! Transport: JSON-RPC 2.0 over a Unix socket, one JSON object per line
//! (`crates/nm-api/src/lib.rs`). Responses are matched to requests by `id`;
//! lines without an `id` are notifications (events, or the closing line of a
//! maintenance).

pub mod launchd;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use nm_api::{Event, Position, RpcError, error_code, method, paths};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader, BufWriter};
use tokio::net::UnixStream;
use tokio::sync::{Mutex, mpsc, oneshot};

/// How long a call may take before it fails (`specifications/tui.md`,
/// section 10: 30 s, then an error — never a silent queue).
pub const CALL_TIMEOUT: Duration = Duration::from_secs(30);

/// The capacity of the events channel. A client that reads slower than the
/// core emits is told to reload everything (`Event::ResyncRequired`), rather
/// than blocking the core or growing without bound (`evenements.md`,
/// section 1).
pub const EVENTS_CAPACITY: usize = 1024;

/// A typed error of the client. An RPC error keeps its `code`, `message` and
/// `data` (`nm_api::RpcError`), so the caller can show the reason
/// (`nm_api::reason`).
#[derive(Debug, thiserror::Error)]
pub enum ClientError {
    /// No core answers on the socket; the message says how to start one.
    #[error("cannot connect to {path}: is the core running? (`nicemailer core start`, or `make core` in development)")]
    CoreAbsent { path: PathBuf },
    #[error(transparent)]
    Io(#[from] std::io::Error),
    /// The core closed the connection (crash, update, stop).
    #[error("connection closed by the core")]
    Closed,
    /// The program on the socket is not our core, refused by its signature
    /// (`architecture.md`, section 9).
    #[error("{path} is not served by NiceMailer's core ({why}): refused")]
    NotOurCore { path: PathBuf, why: String },
    /// An error response of the core, with its code, message and data.
    #[error("error {code}: {message}")]
    Rpc { code: i64, message: String, data: Option<Value> },
    /// The core is in maintenance (error 1003, or the closing line without an
    /// `id`): `0` says why (`mise-a-jour.md`). Retriable when transient.
    #[error("{}", maintenance_text(.0))]
    Maintenance(nm_api::Maintenance),
    /// No answer within [`CALL_TIMEOUT`].
    #[error("no answer within {} s", CALL_TIMEOUT.as_secs())]
    Timeout,
    /// The answer or a request was not the JSON the protocol promises.
    #[error("invalid JSON from the core: {0}")]
    Invalid(String),
}

impl ClientError {
    /// An RPC error response, classified: `MAINTENANCE` (1003) becomes
    /// [`ClientError::Maintenance`], the rest keeps its code, message and
    /// data.
    fn from_rpc(e: RpcError) -> ClientError {
        if e.code == error_code::MAINTENANCE {
            let m = e
                .data
                .clone()
                .and_then(|d| serde_json::from_value::<nm_api::Maintenance>(d).ok())
                .unwrap_or(nm_api::Maintenance {
                    reason: nm_api::MaintenanceReason::Update,
                    from: None,
                    to: None,
                    at: None,
                    since: 0,
                    message: Some(e.message.clone()),
                });
            ClientError::Maintenance(m)
        } else {
            ClientError::Rpc { code: e.code, message: e.message, data: e.data }
        }
    }

    /// The `RpcError` of this error, when it is one: to read its reason
    /// (`nm_api::reason`) and its values.
    pub fn rpc(&self) -> Option<RpcError> {
        match self {
            ClientError::Rpc { code, message, data } => Some(RpcError { code: *code, message: message.clone(), data: data.clone() }),
            _ => None,
        }
    }

    /// Whether the call may be retried once the core is back: no core, a
    /// closed connection, a maintenance that ends by itself. A maintenance
    /// that does not (a database newer than this core) needs the user, not a
    /// retry every second forever (`mise-a-jour.md`).
    pub fn is_retriable(&self) -> bool {
        match self {
            ClientError::CoreAbsent { .. } | ClientError::Closed => true,
            ClientError::Maintenance(m) => m.is_transient(),
            _ => false,
        }
    }
}

/// The one-line text of a maintenance, for logs and banners.
fn maintenance_text(m: &nm_api::Maintenance) -> String {
    format!("the core is in maintenance: {}", m.message.as_deref().unwrap_or("it will be back shortly"))
}

/// The longest line the client reads from the core: a line beyond it ends
/// the connection (`ClientError::Invalid`) rather than growing the memory
/// without bound. The core's own limit on what it reads is 16 MiB
/// (`nm-daemon/src/limits.rs`); its answers can be larger (the HTML of a
/// big mail), hence more room here.
pub const MAX_LINE: usize = 64 << 20;

/// The table of the calls waiting for their answer, by request id.
type PendingTable = Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Value, ClientError>>>>>;

/// One connection to the core: typed calls in flight, and the stream of its
/// events.
///
/// Rust note: the writer and the table of pending calls are in `Arc<Mutex<_>>`
/// because the reader task (which answers the calls) and the caller share
/// them; `call` takes `&self`, so several tasks can call at once.
pub struct Client {
    writer: Arc<Mutex<BufWriter<tokio::net::unix::OwnedWriteHalf>>>,
    pending: PendingTable,
    next_id: Arc<AtomicU64>,
    events: Arc<std::sync::Mutex<Option<Events>>>,
    /// Last event position seen by the reader task, shared with it.
    last_position: Arc<std::sync::Mutex<Option<Position>>>,
    /// Set by the reader task when the connection is dead: later calls fail
    /// at once instead of waiting for their timeout.
    dead: Arc<std::sync::atomic::AtomicBool>,
    /// Why the connection died, when the reader task saw it (a maintenance
    /// closing line, the stream ended): reported by [`Client::dead_error`].
    dead_error: Arc<std::sync::Mutex<Option<ClientError>>>,
}

/// Rust note: `derive(Clone)` on a struct of `Arc`s clones the handles, not
/// the pointees: every clone talks to the same connection and shares the id
/// counter, so two tasks can call at once on one socket.
impl Clone for Client {
    fn clone(&self) -> Self {
        Client {
            writer: self.writer.clone(),
            pending: self.pending.clone(),
            next_id: self.next_id.clone(),
            events: self.events.clone(),
            last_position: self.last_position.clone(),
            dead: self.dead.clone(),
            dead_error: self.dead_error.clone(),
        }
    }
}

/// A request written to the socket, whose answer has not come yet: what
/// [`Client::send`] returns. Splitting "write" from "wait" lets a caller
/// write several requests *in order* (the core answers the ordered methods
/// of one connection in the order it reads them) while waiting for their
/// answers concurrently.
pub struct PendingCall {
    id: u64,
    rx: oneshot::Receiver<Result<Value, ClientError>>,
    pending: PendingTable,
}

impl PendingCall {
    /// Waits for the answer, at most `timeout` (`None`: as long as it
    /// takes — a one-shot program like the CLI waits for a long operation).
    pub async fn wait(self, timeout: Option<Duration>) -> Result<Value, ClientError> {
        let PendingCall { id, rx, pending } = self;
        match timeout {
            None => rx.await.unwrap_or(Err(ClientError::Closed)),
            // Rust note: `tokio::time::timeout` wraps the wait in a
            // deadline; on expiry the pending entry is removed, so a late
            // answer is dropped by the reader task instead of being sent to
            // a closed channel.
            Some(limit) => match tokio::time::timeout(limit, rx).await {
                Ok(Ok(result)) => result,
                Ok(Err(_)) => Err(ClientError::Closed),
                Err(_) => {
                    pending.lock().await.remove(&id);
                    Err(ClientError::Timeout)
                }
            },
        }
    }
}

/// The stream of the core's events, as raw notifications (`Event` parses
/// from them). Bounded: a client that reads slower than the core emits does
/// not block the core nor grow the memory; when a notification does not fit,
/// the stream remembers it and gives `ResyncRequired` at the next read —
/// never a silent loss (`evenements.md`, section 1).
pub struct Events {
    rx: mpsc::Receiver<Value>,
    lost: Arc<std::sync::atomic::AtomicBool>,
    notify: Arc<tokio::sync::Notify>,
}

impl Events {
    /// The next notification; `None` once the connection is dead and every
    /// notification received was read.
    ///
    /// Rust note: `tokio::select!` waits on several futures at once and runs
    /// the branch of the first one ready: a notification, or the signal that
    /// one was lost (which comes even when the channel is empty).
    pub async fn recv(&mut self) -> Option<Value> {
        loop {
            if self.lost.swap(false, Ordering::SeqCst) {
                return Some(resync_notification());
            }
            tokio::select! {
                v = self.rx.recv() => return v,
                // A loss flagged while waiting: the loop gives the resync.
                _ = self.notify.notified() => {}
            }
        }
    }

    /// A notification already waiting, without blocking.
    pub fn try_recv(&mut self) -> Option<Value> {
        if self.lost.swap(false, Ordering::SeqCst) {
            return Some(resync_notification());
        }
        self.rx.try_recv().ok()
    }
}

/// The sending side of [`Events`], owned by the reader task.
struct EventsSender {
    tx: mpsc::Sender<Value>,
    lost: Arc<std::sync::atomic::AtomicBool>,
    notify: Arc<tokio::sync::Notify>,
}

impl EventsSender {
    /// Pushes a notification; when the channel is full, flags the loss (the
    /// reader sees `ResyncRequired`) instead of blocking the socket.
    fn push(&self, v: Value) {
        if self.tx.try_send(v).is_err() {
            self.flag_loss();
        }
    }

    fn flag_loss(&self) {
        self.lost.store(true, Ordering::SeqCst);
        self.notify.notify_one();
    }
}

fn events_channel() -> (EventsSender, Events) {
    let (tx, rx) = mpsc::channel(EVENTS_CAPACITY);
    let lost = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let notify = Arc::new(tokio::sync::Notify::new());
    (EventsSender { tx, lost: lost.clone(), notify: notify.clone() }, Events { rx, lost, notify })
}

impl Client {
    /// Connects to the core of `data_dir` and performs the `hello` handshake
    /// with `source` (`"tui"`, `"cli"`…). One attempt; see
    /// [`Client::connect_waiting`] for the retrying loop of a client that
    /// stays up (`specifications/tui.md`, section 10).
    ///
    /// Before anything is sent, the program on the socket is verified to be
    /// our core by its code signature (`nm_signing::verify_core`); the check
    /// may read the peer's binary from disk, so it runs on the blocking pool.
    pub async fn connect_once(data_dir: &Path, source: &str) -> Result<Client, ClientError> {
        Self::connect_with_limit(data_dir, source, MAX_LINE).await
    }

    /// [`Client::connect_once`] with another limit on the length of a line
    /// (the tests use a small one).
    async fn connect_with_limit(data_dir: &Path, source: &str, max_line: usize) -> Result<Client, ClientError> {
        let path = data_dir.join(paths::SOCKET);
        let stream = UnixStream::connect(&path).await.map_err(|_| ClientError::CoreAbsent { path: path.clone() })?;
        {
            use std::os::unix::io::AsRawFd;
            let token = nm_signing::peer_audit_token(stream.as_raw_fd())?;
            // Rust note: `spawn_blocking` runs a synchronous function on a
            // thread pool made for blocking work; `move` hands it the token
            // (a plain array, copied).
            let check = tokio::task::spawn_blocking(move || nm_signing::verify_core(&token)).await;
            match check {
                Ok(Ok(())) => {}
                Ok(Err(why)) => return Err(ClientError::NotOurCore { path, why }),
                Err(e) => return Err(ClientError::Io(e.into())),
            }
        }
        let (reader, writer) = stream.into_split();
        let pending: PendingTable = Arc::new(Mutex::new(HashMap::new()));
        let dead = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let dead_error: Arc<std::sync::Mutex<Option<ClientError>>> = Arc::new(std::sync::Mutex::new(None));
        let (tx, events) = events_channel();
        let last_position = Arc::new(std::sync::Mutex::new(None));
        tokio::spawn(reader_task(BufReader::new(reader), max_line, pending.clone(), last_position.clone(), dead.clone(), dead_error.clone(), tx));
        let client = Client {
            writer: Arc::new(Mutex::new(BufWriter::new(writer))),
            pending,
            next_id: Arc::new(AtomicU64::new(1)),
            events: Arc::new(std::sync::Mutex::new(Some(events))),
            last_position,
            dead,
            dead_error,
        };
        let _: nm_api::HelloResult = client
            .call(
                method::HELLO,
                nm_api::HelloParams { protocol_version: nm_api::PROTOCOL_VERSION, client: Some(source.to_string()) },
            )
            .await?;
        Ok(client)
    }

    /// Connects, retrying every second while the core is absent or in a
    /// maintenance that ends by itself (`mise-a-jour.md`, section 5: "TUI:
    /// waiting message, a new attempt every second"). `note` is told of each
    /// failed attempt, to show it. A refusal that no retry can fix (the
    /// socket is not served by our core, a database newer than this core)
    /// returns an error; this function otherwise never returns.
    pub async fn connect_waiting(data_dir: &Path, source: &str, mut note: impl FnMut(&ClientError)) -> Result<Client, ClientError> {
        loop {
            match Self::connect_once(data_dir, source).await {
                Ok(client) => return Ok(client),
                Err(e) if e.is_retriable() => {
                    note(&e);
                    tokio::time::sleep(Duration::from_secs(1)).await;
                }
                Err(e) => return Err(e),
            }
        }
    }

    /// A typed call: the method name always comes from a constant of
    /// `nm_api::method`, never a string written at the call. Fails after
    /// [`CALL_TIMEOUT`].
    ///
    /// Rust note: `P: Serialize` / `R: DeserializeOwned` are trait bounds:
    /// any type that can be turned to and from JSON. The params go through
    /// `Value` so that a struct and a `json!` macro both work.
    pub async fn call<P: Serialize, R: DeserializeOwned>(&self, method: &'static str, params: P) -> Result<R, ClientError> {
        let value = self.call_value(method, serde_json::to_value(params).map_err(|e| ClientError::Invalid(e.to_string()))?).await?;
        serde_json::from_value(value).map_err(|e| ClientError::Invalid(format!("{method}: {e}")))
    }

    /// The same, with the result left as a `Value`.
    pub async fn call_value(&self, method: &'static str, params: Value) -> Result<Value, ClientError> {
        self.send(method, params).await?.wait(Some(CALL_TIMEOUT)).await
    }

    /// Writes the request and returns at once, before the answer: see
    /// [`PendingCall`]. Two `send`s awaited one after the other reach the
    /// core in that order.
    pub async fn send(&self, method: &'static str, params: Value) -> Result<PendingCall, ClientError> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        self.pending.lock().await.insert(id, tx);
        // Checked *after* the insertion: the reader task marks the
        // connection dead before failing the pending calls, so either it
        // sees this entry and fails it, or this check sees it dead — a call
        // can never wait for an answer that will not come.
        if self.dead.load(Ordering::SeqCst) {
            self.pending.lock().await.remove(&id);
            return Err(self.dead_error().unwrap_or(ClientError::Closed));
        }
        let written = {
            let mut writer = self.writer.lock().await;
            let request = serde_json::json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
            // One request per line, as the protocol requires.
            let mut line = request.to_string();
            line.push('\n');
            match writer.write_all(line.as_bytes()).await {
                Ok(()) => writer.flush().await,
                Err(e) => Err(e),
            }
        };
        if let Err(e) = written {
            self.pending.lock().await.remove(&id);
            return Err(ClientError::Io(e));
        }
        Ok(PendingCall { id, rx, pending: self.pending.clone() })
    }

    /// Takes the stream of the core's events (once; `None` after). Each is
    /// the raw notification, as the core sent it — `Event` parses from it.
    ///
    /// Rust note: taking the stream lets the caller `recv` it in a
    /// `tokio::select!` loop without locking.
    pub fn take_events(&mut self) -> Option<Events> {
        self.events.lock().unwrap().take()
    }

    /// The last event position this connection saw; `None` before the first
    /// event. To be passed as `since` when resubscribing after a reconnect
    /// (`evenements.md`, section 4).
    pub fn last_position(&self) -> Option<Position> {
        self.last_position.lock().unwrap().clone()
    }

    /// Sets the position from the `subscribe` answer, unless an event
    /// already set one: the reader task may read the first events (or the
    /// replayed ones) before the caller gets the answer, and moving the
    /// position back would make the next event look like a gap.
    pub fn set_last_position(&self, position: Position) {
        let mut last = self.last_position.lock().unwrap();
        if last.is_none() {
            *last = Some(position);
        }
    }

    /// Whether the reader task saw the connection die.
    pub fn is_dead(&self) -> bool {
        self.dead.load(Ordering::SeqCst)
    }

    /// Why the connection died, when the reader task saw it.
    pub fn dead_error(&self) -> Option<ClientError> {
        self.dead_error.lock().unwrap().clone()
    }
}

/// The notification pushed when events were lost: `ResyncRequired`, in the
/// wire shape (`{"jsonrpc":"2.0","method":"ResyncRequired","params":{}}`).
fn resync_notification() -> Value {
    let mut v = serde_json::to_value(Event::ResyncRequired {}).expect("plain enum");
    v.as_object_mut().unwrap().insert("jsonrpc".into(), Value::String("2.0".into()));
    v
}

/// Whether the event at `position` shows that events were lost after
/// `last`: another epoch (the core restarted), or a number further than the
/// next one. A number at or before `last` is a replayed or repeated event,
/// not a loss (`evenements.md`, sections 3 and 4).
pub fn is_gap(last: Option<&Position>, position: &Position) -> bool {
    match last {
        None => false,
        Some(l) => l.epoch != position.epoch || position.seq > l.seq + 1,
    }
}

/// Reads one line of at most `max` bytes: `Ok(None)` at the end of the
/// stream, an error when the line is longer.
///
/// Rust note: `take` wraps a reader and stops it after a number of bytes;
/// `read_line` on it stops at the newline or at that limit.
async fn read_limited(reader: &mut BufReader<tokio::net::unix::OwnedReadHalf>, max: usize, line: &mut String) -> Result<Option<()>, ClientError> {
    line.clear();
    let n = (&mut *reader).take(max as u64 + 1).read_line(line).await?;
    if n == 0 {
        return Ok(None);
    }
    if line.len() > max && !line.ends_with('\n') {
        return Err(ClientError::Invalid(format!("a line longer than {max} bytes")));
    }
    Ok(Some(()))
}

/// Reads the socket line by line and routes each line: responses to the
/// pending call of their `id`, notifications to the events channel.
///
/// A notification without an `id` that carries an `error` is the closing line
/// of a maintenance (`update.rs` of the core): every pending call fails with
/// [`ClientError::Maintenance`], the connection is marked dead and the task
/// ends, which closes the events channel.
///
/// Events are checked for gaps ([`is_gap`]): events lost are replaced by
/// `ResyncRequired`, as are the ones that do not fit in a full channel.
async fn reader_task(
    mut reader: BufReader<tokio::net::unix::OwnedReadHalf>,
    max_line: usize,
    pending: PendingTable,
    last_position: Arc<std::sync::Mutex<Option<Position>>>,
    dead: Arc<std::sync::atomic::AtomicBool>,
    dead_error: Arc<std::sync::Mutex<Option<ClientError>>>,
    events: EventsSender,
) {
    let mut line = String::new();
    let end = loop {
        match read_limited(&mut reader, max_line, &mut line).await {
            Ok(Some(())) => {}
            Ok(None) => break ClientError::Closed,
            Err(e) => break e,
        }
        let value: Value = match serde_json::from_str(line.trim_end()) {
            Ok(v) => v,
            Err(e) => break ClientError::Invalid(e.to_string()),
        };
        if let Some(id) = value.get("id").and_then(Value::as_u64) {
            // A response: route it to the waiting call.
            let tx = pending.lock().await.remove(&id);
            if let Some(tx) = tx {
                let result = match serde_json::from_value::<nm_api::Response>(value) {
                    Ok(r) => match r.error {
                        Some(e) => Err(ClientError::from_rpc(e)),
                        None => Ok(r.result.unwrap_or(Value::Null)),
                    },
                    Err(e) => Err(ClientError::Invalid(e.to_string())),
                };
                // A closed receiver means the caller timed out: drop the answer.
                let _ = tx.send(result);
            }
            continue;
        }
        // A notification.
        if let Some(error) = value.get("error") {
            // The closing line of a maintenance, without an `id`.
            if let Ok(e) = serde_json::from_value::<RpcError>(error.clone()) {
                break ClientError::from_rpc(e);
            }
            continue;
        }
        // An event: `{"method": …, "params": {…, "epoch": …, "seq": …}}`.
        let position = value.get("params").and_then(|p| {
            let epoch = p.get("epoch")?.as_str()?.to_string();
            let seq = p.get("seq")?.as_u64()?;
            Some(Position { epoch, seq })
        });
        if let Some(position) = position {
            let mut last = last_position.lock().unwrap();
            if is_gap(last.as_ref(), &position) {
                events.flag_loss();
            }
            // Never backwards: a replayed event is older than the position.
            let newer = match last.as_ref() {
                Some(l) => l.epoch != position.epoch || position.seq > l.seq,
                None => true,
            };
            if newer {
                *last = Some(position);
            }
        }
        // Every notification with a method is forwarded as the raw line: a
        // one-shot client (the CLI's `watch`) prints it as the core sent it,
        // the TUI skips the ones its version does not know.
        if value.get("method").is_some() {
            events.push(value);
        }
    };
    // The connection is dead: marked first, then the pending calls fail
    // (see `Client::send` for why in this order).
    *dead_error.lock().unwrap() = Some(end.clone());
    dead.store(true, Ordering::SeqCst);
    fail_all(&pending, end).await;
}

/// Fails every pending call, e.g. when the connection closes.
async fn fail_all(pending: &PendingTable, error: ClientError) {
    let senders: Vec<_> = pending.lock().await.drain().map(|(_, tx)| tx).collect();
    for tx in senders {
        let _ = tx.send(Err(error.clone()));
    }
}

impl Clone for ClientError {
    fn clone(&self) -> Self {
        match self {
            ClientError::CoreAbsent { path } => ClientError::CoreAbsent { path: path.clone() },
            ClientError::Io(e) => ClientError::Io(std::io::Error::new(e.kind(), e.to_string())),
            ClientError::Closed => ClientError::Closed,
            ClientError::NotOurCore { path, why } => ClientError::NotOurCore { path: path.clone(), why: why.clone() },
            ClientError::Rpc { code, message, data } => ClientError::Rpc { code: *code, message: message.clone(), data: data.clone() },
            ClientError::Maintenance(m) => ClientError::Maintenance(m.clone()),
            ClientError::Timeout => ClientError::Timeout,
            ClientError::Invalid(m) => ClientError::Invalid(m.clone()),
        }
    }
}

/// A blocking façade over the async [`Client`], for one-shot programs like
/// the CLI: one current-thread runtime, one call at a time (`specifications/tui.md`,
/// section 5.2, phase 7). The errors are mapped by `map`, so each program
/// keeps its own messages and exit codes.
pub mod blocking {
    use super::{Client, ClientError, Duration, Events};
    use serde_json::Value;
    use std::path::Path;

    /// A connected client on its own single-threaded runtime.
    pub struct Blocking {
        rt: tokio::runtime::Runtime,
        client: Client,
        events: Events,
        map: fn(ClientError) -> anyhow::Error,
    }

    /// Connects with `source` (`"cli"`, `"tui"`…). With `wait`, a transient
    /// maintenance is retried every second and `note` is told of each attempt;
    /// anything else returns at once. `map` turns a [`ClientError`] into the
    /// program's own error (message, exit code).
    pub fn connect(
        data_dir: &Path,
        source: &str,
        wait: bool,
        mut note: impl FnMut(&ClientError),
        map: fn(ClientError) -> anyhow::Error,
    ) -> anyhow::Result<Blocking> {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
        let mut client = rt
            .block_on(async {
                if !wait {
                    return Client::connect_once(data_dir, source).await;
                }
                loop {
                    match Client::connect_once(data_dir, source).await {
                        Ok(c) => return Ok(c),
                        // Only a maintenance that ends by itself is waited
                        // for; a newer schema needs the user, not a retry.
                        Err(e) if matches!(&e, ClientError::Maintenance(m) if m.is_transient()) => {
                            note(&e);
                            tokio::time::sleep(Duration::from_secs(1)).await;
                        }
                        Err(e) => return Err(e),
                    }
                }
            })
            .map_err(map)?;
        let events = client.take_events().ok_or_else(|| map(ClientError::Closed))?;
        Ok(Blocking { rt, client, events, map })
    }

    impl Blocking {
        /// A call, its result as a `Value`. No deadline: a one-shot
        /// program waits as long as the operation takes (probing a slow
        /// server, a garbage collection of the raw store, an AI run), as the
        /// CLI always did; the user stops it with ctrl-c.
        pub fn call(&mut self, method: &'static str, params: Value) -> anyhow::Result<Value> {
            let client = self.client.clone();
            self.rt.block_on(async move { client.send(method, params).await?.wait(None).await }).map_err(self.map)
        }

        /// A call that keeps the events received while waiting for the
        /// answer (an AI run's first fragments can come before it).
        pub fn call_keeping_events(&mut self, method: &'static str, params: Value) -> anyhow::Result<(Value, Vec<Value>)> {
            let _ = self.drain_events();
            let result = self.call(method, params)?;
            Ok((result, self.drain_events()))
        }

        /// The next event line, as the core sent it (for `watch`-style
        /// following). When the connection died, the error says why.
        pub fn read_event_line(&mut self) -> anyhow::Result<String> {
            let line = self.rt.block_on(async {
                match self.events.recv().await {
                    Some(v) => Ok(serde_json::to_string(&v).unwrap_or_default()),
                    None => Err(self.client.dead_error().unwrap_or(ClientError::Closed)),
                }
            });
            line.map_err(self.map)
        }

        /// The events waiting on the channel.
        fn drain_events(&mut self) -> Vec<Value> {
            let mut out = Vec::new();
            while let Some(v) = self.events.try_recv() {
                out.push(v);
            }
            out
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader as TokioBufReader};
    use tokio::net::UnixListener;

    /// A fake core on a temporary socket: `script` is answered line by line
    /// to each request line received (a `Vec` of lines to write, in order,
    /// whatever the request), then the connection stays open for events.
    /// Returns the socket path.
    async fn fake_core(script: Vec<String>) -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("core.sock");
        let listener = UnixListener::bind(&path).unwrap();
        tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let (reader, mut writer) = stream.into_split();
            let mut lines = TokioBufReader::new(reader).lines();
            let mut script = script.into_iter();
            while let Ok(Some(_request)) = lines.next_line().await {
                if let Some(answer) = script.next() {
                    writer.write_all(answer.as_bytes()).await.unwrap();
                    writer.write_all(b"\n").await.unwrap();
                    writer.flush().await.unwrap();
                }
            }
        });
        (dir, path)
    }

    fn hello_ok() -> String {
        serde_json::json!({"jsonrpc": "2.0", "id": 1, "result": {"protocol_version": 1, "core_version": "test"}}).to_string()
    }

    #[tokio::test]
    async fn hello_then_a_typed_call() {
        let pong = serde_json::json!({"jsonrpc": "2.0", "id": 2, "result": "pong"}).to_string();
        let (dir, _path) = fake_core(vec![hello_ok(), pong]).await;
        let client = Client::connect_once(dir.path(), "test").await.unwrap();
        let answer: String = client.call(method::PING, serde_json::json!({})).await.unwrap();
        assert_eq!(answer, "pong");
    }

    #[tokio::test]
    async fn responses_are_matched_by_id_not_by_order() {
        // The second request is answered first.
        let r2 = serde_json::json!({"jsonrpc": "2.0", "id": 3, "result": "second"}).to_string();
        let r1 = serde_json::json!({"jsonrpc": "2.0", "id": 2, "result": "first"}).to_string();
        let (_dir, _path) = fake_core(vec![hello_ok(), r2, r1]).await;
        let client = Client::connect_once(_dir.path(), "test").await.unwrap();
        let a = client.call_value(method::PING, serde_json::json!({}));
        let b = client.call_value(method::PING, serde_json::json!({}));
        let (a, b) = tokio::join!(a, b);
        assert_eq!(a.unwrap(), serde_json::json!("first"));
        assert_eq!(b.unwrap(), serde_json::json!("second"));
    }

    #[tokio::test]
    async fn events_arrive_on_the_channel_and_a_gap_asks_for_a_resync() {
        let mut script = vec![hello_ok()];
        // A subscribe answer, then two events with a hole between them (4, 6).
        script.push(serde_json::json!({"jsonrpc":"2.0","id":2,"result":{"epoch":"e1","seq":4,"replayed":false}}).to_string());
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("core.sock");
        let listener = UnixListener::bind(&path).unwrap();
        tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let (reader, mut writer) = stream.into_split();
            let mut lines = TokioBufReader::new(reader).lines();
            let mut script = script.into_iter();
            let mut script_left = 2; // hello + subscribe answers
            while let Ok(Some(_req)) = lines.next_line().await {
                if let Some(answer) = script.next() {
                    writer.write_all(answer.as_bytes()).await.unwrap();
                    writer.write_all(b"\n").await.unwrap();
                    script_left -= 1;
                }
                // After the subscribe, push the two events with a gap.
                if script_left == 0 {
                    for (seq, thread) in [(4, 1), (6, 2)] {
                        let ev = serde_json::json!({"method":"ThreadChanged","params":{"epoch":"e1","seq":seq,"thread_id":thread,"folder_ids":[1]}});
                        writer.write_all(ev.to_string().as_bytes()).await.unwrap();
                        writer.write_all(b"\n").await.unwrap();
                    }
                    writer.flush().await.unwrap();
                    // Keep the connection open a moment so the client reads them.
                    tokio::time::sleep(Duration::from_millis(200)).await;
                }
            }
        });
        let mut client = Client::connect_once(dir.path(), "test").await.unwrap();
        client.set_last_position(Position { epoch: "e1".into(), seq: 3 });
        let _: nm_api::SubscribeResult = client.call(method::SUBSCRIBE, nm_api::SubscribeParams { since: None }).await.unwrap();
        let mut events = client.take_events().unwrap();
        let as_event = |v: Value| serde_json::from_value::<Event>(v).unwrap();
        // Three notifications: the two events and the resync of the hole
        // (the resync may come first: it is given as soon as it is known).
        let mut got = Vec::new();
        for _ in 0..3 {
            got.push(as_event(events.recv().await.unwrap()));
        }
        let resync = got.iter().position(|e| matches!(e, Event::ResyncRequired {})).expect("a resync for the hole");
        let second = got.iter().position(|e| matches!(e, Event::ThreadChanged { thread_id: 2, .. })).unwrap();
        assert!(got.iter().any(|e| matches!(e, Event::ThreadChanged { thread_id: 1, .. })), "{got:?}");
        assert!(resync < second, "the resync comes before the event after the hole: {got:?}");
    }

    #[test]
    fn a_replayed_or_repeated_event_is_not_a_gap() {
        let at = |epoch: &str, seq| Position { epoch: epoch.into(), seq };
        assert!(!is_gap(None, &at("e1", 9)), "the first event");
        assert!(!is_gap(Some(&at("e1", 4)), &at("e1", 5)), "the next one");
        // The subscribe answer gives the current position (4218) before the
        // replayed events (4212…): older numbers are no loss.
        assert!(!is_gap(Some(&at("e1", 4218)), &at("e1", 4212)));
        assert!(!is_gap(Some(&at("e1", 4)), &at("e1", 4)));
        assert!(is_gap(Some(&at("e1", 4)), &at("e1", 6)), "a hole");
        assert!(is_gap(Some(&at("e1", 4)), &at("e2", 1)), "another run of the core");
    }

    #[tokio::test]
    async fn the_subscribe_position_never_moves_an_event_position_back() {
        let (dir, _path) = fake_core(vec![hello_ok()]).await;
        let client = Client::connect_once(dir.path(), "test").await.unwrap();
        *client.last_position.lock().unwrap() = Some(Position { epoch: "e1".into(), seq: 10 });
        client.set_last_position(Position { epoch: "e1".into(), seq: 7 });
        assert_eq!(client.last_position().unwrap().seq, 10);
    }

    /// A fake core that answers `hello`, then pushes `count` events at once
    /// and keeps the connection open.
    async fn flooding_core(count: u64) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("core.sock");
        let listener = UnixListener::bind(&path).unwrap();
        tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let (reader, mut writer) = stream.into_split();
            let mut lines = TokioBufReader::new(reader).lines();
            if let Ok(Some(_)) = lines.next_line().await {
                writer.write_all(format!("{}\n", hello_ok()).as_bytes()).await.unwrap();
            }
            for seq in 1..=count {
                let ev = serde_json::json!({"method":"ThreadChanged","params":{"epoch":"e1","seq":seq,"thread_id":seq,"folder_ids":[1]}});
                writer.write_all(format!("{ev}\n").as_bytes()).await.unwrap();
            }
            writer.flush().await.unwrap();
            tokio::time::sleep(Duration::from_secs(5)).await;
        });
        dir
    }

    #[tokio::test]
    async fn a_full_channel_gives_a_resync_even_with_nothing_after() {
        // More events than the channel holds, and the client reads none
        // until they are all sent: the ones that did not fit are lost, and
        // the stream says so with a resync — not silently.
        let dir = flooding_core(EVENTS_CAPACITY as u64 + 50).await;
        let mut client = Client::connect_once(dir.path(), "test").await.unwrap();
        tokio::time::sleep(Duration::from_millis(300)).await;
        let mut events = client.take_events().unwrap();
        let mut resyncs = 0;
        let mut total = 0;
        while let Ok(Some(v)) = tokio::time::timeout(Duration::from_millis(200), events.recv()).await {
            total += 1;
            if matches!(serde_json::from_value::<Event>(v).unwrap(), Event::ResyncRequired {}) {
                resyncs += 1;
            }
        }
        assert!(resyncs >= 1, "a resync among {total} notifications");
        assert!(total <= EVENTS_CAPACITY + 1, "{total}");
    }

    #[tokio::test]
    async fn an_unknown_event_is_forwarded_raw() {
        // `nicemailer watch` prints every notification as the core sent it,
        // even one this version does not know.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("core.sock");
        let listener = UnixListener::bind(&path).unwrap();
        tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let (reader, mut writer) = stream.into_split();
            let mut lines = TokioBufReader::new(reader).lines();
            if let Ok(Some(_)) = lines.next_line().await {
                writer.write_all(format!("{}\n", hello_ok()).as_bytes()).await.unwrap();
                writer.write_all(b"{\"jsonrpc\":\"2.0\",\"method\":\"FutureEvent\",\"params\":{\"x\":1}}\n").await.unwrap();
                writer.flush().await.unwrap();
            }
            tokio::time::sleep(Duration::from_secs(2)).await;
        });
        let mut client = Client::connect_once(dir.path(), "test").await.unwrap();
        let mut events = client.take_events().unwrap();
        let v = events.recv().await.unwrap();
        assert_eq!(v["method"], "FutureEvent");
    }

    #[tokio::test]
    async fn a_line_too_long_ends_the_connection() {
        let long = serde_json::json!({"jsonrpc": "2.0", "id": 2, "result": "x".repeat(10_000)}).to_string();
        let (dir, _path) = fake_core(vec![hello_ok(), long]).await;
        let client = Client::connect_with_limit(dir.path(), "test", 1_000).await.unwrap();
        let err = client.call_value(method::PING, serde_json::json!({})).await.unwrap_err();
        assert!(matches!(&err, ClientError::Invalid(m) if m.contains("longer")), "{err:?}");
        assert!(client.is_dead());
        // Later calls fail at once, with the reason.
        let err = client.call_value(method::PING, serde_json::json!({})).await.unwrap_err();
        assert!(matches!(err, ClientError::Invalid(_)), "{err:?}");
    }

    #[tokio::test]
    async fn requests_sent_one_after_the_other_reach_the_core_in_that_order() {
        // `send` returns once the line is written: the TUI writes its
        // requests in the order `update` produced them (update_draft, then
        // close_draft), and the core answers them in that order.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("core.sock");
        let listener = UnixListener::bind(&path).unwrap();
        let (seen_tx, mut seen_rx) = mpsc::unbounded_channel::<String>();
        tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let (reader, mut writer) = stream.into_split();
            let mut lines = TokioBufReader::new(reader).lines();
            while let Ok(Some(l)) = lines.next_line().await {
                let v: Value = serde_json::from_str(&l).unwrap();
                let _ = seen_tx.send(v["method"].as_str().unwrap().to_string());
                let answer = if v["method"] == "hello" {
                    serde_json::json!({"jsonrpc":"2.0","id":v["id"],"result":{"protocol_version":1,"core_version":"test"}})
                } else {
                    serde_json::json!({"jsonrpc":"2.0","id":v["id"],"result":null})
                };
                writer.write_all(format!("{answer}\n").as_bytes()).await.unwrap();
            }
        });
        let client = Client::connect_once(dir.path(), "test").await.unwrap();
        let a = client.send(method::UPDATE_DRAFT, serde_json::json!({})).await.unwrap();
        let b = client.send(method::CLOSE_DRAFT, serde_json::json!({})).await.unwrap();
        let (a, b) = tokio::join!(a.wait(None), b.wait(None));
        a.unwrap();
        b.unwrap();
        assert_eq!(seen_rx.recv().await.unwrap(), "hello");
        assert_eq!(seen_rx.recv().await.unwrap(), method::UPDATE_DRAFT);
        assert_eq!(seen_rx.recv().await.unwrap(), method::CLOSE_DRAFT);
    }

    #[test]
    fn a_maintenance_that_needs_the_user_is_not_retried() {
        let m = |reason| nm_api::Maintenance { reason, from: None, to: None, at: None, since: 0, message: None };
        assert!(ClientError::Maintenance(m(nm_api::MaintenanceReason::Update)).is_retriable());
        assert!(ClientError::Maintenance(m(nm_api::MaintenanceReason::Migration)).is_retriable());
        assert!(!ClientError::Maintenance(m(nm_api::MaintenanceReason::NewerSchema)).is_retriable());
        assert!(!ClientError::Maintenance(m(nm_api::MaintenanceReason::MigrationFailed)).is_retriable());
    }

    #[tokio::test]
    async fn a_maintenance_response_is_typed_and_a_closing_line_kills_the_connection() {
        let maintenance = serde_json::json!({"jsonrpc":"2.0","id":2,"error":{"code":1003,"message":"Updating NiceMailer…","data":{"reason":"update"}}}).to_string();
        let (_dir, _path) = fake_core(vec![hello_ok(), maintenance]).await;
        let client = Client::connect_once(_dir.path(), "test").await.unwrap();
        let err = client.call_value(method::PING, serde_json::json!({})).await.unwrap_err();
        assert!(matches!(&err, ClientError::Maintenance(m) if m.message.as_deref().unwrap_or("").contains("Updating")), "{err:?}");

        // The closing line without an id: pending calls fail, the channel closes.
        let closing = serde_json::json!({"jsonrpc":"2.0","error":{"code":1003,"message":"Updating NiceMailer…","data":{"reason":"update"}}}).to_string();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("core.sock");
        let listener = UnixListener::bind(&path).unwrap();
        tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let (reader, mut writer) = stream.into_split();
            let mut lines = TokioBufReader::new(reader).lines();
            if let Ok(Some(_)) = lines.next_line().await {
                writer.write_all(hello_ok().as_bytes()).await.unwrap();
                writer.write_all(b"\n").await.unwrap();
            }
            if let Ok(Some(_)) = lines.next_line().await {
                // No answer to the ping; the closing line arrives instead.
                writer.write_all(closing.as_bytes()).await.unwrap();
                writer.write_all(b"\n").await.unwrap();
                writer.flush().await.unwrap();
            }
        });
        let client = Client::connect_once(dir.path(), "test").await.unwrap();
        let err = client.call_value(method::PING, serde_json::json!({})).await.unwrap_err();
        assert!(matches!(err, ClientError::Maintenance(_)), "{err:?}");
        assert!(client.is_dead());
        // The events channel ends with the connection.
        let mut client = client;
        assert!(client.take_events().unwrap().recv().await.is_none());
        // Later calls fail at once, with the reason of the end.
        let err = client.call_value(method::PING, serde_json::json!({})).await.unwrap_err();
        assert!(matches!(err, ClientError::Maintenance(_)), "{err:?}");
    }

    #[tokio::test]
    async fn a_missing_socket_says_how_to_start_the_core() {
        let dir = tempfile::tempdir().unwrap();
        let err = Client::connect_once(dir.path(), "tui").await.err().unwrap();
        let text = err.to_string();
        assert!(text.contains("nicemailer core start") && text.contains("make core"), "{text}");
        assert!(err.is_retriable());
    }

    #[tokio::test]
    async fn an_rpc_error_keeps_its_code_message_and_reason() {
        let not_found = serde_json::json!({"jsonrpc":"2.0","id":2,"error":{"code":1001,"message":"no such thread","data":{"reason":"not_found","detail":"42"}}}).to_string();
        let (_dir, _path) = fake_core(vec![hello_ok(), not_found]).await;
        let client = Client::connect_once(_dir.path(), "test").await.unwrap();
        let err = client.call_value(method::GET_THREAD, serde_json::json!({"thread_id":42})).await.unwrap_err();
        let rpc = err.rpc().unwrap();
        assert_eq!(rpc.code, 1001);
        assert_eq!(rpc.reason(), Some("not_found"));
        assert_eq!(rpc.message, "no such thread");
    }

    #[tokio::test]
    async fn a_dead_server_makes_calls_fail_as_closed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("core.sock");
        let listener = UnixListener::bind(&path).unwrap();
        tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let (reader, mut writer) = stream.into_split();
            let mut lines = TokioBufReader::new(reader).lines();
            if let Ok(Some(_)) = lines.next_line().await {
                writer.write_all(hello_ok().as_bytes()).await.unwrap();
                writer.write_all(b"\n").await.unwrap();
                writer.flush().await.unwrap();
            }
            // Closes without answering the next call.
            drop(writer);
            drop(lines);
        });
        let client = Client::connect_once(dir.path(), "test").await.unwrap();
        let err = client.call_value(method::PING, serde_json::json!({})).await.unwrap_err();
        assert!(matches!(err, ClientError::Closed), "{err:?}");
    }
}
