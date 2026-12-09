//! The main loop (`specifications/tui.md`, section 5.3): a `tokio::select!`
//! over the keys (crossterm `EventStream`), the core's events, the answers to
//! the calls and the clock; each input goes through the pure [`update`], the
//! effects run in tasks, and the screen is drawn once per turn, only when the
//! state changed.
//!
//! [`Runner`] is shared with the scripted scenarios (`script.rs`), which feed
//! the same inputs and draw into a `TestBackend`.

use std::collections::{HashMap, VecDeque};
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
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
/// Maximum number of already-queued mailbox inputs drained in a single loop
/// turn before redrawing, avoiding redraw storms during sync bursts.
const MAX_DRAIN_PER_TURN: usize = 64;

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
    /// The private randomized directory (0700) of the HTML views of this run
    /// (section 7.3), created at the first `h` and removed automatically when
    /// the runner drops.
    html_dir: Option<tempfile::TempDir>,
    /// How many HTML views were written, to give each its own file.
    html_count: u32,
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
            match &input {
                Input::Response { request, .. } => {
                    self.calls.remove(request);
                }
                Input::Connected { core, .. } => {
                    self.core = Some(core.clone());
                }
                Input::Lost => {
                    self.core = None;
                    self.calls.clear();
                }
                _ => {}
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
                    let p = path.clone();
                    let content = tokio::task::spawn_blocking(move || std::fs::read_to_string(&p).ok()).await.unwrap_or(None);
                    self.followups.push_back(Input::FileContent { path: path.clone(), content });
                }
                Effect::DeleteFile { path } => {
                    let p = path.clone();
                    tokio::task::spawn_blocking(move || {
                        let _ = std::fs::remove_file(&p);
                    });
                }
                Effect::ScanDraftFiles => self.scan_draft_files().await,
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
        let dir = nm_api::paths::default_data_dir();
        let layout = self.state.layout;
        tokio::task::spawn_blocking(move || save_layout_to(&dir, &layout));
    }

    /// `h`: the sanitized HTML of the mail in the browser, locally (section
    /// 7.3). Over SSH, the status bar says it instead. Each view has its own
    /// file, created 0600 inside a randomized 0700 temp directory that is
    /// removed when the TUI exits.
    fn open_html(&mut self, html: String) {
        if !self.state.local {
            self.followups.push_back(Input::Note(strings::HTML_LOCAL_ONLY.to_string()));
            return;
        }
        if self.script {
            self.followups.push_back(Input::Note(strings::HTML_OPENED.to_string()));
            return;
        }
        let dir_path = match &self.html_dir {
            Some(d) => d.path().to_path_buf(),
            None => match tempfile::Builder::new().prefix("nicemailer-tui-").tempdir() {
                Ok(d) => {
                    let _ = std::fs::set_permissions(d.path(), std::fs::Permissions::from_mode(0o700));
                    let p = d.path().to_path_buf();
                    self.html_dir = Some(d);
                    p
                }
                Err(e) => {
                    self.followups.push_back(Input::Note(strings::open_failed(&e.to_string())));
                    return;
                }
            },
        };
        self.html_count += 1;
        let path = dir_path.join(format!("mail-{}.html", self.html_count));
        let mailbox = self.mailbox.clone();
        tokio::task::spawn_blocking(move || {
            let note = match write_private_new(&path, html.as_bytes()) {
                Ok(()) => match run_open_detached(&path) {
                    Ok(()) => strings::HTML_OPENED.to_string(),
                    Err(e) => strings::open_failed(&e.to_string()),
                },
                Err(e) => strings::open_failed(&e.to_string()),
            };
            let _ = mailbox.blocking_send(Input::Note(note));
        });
    }

    /// Whether a call has been running for more than [`SLOW_CALL`].
    pub fn slow(&self) -> bool {
        self.calls.values().any(|t| t.elapsed() > SLOW_CALL)
    }

    /// Opens a file with the default application, locally (section 9). In
    /// script mode nothing is spawned: the scenario only sees the message.
    fn open_path(&mut self, path: &str) {
        let name = Path::new(path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if self.script {
            self.followups.push_back(Input::Note(strings::opened(&name)));
            return;
        }
        let target = PathBuf::from(path);
        let mailbox = self.mailbox.clone();
        tokio::task::spawn_blocking(move || {
            let note = match run_open_detached(&target) {
                Ok(()) => strings::opened(&name),
                Err(e) => strings::open_failed(&e.to_string()),
            };
            let _ = mailbox.blocking_send(Input::Note(note));
        });
    }

    /// Saves a file to `~/Downloads`, never overwriting: ` (2)` before the
    /// extension (section 7.3). In script mode no file is written.
    fn save_file(&mut self, from: &str, name: &str) {
        let safe = sanitize_filename(name);
        if self.script {
            self.followups.push_back(Input::Note(strings::saved_to(&format!("~/Downloads/{safe}"))));
            return;
        }
        let from = PathBuf::from(from);
        let mailbox = self.mailbox.clone();
        tokio::task::spawn_blocking(move || {
            let note = match std::env::var_os("HOME").filter(|h| !h.is_empty()) {
                None => strings::save_failed("HOME is not set"),
                Some(home) => {
                    let dir = PathBuf::from(home).join("Downloads");
                    match save_file_into(&from, &dir, &safe) {
                        Ok(dest) => strings::saved_to(&dest.to_string_lossy()),
                        Err(e) => strings::save_failed(&e.to_string()),
                    }
                }
            };
            let _ = mailbox.blocking_send(Input::Note(note));
        });
    }

    /// Lists `tui-drafts/*.txt` with their mtime, for the orphan recovery
    /// (section 8.5).
    async fn scan_draft_files(&mut self) {
        let dir = self.state.drafts_dir.clone();
        let files = tokio::task::spawn_blocking(move || {
            let mut files = Vec::new();
            if let Ok(rd) = std::fs::read_dir(&dir) {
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
            files
        })
        .await
        .unwrap_or_default();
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
            let payload = text.to_string();
            let mailbox = self.mailbox.clone();
            tokio::task::spawn_blocking(move || {
                let ok = Command::new("/usr/bin/pbcopy")
                    .stdin(Stdio::piped())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                    .and_then(|mut child| {
                        if let Some(mut stdin) = child.stdin.take() {
                            stdin.write_all(payload.as_bytes())?;
                        }
                        child.wait().map(|s| s.success())
                    })
                    .unwrap_or(false);
                let note = if ok { strings::COPIED } else { strings::COPY_FAILED }.to_string();
                let _ = mailbox.blocking_send(Input::Note(note));
            });
        } else {
            let mut out = std::io::stdout();
            let _ = out.write_all(&crate::osc::osc52_clipboard(text));
            let _ = out.flush();
            self.followups.push_back(Input::Note(strings::COPIED_OSC52.to_string()));
        }
    }
}

