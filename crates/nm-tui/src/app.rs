//! The main loop (`specifications/tui.md`, section 5.3): a `tokio::select!`
//! over the keys (crossterm `EventStream`), the core's events, the answers to
//! the calls and the clock; each input goes through the pure [`update`], the
//! effects run in tasks, and the screen is drawn once per turn, only when the
//! state changed.
//!
//! [`Runner`] is shared with the scripted scenarios (`script.rs`), which feed
//! the same inputs and draw into a `TestBackend`.

use std::collections::{HashMap, VecDeque};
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
    /// The inputs an effect produced on the spot (a file read, a message):
    /// handled right after the input that caused them, in the same
    /// `handle`. They never go through the mailbox, which can be full (a
    /// burst of events): a `try_send` there would drop them in silence.
    followups: VecDeque<Input>,
    /// The editor to run, asked by `Effect::EditFile`: the loop runs it, as
    /// it owns the terminal and the key stream (section 8.5).
    editor: Option<(String, String)>,
    /// `ctrl-z` asked to suspend (section 5.4): the loop does it.
    suspend: bool,
    /// Script mode (`--script`): no file is opened, written or copied, the
    /// effects only report their message — a scenario never touches the
    /// user's screen, Downloads, clipboard or remembered layout. (The editor
    /// still runs: a scenario points `EDITOR` at a fake script.)
    pub script: bool,
    /// The terminal guard, to render the terminal around the external
    /// editor (section 8.5). `None` in script mode: nothing is drawn.
    pub terminal: Option<Arc<terminal::TerminalGuard>>,
    /// The private directory of the HTML views of this run (section 7.3),
    /// created at the first `h`, removed when the runner goes.
    html_dir: Option<PathBuf>,
    /// How many HTML views were written, to give each its own file.
    html_count: u32,
}

