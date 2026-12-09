//! `nicemailer core stop` / `start`, and `nicemailer-tui --start-core`: the
//! core of the app run by launchd as the agent `eu.nicemailer.core`
//! (`docs/app-bundle.md`, "Stopping it"). Moved here from the CLI so that
//! the TUI starts the core the same way (`specifications/tui.md`,
//! section 5.2).
//!
//! These commands talk to macOS `launchd` (`/bin/launchctl`), not to the core:
//! starting a core that does not run cannot go through its socket, and a stop
//! by SIGTERM is the one the core already handles (it finishes its work,
//! closes its files cleanly and leaves with code 0, which `KeepAlive` does not
//! restart). No method of the contract is involved.
//!
//! Both commands are synchronous and may block for up to 15–30 s while waiting
//! for the core to leave or answer; async callers must run them through
//! `tokio::task::spawn_blocking`. Both also succeed when there is nothing to
//! do, so that they can be run twice.

use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::{Context, bail};
use nm_api::paths;

/// The label of the agent, as declared by `scripts/make-bundle.sh`.
const LABEL: &str = "eu.nicemailer.core";
/// An absolute path: the command must not depend on the caller's `PATH`.
const LAUNCHCTL: &str = "/bin/launchctl";

/// How long a stop may take. Longer than launchd's own limit before it kills
/// the process (`exit timeout` of the agent), so that a slow stop is reported
/// from what really happened.
const STOP_PATIENCE: Patience = Patience { every: Duration::from_millis(50), limit: Duration::from_secs(30) };
/// How long a start may take before the core answers. A database upgrade does
/// not lengthen it: the core answers on its socket during one.
const START_PATIENCE: Patience = Patience { every: Duration::from_millis(50), limit: Duration::from_secs(15) };

/// How often to check, and for how long.
///
/// Rust note: `#[derive(Clone, Copy)]` lets this small value be passed around
/// by copy, without moving it (ownership) or borrowing it.
#[derive(Clone, Copy)]
struct Patience {
    every: Duration,
    limit: Duration,
}

/// What launchd says of the agent.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
enum AgentState {
    /// launchd does not know the agent: the app was never opened, or it was
    /// turned off in the Login Items.
    NotLoaded,
    /// Known, with no process.
    NotRunning,
    /// Known, with a process.
    Running,
    /// Between the two, such as a core that failed and is about to be started
    /// again by `KeepAlive`.
    Changing,
}

/// The state written by `launchctl print`, a pure function so that it can be
/// tested on real output.
///
/// Only the line at the first level counts: the sections nested in the output
/// have `state = active` lines of their own, indented by two tabs.
fn parse_state(printed: &str) -> AgentState {
    let state = printed.lines().find_map(|line| line.strip_prefix("\tstate = "));
    match state.map(str::trim) {
        Some("running") => AgentState::Running,
        Some("not running") => AgentState::NotRunning,
        _ => AgentState::Changing,
    }
}

/// Whether launchd refuses to start the program, which `launchctl kickstart`
/// does not report: its signature no longer meets the constraint recorded
/// when the app registered the agent (`docs/app-bundle.md`, "Signature").
fn spawn_refused(printed: &str) -> bool {
    printed.lines().any(|line| line.trim() == "job state = spawn failed")
}

/// Runs `launchctl`. A trait, so that the tests play launchd: they must never
/// stop the real core of the machine they run on.
///
/// Rust note: a trait declares what a type can do; the functions below accept
/// any type that implements it (`&impl Launchd`).
trait Launchd {
    /// `Ok(Ok(stdout))` when `launchctl` succeeded, `Ok(Err(stderr))` when it
    /// exited non-zero, or `Err` if `launchctl` could not be spawned.
    fn run(&self, args: &[&str]) -> anyhow::Result<Result<String, String>>;
}

/// The real launchd, for the agent of the logged-in user.
struct System;

