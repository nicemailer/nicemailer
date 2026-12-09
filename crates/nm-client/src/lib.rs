//! Asynchronous client of the core's socket (`specifications/tui.md`,
//! section 5.2), shared by the TUI (`nm-tui`) and the CLI (`nm-cli`). It
//! connects to the socket of a data directory, verifies the core's code
//! signature before anything is sent, performs `hello`, and runs typed calls
//! on tokio, with several calls in flight on one connection and the core's
//! events pushed to a bounded queue while the caller is busy drawing.
//!
//! Transport: JSON-RPC 2.0 over a Unix socket, one JSON object per line
//! (`crates/nm-api/src/lib.rs`). Responses are matched to requests by `id`;
//! lines without an `id` are notifications (events, or the closing line of a
//! maintenance).

pub mod launchd;

use std::collections::{HashMap, VecDeque};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use nm_api::{Event, Position, RpcError, error_code, method, paths};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader, BufWriter};
use tokio::net::UnixStream;
use tokio::sync::{Notify, mpsc, oneshot};
use tokio::task::AbortHandle;

/// How long a call may take before it fails (`specifications/tui.md`,
/// section 10: 30 s, then an error — never a silent queue).
pub const CALL_TIMEOUT: Duration = Duration::from_secs(30);

/// The capacity of the events queue. A client that reads slower than the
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
    /// No answer within the call's timeout.
    #[error("no answer within {} s", .0.as_secs())]
    Timeout(Duration),
    /// The answer or a request was not the JSON the protocol promises.
    #[error("invalid JSON from the core: {0}")]
    Invalid(String),
}

impl ClientError {
    /// An RPC error response, classified: `MAINTENANCE` (1003) becomes
    /// [`ClientError::Maintenance`] only when `data` parses as a typed
    /// [`nm_api::Maintenance`]; an unknown or malformed 1003 falls back to
    /// [`ClientError::Rpc`] so it is never silently coerced into a transient
    /// update that retries forever.
    fn from_rpc(e: RpcError) -> ClientError {
        if e.code == error_code::MAINTENANCE {
            if let Some(mut m) = e.data.clone().and_then(|d| serde_json::from_value::<nm_api::Maintenance>(d).ok()) {
                if m.message.is_none() && !e.message.is_empty() {
                    m.message = Some(e.message);
                }
                return ClientError::Maintenance(m);
            }
        }
        ClientError::Rpc { code: e.code, message: e.message, data: e.data }
    }

    /// The `RpcError` of this error, when it is one: to read its reason
    /// (`nm_api::reason`) and its values.
    pub fn rpc(&self) -> Option<RpcError> {
        match self {
            ClientError::Rpc { code, message, data } => Some(RpcError { code: *code, message: message.clone(), data: data.clone() }),
            _ => None,
        }
    }

    /// Whether the connection attempt may be retried once the core is back: no
    /// core, a closed connection, a timeout during handshake, or a maintenance
    /// that ends by itself. A maintenance that does not (a database newer than
    /// this core) or a signature refusal needs the user, not a retry every
    /// second forever (`mise-a-jour.md`).
    pub fn is_retriable(&self) -> bool {
        match self {
            ClientError::CoreAbsent { .. } | ClientError::Closed | ClientError::Timeout(_) => true,
            ClientError::Maintenance(m) => m.is_transient(),
            _ => false,
        }
    }
}

/// The one-line text of a maintenance, for logs and banners.
fn maintenance_text(m: &nm_api::Maintenance) -> String {
    if let Some(msg) = m.message.as_deref().filter(|s| !s.is_empty()) {
        return format!("the core is in maintenance: {msg}");
    }
    let detail = match m.reason {
        nm_api::MaintenanceReason::Update => "updating NiceMailer, it will be back shortly",
        nm_api::MaintenanceReason::Migration => "upgrading the mailbox, it will be back shortly",
        nm_api::MaintenanceReason::NewerSchema => "this mailbox was upgraded by a newer version of NiceMailer; update NiceMailer",
        nm_api::MaintenanceReason::MigrationFailed => "upgrading the mailbox failed",
    };
    format!("the core is in maintenance: {detail}")
}