impl Drop for Runner {
    /// The HTML files written for the browser are removed when the TUI
    /// exits (section 7.3).
    fn drop(&mut self) {
        if let Some(dir) = self.html_dir.take() {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

impl Runner {
    /// A runner on `data_dir`, and the receiving end of its mailbox. The
    /// connection task is spawned here: it retries every second until the
    /// core answers, then forwards its events, and reconnects after a loss
    /// (`subscribe` with `since` = the last position seen).
    pub fn new(size: (u16, u16), data_dir: PathBuf, start_core: bool) -> (Runner, mpsc::Receiver<Input>) {
        let (mailbox, rx) = mpsc::channel(512);
        // The draft files live in `tui-drafts/` inside the data directory
        // (section 8.5): a draft belongs to one database.
        let drafts_dir = data_dir.join("tui-drafts");
        spawn_connect(data_dir, start_core, mailbox.clone());
        let mut state = State::new(size);
        state.local = is_local();
        state.drafts_dir = drafts_dir;
        let runner = Runner {
            state,
            core: None,
            mailbox,
            calls: HashMap::new(),
            followups: VecDeque::new(),
            editor: None,
            suspend: false,
            script: false,
            terminal: None,
            html_dir: None,
            html_count: 0,
        };
        (runner, rx)
    }

    /// Handles one input: the pure `update`, then the effects — and the
    /// inputs those effects produced on the spot, until there is none left.
    pub async fn handle(&mut self, input: Input) {
        self.followups.push_back(input);
        while let Some(input) = self.followups.pop_front() {
            if let Input::Response { request, .. } = &input {
                self.calls.remove(request);
            }
            if let Input::Connected { core, .. } = &input {
                self.core = Some(core.clone());
            }
            let effects = update(&mut self.state, input);
            self.exec(&effects).await;
        }
    }

    /// The editor `Effect::EditFile` asked for, once: the loop runs it.
    pub fn take_editor(&mut self) -> Option<(String, String)> {
        self.editor.take()
    }

    /// Whether `ctrl-z` asked to suspend, once.
    pub fn take_suspend(&mut self) -> bool {
        std::mem::take(&mut self.suspend)
    }

    /// Runs the editors asked by the last inputs, without a terminal (script
    /// mode), and handles their results.
    pub async fn settle_editors(&mut self) {
        while let Some((path, content)) = self.take_editor() {
            let done = run_editor(self.state.drafts_dir.clone(), path, content).await;
            self.handle(done).await;
        }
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
                        None => self.followups.push_back(Input::Response {
                            request: *request,
                            result: Err(RpcError { code: -1, message: strings::NOT_CONNECTED.to_string(), data: None }),
                        }),
                    }
                }
                Effect::SaveLayout => self.save_layout(),
                Effect::OpenHtml(html) => self.open_html(html.clone()),
                Effect::OpenPath(path) => self.open_path(path),
                Effect::SaveFile { from, name } => self.save_file(from, name),
                Effect::CopyText(text) => self.copy_text(text),
                Effect::EditFile { path, content } => self.editor = Some((path.clone(), content.clone())),
                Effect::ReadFile { path } => {
                    let content = std::fs::read_to_string(path).ok();
                    self.followups.push_back(Input::FileContent { path: path.clone(), content });
                }
                Effect::DeleteFile { path } => {
                    let _ = std::fs::remove_file(path);
                }
                Effect::ScanDraftFiles => self.scan_draft_files(),
                // The one-second read rule: the timer comes back as
                // `Input::Timer` with its number, so that a timer armed for
                // a mail already left is recognized (ui.md, "Lecture").
                Effect::Timer(id) => {
                    let mailbox = self.mailbox.clone();
                    let id = *id;
                    tokio::spawn(async move {
                        tokio::time::sleep(Duration::from_secs(1)).await;
                        let _ = mailbox.send(Input::Timer(id)).await;
                    });
                }
                Effect::Suspend => self.suspend = true,
                Effect::Quit => {}
            }
        }
    }

    /// Persists the layout in `tui-state.json`, next to the `data-dir` choice
    /// file of the default directory (section 5.5): a temporary file, then
    /// `rename`, so a crash never leaves a half-written file. Never in script
    /// mode: a scenario must not change the layout the user remembered.
    fn save_layout(&self) {
        if self.script {
            return;
        }
        save_layout_to(&nm_api::paths::default_data_dir(), &self.state.layout);
    }

    /// `h`: the sanitized HTML of the mail in the browser, locally (section
    /// 7.3). Over SSH, the status bar says it instead. Each view has its own
    /// file, in a private directory (0700, files 0600) removed when the TUI
    /// exits.
    fn open_html(&mut self, html: String) {
        use std::os::unix::fs::PermissionsExt;
        if !self.state.local {
            self.followups.push_back(Input::Note(strings::HTML_LOCAL_ONLY.to_string()));
            return;
        }
        if self.script {
            self.followups.push_back(Input::Note(strings::HTML_OPENED.to_string()));
            return;
        }
        let dir = match &self.html_dir {
            Some(d) => d.clone(),
            None => {
                // Rust note: `unsafe` because `getpid` is a C function; it
                // cannot fail. The process id keeps two TUIs apart.
                let dir = std::env::temp_dir().join(format!("nicemailer-tui-{}", unsafe { libc::getpid() }));
                if std::fs::create_dir_all(&dir).is_err() {
                    return;
                }
                let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
                self.html_dir = Some(dir.clone());
                dir
            }
        };
        self.html_count += 1;
        let path = dir.join(format!("mail-{}.html", self.html_count));
        if std::fs::write(&path, html).is_ok() {
            let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
            let _ = std::process::Command::new("/usr/bin/open").arg(&path).spawn();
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
        self.followups.push_back(Input::Note(strings::opened(&name)));
    }

    /// Saves a file to ~/Downloads, never overwriting: ` (2)` before the
    /// extension (section 7.3). In script mode no file is written.
    fn save_file(&mut self, from: &str, name: &str) {
        if self.script {
            self.followups.push_back(Input::Note(strings::saved_to(&format!("~/Downloads/{name}"))));
            return;
        }
        let dir = std::env::var_os("HOME").map(std::path::PathBuf::from).unwrap_or_else(|| std::path::PathBuf::from("/tmp")).join("Downloads");
        let _ = std::fs::create_dir_all(&dir);
        let dest = dir.join(unique_name(name, &|candidate| dir.join(candidate).exists()));
        let note = match std::fs::copy(from, &dest) {
            Ok(_) => strings::saved_to(&dest.to_string_lossy()),
            Err(e) => format!("Save failed: {e}"),
        };
        self.followups.push_back(Input::Note(note));
    }

    /// Lists `tui-drafts/*.txt` with their mtime, for the orphan recovery
    /// (section 8.5).
    fn scan_draft_files(&mut self) {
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
        self.followups.push_back(Input::DraftFiles { files });
    }

    /// Copies text to the clipboard: `pbcopy` locally, OSC 52 over SSH when
    /// the terminal accepts it (section 9).
    fn copy_text(&mut self, text: &str) {
        if self.script {
            self.followups.push_back(Input::Note(strings::COPIED.to_string()));
            return;
        }
        if self.state.local {
            if let Ok(mut child) = std::process::Command::new("/usr/bin/pbcopy").stdin(std::process::Stdio::piped()).spawn() {
                use std::io::Write;
                if let Some(stdin) = child.stdin.as_mut() {
                    let _ = stdin.write_all(text.as_bytes());
                }
                let _ = child.wait();
            }
            self.followups.push_back(Input::Note(strings::COPIED.to_string()));
        } else {
            use std::io::Write;
            let mut out = std::io::stdout();
            let _ = out.write_all(&crate::osc::osc52_clipboard(text));
            let _ = out.flush();
            self.followups.push_back(Input::Note(strings::COPIED_OSC52.to_string()));
        }
    }
}