impl Launchd for System {
    fn run(&self, args: &[&str]) -> anyhow::Result<Result<String, String>> {
        let output = Command::new(LAUNCHCTL)
            .args(args)
            .stdin(Stdio::null())
            .output()
            .with_context(|| format!("cannot run {LAUNCHCTL}"))?;
        if output.status.success() {
            Ok(Ok(String::from_utf8_lossy(&output.stdout).into_owned()))
        } else {
            Ok(Err(String::from_utf8_lossy(&output.stderr).trim().to_owned()))
        }
    }
}

/// The agent in the domain of the current user: `gui/501/eu.nicemailer.core`.
fn target() -> String {
    // Rust note: `unsafe` is required to call a C function; `getuid` has no
    // precondition and cannot fail.
    let uid = unsafe { libc::getuid() };
    format!("gui/{uid}/{LABEL}")
}

fn agent_state(launchd: &impl Launchd, target: &str) -> anyhow::Result<AgentState> {
    Ok(match launchd.run(&["print", target])? {
        Ok(printed) => parse_state(&printed),
        Err(_) => AgentState::NotLoaded,
    })
}

/// Whether a core answers on this socket. Connecting changes nothing, unlike
/// taking the lock of the mailbox for a moment, which could make a core that
/// is starting believe that another one holds it. The socket file left by a
/// crash refuses the connection.
fn core_answers(socket: &Path) -> bool {
    UnixStream::connect(socket).is_ok()
}

/// Checks until `done` is true; false if the time ran out.
fn wait_until(patience: Patience, mut done: impl FnMut() -> anyhow::Result<bool>) -> anyhow::Result<bool> {
    let started = Instant::now();
    loop {
        if done()? {
            return Ok(true);
        }
        if started.elapsed() >= patience.limit {
            return Ok(false);
        }
        std::thread::sleep(patience.every);
    }
}

/// What a command did, for the message it prints.
#[derive(Debug, PartialEq, Eq)]
enum Outcome {
    Stopped,
    AlreadyStopped,
    Started,
    AlreadyRunning,
}

impl Outcome {
    fn message(&self) -> &'static str {
        match self {
            Outcome::Stopped => "Core stopped.",
            Outcome::AlreadyStopped => "The core is not running.",
            Outcome::Started => "Core started.",
            Outcome::AlreadyRunning => "The core is already running.",
        }
    }
}

/// Stops the core of the app.
fn stop_agent(launchd: &impl Launchd, target: &str, socket: &Path, patience: Patience) -> anyhow::Result<Outcome> {
    match agent_state(launchd, target)? {
        AgentState::Running => {}
        AgentState::Changing => {
            bail!("launchd is restarting the core, which keeps failing: see core.log of the mailbox, then try again")
        }
        // No core of the agent. One that answers was started by hand, and
        // launchd cannot reach it.
        AgentState::NotLoaded | AgentState::NotRunning if core_answers(socket) => {
            bail!("this core was started by hand: stop it where it runs (Ctrl-C)")
        }
        AgentState::NotLoaded | AgentState::NotRunning => return Ok(Outcome::AlreadyStopped),
    }
    // Refused when the core left between the two calls: the wait below then
    // sees that it is gone, which is what was asked.
    let _ = launchd.run(&["kill", "SIGTERM", target])?;
    let mut restarting = false;
    let gone = wait_until(patience, || match agent_state(launchd, target)? {
        AgentState::NotRunning | AgentState::NotLoaded => Ok(true),
        AgentState::Changing => {
            restarting = true;
            Ok(true)
        }
        AgentState::Running => Ok(false),
    })?;
    if restarting {
        bail!("launchd is restarting the core, which keeps failing: see core.log of the mailbox, then try again");
    }
    if !gone {
        bail!("the core is still running after {} s: see core.log of the mailbox", patience.limit.as_secs());
    }
    Ok(Outcome::Stopped)
}