/// The longest line the client reads from the core: a line beyond it ends
/// the connection (`ClientError::Invalid`) rather than growing the memory
/// without bound. The core's own limit on what it reads is 16 MiB
/// (`nm-daemon/src/limits.rs`); its answers can be larger (the HTML of a
/// big mail), hence more room here.
pub const MAX_LINE: usize = 64 << 20;

/// Above this capacity, the reader's reusable line buffer is shrunk back so a
/// single multi-megabyte response does not stay pinned for the connection's
/// lifetime.
const LINE_SHRINK_THRESHOLD: usize = 64 * 1024;

/// The table of the calls waiting for their answer, by request id.
///
/// Rust note: `std::sync::Mutex` is preferred over `tokio::sync::Mutex` here
/// because every lock hold is a short in-memory `HashMap` operation with no
/// `.await`, and `PendingCall::drop` can clean up synchronously without
/// spawning a task.
type PendingTable = Arc<StdMutex<HashMap<u64, oneshot::Sender<Result<Value, ClientError>>>>>;

/// One frame handed to the dedicated writer task, with an acknowledgement sent
/// once the bytes are flushed to the socket. Sending complete lines through a
/// writer task keeps NDJSON framing intact even if a caller cancels `send()`
/// mid-flight.
struct WriteRequest {
    bytes: Vec<u8>,
    ack: oneshot::Sender<Result<(), std::io::Error>>,
}

/// Aborts the background reader and writer tasks when the last handle to a
/// connection (`Client` or `Events`) is dropped, preventing leaked tasks and
/// file descriptors.
struct TaskGuard {
    reader: AbortHandle,
    writer: AbortHandle,
}

impl Drop for TaskGuard {
    fn drop(&mut self) {
        self.reader.abort();
        self.writer.abort();
    }
}

/// One connection to the core: typed calls in flight, and the stream of its
/// events.
///
/// Rust note: the writer channel and the table of pending calls are shared
/// through `Arc` because the reader task (which answers the calls) and every
/// clone of `Client` share them; `call` takes `&self`, so several tasks can
/// call at once.
pub struct Client {
    writer: mpsc::Sender<WriteRequest>,
    pending: PendingTable,
    next_id: Arc<AtomicU64>,
    events: Arc<StdMutex<Option<Events>>>,
    /// Last event position seen by the reader task, shared with it.
    last_position: Arc<StdMutex<Option<Position>>>,
    /// Set by the reader task when the connection is dead: later calls fail
    /// at once instead of waiting for their timeout.
    dead: Arc<AtomicBool>,
    /// Why the connection died, when the reader task saw it (a maintenance
    /// closing line, the stream ended): reported by [`Client::dead_error`].
    dead_error: Arc<StdMutex<Option<ClientError>>>,
    /// Keeps the reader and writer tasks alive until every handle drops.
    _tasks: Arc<TaskGuard>,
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
            _tasks: self._tasks.clone(),
        }
    }
}

/// A request written to the socket, whose answer has not come yet: what
/// [`Client::send`] returns. Splitting "write" from "wait" lets a caller
/// write several requests *in order* (the core answers the ordered methods
/// of one connection in the order it reads them) while waiting for their
/// answers concurrently.
///
/// Dropping a `PendingCall` before awaiting it (or cancelling [`PendingCall::wait`])
/// removes its entry from the pending table synchronously so late answers are
/// discarded rather than leaking map entries.
pub struct PendingCall {
    id: u64,
    rx: Option<oneshot::Receiver<Result<Value, ClientError>>>,
    pending: PendingTable,
    done: bool,
}

impl Drop for PendingCall {
    fn drop(&mut self) {
        if !self.done {
            self.pending.lock().unwrap().remove(&self.id);
        }
    }
}

