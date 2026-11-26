//! The main loop (`specifications/tui.md`, section 5.3): a `tokio::select!`
//! over the keys (crossterm `EventStream`), the core's events, the answers to
//! the calls and the clock; each input goes through the pure [`update`], the
//! effects run in tasks, and the screen is drawn once per turn, only when the
//! state changed.
//!
//! [`Runner`] is shared with the scripted scenarios (`script.rs`), which feed
//! the same inputs and draw into a `TestBackend`.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use nm_api::RpcError;
use tokio::signal::unix::{SignalKind, signal};
use tokio::sync::mpsc;
use tokio_stream::StreamExt;

use crate::core::{ClientCore, Core};
use crate::keys;
use crate::state::{Effect, Input, State, update};
use crate::strings;
use crate::terminal;
use crate::view;

/// The interval of the clock tick: the window that merges the core's events
/// into one reload (section 8.4).
pub const TICK: Duration = Duration::from_millis(50);
/// A call older than this shows the discrete indicator in the status bar
/// (section 10).
pub const SLOW_CALL: Duration = Duration::from_millis(300);

/// The TUI with its core: the state, the handle to the core, and the mailbox
/// the tasks send the answers and events to.
pub struct Runner {
    pub state: State,
    core: Option<Arc<dyn Core>>,
    mailbox: mpsc::Sender<Input>,
    /// When each call in flight was sent, for the slow indicator.
    calls: HashMap<u64, Instant>,
}

impl Runner {
    /// A runner on `data_dir`, and the receiving end of its mailbox. The
    /// connection task is spawned here: it retries every second until the
    /// core answers, then forwards its events, and reconnects after a loss
    /// (`subscribe` with `since` = the last position seen).
    pub fn new(size: (u16, u16), data_dir: PathBuf, start_core: bool) -> (Runner, mpsc::Receiver<Input>) {
        let (mailbox, rx) = mpsc::channel(512);
        spawn_connect(data_dir, start_core, mailbox.clone());
        let runner = Runner { state: State::new(size), core: None, mailbox, calls: HashMap::new() };
        (runner, rx)
    }

    /// Handles one input: the pure `update`, then the effects.
    pub async fn handle(&mut self, input: Input) {
        if let Input::Response { request, .. } = &input {
            self.calls.remove(request);
        }
        if let Input::Connected { core, .. } = &input {
            self.core = Some(core.clone());
        }
        let effects = update(&mut self.state, input);
        self.exec(&effects).await;
    }

    /// Runs the effects: a call goes to the core (its answer comes back as an
    /// `Input::Response`); without a core, the call is refused at once with a
    /// message, never queued silently (section 10).
    pub async fn exec(&mut self, effects: &[Effect]) {
        for effect in effects {
            match effect {
                Effect::Call { request, method, params } => {
                    self.calls.insert(*request, Instant::now());
                    match &self.core {
                        Some(core) => core.call(*request, method, params.clone(), self.mailbox.clone()),
                        None => {
                            let _ = self
                                .mailbox
                                .send(Input::Response {
                                    request: *request,
                                    result: Err(RpcError { code: -1, message: strings::NOT_CONNECTED.to_string(), data: None }),
                                })
                                .await;
                        }
                    }
                }
                Effect::SaveLayout => self.save_layout(),
                Effect::OpenHtml(html) => self.open_html(html.clone()),
                // The one-second read rule: the timer comes back as
                // `Input::Timer` (ui.md, "Lecture").
                Effect::Timer => {
                    let mailbox = self.mailbox.clone();
                    tokio::spawn(async move {
                        tokio::time::sleep(Duration::from_secs(1)).await;
                        let _ = mailbox.send(Input::Timer).await;
                    });
                }
                Effect::Quit => {}
            }
        }
    }

    /// Persists the layout in `tui-state.json`, next to the `data-dir` choice
    /// file of the default directory (section 5.5): a temporary file, then
    /// `rename`, so a crash never leaves a half-written file.
    fn save_layout(&self) {
        save_layout_to(&nm_api::paths::default_data_dir(), &self.state.layout);
    }

    /// `h`: the sanitized HTML of the mail in the browser, locally (section
    /// 7.3). Over SSH, the status bar says it instead.
    fn open_html(&mut self, html: String) {
        let ssh = std::env::var_os("SSH_CONNECTION").is_some() || std::env::var_os("SSH_TTY").is_some();
        if ssh {
            self.state.status = Some("HTML view is only available on this Mac".to_string());
            return;
        }
        // A private directory (0700) and file (0600), removed when the TUI
        // exits.
        let dir = std::env::temp_dir().join(format!("nicemailer-tui-{}", unsafe { libc::getuid() }));
        if std::fs::create_dir_all(&dir).is_ok() {
            let _ = std::fs::set_permissions(&dir, std::os::unix::fs::PermissionsExt::from_mode(0o700));
            let path = dir.join("mail.html");
            if std::fs::write(&path, html).is_ok() {
                let _ = std::fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o600));
                let _ = std::process::Command::new("/usr/bin/open").arg(&path).status();
            }
        }
    }

    /// Whether a call has been running for more than [`SLOW_CALL`].
    pub fn slow(&self) -> bool {
        self.calls.values().any(|t| t.elapsed() > SLOW_CALL)
    }
}

