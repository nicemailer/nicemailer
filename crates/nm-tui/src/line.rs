//! Editing one line of text with a cursor (`specifications/tui.md`, section
//! 7.4; `raccourcis.md`, context `line_edit`): the subject and the address
//! lines of the reply, the query of a picker. Pure functions over the text
//! and a cursor, so they are tested alone; the keys come from the keymap
//! (`line.start`, `line.word_left`…) or are the terminal's own (the arrows,
//! ⌫, del).
//!
//! The cursor counts characters (`char`s), not bytes: a Rust `String` is
//! UTF-8, where `é` takes two bytes, and cutting it in the middle of one
//! would panic.

/// The byte offset of the character `cursor` in `text` (its end when the
/// cursor is past the last one).
///
/// Rust note: `char_indices` yields each character with its byte offset;
/// `nth` takes the one at a position, `map_or` gives the end of the text
/// when there is none.
fn byte_at(text: &str, cursor: usize) -> usize {
    text.char_indices().nth(cursor).map_or(text.len(), |(i, _)| i)
}

/// The number of characters of `text`: where the cursor stands at the end.
pub fn len(text: &str) -> usize {
    text.chars().count()
}

/// Inserts `s` at the cursor and moves the cursor after it.
pub fn insert(text: &mut String, cursor: &mut usize, s: &str) {
    *cursor = (*cursor).min(len(text));
    let at = byte_at(text, *cursor);
    text.insert_str(at, s);
    *cursor += len(s);
}

/// ⌫: deletes the character before the cursor. Returns whether something was
/// deleted (an empty line has a meaning of its own in an address line).
pub fn backspace(text: &mut String, cursor: &mut usize) -> bool {
    *cursor = (*cursor).min(len(text));
    if *cursor == 0 {
        return false;
    }
    let start = byte_at(text, *cursor - 1);
    let end = byte_at(text, *cursor);
    text.replace_range(start..end, "");
    *cursor -= 1;
    true
}

/// del: deletes the character under the cursor.
pub fn delete(text: &mut String, cursor: usize) {
    if cursor >= len(text) {
        return;
    }
    let start = byte_at(text, cursor);
    let end = byte_at(text, cursor + 1);
    text.replace_range(start..end, "");
}

/// The start of the word before the cursor: the spaces before it are
/// skipped, then the word (as `alt-left` does in a macOS text field).
fn word_start(text: &str, cursor: usize) -> usize {
    let chars: Vec<char> = text.chars().collect();
    let mut i = cursor.min(chars.len());
    while i > 0 && chars[i - 1].is_whitespace() {
        i -= 1;
    }
    while i > 0 && !chars[i - 1].is_whitespace() {
        i -= 1;
    }
    i
}

/// The end of the word after the cursor.
fn word_end(text: &str, cursor: usize) -> usize {
    let chars: Vec<char> = text.chars().collect();
    let mut i = cursor.min(chars.len());
    while i < chars.len() && chars[i].is_whitespace() {
        i += 1;
    }
    while i < chars.len() && !chars[i].is_whitespace() {
        i += 1;
    }
    i
}

/// Applies an action of the `line_edit` context (or a native key: `left`,
/// `right`, `del`). Returns whether the action is one of the line's, so the
/// caller can say "no command" for the others.
pub fn apply(action: &str, text: &mut String, cursor: &mut usize) -> bool {
    *cursor = (*cursor).min(len(text));
    match action {
        "line.start" => *cursor = 0,
        "line.end" => *cursor = len(text),
        "line.left" => *cursor = cursor.saturating_sub(1),
        "line.right" => *cursor = (*cursor + 1).min(len(text)),
        "line.word_left" => *cursor = word_start(text, *cursor),
        "line.word_right" => *cursor = word_end(text, *cursor),
        "line.delete_word" => {
            let start = word_start(text, *cursor);
            let (a, b) = (byte_at(text, start), byte_at(text, *cursor));
            text.replace_range(a..b, "");
            *cursor = start;
        }
        "line.delete_to_start" => {
            let b = byte_at(text, *cursor);
            text.replace_range(..b, "");
            *cursor = 0;
        }
        "line.delete" => delete(text, *cursor),
        _ => return false,
    }
    true
}