impl PendingCall {
    /// Waits for the answer, at most `timeout` (`None`: as long as it
    /// takes — a one-shot program like the CLI waits for a long operation).
    pub async fn wait(mut self, timeout: Option<Duration>) -> Result<Value, ClientError> {
        let rx = self.rx.take().expect("PendingCall waited once");
        let res = match timeout {
            None => rx.await.unwrap_or(Err(ClientError::Closed)),
            // Rust note: `tokio::time::timeout` wraps the wait in a deadline;
            // on expiry or cancellation, `Drop` removes the pending entry so a
            // late answer is discarded by the reader task.
            Some(limit) => match tokio::time::timeout(limit, rx).await {
                Ok(Ok(result)) => result,
                Ok(Err(_)) => Err(ClientError::Closed),
                Err(_) => Err(ClientError::Timeout(limit)),
            },
        };
        self.pending.lock().unwrap().remove(&self.id);
        self.done = true;
        res
    }
}

/// Shared bounded queue backing [`Events`] and [`EventsSender`].
///
/// Clearing the queue on overflow (and setting `overflowed = true`) avoids
/// livelocking at full capacity under sustained event bursts and discards
/// obsolete pre-resync notifications immediately.
struct EventsInner {
    queue: VecDeque<Value>,
    overflowed: bool,
    closed: bool,
}

/// The stream of the core's events, as raw notifications (`Event` parses
/// from them). Bounded: a client that reads slower than the core emits does
/// not block the core nor grow the memory; when a notification does not fit,
/// the queue clears and yields `ResyncRequired` at the next read — never a
/// silent loss (`evenements.md`, section 1).
pub struct Events {
    inner: Arc<StdMutex<EventsInner>>,
    notify: Arc<Notify>,
    _tasks: Arc<TaskGuard>,
}

impl Events {
    /// The next notification; `None` once the connection is dead and every
    /// notification received was read.
    pub async fn recv(&mut self) -> Option<Value> {
        loop {
            {
                let mut inner = self.inner.lock().unwrap();
                if inner.overflowed {
                    inner.overflowed = false;
                    return Some(resync_notification());
                }
                if let Some(v) = inner.queue.pop_front() {
                    return Some(v);
                }
                if inner.closed {
                    return None;
                }
            }
            // Rust note: `tokio::sync::Notify` stores one permit when
            // `notify_one()` fires before `.await`, so a push between dropping
            // the lock and awaiting wakes this immediately with no lost signal.
            self.notify.notified().await;
        }
    }

    /// A notification already waiting, without blocking.
    pub fn try_recv(&mut self) -> Option<Value> {
        let mut inner = self.inner.lock().unwrap();
        if inner.overflowed {
            inner.overflowed = false;
            return Some(resync_notification());
        }
        inner.queue.pop_front()
    }
}

/// The sending side of [`Events`], owned by the reader task.
struct EventsSender {
    inner: Arc<StdMutex<EventsInner>>,
    notify: Arc<Notify>,
}

impl EventsSender {
    /// Pushes a notification; when the queue is full, clears it and flags
    /// overflow (`ResyncRequired`) instead of blocking the socket or staying
    /// wedged at capacity.
    fn push(&self, v: Value) {
        let mut inner = self.inner.lock().unwrap();
        if inner.queue.len() >= EVENTS_CAPACITY {
            inner.queue.clear();
            inner.overflowed = true;
        } else {
            inner.queue.push_back(v);
        }
        drop(inner);
        self.notify.notify_one();
    }

    /// Pushes `ResyncRequired` at the exact stream position of a sequence gap.
    fn push_resync(&self) {
        self.push(resync_notification());
    }
}