/// Runs `/usr/bin/open` with stdio disconnected (so macOS errors never paint
/// over the alternate screen) and waits for it to exit so no zombie child is
/// left behind. `/usr/bin/open` itself returns immediately after asking
/// LaunchServices to open the file.
fn run_open_detached(path: &Path) -> std::io::Result<()> {
    let status = Command::new("/usr/bin/open")
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(std::io::Error::other(format!("/usr/bin/open exited with {status}")))
    }
}

/// Creates a brand-new owner-only (`0600`) file (`create_new(true)` refuses
/// pre-existing files and symlinks) and writes `bytes` into it.
fn write_private_new(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(path)?;
    file.write_all(bytes)
}

/// Sanitizes an untrusted attachment filename into a single safe basename
/// component: strips directory separators (`/`, `\`), NUL, control and bidi
/// characters, and rejects `.` / `..` / hidden dot-only names.
pub fn sanitize_filename(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or("");
    let cleaned: String = base
        .chars()
        .filter(|&c| !c.is_control() && !crate::text::is_bidi_control(c) && c != '/' && c != '\\' && c != '\0')
        .collect();
    let trimmed = cleaned.trim().trim_start_matches('.');
    if trimmed.is_empty() { "attachment".to_string() } else { trimmed.to_string() }
}

