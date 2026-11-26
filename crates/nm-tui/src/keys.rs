//! Keys in the canonical notation of `keymap.toml` (`raccourcis.md`,
//! section 4): `ctrl-cmd-alt-shift-` then the key, e.g. `ctrl-shift-enter`,
//! `alt-f`, `J` (= `shift-j`), `space`, `enter`. The TUI displays keys in this
//! notation, not with the symbols of the Mac: a terminal over SSH is not
//! necessarily on a Mac (`specifications/tui.md`, section 6.4).
//!
//! The translation of the app's `cmd-` bindings to the terminal's `alt-`
//! (`keys::to_terminal`) comes with the keymap (`specifications/tui.md`,
//! section 6.2); this module holds the notation itself, the conversion from
//! crossterm events, and the pairs of keys a terminal without the kitty
//! protocol cannot tell apart (section 6.3).

/// Modifier bits, in the canonical order of the notation.
pub mod mods {
    pub const CTRL: u8 = 1;
    pub const CMD: u8 = 2;
    pub const ALT: u8 = 4;
    pub const SHIFT: u8 = 8;
}

/// A key of the keyboard, without its modifiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KeyCode {
    Char(char),
    Enter,
    Esc,
    Tab,
    Backspace,
    Del,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    F(u8),
}

/// A key press: a code and its modifiers.
///
/// Rust note: a `struct` with two fields, compared and hashed as a whole, so
/// it can be the key of a `HashMap` of bindings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Key {
    pub code: KeyCode,
    pub mods: u8,
}

impl Key {
    pub fn char(c: char) -> Key {
        Key { code: KeyCode::Char(c), mods: 0 }
    }

    /// The Enter key.
    pub fn enter() -> Key {
        Key { code: KeyCode::Enter, mods: 0 }
    }

    pub fn ctrl(c: char) -> Key {
        Key { code: KeyCode::Char(c), mods: mods::CTRL }
    }

    pub fn alt(c: char) -> Key {
        Key { code: KeyCode::Char(c), mods: mods::ALT }
    }

    /// Normalizes: an uppercase character is `shift-` + the lowercase one
    /// (`J` and `shift-j` are the same key, `raccourcis.md` section 11), and
    /// `cmd-` is kept as is here (it becomes `alt-` in [`to_terminal`]).
    pub fn normalized(mut self) -> Key {
        if let KeyCode::Char(c) = self.code {
            if c.is_uppercase() {
                self.code = KeyCode::Char(c.to_ascii_lowercase());
                self.mods |= mods::SHIFT;
            }
            // crossterm reports the shift of a character itself; the canonical
            // form carries it in the modifiers.
            if c == ' ' {
                self.mods &= !mods::SHIFT;
            }
        }
        self
    }

    /// The canonical spelling, e.g. `ctrl-shift-enter`, `J` written
    /// `shift-j`, `space` for the space bar.
    pub fn to_canonical(self) -> String {
        let mut out = String::new();
        if self.mods & mods::CTRL != 0 {
            out.push_str("ctrl-");
        }
        if self.mods & mods::CMD != 0 {
            out.push_str("cmd-");
        }
        if self.mods & mods::ALT != 0 {
            out.push_str("alt-");
        }
        if self.mods & mods::SHIFT != 0 {
            out.push_str("shift-");
        }
        out.push_str(&self.code.to_canonical());
        out
    }

    /// Parses the canonical notation; `None` for a spelling the keymap
    /// refuses (`raccourcis.md`, section 4).
    pub fn parse(text: &str) -> Option<Key> {
        let mut mods = 0;
        let mut rest = text;
        loop {
            let (m, tail) = if let Some(t) = rest.strip_prefix("ctrl-") {
                (mods::CTRL, t)
            } else if let Some(t) = rest.strip_prefix("cmd-") {
                (mods::CMD, t)
            } else if let Some(t) = rest.strip_prefix("alt-") {
                (mods::ALT, t)
            } else if let Some(t) = rest.strip_prefix("shift-") {
                (mods::SHIFT, t)
            } else {
                break;
            };
            mods |= m;
            rest = tail;
        }
        let code = KeyCode::parse(rest)?;
        Some(Key { code, mods }.normalized())
    }
}