impl Drop for EventsSender {
    fn drop(&mut self) {
        let mut inner = self.inner.lock().unwrap();
        inner.closed = true;
        drop(inner);
        self.notify.notify_one();
    }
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
        let stream = UnixStream::connect(&path).await.map_err(|e| match e.kind() {
            ErrorKind::NotFound | ErrorKind::ConnectionRefused => ClientError::CoreAbsent { path: path.clone() },
            _ => ClientError::Io(e),
        })?;
        {
            use std::os::unix::io::AsRawFd;
            let token = nm_signing::peer_audit_token(stream.as_raw_fd()).map_err(|e| match e.kind() {
                ErrorKind::ConnectionReset | ErrorKind::NotConnected | ErrorKind::BrokenPipe => ClientError::Closed,
                _ => ClientError::Io(e),
            })?;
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
        let pending: PendingTable = Arc::new(StdMutex::new(HashMap::new()));
        let dead = Arc::new(AtomicBool::new(false));
        let dead_error: Arc<StdMutex<Option<ClientError>>> = Arc::new(StdMutex::new(None));
        let last_position = Arc::new(StdMutex::new(None));

        let (write_tx, write_rx) = mpsc::channel::<WriteRequest>(128);
        let writer_handle = tokio::spawn(writer_task(BufWriter::new(writer), write_rx));

        // Create the events channel after spawning both tasks so `Events`
        // also keeps them alive if `Client` is dropped first.
        let events_inner = Arc::new(StdMutex::new(EventsInner { queue: VecDeque::new(), overflowed: false, closed: false }));
        let events_notify = Arc::new(Notify::new());
        let events_tx = EventsSender { inner: events_inner.clone(), notify: events_notify.clone() };
        let reader_handle = tokio::spawn(reader_task(
            BufReader::new(reader),
            max_line,
            pending.clone(),
            last_position.clone(),
            dead.clone(),
            dead_error.clone(),
            events_tx,
        ));
        let tasks = Arc::new(TaskGuard { reader: reader_handle.abort_handle(), writer: writer_handle.abort_handle() });
        let events = Events { inner: events_inner, notify: events_notify, _tasks: tasks.clone() };
        let client = Client {
            writer: write_tx,
            pending,
            next_id: Arc::new(AtomicU64::new(1)),
            events: Arc::new(StdMutex::new(Some(events))),
            last_position,
            dead,
            dead_error,
            _tasks: tasks,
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
        // Serialize before touching the writer task so formatting never stalls
        // other callers and the writer only handles complete NDJSON frames.
        let request = serde_json::json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        let mut bytes = request.to_string().into_bytes();
        bytes.push(b'\n');

        let (tx, rx) = oneshot::channel();
        self.pending.lock().unwrap().insert(id, tx);
        // Construct `PendingCall` now so cancelling `send()` at any `.await`
        // below still runs `PendingCall::drop` and removes `id` from `pending`.
        let mut call = PendingCall { id, rx: Some(rx), pending: self.pending.clone(), done: false };

        // Checked *after* the insertion: the reader task marks the
        // connection dead before failing the pending calls, so either it
        // sees this entry and fails it, or this check sees it dead — a call
        // can never wait for an answer that will not come.
        if self.dead.load(Ordering::SeqCst) {
            return Err(self.dead_error().unwrap_or(ClientError::Closed));
        }

        let (ack_tx, ack_rx) = oneshot::channel();
        let write_result = match self.writer.send(WriteRequest { bytes, ack: ack_tx }).await {
            Ok(()) => match ack_rx.await {
                Ok(res) => res,
                Err(_) => Err(std::io::Error::new(ErrorKind::BrokenPipe, "writer closed")),
            },
            Err(_) => Err(std::io::Error::new(ErrorKind::BrokenPipe, "writer closed")),
        };
        if let Err(e) = write_result {
            // Prefer the reader task's typed reason (e.g. a maintenance
            // closing line) or an error already pushed to `rx` over a raw
            // broken pipe from writing to a closing socket.
            if let Some(err) = self.dead_error() {
                return Err(err);
            }
            if let Some(Ok(Err(err))) = call.rx.as_mut().map(oneshot::Receiver::try_recv) {
                return Err(err);
            }
            return Err(match e.kind() {
                ErrorKind::BrokenPipe | ErrorKind::ConnectionReset | ErrorKind::NotConnected => ClientError::Closed,
                _ => ClientError::Io(e),
            });
        }
        Ok(call)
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

/// Dedicated task writing complete NDJSON lines sequentially to the socket.
/// Because writes happen inside this task rather than in a caller's future,
/// cancelling `Client::send` can never truncate a frame on the wire.
async fn writer_task(mut writer: BufWriter<tokio::net::unix::OwnedWriteHalf>, mut rx: mpsc::Receiver<WriteRequest>) {
    while let Some(req) = rx.recv().await {
        let res = match writer.write_all(&req.bytes).await {
            Ok(()) => writer.flush().await,
            Err(e) => Err(e),
        };
        let failed = res.is_err();
        let _ = req.ack.send(res);
        if failed {
            break;
        }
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
        Some(l) => l.epoch != position.epoch || position.seq > l.seq.saturating_add(1),
    }
}

/// Reads one newline-terminated line of at most `max` bytes into `buf`:
/// `Ok(None)` at clean EOF, `Err(ClientError::Closed)` if EOF splits a partial
/// frame mid-line, and `Err(ClientError::Invalid)` if the line exceeds `max`
/// bytes or is not valid UTF-8.
///
/// Rust note: reading raw bytes with `read_until(b'\n', ...)` avoids false
/// `InvalidData` I/O errors when the `max + 1` byte limit lands inside a
/// multi-byte UTF-8 sequence.
async fn read_limited(reader: &mut BufReader<tokio::net::unix::OwnedReadHalf>, max: usize, buf: &mut Vec<u8>) -> Result<Option<()>, ClientError> {
    buf.clear();
    let n = (&mut *reader).take((max as u64).saturating_add(1)).read_until(b'\n', buf).await?;
    if n == 0 {
        return Ok(None);
    }
    if !buf.ends_with(b"\n") {
        if buf.len() > max {
            return Err(ClientError::Invalid(format!("a line longer than {max} bytes")));
        }
        // Clean bytes without a trailing newline at EOF mean the peer died
        // mid-frame: treat as a closed connection so clients can reconnect.
        return Err(ClientError::Closed);
    }
    if buf.len() > max.saturating_add(1) {
        return Err(ClientError::Invalid(format!("a line longer than {max} bytes")));
    }
    Ok(Some(()))
}

/// Reads the socket line by line and routes each line: responses to the
/// pending call of their `id`, notifications to the events queue.
///
/// A notification without an `id` that carries an `error` (such as the closing
/// line of a maintenance in `update.rs`, or a top-level protocol error) ends
/// the connection with that error: every pending call fails with it, the
/// connection is marked dead and the task ends, closing the events stream.
///
/// Events are checked for gaps ([`is_gap`]): events lost are signalled with
/// `ResyncRequired`, as are the ones that do not fit in a full queue.
async fn reader_task(
    mut reader: BufReader<tokio::net::unix::OwnedReadHalf>,
    max_line: usize,
    pending: PendingTable,
    last_position: Arc<StdMutex<Option<Position>>>,
    dead: Arc<AtomicBool>,
    dead_error: Arc<StdMutex<Option<ClientError>>>,
    events: EventsSender,
) {
    let mut buf = Vec::new();
    let end = loop {
        match read_limited(&mut reader, max_line, &mut buf).await {
            Ok(Some(())) => {}
            Ok(None) => break ClientError::Closed,
            Err(e) => break e,
        }
        let line = match std::str::from_utf8(&buf) {
            Ok(s) => s.trim_end(),
            Err(e) => break ClientError::Invalid(e.to_string()),
        };
        if line.is_empty() {
            continue;
        }
        let value: Value = match serde_json::from_str(line) {
            Ok(v) => v,
            Err(e) => break ClientError::Invalid(e.to_string()),
        };
        if buf.capacity() > LINE_SHRINK_THRESHOLD {
            buf = Vec::new();
        }
        if let Some(id) = value.get("id").and_then(Value::as_u64) {
            // A response: route it to the waiting call.
            let tx = pending.lock().unwrap().remove(&id);
            if let Some(tx) = tx {
                let result = match serde_json::from_value::<nm_api::Response>(value) {
                    Ok(r) => match r.error {
                        Some(e) => Err(ClientError::from_rpc(e)),
                        None => Ok(r.result.unwrap_or(Value::Null)),
                    },
                    Err(e) => Err(ClientError::Invalid(e.to_string())),
                };
                // A closed receiver means the caller timed out or cancelled: drop the answer.
                let _ = tx.send(result);
            }
            continue;
        }
        // A notification (or an error without a request id).
        if let Some(error) = value.get("error").filter(|v| !v.is_null()) {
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
            let gap = is_gap(last.as_ref(), &position);
            // Never backwards: a replayed event is older than the position.
            let newer = match last.as_ref() {
                Some(l) => l.epoch != position.epoch || position.seq > l.seq,
                None => true,
            };
            if newer {
                *last = Some(position);
            }
            drop(last);
            if gap {
                events.push_resync();
            }
        }
        // Every notification with a method is forwarded: `nicemailer watch`
        // prints even unknown future events, while the TUI skips them.
        if value.get("method").is_some() {
            events.push(value);
        }
    };
    // The connection is dead: marked first, then the pending calls fail
    // (see `Client::send` for why in this order).
    *dead_error.lock().unwrap() = Some(end.clone());
    dead.store(true, Ordering::SeqCst);
    fail_all(&pending, end);
}

/// Fails every pending call, e.g. when the connection closes.
fn fail_all(pending: &PendingTable, error: ClientError) {
    let senders: Vec<_> = pending.lock().unwrap().drain().map(|(_, tx)| tx).collect();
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
            ClientError::Timeout(d) => ClientError::Timeout(*d),
            ClientError::Invalid(m) => ClientError::Invalid(m.clone()),
        }
    }
}

/// A blocking façade over the async [`Client`], for one-shot programs like
/// the CLI: one current-thread runtime, one call at a time (`specifications/tui.md`,
/// section 5.2, phase 7). The errors are mapped by `map`, so each program
/// keeps its own messages and exit codes.
///
/// Must only be called outside an active tokio runtime (`block_on` panics if
/// nested inside another runtime).
pub mod blocking {
    use super::{Client, ClientError, Duration, Events};
    use serde_json::Value;
    use std::path::Path;