/// Starts the core of the app.
fn start_agent(launchd: &impl Launchd, target: &str, socket: &Path, patience: Patience) -> anyhow::Result<Outcome> {
    if core_answers(socket) {
        return Ok(Outcome::AlreadyRunning);
    }
    // Only the app can register the agent (`SMAppService`).
    match agent_state(launchd, target)? {
        AgentState::NotLoaded => {
            bail!("the core is not installed as a background item: open NiceMailer once, and allow it in System Settings > General > Login Items if asked");
        }
        // Already starting (e.g. launched by Login Items or a concurrent
        // caller) before `core.sock` is bound: `kickstart` without `-k` would
        // return an "already in progress" error, so wait directly.
        AgentState::Running | AgentState::Changing => {}
        AgentState::NotRunning => {
            if let Err(stderr) = launchd.run(&["kickstart", target])? {
                if core_answers(socket) {
                    return Ok(Outcome::AlreadyRunning);
                }
                match agent_state(launchd, target)? {
                    AgentState::Running | AgentState::Changing => {}
                    AgentState::NotLoaded => {
                        bail!("the core is not installed as a background item: open NiceMailer once, and allow it in System Settings > General > Login Items if asked");
                    }
                    AgentState::NotRunning => {
                        if stderr.is_empty() {
                            bail!("the core is not installed as a background item: open NiceMailer once, and allow it in System Settings > General > Login Items if asked");
                        }
                        bail!("launchctl kickstart refused to start the core: {stderr}");
                    }
                }
            }
        }
    }
    if wait_until(patience, || Ok(core_answers(socket)))? {
        return Ok(Outcome::Started);
    }
    let refused = launchd.run(&["print", target])?.is_ok_and(|printed| spawn_refused(&printed));
    if refused {
        bail!("launchd refuses to start this build of the core: open NiceMailer, which registers it again");
    }
    bail!("the core did not answer within {} s: see core.log of the mailbox", patience.limit.as_secs())
}

/// The mailbox the agent serves: launchd gives its core no variable, so it is
/// the one chosen in the app, whatever `NICEMAILER_DATA_DIR` says here.
fn agent_data_dir() -> PathBuf {
    let default = paths::default_data_dir();
    let chosen = std::fs::read_to_string(default.join(paths::CHOICE_FILE)).ok();
    paths::resolve(None, chosen.as_deref(), default)
}

/// Whether two paths name one folder, through symbolic links if they exist.
fn same_dir(a: &Path, b: &Path) -> bool {
    let real = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    real(a) == real(b)
}

/// Checks the mailbox before launchd is asked anything: stopping or starting
/// the core of the app because of a command aimed at another mailbox would be
/// a surprise.
fn check_mailbox_against(data_dir: &Path, agent_dir: &Path, for_stop: bool) -> anyhow::Result<()> {
    if !same_dir(data_dir, agent_dir) {
        let hint = if for_stop {
            "Stop a core started by hand where it runs (Ctrl-C)"
        } else {
            "Start a core for another mailbox by hand (`make core` in development)"
        };
        bail!(
            "{} is not the mailbox of the app's core ({}): this command only acts on that core. {hint}",
            data_dir.display(),
            agent_dir.display()
        );
    }
    Ok(())
}

fn check_mailbox(data_dir: &Path, for_stop: bool) -> anyhow::Result<PathBuf> {
    let agent_dir = agent_data_dir();
    check_mailbox_against(data_dir, &agent_dir, for_stop)?;
    Ok(agent_dir)
}

/// `nicemailer core stop`, on the mailbox the command was given.
pub fn stop(data_dir: &Path) -> anyhow::Result<()> {
    let agent_dir = check_mailbox(data_dir, true)?;
    let socket = agent_dir.join(paths::SOCKET);
    let outcome = stop_agent(&System, &target(), &socket, STOP_PATIENCE)?;
    println!("{}", outcome.message());
    Ok(())
}