/// The connection task: connects (retrying every second, with
/// `--start-core` first when asked), subscribes, forwards the events, and on
/// a loss reconnects with `since` = the last position (`evenements.md`).
fn spawn_connect(data_dir: PathBuf, start_core: bool, mailbox: mpsc::Sender<Input>) {
    tokio::spawn(async move {
        if start_core {
            // launchd through a blocking call: it runs `launchctl`.
            let dir = data_dir.clone();
            let _ = tokio::task::spawn_blocking(move || nm_client::launchd::start_if_needed(&dir)).await;
        }
        let mut since = None;
        loop {
            match ClientCore::connect(&data_dir, since.clone()).await {
                Ok((mut core, position)) => {
                    tracing::info!(?position, "connected");
                    let mut events = match core.take_events() {
                        Some(e) => e,
                        None => {
                            let _ = mailbox.send(Input::Lost).await;
                            tokio::time::sleep(Duration::from_secs(1)).await;
                            continue;
                        }
                    };
                    let handle: Arc<dyn Core> = Arc::new(core);
                    if mailbox.send(Input::Connected { core: handle.clone(), position }).await.is_err() {
                        return;
                    }
                    // Forward the events until the connection dies.
                    while let Some(event) = events.recv().await {
                        if mailbox.send(Input::Event(event)).await.is_err() {
                            return;
                        }
                    }
                    tracing::warn!("connection lost");
                    let _ = mailbox.send(Input::Lost).await;
                    since = handle.last_position();
                    tokio::time::sleep(Duration::from_secs(1)).await;
                }
                Err(e) => {
                    tracing::warn!(error = %e, "connection attempt failed");
                    let _ = mailbox.send(Input::ConnectFailed(e.to_string())).await;
                    if !e.is_retriable() {
                        // Not our core on the socket: no retry can fix it.
                        return;
                    }
                    tokio::time::sleep(Duration::from_secs(1)).await;
                }
            }
        }
    });
}

/// Writes the layout to `<dir>/tui-state.json`: a temporary file, then
/// `rename`, so a crash never leaves a half-written file (section 5.5).
pub fn save_layout_to(dir: &std::path::Path, layout: &crate::state::Layout) {
    let path = dir.join("tui-state.json");
    let tmp = dir.join("tui-state.json.tmp");
    let Ok(text) = serde_json::to_string(layout) else { return };
    if std::fs::write(&tmp, text).and_then(|_| std::fs::rename(&tmp, &path)).is_err() {
        tracing::warn!("cannot write {}", path.display());
    }
}

/// Reads the remembered layout from `<dir>/tui-state.json`; an unreadable
/// file gives the defaults, without an error (section 5.5).
pub fn load_layout_from(dir: &std::path::Path) -> crate::state::Layout {
    std::fs::read_to_string(dir.join("tui-state.json"))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// The interactive loop. Returns when the user quits or a signal arrives; the
/// terminal guard restores the terminal on the way out.
pub async fn run_interactive(data_dir: &PathBuf, start_core: bool) -> anyhow::Result<()> {
    let (mut terminal, guard) = terminal::enter()?;
    let size = terminal.size()?;
    let (mut runner, mut mailbox) = Runner::new((size.width, size.height), data_dir.clone(), start_core);
    runner.state.set_layout(load_layout_from(&nm_api::paths::default_data_dir()));
    let mut keys = crossterm::event::EventStream::new();
    let mut tick = tokio::time::interval(TICK);
    // Rust note: `signal` registers a handler and returns a stream; the
    // terminal is restored before exiting on `SIGTERM` / `SIGHUP` (section
    // 5.4). In raw mode `ctrl-c` is a key, not `SIGINT`.
    let mut term = signal(SignalKind::terminate())?;
    let mut hup = signal(SignalKind::hangup())?;
    let mut tstp = signal(SignalKind::from_raw(libc::SIGTSTP))?;
    let result: anyhow::Result<()> = loop {
        tokio::select! {
            input = mailbox.recv() => {
                if let Some(input) = input {
                    tracing::debug!(?input, "input");
                    runner.handle(input).await;
                }
            }
            event = keys.next() => {
                match event {
                    Some(Ok(crossterm::event::Event::Key(key))) => {
                        if let Some(key) = keys::from_crossterm(key) {
                            runner.handle(Input::Key(key)).await;
                        }
                    }
                    Some(Ok(crossterm::event::Event::Resize(w, h))) => runner.handle(Input::Resize(w, h)).await,
                    _ => {}
                }
            }
            _ = tick.tick() => runner.handle(Input::Tick).await,
            _ = term.recv() => break Ok(()),
            _ = hup.recv() => break Ok(()),
            _ = tstp.recv() => {
                // `ctrl-z` suspends like vim: the terminal is rendered, the
                // process stops itself, and takes the terminal again on
                // `SIGCONT` (section 5.4).
                guard.suspend();
                unsafe {
                    libc::signal(libc::SIGTSTP, libc::SIG_DFL);
                    libc::kill(libc::getpid(), libc::SIGTSTP);
                }
                guard.resume()?;
                tstp = signal(SignalKind::from_raw(libc::SIGTSTP))?;
                runner.state.needs_draw = true;
            }
        }
        // One drawing per turn, only when the state changed (section 5.3).
        runner.state.slow = runner.slow();
        if runner.state.needs_draw {
            terminal.draw(|frame| view::view(&runner.state, frame))?;
            runner.state.needs_draw = false;
        }
        if runner.state.quit {
            break Ok(());
        }
    };
    drop(terminal);
    drop(guard);
    result
}

