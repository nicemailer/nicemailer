//! Keys in the canonical notation of `keymap.toml` (`raccourcis.md`,
//! section 4): `ctrl-cmd-alt-shift-` then the key, e.g. `ctrl-shift-enter`,
//! `alt-f`, `J` (= `shift-j`), `space`, `enter`. The TUI displays keys in this
//! notation, not with the symbols of the Mac: a terminal over SSH is not
//! necessarily on a Mac (`specifications/tui.md`, section 6.4).
//!
//! The translation of the app's `cmd-` bindings to the terminal's `alt-`
//! (`keymap::to_terminal`) comes with the keymap (`specifications/tui.md`,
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

/// The `(lower, upper)` single-character pair of `c` when `c` has a clean
/// 1-to-1 case mapping (e.g. `j`/`J`, `é`/`É`). Excludes caseless scripts
/// (CJK, Arabic) and multi-character mappings (`ß` → `"SS"`, Turkish `İ` →
/// `"i\u{0307}"`) so `normalized` and `typed_text` never mangle them.
fn case_pair(c: char) -> Option<(char, char)> {
    let mut lower = c.to_lowercase();
    let l = lower.next()?;
    if lower.next().is_some() {
        return None;
    }
    let mut upper = l.to_uppercase();
    let u = upper.next()?;
    if upper.next().is_some() || l == u {
        return None;
    }
    Some((l, u))
}

impl Key {
    pub const fn char(c: char) -> Key {
        Key { code: KeyCode::Char(c), mods: 0 }
    }

    /// The Enter key.
    pub const fn enter() -> Key {
        Key { code: KeyCode::Enter, mods: 0 }
    }

    /// The Escape key.
    pub const fn esc() -> Key {
        Key { code: KeyCode::Esc, mods: 0 }
    }

    /// The Up arrow key.
    pub const fn up() -> Key {
        Key { code: KeyCode::Up, mods: 0 }
    }

    /// The Down arrow key.
    pub const fn down() -> Key {
        Key { code: KeyCode::Down, mods: 0 }
    }

    pub const fn ctrl(c: char) -> Key {
        Key { code: KeyCode::Char(c), mods: mods::CTRL }
    }

    pub const fn alt(c: char) -> Key {
        Key { code: KeyCode::Char(c), mods: mods::ALT }
    }

    /// Normalizes: an uppercase letter with a clean 1-to-1 case pair becomes
    /// `shift-` + the lowercase one (`J` and `shift-j` are the same key,
    /// `raccourcis.md` section 11); a symbol or caseless character typed with
    /// shift (`?`, `@`, `;`, `ß`, CJK) drops `shift-` since the shift is part
    /// of the character. `shift-space` stays a key of its own
    /// (`reader.page_up`). `cmd-` is kept as is here (it becomes `alt-` in
    /// `keymap::to_terminal`).
    pub fn normalized(mut self) -> Key {
        if let KeyCode::Char(c) = self.code {
            if let Some((lower, upper)) = case_pair(c) {
                if c == upper {
                    self.code = KeyCode::Char(lower);
                    self.mods |= mods::SHIFT;
                }
            } else if c != ' ' {
                self.mods &= !mods::SHIFT;
            }
        }
        self
    }

    /// The text this key types in a line of text (a field of the reply, the
    /// query of a picker): the character, uppercase again when the shift
    /// is held — the normalization keeps case-paired letters in lowercase with
    /// `shift-`, so the case comes back here. `None` for a key with ctrl, alt
    /// or cmd, or a key that is not a character.
    pub fn typed_text(self) -> Option<String> {
        let KeyCode::Char(c) = self.code else { return None };
        if self.mods == 0 {
            Some(c.to_string())
        } else if self.mods == mods::SHIFT {
            match case_pair(c) {
                Some((_, upper)) => Some(upper.to_string()),
                None => Some(c.to_string()),
            }
        } else {
            None
        }
    }

