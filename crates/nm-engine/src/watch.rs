//! Watching `config.toml` and `accounts.toml` to apply them without a
//! restart (`configuration.md`, section 4).
//!
//! The directory of each file is watched, not the file itself: editors save
//! by writing a new file and renaming it over the old one, and a watch on
//! the old file would stop at the first save. The directory also sees the
//! file appear when it did not exist.
//!
//! A dotfiles repository often makes `~/.config/nicemailer/config.toml` a
//! symbolic link to a file of the repository. Editing that file changes
//! nothing in `~/.config/nicemailer`, so the directory of the link's target
//! is watched too.
//!
//! One save produces several file system events (write, rename, attribute
//! change). They are grouped: the callback runs once the directory has been
//! quiet for [`QUIET`]. Reading a half-written file is harmless anyway: it
//! is refused as invalid, and the next event reads it again, complete.

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use notify::{EventKind, RecursiveMode, Watcher as _};

/// How long the directory must stay quiet before the file is read.
pub const QUIET: Duration = Duration::from_millis(150);
/// Maximum total time events are debounced before firing `on_change`, so a
/// continuously written file cannot starve reloads indefinitely.
const MAX_WAIT: Duration = Duration::from_secs(2);

/// A running watch. Dropping it stops the watch and joins its thread cleanly.
pub struct Watcher {
    inner: Option<notify::RecommendedWatcher>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Watcher {
    fn drop(&mut self) {
        // Drop the `notify` watcher first so its handler drops `tx`, closing
        // the channel and letting the debounce thread exit cleanly.
        self.inner.take();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Inserts a directory into `dirs` using its canonical path when available
/// (deduplicating macOS `/var` vs `/private/var` aliases).
fn insert_dir(dirs: &mut BTreeSet<PathBuf>, dir: PathBuf) {
    dirs.insert(std::fs::canonicalize(&dir).unwrap_or(dir));
}

/// Resolves a symlink (even if dangling) to its target path so we can watch
/// the target's parent directory as soon as it exists.
fn symlink_target(path: &Path) -> Option<PathBuf> {
    if let Ok(target) = std::fs::canonicalize(path) {
        return (target != path).then_some(target);
    }
    let meta = std::fs::symlink_metadata(path).ok()?;
    if !meta.file_type().is_symlink() {
        return None;
    }
    let link = std::fs::read_link(path).ok()?;
    let resolved = if link.is_absolute() {
        link
    } else {
        path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new(".")).join(link)
    };
    Some(resolved)
}

/// Starts watching `paths`; `on_change` runs on a thread of its own after
/// each group of changes to any of them (one callback for a save that
/// touches both). Creates the directory of each file if it is missing, so
/// that a file deleted, or created later, is still seen.
///
/// The names are matched without their directory: `config.toml` and
/// `accounts.toml` live in the same one, and an event about another file
/// of that name in a watched directory only costs a read that finds
/// nothing changed.
pub fn watch(paths: &[&Path], on_change: impl Fn() + Send + 'static) -> Result<Watcher, String> {
    let mut dirs: BTreeSet<PathBuf> = BTreeSet::new();
    let mut names: BTreeSet<OsString> = BTreeSet::new();
    for path in paths {
        let dir = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new(".")).to_path_buf();
        std::fs::create_dir_all(&dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
        insert_dir(&mut dirs, dir);
        if let Some(n) = path.file_name() {
            names.insert(n.to_os_string());
        }
        // Watch the target's directory too, even when the symlink is dangling
        // and its target file has not been created yet (dotfiles setup).
        if let Some(target) = symlink_target(path)
            && let (Some(d), Some(n)) = (target.parent(), target.file_name())
        {
            if d.is_dir() {
                insert_dir(&mut dirs, d.to_path_buf());
            }
            names.insert(n.to_os_string());
        }
    }

    // An event about the file, under any of its names.
    start(dirs, move |path| path.file_name().is_some_and(|n| names.contains(n)), on_change)
}

/// Starts watching every file of the directory `dir` (the themes,
/// `themes.md`, section 3): a file added, changed, renamed or deleted runs
/// `on_change`, grouped as in [`watch`]. Creates the directory if it is
/// missing. When `dir` is a symbolic link (a dotfiles repository), the
/// directory it points to is watched too.
pub fn watch_dir(dir: &Path, on_change: impl Fn() + Send + 'static) -> Result<Watcher, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    let mut dirs = BTreeSet::new();
    insert_dir(&mut dirs, dir.to_path_buf());
    if let Some(target) = symlink_target(dir)
        && target.is_dir()
    {
        insert_dir(&mut dirs, target);
    }
    // The watch is not recursive: every event is about a file of the
    // directory.
    start(dirs, |_| true, on_change)
}

/// Watches `dirs`, not recursively; runs `on_change` after each group of
/// events about a path for which `relevant` says yes.
fn start(
    dirs: BTreeSet<PathBuf>,
    relevant: impl Fn(&Path) -> bool + Send + 'static,
    on_change: impl Fn() + Send + 'static,
) -> Result<Watcher, String> {
    // Bounded channel of size 1: bursts coalesce without unbounded memory
    // growth, because the debounce thread only needs to know that at least
    // one relevant event occurred.
    let (tx, rx) = mpsc::sync_channel::<()>(1);
    let handler = move |res: notify::Result<notify::Event>| {
        let relevant = match res {
            // Pure access/read events never modify the file; ignore them so
            // reading the config does not trigger spurious reloads.
            Ok(event) if matches!(event.kind, EventKind::Access(_)) => false,
            Ok(event) => event.paths.is_empty() || event.paths.iter().any(|p| relevant(p)),
            // An error of the watch (events lost by the system): read the
            // file again to be sure.
            Err(_) => true,
        };
        if relevant {
            let _ = tx.try_send(());
        }
    };
    let mut inner = notify::recommended_watcher(handler).map_err(|e| e.to_string())?;
    for d in &dirs {
        inner.watch(d, RecursiveMode::NonRecursive).map_err(|e| format!("cannot watch {}: {e}", d.display()))?;
    }

    let thread = std::thread::Builder::new()
        .name("nicemailer-config-watch".into())
        .spawn(move || {
            // `recv` fails once the watcher, which owns the sending side
            // through its handler, is dropped: the thread then ends.
            while rx.recv().is_ok() {
                // Wait until no event arrived for `QUIET`, capped at
                // `MAX_WAIT` from the first event so continuous writes cannot
                // starve `on_change`.
                let max_deadline = Instant::now() + MAX_WAIT;
                loop {
                    let remaining = max_deadline.saturating_duration_since(Instant::now());
                    if remaining.is_zero() {
                        break;
                    }
                    match rx.recv_timeout(QUIET.min(remaining)) {
                        Ok(()) => continue,
                        Err(mpsc::RecvTimeoutError::Timeout) => break,
                        Err(mpsc::RecvTimeoutError::Disconnected) => return,
                    }
                }
                on_change();
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(Watcher { inner: Some(inner), thread: Some(thread) })
}