/// Copies `from` into `dir` under a unique, sanitized filename created
/// atomically with `create_new(true)` (no TOCTOU race and never follows a
/// pre-existing symlink).
fn save_file_into(from: &Path, dir: &Path, safe_name: &str) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let (stem, ext) = split_stem_ext(safe_name);
    for i in 1u32..10_000 {
        let candidate = if i == 1 { safe_name.to_string() } else { format!("{stem} ({i}){ext}") };
        let dest = dir.join(&candidate);
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&dest) {
            Ok(mut out) => {
                let mut src = std::fs::File::open(from)?;
                if let Err(e) = std::io::copy(&mut src, &mut out) {
                    let _ = std::fs::remove_file(&dest);
                    return Err(e);
                }
                return Ok(dest);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::new(std::io::ErrorKind::AlreadyExists, "too many files with the same name"))
}

fn split_stem_ext(name: &str) -> (String, String) {
    match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s.to_string(), format!(".{e}")),
        _ => (name.to_string(), String::new()),
    }
}

/// `Effect::EditFile`: the body of a draft in `$VISUAL`, else `$EDITOR`,
/// else `vi`, split like a shell would (so `code --wait` works). The file is
/// created owner-only (`0600`) inside a `0700` `tui-drafts/` directory and
/// read back into `Input::EditorDone` — `update` stays pure (section 8.5).
///
/// Rust note: the editor is waited for on tokio's blocking pool
/// (`spawn_blocking`): the runtime's other tasks (the connection, the answers
/// in flight) go on meanwhile, and the result is handed to the loop directly,
/// not through a channel that could be full.
pub async fn run_editor(drafts_dir: PathBuf, path: String, content: String) -> Input {
    let file = path.clone();
    let read = tokio::task::spawn_blocking(move || {
        let mut dir_builder = std::fs::DirBuilder::new();
        dir_builder.recursive(true).mode(0o700);
        if dir_builder.create(&drafts_dir).is_err() {
            return None;
        }
        let _ = std::fs::set_permissions(&drafts_dir, std::fs::Permissions::from_mode(0o700));
        let target = Path::new(&file);
        // Open directly with 0600 so private draft text is never briefly 0644.
        let write_ok = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(target)
            .and_then(|mut f| f.write_all(content.as_bytes()));
        if write_ok.is_err() {
            return None;
        }
        let editor = std::env::var("VISUAL")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .or_else(|| std::env::var("EDITOR").ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()))
            .unwrap_or_else(|| "vi".to_string());
        // Rust note: `split_first` on a slice gives the head and the rest as
        // two borrows, here the program and its arguments.
        let parts = shell_words::split(&editor).unwrap_or_else(|_| vec![editor]);
        let Some((prog, args)) = parts.split_first() else {
            return None;
        };
        let status = Command::new(prog).args(args).arg(&file).status();
        match status {
            Ok(s) if s.success() => std::fs::read_to_string(&file).ok(),
            Ok(_) => {
                // Non-zero exit (e.g. `:cq` in vim): keep file on disk if
                // unreadable or still read back so user text is not silently lost.
                std::fs::read_to_string(&file).ok()
            }
            Err(_) => None,
        }
    })
    .await
    .unwrap_or(None);
    Input::EditorDone { path, content: read }
}

/// Whether the TUI runs on the Mac itself, not over SSH (section 9):
/// `SSH_CONNECTION`, `SSH_TTY` or `SSH_CLIENT` present means a remote session.
pub fn is_local() -> bool {
    std::env::var_os("SSH_CONNECTION").is_none()
        && std::env::var_os("SSH_TTY").is_none()
        && std::env::var_os("SSH_CLIENT").is_none()
}