    /// The canonical spelling (`raccourcis.md`, section 4): modifiers in order
    /// `ctrl-cmd-alt-shift-`, a bare shifted letter written uppercase (`J`),
    /// `space` for the space bar.
    pub fn to_canonical(self) -> String {
        if self.mods == mods::SHIFT {
            if let KeyCode::Char(c) = self.code {
                if let Some((_, upper)) = case_pair(c) {
                    return upper.to_string();
                }
            }
        }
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
    /// refuses (`raccourcis.md`, section 4): duplicate modifiers, invalid
    /// function keys (`f01`, `f+1`), control/format characters, or `shift-`
    /// on a non-letter symbol.
    pub fn parse(text: &str) -> Option<Key> {
        let mut mods = 0u8;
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
            if mods & m != 0 {
                return None;
            }
            mods |= m;
            rest = tail;
        }
        let code = KeyCode::parse(rest)?;
        // Shift on a non-letter symbol (`shift-/`) is refused (`raccourcis.md`,
        // section 4); `shift-space` is allowed.
        if mods & mods::SHIFT != 0 {
            if let KeyCode::Char(c) = code {
                if c != ' ' && case_pair(c).is_none() {
                    return None;
                }
            }
        }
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
            f if f.len() > 1 && f.starts_with('f') => {
                let digits = &f[1..];
                if !digits.bytes().all(|b| b.is_ascii_digit()) || digits.starts_with('0') {
                    return None;
                }
                digits.parse::<u8>().ok().filter(|&n| (1..=12).contains(&n)).map(KeyCode::F)?
            }
            c if c.chars().count() == 1 => {
                let ch = c.chars().next().unwrap();
                // Control, zero-width format and bidi characters are not typeable keys.
                if ch.is_control() || crate::text::is_bidi_control(ch) || matches!(ch, '\u{200B}'..='\u{200D}' | '\u{FEFF}') {
                    return None;
                }
                KeyCode::Char(ch)
            }
            _ => return None,
        })
    }
}

