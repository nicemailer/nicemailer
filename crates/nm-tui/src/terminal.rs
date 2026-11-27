//! The terminal itself (`specifications/tui.md`, section 5.4): crossterm,
//! alternate screen, raw mode, hidden cursor — and above all the guarantee
//! that the terminal is always left in its original state: a `Drop` guard, a
//! panic hook, `SIGTERM` / `SIGHUP`, and `ctrl-z` suspends like vim after
//! having rendered the terminal, unless `keymap.toml` binds `ctrl-z`.

use std::io::{self, Write};

use crossterm::cursor::{Hide, Show};
use crossterm::event::{DisableBracketedPaste, EnableBracketedPaste, KeyboardEnhancementFlags, PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags};
use crossterm::execute;
use crossterm::terminal::{EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode, supports_keyboard_enhancement};
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;

pub type AppTerminal = Terminal<CrosstermBackend<io::Stdout>>;

/// Restores the terminal on drop, whatever happens: normal exit, error,
/// panic (the panic hook calls [`restore`] before printing), signal (the
/// loop restores before exiting).
pub struct TerminalGuard {
    /// Whether the kitty keyboard protocol was pushed, to pop it back.
    enhancements: bool,
}

/// Puts the terminal in the TUI's mode and returns the guard that restores
/// it. Also installs the panic hook, once.
pub fn enter() -> io::Result<(AppTerminal, TerminalGuard)> {
    install_panic_hook();
    enable_raw_mode()?;
    let mut out = io::stdout();
    // No mouse capture is ever enabled (section 3: no mouse in the v1), so
    // none is touched on the way out either: enabling it at exit would leave
    // the shell printing escape sequences on every click.
    // Bracketed paste: a paste arrives as one event, not as keys — a
    // pasted list of addresses is not committed comma by comma, and does not
    // ask a suggestion per character.
    execute!(out, EnterAlternateScreen, Hide, EnableBracketedPaste)?;
    // Rust note: the kitty protocol makes `esc` answer at once and tells
    // `ctrl-i` from Tab and the like apart (section 5.4). Without it the TUI
    // still works; some keys are ambiguous (section 6.3).
    let enhancements = supports_keyboard_enhancement().unwrap_or(false);
    if enhancements {
        execute!(out, PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES))?;
    }
    let terminal = Terminal::new(CrosstermBackend::new(out))?;
    Ok((terminal, TerminalGuard { enhancements }))
}

impl TerminalGuard {
    /// Whether the terminal accepted the kitty keyboard protocol: without
    /// it, some keys are ambiguous (section 6.3).
    pub fn enhancements(&self) -> bool {
        self.enhancements
    }

    /// Renders the terminal back to its original state. Called by `Drop`, by
    /// the panic hook and by the signal handlers; safe to call twice.
    pub fn restore(&self) {
        let mut out = io::stdout();
        let _ = leave_sequences(&mut out, self.enhancements);
        let _ = disable_raw_mode();
        let _ = out.flush();
    }

    /// Renders the terminal for a suspend (`ctrl-z`) or the external editor:
    /// raw mode off, alternate screen left, cursor back.
    /// [`TerminalGuard::resume`] takes it again.
    pub fn suspend(&self) {
        self.restore();
    }

    /// Takes the terminal again after a `SIGCONT` or the editor.
    pub fn resume(&self) -> io::Result<()> {
        enable_raw_mode()?;
        let mut out = io::stdout();
        execute!(out, EnterAlternateScreen, Hide, EnableBracketedPaste)?;
        if self.enhancements {
            execute!(out, PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES))?;
        }
        out.flush()?;
        Ok(())
    }
}

/// The escape sequences that give the terminal back: the keyboard protocol
/// popped (when pushed), the cursor shown, the alternate screen left. Nothing
/// about the mouse: the TUI never captures it, and turning the capture on at
/// the exit would make every click in the shell print escape sequences.
///
/// Rust note: `impl Write` accepts any writer (stdout, or a `Vec<u8>` in the
/// tests), so the sequences are tested without a terminal.
fn leave_sequences(out: &mut impl Write, enhancements: bool) -> io::Result<()> {
    if enhancements {
        execute!(out, PopKeyboardEnhancementFlags)?;
    }
    execute!(out, DisableBracketedPaste, Show, LeaveAlternateScreen)
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        self.restore();
    }
}

/// The panic hook: the terminal is restored *before* the error is written,
/// so the panic is readable in the normal screen (section 5.4).
fn install_panic_hook() {
    use std::sync::Once;
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            // Best effort: a terminal already restored is left alone.
            let _ = disable_raw_mode();
            let mut out = io::stdout();
            let _ = leave_sequences(&mut out, true);
            let _ = out.flush();
            previous(info);
        }));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaving_never_turns_the_mouse_capture_on() {
        for enhancements in [false, true] {
            let mut out = Vec::new();
            leave_sequences(&mut out, enhancements).unwrap();
            let text = String::from_utf8_lossy(&out);
            // `?1000h` (and its kin 1002, 1003, 1006) turn the mouse
            // reporting on.
            for mode in ["?1000h", "?1002h", "?1003h", "?1006h"] {
                assert!(!text.contains(mode), "{mode} in {text:?}");
            }
            assert!(text.contains("?1049l"), "the alternate screen is left: {text:?}");
            assert!(text.contains("?25h"), "the cursor is shown: {text:?}");
            assert!(text.contains("?2004l"), "the bracketed paste is turned off: {text:?}");
            assert_eq!(text.contains("\x1b[<"), enhancements, "the keyboard protocol is popped when pushed: {text:?}");
        }
    }
}
