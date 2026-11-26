//! The terminal itself (`specifications/tui.md`, section 5.4): crossterm,
//! alternate screen, raw mode, hidden cursor — and above all the guarantee
//! that the terminal is always left in its original state: a `Drop` guard, a
//! panic hook, `SIGTERM` / `SIGHUP`, and `ctrl-z` suspends like vim after
//! having rendered the terminal, unless `keymap.toml` binds `ctrl-z`.

use std::io::{self, Write};

use crossterm::cursor::{Hide, Show};
use crossterm::event::{DisableMouseCapture, EnableMouseCapture, KeyboardEnhancementFlags, PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags};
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
    execute!(out, EnterAlternateScreen, Hide, DisableMouseCapture)?;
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
    /// Renders the terminal back to its original state. Called by `Drop`, by
    /// the panic hook and by the signal handlers; safe to call twice.
    pub fn restore(&self) {
        let mut out = io::stdout();
        if self.enhancements {
            let _ = execute!(out, PopKeyboardEnhancementFlags);
        }
        let _ = execute!(out, Show, LeaveAlternateScreen, EnableMouseCapture);
        let _ = disable_raw_mode();
        let _ = out.flush();
    }

    /// Renders the terminal for a suspend (`ctrl-z`): raw mode off, alternate
    /// screen left, cursor back. [`TerminalGuard::resume`] takes it again.
    pub fn suspend(&self) {
        let mut out = io::stdout();
        if self.enhancements {
            let _ = execute!(out, PopKeyboardEnhancementFlags);
        }
        let _ = execute!(out, Show, LeaveAlternateScreen);
        let _ = disable_raw_mode();
        let _ = out.flush();
    }

    /// Takes the terminal again after a `SIGCONT`.
    pub fn resume(&self) -> io::Result<()> {
        enable_raw_mode()?;
        let mut out = io::stdout();
        execute!(out, EnterAlternateScreen, Hide)?;
        if self.enhancements {
            execute!(out, PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES))?;
        }
        out.flush()?;
        Ok(())
    }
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
            let _ = execute!(out, Show, LeaveAlternateScreen, PopKeyboardEnhancementFlags);
            let _ = out.flush();
            previous(info);
        }));
    });
}