/// Converts a crossterm key event to our `Key`. Presses and repeats are kept
/// (holding `j` goes on down the list), releases dropped. Keys carrying
/// `SUPER` (⌘), `HYPER` or `META` under the kitty keyboard protocol are
/// ignored rather than stripped, so `⌘⌫` or `⌘d` never silently fire plain
/// `Backspace` (`mail.delete`) or `d` (`mail.archive`).
pub fn from_crossterm(event: crossterm::event::KeyEvent) -> Option<Key> {
    use crossterm::event::{KeyCode as C, KeyModifiers as M};
    if matches!(event.kind, crossterm::event::KeyEventKind::Release) {
        return None;
    }
    if event.modifiers.intersects(M::SUPER | M::HYPER | M::META) {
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

/// What a terminal *without* the kitty keyboard protocol sends for `key`,
/// when it sends the same bytes as for another key (`specifications/tui.md`,
/// section 6.3): that other key, which wins — the action bound to `key`
/// cannot be reached in such a terminal, and the help marks it. `None` when
/// the key is distinct everywhere.
///
/// The pairs, checked against crossterm 0.29's parser in raw mode:
/// - `ctrl-i` / `ctrl-shift-i` → Tab, `ctrl-m` / `ctrl-shift-m` → Enter,
///   `ctrl-h` / `ctrl-shift-h` → ⌫, `ctrl-[` → Esc (the same control byte);
/// - `ctrl-shift-<letter>` → `ctrl-<letter>`: a control byte has no case;
/// - `shift-enter`, `ctrl-enter` → Enter, and with alt (`alt-shift-enter`
///   arrives as `alt-enter`: in Terminal.app, the key that chooses the
///   filing before sending would *send*); `shift-space` → space;
///   `shift-backspace`, `ctrl-backspace` → ⌫; `ctrl-tab` → Tab;
/// - `alt-esc` → Esc (two escapes read as one).
///
/// `ctrl-j` is not one: crossterm in raw mode reads `0x0A` as `ctrl-j` and
/// `\r` as Enter, so the two are distinct without the protocol.
pub fn legacy_equivalent(key: Key) -> Option<Key> {
    let ctrl = key.mods & mods::CTRL != 0;
    let shift = key.mods & mods::SHIFT != 0;
    let alt = key.mods & mods::ALT;
    let named = |code| Some(Key { code, mods: alt });
    match key.code {
        KeyCode::Char('i') if ctrl => named(KeyCode::Tab),
        KeyCode::Char('m') if ctrl => named(KeyCode::Enter),
        KeyCode::Char('h') if ctrl => named(KeyCode::Backspace),
        KeyCode::Char('[') if ctrl => Some(Key { code: KeyCode::Esc, mods: 0 }),
        KeyCode::Char(c) if ctrl && shift && c.is_ascii_alphabetic() => Some(Key { code: key.code, mods: key.mods & !mods::SHIFT }),
        KeyCode::Char(' ') if shift => Some(Key { code: KeyCode::Char(' '), mods: key.mods & !mods::SHIFT }),
        KeyCode::Enter if shift || ctrl => named(KeyCode::Enter),
        KeyCode::Backspace if shift || ctrl => named(KeyCode::Backspace),
        KeyCode::Tab if ctrl => named(KeyCode::Tab),
        KeyCode::Esc if alt != 0 || ctrl || shift => Some(Key { code: KeyCode::Esc, mods: 0 }),
        _ => None,
    }
}

/// Whether `key` cannot be told apart from another key without keyboard
/// enhancements ([`legacy_equivalent`]): the other key wins (section 6.3).
pub fn is_ambiguous_without_enhancements(key: Key) -> bool {
    legacy_equivalent(key).is_some()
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
        assert_eq!(Key::parse("shift-J").unwrap().to_canonical(), "J");
        assert_eq!(Key::parse("space").unwrap().to_canonical(), "space");
        assert_ne!(Key::parse("shift-space").unwrap(), Key::parse("space").unwrap());
        assert_eq!(Key::parse("ctrl-shift-enter").unwrap().to_canonical(), "ctrl-shift-enter");
        assert_eq!(Key::parse("cmd-alt-f").unwrap().to_canonical(), "cmd-alt-f");
        // Refused spellings.
        for bad in ["ctrl-", "ctrl-ctrl-a", "hyper-a", "f0", "f01", "f+1", "f13", "ab", "shift-/", "\u{200B}"] {
            assert!(Key::parse(bad).is_none(), "{bad:?} should be refused");
        }
    }

    #[test]
    fn each_ambiguous_pair_is_covered() {
        let k = |t: &str| Key::parse(t).unwrap();
        for (ambiguous, arrives_as) in [
            ("ctrl-i", "tab"),
            ("ctrl-shift-i", "tab"),
            ("ctrl-m", "enter"),
            ("ctrl-shift-m", "enter"),
            ("ctrl-h", "backspace"),
            ("ctrl-shift-h", "backspace"),
            ("ctrl-[", "esc"),
            ("ctrl-shift-c", "ctrl-c"),
            ("ctrl-shift-a", "ctrl-a"),
            ("shift-enter", "enter"),
            ("ctrl-enter", "enter"),
            ("alt-shift-enter", "alt-enter"),
            ("shift-space", "space"),
            ("shift-backspace", "backspace"),
            ("ctrl-backspace", "backspace"),
            ("ctrl-tab", "tab"),
            ("alt-esc", "esc"),
        ] {
            assert_eq!(legacy_equivalent(k(ambiguous)), Some(k(arrives_as)), "{ambiguous}");
            assert!(is_ambiguous_without_enhancements(k(ambiguous)));
            assert!(!is_ambiguous_without_enhancements(k(arrives_as)), "{arrives_as} is the key that wins");
        }
        // Distinct in every terminal.
        for key in ["ctrl-j", "ctrl-k", "ctrl-c", "alt-enter", "shift-tab", "esc", "J", "?", "alt-f", "ctrl-d"] {
            assert!(!is_ambiguous_without_enhancements(k(key)), "{key}");
        }
    }

    #[test]
    fn typed_text_keeps_the_case_and_unicode_safe() {
        let typed = |code, modifiers| {
            use crossterm::event::{KeyEvent, KeyEventKind, KeyEventState};
            from_crossterm(KeyEvent { code, modifiers, kind: KeyEventKind::Press, state: KeyEventState::NONE }).and_then(Key::typed_text)
        };
        use crossterm::event::{KeyCode as C, KeyModifiers as M};
        assert_eq!(typed(C::Char('D'), M::SHIFT).as_deref(), Some("D"));
        assert_eq!(typed(C::Char('d'), M::NONE).as_deref(), Some("d"));
        // An accented capital: `É` is not ASCII.
        assert_eq!(typed(C::Char('É'), M::SHIFT).as_deref(), Some("É"));
        assert_eq!(typed(C::Char('É'), M::NONE).as_deref(), Some("É"));
        // Multi-char case mappings and caseless scripts stay intact.
        assert_eq!(typed(C::Char('ß'), M::SHIFT).as_deref(), Some("ß"));
        assert_eq!(typed(C::Char('İ'), M::SHIFT).as_deref(), Some("İ"));
        assert_eq!(typed(C::Char('日'), M::SHIFT).as_deref(), Some("日"));
        // A symbol typed with shift, reported or not.
        assert_eq!(typed(C::Char('?'), M::SHIFT).as_deref(), Some("?"));
        assert_eq!(typed(C::Char('@'), M::NONE).as_deref(), Some("@"));
        assert_eq!(typed(C::Char(' '), M::NONE).as_deref(), Some(" "));
        // A combination types nothing.
        assert_eq!(typed(C::Char('d'), M::CONTROL), None);
        assert_eq!(typed(C::Char('f'), M::ALT), None);
        // SUPER (⌘) is ignored, never stripped to an unmodified destructive key.
        assert_eq!(from_crossterm(crossterm::event::KeyEvent::new(C::Backspace, M::SUPER)), None);
        assert_eq!(from_crossterm(crossterm::event::KeyEvent::new(C::Char('d'), M::SUPER)), None);
        // `?` with a shift reported is still the help key.
        assert_eq!(from_crossterm(crossterm::event::KeyEvent::new(C::Char('?'), M::SHIFT)), Some(Key::char('?')));
        // shift-space stays its own key.
        assert_eq!(Key::parse("shift-space").unwrap().to_canonical(), "shift-space");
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
