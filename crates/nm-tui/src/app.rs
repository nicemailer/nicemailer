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
    /// Script mode (`--script`): no file is opened, written or copied, the
    /// effects only report their message — a scenario never touches the
    /// user's screen, Downloads or clipboard. (The editor still runs: a
    /// scenario points `EDITOR` at a fake script.)
    pub script: bool,
    /// The terminal guard, to render the terminal around the external
    /// editor (section 8.5). `None` in script mode: nothing is drawn.
    pub terminal: Option<Arc<terminal::TerminalGuard>>,
}

impl Runner {
    /// A runner on `data_dir`, and the receiving end of its mailbox. The
    /// connection task is spawned here: it retries every second until the
    /// core answers, then forwards its events, and reconnects after a loss
    /// (`subscribe` with `since` = the last position seen).
    pub fn new(size: (u16, u16), data_dir: PathBuf, start_core: bool) -> (Runner, mpsc::Receiver<Input>) {
        let (mailbox, rx) = mpsc::channel(512);
        // The draft files live in `tui-drafts/` inside the data directory,
        // next to `tui-state.json` (section 8.5).
        let drafts_dir = data_dir.join("tui-drafts");
        spawn_connect(data_dir, start_core, mailbox.clone());
        let mut state = State::new(size);
        state.local = is_local();
        state.drafts_dir = drafts_dir;
        let runner = Runner { state, core: None, mailbox, calls: HashMap::new(), script: false, terminal: None };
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
                Effect::OpenPath(path) => self.open_path(path),
                Effect::SaveFile { from, name } => self.save_file(from, name),
                Effect::CopyText(text) => self.copy_text(text),
                Effect::EditFile { path, content } => self.edit_file(path, content),
                Effect::ReadFile { path } => self.read_file(path),
                Effect::DeleteFile { path } => self.delete_file(path),
                Effect::ScanDraftFiles => self.scan_draft_files(),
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
        if !is_local() {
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

    /// Opens a file with the default application, locally (section 9). In
    /// script mode nothing is spawned: the scenario only sees the message.
    fn open_path(&mut self, path: &str) {
        let name = std::path::Path::new(path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if !self.script {
            let _ = std::process::Command::new("/usr/bin/open").arg(path).spawn();
        }
        let _ = self.mailbox.try_send(Input::Note(strings::opened(&name)));
    }

    /// Saves a file to ~/Downloads, never overwriting: ` (2)` before the
    /// extension (section 7.3). In script mode no file is written.
    fn save_file(&mut self, from: &str, name: &str) {
        if self.script {
            let _ = self.mailbox.try_send(Input::Note(strings::saved_to(&format!("~/Downloads/{name}"))));
            return;
        }
        let dir = std::env::var_os("HOME").map(std::path::PathBuf::from).unwrap_or_else(|| std::path::PathBuf::from("/tmp")).join("Downloads");
        let _ = std::fs::create_dir_all(&dir);
        let dest = dir.join(unique_name(name, &|candidate| dir.join(candidate).exists()));
        match std::fs::copy(from, &dest) {
            Ok(_) => {
                let _ = self.mailbox.try_send(Input::Note(strings::saved_to(&dest.to_string_lossy())));
            }
            Err(e) => {
                let _ = self.mailbox.try_send(Input::Note(format!("Save failed: {e}")));
            }
        }
    }

    /// `Effect::EditFile`: the body of a draft in `$VISUAL`, else `$EDITOR`,
    /// else `vi`, split like a shell would (so `code --wait` works). The
    /// file is written first (0600, in the 0700 `tui-drafts/`), the terminal
    /// is rendered around the editor, taken back after, and the file is read
    /// back into `Input::EditorDone` — `update` stays pure (section 8.5).
    /// In script mode the editor still runs (a test points `EDITOR` at a
    /// fake script) but the terminal is not touched.
    fn edit_file(&mut self, path: &str, content: &str) {
        use std::os::unix::fs::PermissionsExt;
        let dir = self.state.drafts_dir.clone();
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
        let file = std::path::Path::new(path);
        if std::fs::write(file, content).is_ok() {
            let _ = std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o600));
        }
        let editor = std::env::var("VISUAL")
            .ok()
            .filter(|s| !s.is_empty())
            .or_else(|| std::env::var("EDITOR").ok().filter(|s| !s.is_empty()))
            .unwrap_or_else(|| "vi".to_string());
        // Rust note: `split_first` on a slice gives the head and the rest as
        // two borrows, here the program and its arguments.
        let parts = shell_words::split(&editor).unwrap_or_else(|_| vec![editor]);
        let Some((prog, args)) = parts.split_first() else { return };
        if !self.script {
            if let Some(guard) = &self.terminal {
                guard.suspend();
            }
        }
        let _ = std::process::Command::new(prog).args(args).arg(path).status();
        if !self.script {
            if let Some(guard) = &self.terminal {
                let _ = guard.resume();
            }
        }
        self.state.needs_draw = true;
        let content = std::fs::read_to_string(path).ok();
        let _ = self.mailbox.try_send(Input::EditorDone { path: path.to_string(), content });
    }

    /// Reads a draft file back (the `y` of the orphan question).
    fn read_file(&mut self, path: &str) {
        let content = std::fs::read_to_string(path).ok();
        let _ = self.mailbox.try_send(Input::FileContent { path: path.to_string(), content });
    }

    /// Deletes a draft file, once the core acknowledged its content.
    fn delete_file(&self, path: &str) {
        let _ = std::fs::remove_file(path);
    }

    /// Lists `tui-drafts/*.txt` with their mtime, for the orphan recovery
    /// (section 8.5).
    fn scan_draft_files(&self) {
        let mut files = Vec::new();
        if let Ok(rd) = std::fs::read_dir(&self.state.drafts_dir) {
            for entry in rd.flatten() {
                let p = entry.path();
                if p.extension().map(|x| x == "txt").unwrap_or(false) {
                    let mtime = entry
                        .metadata()
                        .and_then(|m| m.modified())
                        .ok()
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map(|d| d.as_secs() as i64)
                        .unwrap_or(0);
                    files.push((p.to_string_lossy().into_owned(), mtime));
                }
            }
        }
        let _ = self.mailbox.try_send(Input::DraftFiles { files });
    }

    /// Copies text to the clipboard: `pbcopy` locally, OSC 52 over SSH when
    /// the terminal accepts it (section 9).
    fn copy_text(&mut self, text: &str) {
        if self.script {
            let _ = self.mailbox.try_send(Input::Note(strings::COPIED.to_string()));
            return;
        }
        if is_local() {
            if let Ok(mut child) = std::process::Command::new("/usr/bin/pbcopy").stdin(std::process::Stdio::piped()).spawn() {
                use std::io::Write;
                if let Some(stdin) = child.stdin.as_mut() {
                    let _ = stdin.write_all(text.as_bytes());
                }
                let _ = child.wait();
            }
            let _ = self.mailbox.try_send(Input::Note(strings::COPIED.to_string()));
        } else {
            use std::io::Write;
            let mut out = std::io::stdout();
            let _ = out.write_all(&crate::osc::osc52_clipboard(text));
            let _ = out.flush();
            let _ = self.mailbox.try_send(Input::Note(strings::COPIED_OSC52.to_string()));
        }
    }
}

/// Whether the TUI runs on the Mac itself, not over SSH (section 9):
/// `SSH_CONNECTION` or `SSH_TTY` present means a remote session.
pub fn is_local() -> bool {
    std::env::var_os("SSH_CONNECTION").is_none() && std::env::var_os("SSH_TTY").is_none()
}

/// The name to save `name` under, without overwriting an existing file:
/// `devis.pdf`, then `devis (2).pdf`, `devis (3).pdf`… (ui.md, « Pièces
/// jointes »). `exists` answers for a candidate name.
pub fn unique_name(name: &str, exists: &dyn Fn(&str) -> bool) -> String {
    if !exists(name) {
        return name.to_string();
    }
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s.to_string(), format!(".{e}")),
        _ => (name.to_string(), String::new()),
    };
    for i in 2..1000 {
        let candidate = format!("{stem} ({i}){ext}");
        if !exists(&candidate) {
            return candidate;
        }
    }
    format!("{stem} (copy){ext}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unique_name_never_overwrites() {
        let existing = ["devis.pdf", "devis (2).pdf"];
        let exists = |c: &str| existing.contains(&c);
        assert_eq!(unique_name("devis.pdf", &exists), "devis (3).pdf");
        assert_eq!(unique_name("rapport", &exists), "rapport");
        assert_eq!(unique_name("archive.tar.gz", &|c| c == "archive.tar.gz"), "archive.tar (2).gz");
        // A dot at the start is not an extension.
        assert_eq!(unique_name(".env", &|c| c == ".env"), ".env (2)");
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
    // The guard, shared, so the external editor can render the terminal
    // around itself (section 8.5).
    let guard = std::sync::Arc::new(guard);
    runner.terminal = Some(guard.clone());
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