/// The action of a key the terminal handles itself in a line, whatever the
/// keymap says: the arrows and del, as in any text field.
pub fn native_action(key: crate::keys::Key) -> Option<&'static str> {
    use crate::keys::KeyCode;
    if key.mods != 0 {
        return None;
    }
    match key.code {
        KeyCode::Left => Some("line.left"),
        KeyCode::Right => Some("line.right"),
        KeyCode::Del => Some("line.delete"),
        KeyCode::Home => Some("line.start"),
        KeyCode::End => Some("line.end"),
        _ => None,
    }
}

/// Text pasted into a line (bracketed paste): one line, line breaks and tabs
/// become spaces, and terminal/bidi control characters are stripped ("paste,
/// on one line", `raccourcis.md`).
pub fn one_line(pasted: &str) -> String {
    crate::text::sanitize_inline(pasted).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edit(text: &str, cursor: usize, action: &str) -> (String, usize) {
        let mut t = text.to_string();
        let mut c = cursor;
        assert!(apply(action, &mut t, &mut c), "{action}");
        (t, c)
    }

    #[test]
    fn insertion_and_deletion_at_the_cursor() {
        let mut t = "Devi toiture".to_string();
        let mut c = 4;
        insert(&mut t, &mut c, "s");
        assert_eq!((t.as_str(), c), ("Devis toiture", 5));
        // Accents are one character each: no byte is cut.
        let mut t = "été".to_string();
        let mut c = 2;
        assert!(backspace(&mut t, &mut c));
        assert_eq!((t.as_str(), c), ("éé", 1));
        delete(&mut t, 0);
        assert_eq!(t, "é");
        let mut c = 0;
        assert!(!backspace(&mut t, &mut c), "nothing before the cursor");
    }

    #[test]
    fn out_of_bounds_cursor_is_clamped() {
        let mut t = "ab".to_string();
        let mut c = 99;
        insert(&mut t, &mut c, "c");
        assert_eq!((t.as_str(), c), ("abc", 3));
        c = 50;
        assert!(backspace(&mut t, &mut c));
        assert_eq!((t.as_str(), c), ("ab", 2));
    }

    #[test]
    fn the_line_edit_actions() {
        assert_eq!(edit("re: devis toiture", 17, "line.start"), ("re: devis toiture".into(), 0));
        assert_eq!(edit("re: devis", 0, "line.end"), ("re: devis".into(), 9));
        assert_eq!(edit("re: devis toiture", 17, "line.word_left"), ("re: devis toiture".into(), 10));
        assert_eq!(edit("re: devis toiture", 10, "line.word_left"), ("re: devis toiture".into(), 4));
        assert_eq!(edit("re: devis toiture", 0, "line.word_right"), ("re: devis toiture".into(), 3));
        assert_eq!(edit("re: devis toiture", 17, "line.delete_word"), ("re: devis ".into(), 10));
        assert_eq!(edit("re: devis toiture", 10, "line.delete_to_start"), ("toiture".into(), 0));
        assert_eq!(edit("ab", 0, "line.left"), ("ab".into(), 0));
        assert_eq!(edit("ab", 2, "line.right"), ("ab".into(), 2));
        let mut t = String::new();
        let mut c = 0;
        assert!(!apply("line.paste", &mut t, &mut c), "not a line action here");
    }

    #[test]
    fn a_paste_is_one_line_and_strips_controls() {
        assert_eq!(one_line("alice@example.org,\r\nbob@example.com\tcarol"), "alice@example.org, bob@example.com carol");
        assert_eq!(one_line("hi\x1b[31m\x07\u{2028}there"), "hi[31m there");
    }
}
