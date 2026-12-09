//! The trait `Core` (`specifications/tui.md`, section 5.3): the methods of
//! the contract the TUI uses, with two implementations — [`ClientCore`],
//! over `nm_client::Client` (the real core), and `FakeCore` (`fake.rs`, the
//! tests). The answers always come back as `Input::Response`, never
//! synchronously: the tests play the real order.

use nm_api::{Event, Position, SubscribeParams, method};
use serde_json::Value;
use tokio::sync::mpsc;

use crate::state::Input;

/// A handle to the core. `call` sends a request; `respond` receives the
/// `Input::Response` when the answer arrives (the loop owns the receiving
/// end).
///
/// Rust note: the trait is object-safe (`Box<dyn Core>`): no generic methods,
/// no `async fn` — an async call would need a boxed future, so `call` takes
/// the answer channel instead of returning a future.
pub trait Core: Send + Sync + 'static {
    /// Sends `method` with `params`; the answer is delivered on `respond` as
    /// `Input::Response { request, .. }`.
    fn call(&self, request: u64, method: &'static str, params: Value, respond: mpsc::Sender<Input>);
    /// The stream of the core's events, after `subscribe`.
    fn take_events(&mut self) -> Option<mpsc::Receiver<Event>>;
    /// The last event position seen, to resubscribe with `since` after a
    /// reconnect (`evenements.md`, section 4).
    fn last_position(&self) -> Option<Position>;
    /// Whether the connection is known dead.
    fn is_dead(&self) -> bool;
}

/// One call queued for the dispatcher task of [`ClientCore`].
struct Queued {
    request: u64,
    method: &'static str,
    params: Value,
    respond: mpsc::Sender<Input>,
}

/// The real core, over [`nm_client::Client`].
///
/// The calls go through one dispatcher task, which *writes* them to the
/// socket in the order `update` produced them, then waits for each answer on
/// a task of its own. The core answers the ordered methods of a connection
/// in the order it reads them, so `update_draft` then `close_draft` (Esc on
/// the reply screen) can never be swapped — which a task per call, racing
/// for the socket, allowed.
pub struct ClientCore {
    client: nm_client::Client,
    queue: mpsc::UnboundedSender<Queued>,
}

impl ClientCore {
    /// Connects, says `hello` with the source `"tui"`, and subscribes to the
    /// events, replaying from `since` when given.
    pub async fn connect(data_dir: &std::path::Path, since: Option<Position>) -> Result<(ClientCore, nm_api::SubscribeResult), nm_client::ClientError> {
        let client = nm_client::Client::connect_once(data_dir, "tui").await?;
        // Rust note: an unbounded channel never makes the sender wait, so
        // `Core::call`, a plain (not async) function, can queue at once; the
        // queue stays short, `update` produces a handful of calls per input.
        let (queue, mut rx) = mpsc::unbounded_channel::<Queued>();
        let dispatcher = client.clone();
        tokio::spawn(async move {
            while let Some(q) = rx.recv().await {
                let Queued { request, method, params, respond } = q;
                match dispatcher.send(method, params).await {
                    Ok(call) => {
                        tokio::spawn(async move {
                            let result = call.wait(Some(nm_client::CALL_TIMEOUT)).await.map_err(to_rpc);
                            let _ = respond.send(Input::Response { request, result }).await;
                        });
                    }
                    Err(e) => {
                        let _ = respond.send(Input::Response { request, result: Err(to_rpc(e)) }).await;
                    }
                }
            }
        });
        let mut core = ClientCore { client, queue };
        let position = core.subscribe(since).await?;
        Ok((core, position))
    }

    /// `subscribe`, with the last position when reconnecting. After a
    /// replay, the position the client stands at is `since` (the replayed
    /// events, read next, move it forward); otherwise the core's.
    pub async fn subscribe(&mut self, since: Option<Position>) -> Result<nm_api::SubscribeResult, nm_client::ClientError> {
        let result: nm_api::SubscribeResult = self
            .client
            .call(method::SUBSCRIBE, SubscribeParams { since: since.clone() })
            .await?;
        let position = match since {
            Some(since) if result.replayed => since,
            _ => Position { epoch: result.epoch.clone(), seq: result.seq },
        };
        self.client.set_last_position(position);
        Ok(result)
    }
}

/// A client error as the `RpcError` the state shows: an RPC error keeps its
/// code and data; the rest (closed, timeout, maintenance) its message.
fn to_rpc(e: nm_client::ClientError) -> nm_api::RpcError {
    match e.rpc() {
        Some(rpc) => rpc,
        None => nm_api::RpcError { code: -1, message: e.to_string(), data: None },
    }
}

impl Core for ClientCore {
    fn call(&self, request: u64, method: &'static str, params: Value, respond: mpsc::Sender<Input>) {
        if let Err(mpsc::error::SendError(q)) = self.queue.send(Queued { request, method, params, respond }) {
            // The dispatcher is gone (the runtime is shutting down): the
            // answer is an error, never a silent drop.
            let respond = q.respond;
            tokio::spawn(async move {
                let error = nm_api::RpcError { code: -1, message: "connection closed by the core".into(), data: None };
                let _ = respond.send(Input::Response { request, result: Err(error) }).await;
            });
        }
    }

    fn take_events(&mut self) -> Option<mpsc::Receiver<Event>> {
        // nm-client hands the raw notifications; they are parsed here, so an
        // event of a newer core is skipped rather than fatal.
        let mut raw = self.client.take_events()?;
        let (tx, out) = mpsc::channel(nm_client::EVENTS_CAPACITY);
        tokio::spawn(async move {
            while let Some(v) = raw.recv().await {
                match serde_json::from_value::<Event>(v) {
                    Ok(e) => {
                        if tx.send(e).await.is_err() {
                            break;
                        }
                    }
                    Err(err) => {
                        tracing::debug!(%err, "ignoring unrecognized core event");
                    }
                }
            }
        });
        Some(out)
    }

    fn last_position(&self) -> Option<Position> {
        self.client.last_position()
    }

    fn is_dead(&self) -> bool {
        self.client.is_dead()
    }
}