/// The name to save `name` under, without overwriting an existing file:
/// `devis.pdf`, then `devis (2).pdf`, `devis (3).pdf`… (ui.md, « Pièces
/// jointes »). `exists` answers for a candidate name.
pub fn unique_name(name: &str, exists: &dyn Fn(&str) -> bool) -> String {
    if !exists(name) {
        return name.to_string();
    }
    let (stem, ext) = split_stem_ext(name);
    for i in 2..1000 {
        let candidate = format!("{stem} ({i}){ext}");
        if !exists(&candidate) {
            return candidate;
        }
    }
    format!("{stem} (copy){ext}")
}

/// Stops the process until the shell continues it (`fg`): the terminal has
/// been restored first. `SIGSTOP` cannot be caught, so no signal handler is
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
                    let retriable = e.is_retriable();
                    let msg = if retriable { Input::ConnectFailed(e.to_string()) } else { Input::ConnectFatal(e.to_string()) };
                    let _ = mailbox.send(msg).await;
                    if !retriable {
                        // Not our core on the socket or newer schema: no retry can fix it.
                        return;
                    }
                    tokio::time::sleep(Duration::from_secs(1)).await;
                }
            }
        }
    });
}

/// Writes the layout to `<dir>/tui-state.json`: a PID-specific temporary file
/// (0600), then atomic `rename`, so a crash or two concurrent TUIs never leave
/// a half-written file (section 5.5).
pub fn save_layout_to(dir: &Path, layout: &crate::state::Layout) {
    if std::fs::create_dir_all(dir).is_err() {
        tracing::warn!("cannot create {}", dir.display());
        return;
    }
    let path = dir.join("tui-state.json");
    let tmp = dir.join(format!("tui-state.json.{}.tmp", unsafe { libc::getpid() }));
    let Ok(text) = serde_json::to_string(layout) else { return };
    let write_res = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&tmp)
        .and_then(|mut f| f.write_all(text.as_bytes()))
        .and_then(|_| std::fs::rename(&tmp, &path));
    if write_res.is_err() {
        let _ = std::fs::remove_file(&tmp);
        tracing::warn!("cannot write {}", path.display());
    }
}