    /// A connected client on its own single-threaded runtime.
    ///
    /// Rust note: struct fields drop in declaration order, so `client` and
    /// `events` come before `rt` and release their socket/tasks before the
    /// runtime tears down.
    pub struct Blocking {
        client: Client,
        events: Events,
        map: fn(ClientError) -> anyhow::Error,
        rt: tokio::runtime::Runtime,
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
        Ok(Blocking { client, events, map, rt })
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

        /// The next event as a parsed JSON [`Value`]. When the connection died,
        /// the error says why.
        pub fn read_event(&mut self) -> anyhow::Result<Value> {
            let ev = self.rt.block_on(async {
                match self.events.recv().await {
                    Some(v) => Ok(v),
                    None => Err(self.client.dead_error().unwrap_or(ClientError::Closed)),
                }
            });
            ev.map_err(self.map)
        }

        /// The next event serialized as a single JSON line (for `watch`-style
        /// output). Keys are serialized in `serde_json`'s canonical order.
        pub fn read_event_line(&mut self) -> anyhow::Result<String> {
            let v = self.read_event()?;
            Ok(serde_json::to_string(&v).unwrap_or_default())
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
        let got: Vec<Event> = vec![
            as_event(events.recv().await.unwrap()),
            as_event(events.recv().await.unwrap()),
            as_event(events.recv().await.unwrap()),
        ];
        // The gap resync sits at the exact position between thread 1 and thread 2.
        assert!(matches!(got[0], Event::ThreadChanged { thread_id: 1, .. }), "{got:?}");
        assert!(matches!(got[1], Event::ResyncRequired {}), "{got:?}");
        assert!(matches!(got[2], Event::ThreadChanged { thread_id: 2, .. }), "{got:?}");
    }

