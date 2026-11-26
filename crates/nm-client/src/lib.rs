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
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, BufWriter};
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
    /// closed connection, a maintenance.
    pub fn is_retriable(&self) -> bool {
        matches!(self, ClientError::CoreAbsent { .. } | ClientError::Closed | ClientError::Maintenance(_))
    }
}

/// The one-line text of a maintenance, for logs and banners.
fn maintenance_text(m: &nm_api::Maintenance) -> String {
    format!("the core is in maintenance: {}", m.message.as_deref().unwrap_or("it will be back shortly"))
}

/// One connection to the core: typed calls in flight, and the stream of its
/// events.
///
/// Rust note: the writer and the table of pending calls are in `Arc<Mutex<_>>`
/// because the reader task (which answers the calls) and the caller share
/// them; `call` takes `&self`, so several tasks can call at once.
pub struct Client {
    writer: Arc<Mutex<BufWriter<tokio::net::unix::OwnedWriteHalf>>>,
    pending: Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Value, ClientError>>>>>,
    next_id: Arc<AtomicU64>,
    events: Arc<std::sync::Mutex<Option<mpsc::Receiver<Value>>>>,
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
        let pending: Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Value, ClientError>>>>> = Arc::new(Mutex::new(HashMap::new()));
        let dead = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let dead_error: Arc<std::sync::Mutex<Option<ClientError>>> = Arc::new(std::sync::Mutex::new(None));
        let (tx, events) = mpsc::channel(EVENTS_CAPACITY);
        let last_position = Arc::new(std::sync::Mutex::new(None));
        tokio::spawn(reader_task(BufReader::new(reader), pending.clone(), last_position.clone(), dead.clone(), dead_error.clone(), tx));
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

