//! The signature of a draft (`specifications/reponse.md`, section 4,
//! "Signature"; `configuration.md`, section 6, "Signatures").
//!
//! Each address an account sends from may have a signature: plain text
//! written in `accounts.toml`. A draft gets the one of its sender:
//!
//! - **where**: under a line `-- ` (two dashes and a space, RFC 3676,
//!   section 4.3: what mail readers recognise, and what the AI leaves out,
//!   `segments.rs`), above the quoted mail of a reply or the mail of a
//!   forward, at the end of a new mail; after two empty lines, so the
//!   cursor, at the top, has a line to write on;
//! - **when the sender changes**: the signature of the old address is
//!   replaced by the new one's, where it is. Only a signature the user left
//!   as it was is replaced: one they edited, or removed, is their text now,
//!   and is left alone.
//!
//! Both are one rule, [`change`]: a draft is started by applying the change
//! from "no signature" to the sender's, to the body without one.
//!
//! The change is computed here, on the text, and applied by whoever holds
//! the text: the core for a draft it starts, the editor for a draft open
//! in it (as for a passage rewritten by the AI), so that what the user
//! types meanwhile is never overwritten.

use std::ops::Range;

/// The line a signature starts with (RFC 3676, section 4.3).
pub const SEPARATOR: &str = "-- ";

/// A change of a text: `range` (byte offsets) replaced by `text`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub range: Range<usize>,
    pub text: String,
}

impl Change {
    /// The text with the change applied.
    pub fn apply(&self, text: &str) -> String {
        format!("{}{}{}", &text[..self.range.start], self.text, &text[self.range.end..])
    }

    /// The range in UTF-16 units, as the editor counts (JavaScript strings):
    /// what `update_draft` returns to a client.
    pub fn utf16_range(&self, text: &str) -> Range<usize> {
        let units = |s: &str| s.encode_utf16().count();
        let start = units(&text[..self.range.start]);
        start..start + units(&text[self.range.clone()])
    }
}

/// The block a signature takes in a draft: the separator line, then the
/// signature.
pub fn block(signature: &str) -> String {
    format!("{SEPARATOR}\n{signature}")
}

/// A signature that says something: `None` for an absent or blank one.
fn some(s: Option<&str>) -> Option<&str> {
    s.filter(|s| !s.trim().is_empty())
}

/// The change that makes the signature of `text` the one of the new
/// sender, `new`, the old sender's being `old`. `None`: nothing to change.
///
/// - The old signature found as the draft wrote it (its separator line, a
///   space after the dashes or not, then its lines exactly, whole lines):
///   replaced by the new one, or removed with the empty line that separated
///   it from what follows (or precedes, at the end of the text).
/// - The old signature not found (edited, removed by the user): nothing.
/// - No old signature: the new one is inserted above the quoted part
///   ([`crate::segments::quoted_part_start`]), else at the end, unless the
///   text has a signature already (one the user typed). `insert` false
///   (a formatted draft, whose text has no `>` to find the quotation by)
///   skips the insertion: replacing and removing are still safe there.
pub fn change(text: &str, old: Option<&str>, new: Option<&str>, insert: bool) -> Option<Change> {
    let (old, new) = (some(old), some(new));
    if old == new {
        return None;
    }
    match old {
        Some(old) => {
            let found = find(text, old)?;
            Some(match new {
                Some(new) => Change { range: found, text: block(new) },
                None => Change { range: removal(text, found), text: String::new() },
            })
        }
        None => {
            let new = new?;
            if !insert || crate::segments::has_signature(text) {
                return None;
            }
            Some(insertion(text, new))
        }
    }
}

/// The body a draft starts with: `body` and the sender's `signature`.
pub fn initial(body: &str, signature: Option<&str>) -> String {
    match change(body, None, signature, true) {
        Some(c) => c.apply(body),
        None => body.to_string(),
    }
}

/// Whether a draft's text holds nothing of the user's: empty, or only a
/// signature (a separator line first, nothing quoted after it). A new mail
/// opened then left starts with its sender's signature, and is still
/// "left blank" (`reponse.md`, section 3): dropped rather than kept in
/// Drafts.
pub fn is_blank(text: &str) -> bool {
    let t = text.trim_start();
    if t.is_empty() {
        return true;
    }
    let first = t.lines().next().unwrap_or("");
    (first == SEPARATOR || first == "--") && !t.lines().any(|l| l.starts_with('>'))
}

/// The range of the block of `signature` in `text`, whole lines: the first
/// one, outside quoted lines (a quoted mail may hold the same signature,
/// when one answers oneself).
fn find(text: &str, signature: &str) -> Option<Range<usize>> {
    let quoted_from = crate::segments::quoted_part_start(text).unwrap_or(text.len());
    for sep in [SEPARATOR, "--"] {
        let needle = format!("{sep}\n{signature}");
        let mut from = 0;
        while let Some(i) = text[from..].find(&needle) {
            let start = from + i;
            let end = start + needle.len();
            let line_start = start == 0 || text.as_bytes()[start - 1] == b'\n';
            let line_end = end == text.len() || text.as_bytes()[end] == b'\n';
            if line_start && line_end && start < quoted_from {
                return Some(start..end);
            }
            from = start + 1;
        }
    }
    None
}

/// What goes when a signature is removed: the block, and the empty line
/// that separated it from the quoted part below, or, at the end of the
/// text, from the text above.
fn removal(text: &str, block: Range<usize>) -> Range<usize> {
    let after = &text[block.end..];
    if after.starts_with("\n\n") {
        block.start..block.end + 2
    } else if after.is_empty() {
        let before = &text[..block.start];
        let blank = before.len() - before.trim_end_matches('\n').len();
        block.start - blank.min(2)..block.end
    } else if after.starts_with('\n') {
        block.start..block.end + 1
    } else {
        block
    }
}