/// `nicemailer core start`, on the mailbox the command was given.
pub fn start(data_dir: &Path) -> anyhow::Result<()> {
    let agent_dir = check_mailbox(data_dir, false)?;
    let socket = agent_dir.join(paths::SOCKET);
    let outcome = start_agent(&System, &target(), &socket, START_PATIENCE)?;
    println!("{}", outcome.message());
    Ok(())
}

/// `nicemailer-tui --start-core`: starts the core of the app when none
/// answers, then returns. Nothing is printed when a core already answers
/// (including a hand-started development core on a custom `data_dir`).
pub fn start_if_needed(data_dir: &Path) -> anyhow::Result<()> {
    if core_answers(&data_dir.join(paths::SOCKET)) {
        return Ok(());
    }
    let agent_dir = check_mailbox(data_dir, false)?;
    let socket = agent_dir.join(paths::SOCKET);
    start_agent(&System, &target(), &socket, START_PATIENCE)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::os::unix::net::UnixListener;

    /// The output of `launchctl print` for a running agent, shortened from a
    /// real one: the nested `state = active` must not be taken for its state.
    const RUNNING: &str = "gui/501/eu.nicemailer.core = {\n\tactive count = 1\n\tstate = running\n\n\tpid = 1160\n\tendpoints = {\n\t\t\"x\" = {\n\t\t\tport = 0x1\n\t\t}\n\t}\n\tevent channels = {\n\t\tstate = active\n\t}\n}\n";
    const STOPPED: &str = "gui/501/eu.nicemailer.core = {\n\tactive count = 0\n\tstate = not running\n\n\tlast exit code = 0\n\tevent channels = {\n\t\tstate = active\n\t}\n}\n";
    const REFUSED: &str = "gui/501/eu.nicemailer.core = {\n\tstate = not running\n\tjob state = spawn failed\n\tlast exit code = 78: EX_CONFIG\n}\n";
    const SCHEDULED: &str = "gui/501/eu.nicemailer.core = {\n\tstate = spawn scheduled\n}\n";

    const QUICK: Patience = Patience { every: Duration::from_millis(1), limit: Duration::from_millis(40) };

    /// launchd played by a test. `prints` are the answers to `print`, in
    /// order, the last one repeating; `None` is an unknown agent.
    struct FakeLaunchd {
        prints: RefCell<VecDeque<Option<&'static str>>>,
        calls: RefCell<Vec<String>>,
        /// `kickstart` is refused (with optional stderr).
        refuse_kickstart: Option<&'static str>,
        /// The socket `kickstart` makes a core answer on.
        starts_on: Option<PathBuf>,
        /// Keeps that core's socket open until the end of the test.
        listener: RefCell<Option<UnixListener>>,
    }

    impl FakeLaunchd {
        fn new(prints: &[Option<&'static str>]) -> Self {
            FakeLaunchd {
                prints: RefCell::new(prints.iter().copied().collect()),
                calls: RefCell::new(Vec::new()),
                refuse_kickstart: None,
                starts_on: None,
                listener: RefCell::new(None),
            }
        }

        /// The commands other than `print`: those that change something.
        fn actions(&self) -> Vec<String> {
            self.calls.borrow().iter().filter(|c| !c.starts_with("print")).cloned().collect()
        }
    }

    impl Launchd for FakeLaunchd {
        fn run(&self, args: &[&str]) -> anyhow::Result<Result<String, String>> {
            self.calls.borrow_mut().push(args.join(" "));
            Ok(match args[0] {
                "print" => {
                    let mut prints = self.prints.borrow_mut();
                    let current = if prints.len() > 1 { prints.pop_front().unwrap() } else { prints[0] };
                    match current {
                        Some(s) => Ok(s.to_string()),
                        None => Err("Could not find service".to_string()),
                    }
                }
                "kickstart" if self.refuse_kickstart.is_some() => Err(self.refuse_kickstart.unwrap().to_string()),
                "kickstart" => {
                    if let Some(socket) = &self.starts_on {
                        *self.listener.borrow_mut() = Some(UnixListener::bind(socket).unwrap());
                    }
                    Ok(String::new())
                }
                _ => Ok(String::new()),
            })
        }
    }

    /// A folder for a socket, and the path of that socket.
    fn socket() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(paths::SOCKET);
        (dir, path)
    }

    #[test]
    fn the_state_is_read_at_the_first_level_only() {
        assert_eq!(parse_state(RUNNING), AgentState::Running);
        assert_eq!(parse_state(STOPPED), AgentState::NotRunning);
        assert_eq!(parse_state(SCHEDULED), AgentState::Changing);
        // Only a nested state: not the state of the agent.
        assert_eq!(parse_state("x = {\n\tsub = {\n\t\tstate = running\n\t}\n}\n"), AgentState::Changing);
    }

    #[test]
    fn a_refused_spawn_is_recognized() {
        assert!(spawn_refused(REFUSED));
        assert!(!spawn_refused(STOPPED));
        assert!(!spawn_refused(RUNNING));
    }

    #[test]
    fn stop_sends_sigterm_and_waits_for_the_core_to_leave() {
        let (_dir, sock) = socket();
        let launchd = FakeLaunchd::new(&[Some(RUNNING), Some(RUNNING), Some(RUNNING), Some(STOPPED)]);
        assert_eq!(stop_agent(&launchd, "t", &sock, QUICK).unwrap(), Outcome::Stopped);
        assert_eq!(launchd.actions(), ["kill SIGTERM t"]);
        // The state was read until the core had left.
        assert_eq!(launchd.calls.borrow().iter().filter(|c| c.starts_with("print")).count(), 4);
    }

    #[test]
    fn stop_fails_if_keepalive_schedules_a_restart() {
        let (_dir, sock) = socket();
        let launchd = FakeLaunchd::new(&[Some(RUNNING), Some(SCHEDULED)]);
        let error = stop_agent(&launchd, "t", &sock, QUICK).unwrap_err().to_string();
        assert!(error.contains("keeps failing"), "{error}");
    }

    #[test]
    fn stop_twice_succeeds_and_sends_nothing() {
        let (_dir, sock) = socket();
        for state in [Some(STOPPED), None] {
            let launchd = FakeLaunchd::new(&[state]);
            assert_eq!(stop_agent(&launchd, "t", &sock, QUICK).unwrap(), Outcome::AlreadyStopped);
            assert!(launchd.actions().is_empty());
        }
    }

    #[test]
    fn stop_reports_a_core_that_does_not_leave() {
        let (_dir, sock) = socket();
        let launchd = FakeLaunchd::new(&[Some(RUNNING)]);
        let error = stop_agent(&launchd, "t", &sock, QUICK).unwrap_err().to_string();
        assert!(error.contains("still running"), "{error}");
    }

    #[test]
    fn stop_refuses_a_core_started_by_hand() {
        let (_dir, sock) = socket();
        let _core = UnixListener::bind(&sock).unwrap();
        for state in [Some(STOPPED), None] {
            let launchd = FakeLaunchd::new(&[state]);
            let error = stop_agent(&launchd, "t", &sock, QUICK).unwrap_err().to_string();
            assert!(error.contains("started by hand"), "{error}");
            assert!(launchd.actions().is_empty());
        }
    }

    #[test]
    fn stop_says_when_launchd_keeps_restarting_a_failing_core() {
        let (_dir, sock) = socket();
        let launchd = FakeLaunchd::new(&[Some(SCHEDULED)]);
        let error = stop_agent(&launchd, "t", &sock, QUICK).unwrap_err().to_string();
        assert!(error.contains("keeps failing"), "{error}");
        assert!(launchd.actions().is_empty());
    }

    #[test]
    fn start_asks_launchd_and_waits_for_the_core_to_answer() {
        let (_dir, sock) = socket();
        let mut launchd = FakeLaunchd::new(&[Some(STOPPED)]);
        launchd.starts_on = Some(sock.clone());
        assert_eq!(start_agent(&launchd, "t", &sock, QUICK).unwrap(), Outcome::Started);
        assert_eq!(launchd.actions(), ["kickstart t"]);
    }

    #[test]
    fn start_waits_without_kickstart_when_already_starting() {
        let (_dir, sock) = socket();
        // Agent is Running (or Changing) before the socket binds: kickstart
        // must not be called (it would fail with EALREADY and misreport "not installed").
        for state in [Some(RUNNING), Some(SCHEDULED)] {
            let mut launchd = FakeLaunchd::new(&[state]);
            launchd.refuse_kickstart = Some("Operation already in progress");
            let error = start_agent(&launchd, "t", &sock, QUICK).unwrap_err().to_string();
            assert!(error.contains("did not answer"), "{error}");
            assert!(launchd.actions().is_empty());
        }
    }

    #[test]
    fn start_does_nothing_when_a_core_answers() {
        let (_dir, sock) = socket();
        let _core = UnixListener::bind(&sock).unwrap();
        let launchd = FakeLaunchd::new(&[Some(RUNNING)]);
        assert_eq!(start_agent(&launchd, "t", &sock, QUICK).unwrap(), Outcome::AlreadyRunning);
        assert!(launchd.calls.borrow().is_empty());
    }

    #[test]
    fn a_socket_left_by_a_crash_is_not_a_running_core() {
        let (_dir, sock) = socket();
        // Rust note: the listener is dropped at once, its file stays behind.
        drop(UnixListener::bind(&sock).unwrap());
        assert!(sock.exists());
        assert!(!core_answers(&sock));
    }

    #[test]
    fn start_explains_an_agent_the_app_has_not_registered_or_kickstart_stderr() {
        let (_dir, sock) = socket();
        let launchd = FakeLaunchd::new(&[None]);
        let error = start_agent(&launchd, "t", &sock, QUICK).unwrap_err().to_string();
        assert!(error.contains("open NiceMailer once"), "{error}");
        assert!(launchd.actions().is_empty());

        let mut refused = FakeLaunchd::new(&[Some(STOPPED)]);
        refused.refuse_kickstart = Some("");
        let error = start_agent(&refused, "t", &sock, QUICK).unwrap_err().to_string();
        assert!(error.contains("open NiceMailer once"), "{error}");

        let mut stderr = FakeLaunchd::new(&[Some(STOPPED)]);
        stderr.refuse_kickstart = Some("Domain does not support specified action");
        let error = start_agent(&stderr, "t", &sock, QUICK).unwrap_err().to_string();
        assert!(error.contains("Domain does not support"), "{error}");
    }

    #[test]
    fn start_tells_a_refused_spawn_from_a_silent_core() {
        let (_dir, sock) = socket();
        let launchd = FakeLaunchd::new(&[Some(REFUSED)]);
        let error = start_agent(&launchd, "t", &sock, QUICK).unwrap_err().to_string();
        assert!(error.contains("refuses to start"), "{error}");

        let launchd = FakeLaunchd::new(&[Some(STOPPED)]);
        let error = start_agent(&launchd, "t", &sock, QUICK).unwrap_err().to_string();
        assert!(error.contains("did not answer"), "{error}");
    }

    #[test]
    fn check_mailbox_wording_matches_stop_and_start() {
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        let stop_err = check_mailbox_against(a.path(), b.path(), true).unwrap_err().to_string();
        assert!(stop_err.contains("Stop a core"), "{stop_err}");
        let start_err = check_mailbox_against(a.path(), b.path(), false).unwrap_err().to_string();
        assert!(start_err.contains("Start a core"), "{start_err}");
    }

    #[test]
    fn two_spellings_of_a_folder_are_the_same_folder() {
        let dir = tempfile::tempdir().unwrap();
        let link = dir.path().join("link");
        let real = dir.path().join("real");
        std::fs::create_dir(&real).unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        assert!(same_dir(&real, &link));
        assert!(same_dir(&real, &real.join(".")));
        assert!(!same_dir(&real, dir.path()));
    }
}