impl KeyCode {
    fn to_canonical(self) -> String {
        match self {
            KeyCode::Char(' ') => "space".to_string(),
            KeyCode::Char(c) => c.to_string(),
            KeyCode::Enter => "enter".into(),
            KeyCode::Esc => "esc".into(),
            KeyCode::Tab => "tab".into(),
            KeyCode::Backspace => "backspace".into(),
            KeyCode::Del => "del".into(),
            KeyCode::Up => "up".into(),
            KeyCode::Down => "down".into(),
            KeyCode::Left => "left".into(),
            KeyCode::Right => "right".into(),
            KeyCode::Home => "home".into(),
            KeyCode::End => "end".into(),
            KeyCode::PageUp => "pageup".into(),
            KeyCode::PageDown => "pagedown".into(),
            KeyCode::F(n) => format!("f{n}"),
        }
    }

    fn parse(text: &str) -> Option<KeyCode> {
        Some(match text {
            "enter" => KeyCode::Enter,
            "esc" => KeyCode::Esc,
            "tab" => KeyCode::Tab,
            "backspace" => KeyCode::Backspace,
            "del" => KeyCode::Del,
            "up" => KeyCode::Up,
            "down" => KeyCode::Down,
            "left" => KeyCode::Left,
            "right" => KeyCode::Right,
            "home" => KeyCode::Home,
            "end" => KeyCode::End,
            "pageup" => KeyCode::PageUp,
            "pagedown" => KeyCode::PageDown,
            "space" => KeyCode::Char(' '),
            f if f.len() > 1 && f.starts_with('f') => f[1..].parse::<u8>().ok().filter(|&n| (1..=12).contains(&n)).map(KeyCode::F)?,
            c if c.chars().count() == 1 => {
                let ch = c.chars().next().unwrap();
                // A control character is not a typeable key (ESC is `esc`).
                if ch.is_control() {
                    return None;
                }
                KeyCode::Char(ch)
            }
            _ => return None,
        })
    }
}

/// Converts a crossterm key event to our `Key`. Only key presses are kept:
/// with `DISAMBIGUATE_ESCAPE_CODES` the terminal reports press, repeat and
/// release, and a repeat is the same key held down, not a new press.
pub fn from_crossterm(event: crossterm::event::KeyEvent) -> Option<Key> {
    use crossterm::event::{KeyCode as C, KeyModifiers as M};
    if !matches!(event.kind, crossterm::event::KeyEventKind::Press) {
        return None;
    }
    let mut mods = 0;
    if event.modifiers.contains(M::CONTROL) {
        mods |= mods::CTRL;
    }
    if event.modifiers.contains(M::ALT) {
        mods |= mods::ALT;
    }
    if event.modifiers.contains(M::SHIFT) {
        mods |= mods::SHIFT;
    }
    let code = match event.code {
        C::Char(c) => KeyCode::Char(c),
        C::Enter => KeyCode::Enter,
        C::Esc => KeyCode::Esc,
        C::Tab => KeyCode::Tab,
        C::BackTab => return Some(Key { code: KeyCode::Tab, mods: mods | mods::SHIFT }),
        C::Backspace => KeyCode::Backspace,
        C::Delete => KeyCode::Del,
        C::Up => KeyCode::Up,
        C::Down => KeyCode::Down,
        C::Left => KeyCode::Left,
        C::Right => KeyCode::Right,
        C::Home => KeyCode::Home,
        C::End => KeyCode::End,
        C::PageUp => KeyCode::PageUp,
        C::PageDown => KeyCode::PageDown,
        C::F(n) => KeyCode::F(n),
        _ => return None,
    };
    Some(Key { code, mods }.normalized())
}

/// The pairs of keys a terminal *without* the kitty keyboard protocol sends
/// as the same bytes (`specifications/tui.md`, section 6.3): the first is the
/// control combination, the second the key it collides with. The named key
/// (the second) wins: the action of the pair loses its key in such a terminal.
///
/// `ctrl-j` is not here: verified in phase 0, crossterm 0.29 in raw mode reads
/// `0x0A` as `ctrl-j` (`\r` alone is Enter), so the two are distinct without
/// the protocol.
pub const AMBIGUOUS_PAIRS: &[(&str, &str)] = &[
    ("ctrl-i", "tab"),
    ("ctrl-m", "enter"),
    ("ctrl-h", "backspace"),
    ("ctrl-shift-c", "ctrl-c"),
];