/// `Effect::EditFile`: the body of a draft in `$VISUAL`, else `$EDITOR`,
/// else `vi`, split like a shell would (so `code --wait` works). The file is
/// written first (0600, in the 0700 `tui-drafts/`), and read back into
/// `Input::EditorDone` — `update` stays pure (section 8.5).
///
/// Rust note: the editor is waited for on tokio's blocking pool
/// (`spawn_blocking`): the runtime's other tasks (the connection, the answers
/// in flight) go on meanwhile, and the result is handed to the loop directly,
/// not through a channel that could be full.
pub async fn run_editor(drafts_dir: PathBuf, path: String, content: String) -> Input {
    let file = path.clone();
    let read = tokio::task::spawn_blocking(move || {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::create_dir_all(&drafts_dir);
        let _ = std::fs::set_permissions(&drafts_dir, std::fs::Permissions::from_mode(0o700));
        let target = std::path::Path::new(&file);
        if std::fs::write(target, &content).is_ok() {
            let _ = std::fs::set_permissions(target, std::fs::Permissions::from_mode(0o600));
        }
        let editor = std::env::var("VISUAL")
            .ok()
            .filter(|s| !s.is_empty())
            .or_else(|| std::env::var("EDITOR").ok().filter(|s| !s.is_empty()))
            .unwrap_or_else(|| "vi".to_string());
        // Rust note: `split_first` on a slice gives the head and the rest as
        // two borrows, here the program and its arguments.
        let parts = shell_words::split(&editor).unwrap_or_else(|_| vec![editor]);
        if let Some((prog, args)) = parts.split_first() {
            let _ = std::process::Command::new(prog).args(args).arg(&file).status();
        }
        std::fs::read_to_string(&file).ok()
    })
    .await
    .unwrap_or(None);
    Input::EditorDone { path, content: read }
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

/// Stops the process until the shell continues it (`fg`): the terminal has
/// been rendered first. `SIGSTOP` cannot be caught, so no signal handler is
/// changed (the `SIGTSTP` one of tokio stays in place for the next time).
fn stop_until_continued() {
    // Rust note: `unsafe` for C calls; `kill` returns once the process is
    // continued.
    unsafe {
        libc::kill(libc::getpid(), libc::SIGSTOP);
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
    runner.state.enhancements = guard.enhancements();
    // The guard, shared, so the external editor can render the terminal
    // around itself (section 8.5).
    let guard = std::sync::Arc::new(guard);
    runner.terminal = Some(guard.clone());
    let mut keys = crossterm::event::EventStream::new();
    let mut tick = tokio::time::interval(TICK);
    // Rust note: `signal` registers a handler and returns a stream; the
    // terminal is restored before exiting on `SIGTERM` / `SIGHUP` (section
    // 5.4). In raw mode `ctrl-c` and `ctrl-z` are keys, not signals: a
    // `SIGTSTP` only comes from outside (`kill -TSTP`).
    let mut term = signal(SignalKind::terminate())?;
    let mut hup = signal(SignalKind::hangup())?;
    let mut tstp = signal(SignalKind::from_raw(libc::SIGTSTP))?;
    let result: anyhow::Result<()> = loop {
        let mut suspend = false;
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
                    Some(Ok(crossterm::event::Event::Paste(text))) => runner.handle(Input::Paste(text)).await,
                    _ => {}
                }
            }
            _ = tick.tick() => runner.handle(Input::Tick).await,
            _ = term.recv() => break Ok(()),
            _ = hup.recv() => break Ok(()),
            _ = tstp.recv() => suspend = true,
        }
        // The external editor (section 8.5): the key stream is dropped first,
        // so that crossterm stops reading the terminal — it would otherwise
        // take the first keys typed in the editor.
        while let Some((path, content)) = runner.take_editor() {
            drop(keys);
            guard.suspend();
            let done = run_editor(runner.state.drafts_dir.clone(), path, content).await;
            let resumed = guard.resume();
            keys = crossterm::event::EventStream::new();
            // The screen was the editor's: everything is drawn again.
            terminal.clear()?;
            resumed?;
            runner.state.needs_draw = true;
            runner.handle(done).await;
        }
        // `ctrl-z` (a key in raw mode) or a `SIGTSTP` from outside: suspend
        // like vim (section 5.4).
        if suspend || runner.take_suspend() {
            drop(keys);
            guard.suspend();
            stop_until_continued();
            let resumed = guard.resume();
            keys = crossterm::event::EventStream::new();
            terminal.clear()?;
            resumed?;
            runner.state.needs_draw = true;
        }
        // One drawing per turn, only when the state changed (section 5.3).
        let slow = runner.slow();
        if slow != runner.state.slow {
            runner.state.slow = slow;
            runner.state.needs_draw = true;
        }
        if runner.state.needs_draw {
            let completed = terminal.draw(|frame| view::view(&runner.state, frame))?;
            // Links in the reader become OSC 8 hyperlinks (section 7.3).
            let links = view::hyperlinks(completed.buffer, view::reader_area(&runner.state, completed.area));
            if !links.is_empty() {
                use std::io::Write;
                let mut out = std::io::stdout();
                let _ = out.write_all(&links);
                let _ = out.flush();
            }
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