    #[test]
    fn a_replayed_or_repeated_event_is_not_a_gap() {
        let at = |epoch: &str, seq| Position { epoch: epoch.into(), seq };
        assert!(!is_gap(None, &at("e1", 9)), "the first event");
        assert!(!is_gap(Some(&at("e1", 4)), &at("e1", 5)), "the next one");
        assert!(!is_gap(Some(&at("e1", u64::MAX)), &at("e1", u64::MAX)), "saturating at u64::MAX");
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
    async fn a_full_channel_gives_a_resync_and_clears_obsolete_events() {
        // More events than the queue holds: overflowing clears stale queued
        // events and delivers `ResyncRequired` cleanly without livelocking
        // even when more events arrive right after.
        let dir = flooding_core(EVENTS_CAPACITY as u64 + 50).await;
        let mut client = Client::connect_once(dir.path(), "test").await.unwrap();
        tokio::time::sleep(Duration::from_millis(200)).await;
        let mut events = client.take_events().unwrap();
        let first = events.recv().await.unwrap();
        assert!(matches!(serde_json::from_value::<Event>(first).unwrap(), Event::ResyncRequired {}));
        // The 49 post-overflow events are delivered normally without looping.
        let mut rest = 0;
        while let Ok(Some(v)) = tokio::time::timeout(Duration::from_millis(150), events.recv()).await {
            assert!(matches!(serde_json::from_value::<Event>(v).unwrap(), Event::ThreadChanged { .. }));
            rest += 1;
        }
        assert!(rest > 0 && rest < EVENTS_CAPACITY, "expected post-overflow events without stale backlog, got {rest}");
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
    async fn a_line_too_long_ends_the_connection_even_on_multibyte_utf8() {
        // Multi-byte characters spanning the `max_line` boundary must still
        // classify as `Invalid("a line longer than ...")`, not an I/O UTF-8 error.
        let long = serde_json::json!({"jsonrpc": "2.0", "id": 2, "result": "é".repeat(1_000)}).to_string();
        let (dir, _path) = fake_core(vec![hello_ok(), long]).await;
        let client = Client::connect_with_limit(dir.path(), "test", 500).await.unwrap();
        let err = client.call_value(method::PING, serde_json::json!({})).await.unwrap_err();
        assert!(matches!(&err, ClientError::Invalid(m) if m.contains("longer")), "{err:?}");
        assert!(client.is_dead());
        // Later calls fail at once, with the reason.
        let err = client.call_value(method::PING, serde_json::json!({})).await.unwrap_err();
        assert!(matches!(err, ClientError::Invalid(_)), "{err:?}");
    }

    #[tokio::test]
    async fn a_truncated_frame_at_eof_is_closed_not_invalid() {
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
            if let Ok(Some(_)) = lines.next_line().await {
                // Core crashes mid-line without writing '\n'.
                writer.write_all(b"{\"jsonrpc\":\"2.0\",\"id\":2,\"res").await.unwrap();
                writer.flush().await.unwrap();
            }
        });
        let client = Client::connect_once(dir.path(), "test").await.unwrap();
        let err = client.call_value(method::PING, serde_json::json!({})).await.unwrap_err();
        assert!(matches!(err, ClientError::Closed), "{err:?}");
        assert!(err.is_retriable());
    }