/// The insertion of `signature` where a draft has it: on the line of the
/// quoted part, an empty line between them; else at the end of the text,
/// after an empty line.
fn insertion(text: &str, signature: &str) -> Change {
    let b = block(signature);
    match crate::segments::quoted_part_start(text) {
        Some(at) => {
            // The line above is the user's text: an empty line between.
            let above = &text[..at];
            let sep = if above.is_empty() || above.ends_with("\n\n") { "" } else { "\n" };
            Change { range: at..at, text: format!("{sep}{b}\n\n") }
        }
        None => {
            let sep = if text.is_empty() {
                "\n\n"
            } else if text.ends_with("\n\n") {
                ""
            } else if text.ends_with('\n') {
                "\n"
            } else {
                "\n\n"
            };
            Change { range: text.len()..text.len(), text: format!("{sep}{b}") }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compose::{forward_body, initial_body};

    #[test]
    fn a_draft_starts_with_its_signature_above_the_quotation() {
        assert_eq!(initial("", Some("Robin\nAcme")), "\n\n-- \nRobin\nAcme", "a new mail");
        let reply = initial_body("On Nov 7, Alice wrote:", "> Hello\n");
        assert_eq!(initial(&reply, Some("Robin")), "\n\n-- \nRobin\n\nOn Nov 7, Alice wrote:\n> Hello\n");
        let fwd = forward_body("---------- Forwarded message ---------\nFrom: Alice", "Hello");
        assert_eq!(
            initial(&fwd, Some("Robin")),
            "\n\n-- \nRobin\n\n---------- Forwarded message ---------\nFrom: Alice\n\nHello"
        );
        assert_eq!(initial(&reply, None), reply, "no signature, the body as it was");
        assert_eq!(initial(&reply, Some("  \n")), reply, "a blank signature is none");
    }

    #[test]
    fn changing_the_sender_replaces_the_signature_where_it_is() {
        let reply = initial(&initial_body("Alice wrote:", "> Hello\n"), Some("Robin\nAcme"));
        let typed = format!("Thanks!{reply}");
        let c = change(&typed, Some("Robin\nAcme"), Some("Billing team"), true).unwrap();
        assert_eq!(c.apply(&typed), "Thanks!\n\n-- \nBilling team\n\nAlice wrote:\n> Hello\n");
        // And back: the same text again.
        let back = change(&c.apply(&typed), Some("Billing team"), Some("Robin\nAcme"), true).unwrap();
        assert_eq!(back.apply(&c.apply(&typed)), typed);
    }

    #[test]
    fn a_sender_without_signature_removes_it_and_a_return_puts_it_back() {
        for body in ["", "Hi"] {
            let start = initial(body, Some("Robin"));
            let removed = change(&start, Some("Robin"), None, true).unwrap().apply(&start);
            assert_eq!(removed, body, "{body:?}");
            assert_eq!(initial(&removed, Some("Robin")), start);
        }
        let reply = initial_body("Alice wrote:", "> Hello\n");
        let signed = initial(&reply, Some("Robin"));
        assert_eq!(change(&signed, Some("Robin"), None, true).unwrap().apply(&signed), reply);
    }

    #[test]
    fn a_signature_the_user_edited_or_typed_is_left_alone() {
        let edited = "Hi\n\n-- \nRobin, at home\n\nAlice wrote:\n> Hello\n";
        assert_eq!(change(edited, Some("Robin"), Some("Billing"), true), None, "edited: not found");
        let typed = "Hi\n\n--\nRob\n";
        assert_eq!(change(typed, None, Some("Billing"), true), None, "a signature of the user's own");
        assert_eq!(change("Hi", Some("Robin"), Some("Robin"), true), None, "same signature");
        assert_eq!(change("Hi", None, Some("Robin"), false), None, "no insertion in a formatted draft");
    }

    #[test]
    fn only_whole_lines_outside_the_quotation_are_a_signature() {
        // The same signature in the quoted mail (one answers oneself).
        let body = "\n\nAlice wrote:\n> -- \n> Robin\n";
        let c = change(body, Some("Robin"), Some("Billing"), true);
        assert_eq!(c, None, "a quoted line is not the draft's signature");
        // Not a whole line: "Robin Hood" is not "Robin".
        let body = "Hi\n\n-- \nRobin Hood";
        assert_eq!(change(body, Some("Robin"), None, true), None);
        // The separator without its space, as an editor may leave it.
        let body = "Hi\n\n--\nRobin";
        assert_eq!(change(body, Some("Robin"), None, true).unwrap().apply(body), "Hi");
    }

    #[test]
    fn a_text_with_only_a_signature_is_blank() {
        assert!(is_blank(""));
        assert!(is_blank(" \n\n"));
        assert!(is_blank(&initial("", Some("Robin\nAcme"))));
        assert!(is_blank("\n--\nRobin"));
        assert!(!is_blank("Hi\n\n-- \nRobin"), "a word of the user's");
        assert!(!is_blank("-- \nRobin\n\n> quoted"), "something quoted");
        assert!(!is_blank("--- not a separator"));
    }

    #[test]
    fn the_range_is_given_in_utf16_units_for_the_editor() {
        let body = "Héllo 👋\n\n-- \nRobin";
        let c = change(body, Some("Robin"), Some("Billing"), true).unwrap();
        // "Héllo 👋\n\n" is 10 UTF-16 units (the emoji takes two), the
        // block "-- \nRobin" 9.
        assert_eq!(c.utf16_range(body), 10..19);
    }
}