    /// Connects, retrying every second while the core is absent or in
    /// maintenance (`mise-a-jour.md`, section 5: "TUI: waiting message, a new
    /// attempt every second"). `note` is told of each failed attempt, to show
    /// it. Only a refusal that no retry can fix (the socket is not served by
    /// our core) returns an error; this function otherwise never returns.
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
    /// `nm_api::method`, never a string written at the call.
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
        if self.dead.load(Ordering::Relaxed) {
            return Err(ClientError::Closed);
        }
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        self.pending.lock().await.insert(id, tx);
        {
            let mut writer = self.writer.lock().await;
            let request = serde_json::json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
            // One request per line, as the protocol requires.
            writer.write_all(request.to_string().as_bytes()).await?;
            writer.write_all(b"\n").await?;
            writer.flush().await?;
        }
        // Rust note: `tokio::time::timeout` wraps the wait in a deadline;
        // on expiry the pending entry is removed, so a late answer is
        // dropped by the reader task instead of being sent to a closed
        // channel.
        match tokio::time::timeout(CALL_TIMEOUT, rx).await {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => Err(ClientError::Closed),
            Err(_) => {
                self.pending.lock().await.remove(&id);
                Err(ClientError::Timeout)
            }
        }
    }

    /// The stream of the core's events. Empty once the connection is dead.
    ///
    /// Rust note: taking the receiver (`&mut self`) lets the caller `recv`
    /// it in a `tokio::select!` loop without locking.
    /// Takes the stream of the core's events (once; `None` after). Each is
    /// the raw notification, as the core sent it — `Event` parses from it.
    pub fn take_events(&mut self) -> Option<mpsc::Receiver<Value>> {
        self.events.lock().unwrap().take()
    }

    /// The last event position this connection saw; `None` before the first
    /// event. To be passed as `since` when resubscribing after a reconnect
    /// (`evenements.md`, section 4).
    pub fn last_position(&self) -> Option<Position> {
        self.last_position.lock().unwrap().clone()
    }

    /// Sets the last position, e.g. from the `subscribe` answer, so that the
    /// reader task can detect a gap in the numbers that follow.
    pub fn set_last_position(&self, position: Position) {
        *self.last_position.lock().unwrap() = Some(position);
    }

    /// Whether the reader task saw the connection die.
    pub fn is_dead(&self) -> bool {
        self.dead.load(Ordering::Relaxed)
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

/// Reads the socket line by line and routes each line: responses to the
/// pending call of their `id`, notifications to the events channel.
///
/// A notification without an `id` that carries an `error` is the closing line
/// of a maintenance (`update.rs` of the core): every pending call fails with
/// [`ClientError::Maintenance`], the connection is marked dead and the task
/// ends, which closes the events channel.
///
/// Events are checked for gaps (`evenements.md`, section 3): a new `epoch` or
/// a `seq` that is not the previous one plus one means events were lost, and
/// `ResyncRequired` is pushed in their place. A channel full of events (a
/// client that does not read) gets the same, rather than blocking the core.
async fn reader_task(
    mut reader: BufReader<tokio::net::unix::OwnedReadHalf>,
    pending: Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Value, ClientError>>>>>,
    last_position: Arc<std::sync::Mutex<Option<Position>>>,
    dead: Arc<std::sync::atomic::AtomicBool>,
    dead_error: Arc<std::sync::Mutex<Option<ClientError>>>,
    events: mpsc::Sender<Value>,
) {
    let mut line = String::new();
    loop {
        line.clear();
        // `read_line` returns 0 at the end of the stream: the core is gone.
        let n = match reader.read_line(&mut line).await {
            Ok(n) => n,
            Err(_) => break,
        };
        if n == 0 {
            break;
        }
        let value: Value = match serde_json::from_str(line.trim_end()) {
            Ok(v) => v,
            Err(_) => break,
        };
        if let Some(id) = value.get("id").and_then(Value::as_u64) {
            // A response: route it to the waiting call.
            let tx = pending.lock().await.remove(&id);
            if let Some(tx) = tx {
                let result = match serde_json::from_value::<nm_api::Response>(value.clone()) {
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
                let error = ClientError::from_rpc(e);
                fail_all(&pending, error.clone()).await;
                dead.store(true, Ordering::Relaxed);
                *dead_error.lock().unwrap() = Some(error);
                return;
            }
            continue;
        }
        // An event: `{"method": …, "params": {…, "epoch": …, "seq": …}}`.
        let position = value.get("params").and_then(|p| {
            let epoch = p.get("epoch")?.as_str()?.to_string();
            let seq = p.get("seq")?.as_u64()?;
            Some(Position { epoch, seq })
        });
        if let Some(position) = &position {
            let mut last = last_position.lock().unwrap();
            let gap = match last.as_ref() {
                None => false,
                Some(l) => l.epoch != position.epoch || position.seq != l.seq + 1,
            };
            *last = Some(position.clone());
            if gap && events.try_send(resync_notification()).is_err() {
                // The channel was full anyway: the client reloads everything.
            }
        }
        // Only an event this version knows is forwarded, as the raw line:
        // a one-shot client (the CLI's `watch`) prints it as the core sent it.
        if serde_json::from_value::<Event>(value.clone()).is_ok() {
            if events.try_send(value.clone()).is_err() {
                // The client reads too slowly: it must reload everything
                // rather than miss what does not fit.
                let _ = events.try_send(resync_notification());
            }
        }
    }
    // The stream ended: the connection is dead.
    dead.store(true, Ordering::Relaxed);
    *dead_error.lock().unwrap() = Some(ClientError::Closed);
    fail_all(&pending, ClientError::Closed).await;
}

/// Fails every pending call, e.g. when the connection closes.
async fn fail_all(pending: &Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Value, ClientError>>>>>, error: ClientError) {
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
    use super::{Client, ClientError, Duration};
    use serde_json::Value;
    use std::path::Path;
    use tokio::sync::mpsc;

    /// A connected client on its own single-threaded runtime.
    pub struct Blocking {
        rt: tokio::runtime::Runtime,
        client: Client,
        events: mpsc::Receiver<Value>,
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
        /// A call, its result as a `Value`.
        pub fn call(&mut self, method: &'static str, params: Value) -> anyhow::Result<Value> {
            self.rt.block_on(self.client.call_value(method, params)).map_err(self.map)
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
            while let Ok(v) = self.events.try_recv() {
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
        let mut client = client;
        let events = client.take_events().unwrap();
        let events = Box::leak(Box::new(events));
        let as_event = |v: Value| serde_json::from_value::<Event>(v).unwrap();
        let first = as_event(events.recv().await.unwrap());
        assert!(matches!(first, Event::ThreadChanged { thread_id: 1, .. }));
        let second = as_event(events.recv().await.unwrap());
        assert!(matches!(second, Event::ResyncRequired {}), "{second:?}");
        let third = as_event(events.recv().await.unwrap());
        assert!(matches!(third, Event::ThreadChanged { thread_id: 2, .. }));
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
        let mut client = Client::connect_once(dir.path(), "test").await.unwrap();
        let err = client.call_value(method::PING, serde_json::json!({})).await.unwrap_err();
        assert!(matches!(err, ClientError::Maintenance(_)), "{err:?}");
        assert!(client.is_dead());
        // The events channel ends with the connection.
        let mut client = client;
        assert!(client.take_events().unwrap().recv().await.is_none());
        // Later calls fail at once.
        let err = client.call_value(method::PING, serde_json::json!({})).await.unwrap_err();
        assert!(matches!(err, ClientError::Closed), "{err:?}");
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