    #[tokio::test]
    async fn timeout_and_dropped_pending_call_clean_the_pending_table() {
        let (dir, _path) = fake_core(vec![hello_ok()]).await;
        let client = Client::connect_once(dir.path(), "test").await.unwrap();
        let call = client.send(method::PING, serde_json::json!({})).await.unwrap();
        let err = call.wait(Some(Duration::from_millis(20))).await.unwrap_err();
        assert!(matches!(err, ClientError::Timeout(d) if d == Duration::from_millis(20)), "{err:?}");
        assert!(client.pending.lock().unwrap().is_empty());

        // Dropping an unawaited PendingCall also cleans the table immediately.
        let dropped = client.send(method::PING, serde_json::json!({})).await.unwrap();
        assert_eq!(client.pending.lock().unwrap().len(), 1);
        drop(dropped);
        assert!(client.pending.lock().unwrap().is_empty());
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
    fn maintenance_classification_and_display_match_real_payloads() {
        let newer = nm_api::Maintenance {
            reason: nm_api::MaintenanceReason::NewerSchema,
            from: Some(25),
            to: Some(24),
            at: None,
            since: 1_700_000_000,
            message: None,
        };
        let err = ClientError::from_rpc(newer.error());
        assert!(matches!(&err, ClientError::Maintenance(m) if m.reason == nm_api::MaintenanceReason::NewerSchema));
        assert!(!err.is_retriable());
        // Display must not say "back shortly" for a newer schema.
        assert!(!err.to_string().contains("back shortly"), "{err}");

        // Malformed 1003 data must not silently become a transient Update.
        let malformed = RpcError { code: error_code::MAINTENANCE, message: "unexpected".into(), data: Some(serde_json::json!({"reason": "future"})) };
        let err = ClientError::from_rpc(malformed);
        assert!(matches!(err, ClientError::Rpc { code: 1003, .. }), "{err:?}");
        assert!(!err.is_retriable());

        // `Maintenance::Display` without an override message still explains each reason.
        let no_msg = ClientError::Maintenance(newer);
        assert!(no_msg.to_string().contains("newer version"), "{no_msg}");
    }

    #[tokio::test]
    async fn a_maintenance_response_is_typed_and_a_closing_line_kills_the_connection() {
        let update = nm_api::Maintenance {
            reason: nm_api::MaintenanceReason::Update,
            from: None,
            to: None,
            at: None,
            since: 1_700_000_000,
            message: None,
        };
        let maintenance = serde_json::json!({"jsonrpc":"2.0","id":2,"error": update.error()}).to_string();
        let (_dir, _path) = fake_core(vec![hello_ok(), maintenance]).await;
        let client = Client::connect_once(_dir.path(), "test").await.unwrap();
        let err = client.call_value(method::PING, serde_json::json!({})).await.unwrap_err();
        assert!(matches!(&err, ClientError::Maintenance(m) if m.reason == nm_api::MaintenanceReason::Update), "{err:?}");

        // The closing line without an id: pending calls fail, the channel closes.
        let closing = serde_json::json!({"jsonrpc":"2.0","error": update.error()}).to_string();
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

    #[test]
    fn blocking_facade_calls_keeps_events_and_reads_events() {
        // Run the fake server on its own OS thread so the blocking facade
        // runs outside any tokio runtime, as in the CLI.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("core.sock");
        let listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
        let server = std::thread::spawn(move || {
            use std::io::{BufRead, BufReader, Write};
            let (stream, _) = listener.accept().unwrap();
            let mut writer = stream.try_clone().unwrap();
            let mut lines = BufReader::new(stream).lines();
            // 1. hello
            let _ = lines.next().unwrap().unwrap();
            writeln!(writer, "{}", hello_ok()).unwrap();
            // 2. call_keeping_events: push an event before the answer
            let _ = lines.next().unwrap().unwrap();
            writeln!(writer, "{{\"jsonrpc\":\"2.0\",\"method\":\"AiChunk\",\"params\":{{\"run\":1}}}}").unwrap();
            writeln!(writer, "{{\"jsonrpc\":\"2.0\",\"id\":2,\"result\":{{\"ok\":true}}}}").unwrap();
            writer.flush().unwrap();
            // 3. trailing event sent after the client asks for it via read_event
            std::thread::sleep(Duration::from_millis(50));
            writeln!(writer, "{{\"jsonrpc\":\"2.0\",\"method\":\"AiDone\",\"params\":{{\"run\":1}}}}").unwrap();
            writer.flush().unwrap();
        });
        let mut client = blocking::connect(dir.path(), "cli", false, |_| {}, |e| anyhow::anyhow!("{e}")).unwrap();
        let (val, kept) = client.call_keeping_events(method::PING, serde_json::json!({})).unwrap();
        assert_eq!(val["ok"], true);
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0]["method"], "AiChunk");
        let next = client.read_event().unwrap();
        assert_eq!(next["method"], "AiDone");
        // After server closes, read_event surfaces Closed.
        let err = client.read_event().unwrap_err().to_string();
        assert!(err.contains("connection closed"), "{err}");
        server.join().unwrap();
    }
}
