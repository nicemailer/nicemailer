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

/// The real core, over [`nm_client::Client`].
pub struct ClientCore {
    client: nm_client::Client,
}

impl ClientCore {
    /// Connects, says `hello` with the source `"tui"`, and subscribes to the
    /// events, replaying from `since` when given.
    pub async fn connect(data_dir: &std::path::Path, since: Option<Position>) -> Result<(ClientCore, nm_api::SubscribeResult), nm_client::ClientError> {
        let client = nm_client::Client::connect_once(data_dir, "tui").await?;
        let mut core = ClientCore { client };
        let position = core.subscribe(since).await?;
        Ok((core, position))
    }

    /// `subscribe`, with the last position when reconnecting.
    pub async fn subscribe(&mut self, since: Option<Position>) -> Result<nm_api::SubscribeResult, nm_client::ClientError> {
        let result: nm_api::SubscribeResult = self
            .client
            .call(method::SUBSCRIBE, SubscribeParams { since })
            .await?;
        if let Some(position) = result.clone().into_position() {
            self.client.set_last_position(position);
        }
        Ok(result)
    }
}

/// The position of a `subscribe` answer, as a [`Position`].
trait IntoPosition {
    fn into_position(self) -> Option<Position>;
}

impl IntoPosition for nm_api::SubscribeResult {
    fn into_position(self) -> Option<Position> {
        Some(Position { epoch: self.epoch, seq: self.seq })
    }
}

impl Core for ClientCore {
    fn call(&self, request: u64, method: &'static str, params: Value, respond: mpsc::Sender<Input>) {
        let client = self.client.clone();
        // Rust note: `tokio::spawn` runs the call on its own task, so several
        // calls are in flight on one connection while the loop keeps drawing.
        tokio::spawn(async move {
            let result = client.call_value(method, params).await.map_err(|e| match e.rpc() {
                Some(rpc) => rpc,
                None => nm_api::RpcError { code: -1, message: e.to_string(), data: None },
            });
            let _ = respond.send(Input::Response { request, result }).await;
        });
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
                    Err(_) => {}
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