/// Reads the remembered layout from `<dir>/tui-state.json`; an unreadable
/// file gives the defaults, without an error (section 5.5).
pub fn load_layout_from(dir: &Path) -> crate::state::Layout {
    std::fs::read_to_string(dir.join("tui-state.json"))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// Returns true if a termination signal (`SIGTERM`/`SIGHUP`) is already ready.
fn signal_ready(sig: &mut tokio::signal::unix::Signal) -> bool {
    use std::task::{Context, Poll, Waker};
    let waker = Waker::noop();
    let mut cx = Context::from_waker(waker);
    matches!(sig.poll_recv(&mut cx), Poll::Ready(Some(())))
}

/// The interactive loop. Returns when the user quits or a signal arrives; the
/// terminal guard restores the terminal on the way out.
pub async fn run_interactive(data_dir: &PathBuf, start_core: bool) -> anyhow::Result<()> {
    let (mut terminal, guard) = terminal::enter()?;
    let size = terminal.size()?;
    let (mut runner, mut mailbox) = Runner::new((size.width, size.height), data_dir.clone(), start_core);
    runner.state.set_layout(load_layout_from(&nm_api::paths::default_data_dir()));
    runner.state.enhancements = guard.enhancements();
    let mut keys = crossterm::event::EventStream::new();
    let mut tick = tokio::time::interval(TICK);
    // Avoid firing thousands of catch-up ticks after returning from `$EDITOR`
    // or a `SIGTSTP`/`SIGCONT` suspend.
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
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
                    // Drain a bounded batch of already-queued mailbox inputs
                    // before redrawing to avoid redraw storms during sync bursts.
                    for _ in 0..MAX_DRAIN_PER_TURN {
                        if runner.state.quit || runner.editor.is_some() || runner.suspend {
                            break;
                        }
                        match mailbox.try_recv() {
                            Ok(next) => {
                                tracing::debug!(?next, "input");
                                runner.handle(next).await;
                            }
                            Err(_) => break,
                        }
                    }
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
                    Some(Ok(_)) => {}
                    // Stdin EOF / closed TTY / reader error: exit cleanly rather
                    // than spinning at 100% CPU in `tokio::select!`.
                    None => break Ok(()),
                    Some(Err(e)) => break Err(e.into()),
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
            if signal_ready(&mut term) || signal_ready(&mut hup) {
                return Ok(());
            }
            guard.resume()?;
            tick.reset();
            keys = crossterm::event::EventStream::new();
            // The screen was the editor's: clear and re-read size (the window
            // may have been resized while the editor ran).
            terminal.clear()?;
            let sz = terminal.size()?;
            runner.handle(Input::Resize(sz.width, sz.height)).await;
            runner.state.needs_draw = true;
            runner.handle(done).await;
        }
        // `ctrl-z` (a key in raw mode) or a `SIGTSTP` from outside: suspend
        // like vim (section 5.4).
        if suspend || runner.take_suspend() {
            drop(keys);
            guard.suspend();
            stop_until_continued();
            if signal_ready(&mut term) || signal_ready(&mut hup) {
                return Ok(());
            }
            guard.resume()?;
            tick.reset();
            keys = crossterm::event::EventStream::new();
            terminal.clear()?;
            let sz = terminal.size()?;
            runner.handle(Input::Resize(sz.width, sz.height)).await;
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

    #[test]
    fn sanitize_filename_blocks_traversal_and_controls() {
        assert_eq!(sanitize_filename("../../Library/LaunchAgents/evil.plist"), "evil.plist");
        assert_eq!(sanitize_filename("/Users/victim/.zshrc"), "zshrc");
        assert_eq!(sanitize_filename("a\\b\\report.pdf"), "report.pdf");
        assert_eq!(sanitize_filename(".."), "attachment");
        assert_eq!(sanitize_filename("invoice_\u{202E}fdp.exe"), "invoice_fdp.exe");
        assert_eq!(sanitize_filename("clean-file.pdf"), "clean-file.pdf");
    }

    #[test]
    fn save_file_into_creates_unique_files_without_overwriting_symlinks() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src.txt");
        let downloads = dir.path().join("Downloads");
        std::fs::write(&src, b"hello").unwrap();
        let first = save_file_into(&src, &downloads, "doc.txt").unwrap();
        assert_eq!(first.file_name().unwrap(), "doc.txt");
        let second = save_file_into(&src, &downloads, "doc.txt").unwrap();
        assert_eq!(second.file_name().unwrap(), "doc (2).txt");
        assert_eq!(std::fs::read(&second).unwrap(), b"hello");
    }

    #[test]
    fn layout_round_trips_and_creates_missing_directory() {
        let dir = tempfile::tempdir().unwrap();
        let nested = dir.path().join("nested").join("dir");
        let layout = crate::state::Layout {
            columns: crate::state::Columns::Three,
            list_rows: crate::state::ListRows::Three,
            status_bar: crate::state::StatusBar::Top,
        };
        save_layout_to(&nested, &layout);
        assert_eq!(load_layout_from(&nested), layout);
        let mode = std::fs::metadata(nested.join("tui-state.json")).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }

    #[test]
    fn write_private_new_sets_0600_and_refuses_existing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mail-1.html");
        write_private_new(&path, b"<p>hi</p>").unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        // Second write to the same path is refused (guards against pre-created files/symlinks).
        assert!(write_private_new(&path, b"other").is_err());
    }
}