/// Whether `key` is the control side of an ambiguous pair: without keyboard
/// enhancements, the terminal sends the same bytes for both, and the named
/// key wins (section 6.3).
pub fn is_ambiguous_without_enhancements(key: Key) -> bool {
    let canonical = key.to_canonical();
    AMBIGUOUS_PAIRS.iter().any(|(ctrl, _)| *ctrl == canonical)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notation_round_trips() {
        for text in ["ctrl-c", "ctrl-shift-enter", "alt-f", "alt-shift-enter", "shift-j", "J", "space", "enter", "esc", "tab", "backspace", "del", "up", "home", "f5", ";", "?", "cmd-q", "ctrl-cmd-f", "cmd-alt-f", "ctrl-alt-f"] {
            let key = Key::parse(text).unwrap_or_else(|| panic!("{text} refused"));
            assert_eq!(key.to_canonical(), Key::parse(&key.to_canonical()).unwrap().to_canonical(), "{text}");
        }
        assert_eq!(Key::parse("J").unwrap(), Key::parse("shift-j").unwrap());
        assert_eq!(Key::parse("ctrl-C").unwrap(), Key::parse("ctrl-shift-c").unwrap());
        assert_eq!(Key::parse("shift-J").unwrap().to_canonical(), "shift-j");
        assert_eq!(Key::parse("space").unwrap().to_canonical(), "space");
        assert_eq!(Key::parse("ctrl-shift-enter").unwrap().to_canonical(), "ctrl-shift-enter");
        assert_eq!(Key::parse("cmd-alt-f").unwrap().to_canonical(), "cmd-alt-f");
        // Refused spellings.
        assert!(Key::parse("ctrl-").is_none());
        assert!(Key::parse("hyper-a").is_none());
        assert!(Key::parse("f13").is_none());
        assert!(Key::parse("ab").is_none());
    }

    #[test]
    fn each_ambiguous_pair_is_covered() {
        for (ctrl, named) in AMBIGUOUS_PAIRS {
            let ctrl = Key::parse(ctrl).unwrap();
            let named = Key::parse(named).unwrap();
            assert!(is_ambiguous_without_enhancements(ctrl), "{}", ctrl.to_canonical());
            assert!(!is_ambiguous_without_enhancements(named), "{}", named.to_canonical());
            // The named key is never a control combination of the pair.
            assert_ne!(ctrl, named);
        }
        // `ctrl-j` is distinct from Enter in raw mode (phase 0 check).
        assert!(!is_ambiguous_without_enhancements(Key::parse("ctrl-j").unwrap()));
    }

    #[test]
    fn crossterm_events_convert() {
        use crossterm::event::{KeyCode as C, KeyEvent, KeyEventKind, KeyModifiers as M};
        let press = |code, modifiers| KeyEvent { code, modifiers, kind: KeyEventKind::Press, state: crossterm::event::KeyEventState::NONE };
        assert_eq!(from_crossterm(press(C::Char('j'), M::NONE)), Some(Key::char('j')));
        assert_eq!(from_crossterm(press(C::Char('J'), M::SHIFT)), Some(Key::parse("shift-j").unwrap()));
        assert_eq!(from_crossterm(press(C::Enter, M::NONE)), Some(Key::parse("enter").unwrap()));
        assert_eq!(from_crossterm(press(C::Char('q'), M::ALT)), Some(Key::parse("alt-q").unwrap()));
        assert_eq!(from_crossterm(press(C::Char('d'), M::CONTROL)), Some(Key::parse("ctrl-d").unwrap()));
        // A release is not a press.
        let release = KeyEvent { code: C::Char('j'), modifiers: M::NONE, kind: KeyEventKind::Release, state: crossterm::event::KeyEventState::NONE };
        assert_eq!(from_crossterm(release), None);
        // BackTab is shift-tab.
        assert_eq!(from_crossterm(press(C::BackTab, M::NONE)), Some(Key::parse("shift-tab").unwrap()));
    }
}
