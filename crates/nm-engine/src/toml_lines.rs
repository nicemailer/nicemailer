//! Changing a TOML file of the user **line by line**, keeping their
//! comments, the order of their lines and the commented-out lines of the
//! created file. Used by Settings > Folders (`folder_settings.rs`) and
//! Settings > Shortcuts (`keymap/edit.rs`, `raccourcis.md`, section 12.9).
//!
//! The rules, for a value set in a table:
//!
//! - a value already written is changed on its own line, and keeps the
//!   comment after it (`f = "goto.todo"   # Todo`);
//! - a value not written yet takes the place of its commented-out line of
//!   the created file (`# waiting = "En attente"` becomes
//!   `waiting = "Pending"`), else goes at the end of its table, which is
//!   added when missing;
//! - a value going back to its default is removed, and its commented-out
//!   line is put back when the file no longer has one, so the file keeps
//!   showing what can be changed.
//!
//! The callers check the file before and after: these lines handle tables
//! written as `[table]` headers, not inline tables nor dotted keys at the
//! root, and the caller refuses a result that does not say what was asked.

use toml_edit::{DocumentMut, Value};

use crate::keymap::Chord;


/// A key as TOML writes it: bare when it can be (`t`, `waiting`), quoted
/// otherwise (`";"`, `"?"`).
pub(crate) fn key_repr(key: &str) -> String {
    toml_edit::Key::new(key).display_repr().into_owned()
}

/// The `key = value` of one line, with the comment after the value in the
/// value's decoration, or `None` for a line that is not one (a header, a
/// comment, a blank line, a line of a multi-line value).
pub(crate) fn key_value(line: &str) -> Option<(String, Value)> {
    let doc = line.parse::<DocumentMut>().ok()?;
    let mut items = doc.as_table().iter();
    let (key, item) = items.next()?;
    if items.next().is_some() {
        return None;
    }
    Some((key.to_string(), item.as_value()?.clone()))
}

/// Parses a `key = value` entry starting at `lines[start]` (within `end`),
/// supporting both single-line entries and multi-line `[...]` arrays (such as
/// a hand-formatted `[folder_order]` list). Returns `(span_len, key, value)`.
fn key_value_at(lines: &[String], start: usize, end: usize) -> Option<(usize, String, Value)> {
    let first = lines[start].trim();
    if first.is_empty() || first.starts_with('#') || first.starts_with('[') {
        return None;
    }
    if let Some((k, v)) = key_value(&lines[start]) {
        return Some((1, k, v));
    }
    // Check for a multi-line value (e.g. `folders = [\n  "inbox",\n]`) by
    // accumulating lines within the current section until `DocumentMut` parses.
    if !first.contains('=') {
        return None;
    }
    let mut joined = lines[start].clone();
    for offset in 1..(end - start) {
        joined.push('\n');
        joined.push_str(&lines[start + offset]);
        if let Some((k, v)) = key_value(&joined) {
            return Some((offset + 1, k, v));
        }
    }
    None
}

/// The `key = value` of a commented-out line (`# t = "goto.todo"`).
pub(crate) fn commented(line: &str) -> Option<(String, Value)> {
    let rest = line.trim_start().strip_prefix('#')?;
    key_value(rest.strip_prefix(' ').unwrap_or(rest))
}

/// Whether `line` opens any TOML table header (`[...]` or `[[...]]`), used to
/// bound the end of a section so `[[...]]` tables are never folded into the
/// preceding table.
fn is_any_header(line: &str) -> bool {
    let t = line.trim_start();
    if !t.starts_with('[') {
        return false;
    }
    let body = t.split('#').next().unwrap_or("").trim();
    (body.starts_with("[[") && body.ends_with("]]") && body.len() > 4)
        || (body.starts_with('[') && body.ends_with(']') && body.len() > 2)
}

/// The name of the table a header line opens (`[menu.goto]` or `['menu'.'goto']`
/// → `menu.goto`). An array of tables (`[[…]]`) opens none of ours.
fn header(line: &str) -> Option<String> {
    let t = line.trim_start();
    if !t.starts_with('[') || t.starts_with("[[") {
        return None;
    }
    let body = t.split('#').next().unwrap_or("").trim();
    let inner = body.strip_prefix('[')?.strip_suffix(']')?;
    Some(
        inner
            .split('.')
            .map(|p| p.trim().trim_matches('"').trim_matches('\''))
            .collect::<Vec<_>>()
            .join("."),
    )
}

/// A file as lines, changed table by table.
pub(crate) struct Lines {
    lines: Vec<String>,
    /// The file ended with a line break.
    final_newline: bool,
    /// Preserve CRLF when the input used Windows line endings.
    crlf: bool,
    /// The tables in the order of the created file: a table added goes
    /// before the first one after it in this list that the file has, so
    /// that `[compose]` added to a file holding `[mail]` and
    /// `[menu.goto]` lands between them, as in the created file. Empty:
    /// a table added goes at the end.
    order: Vec<String>,
}

impl Lines {
    pub(crate) fn new(text: &str) -> Lines {
        let crlf = text.contains("\r\n");
        let final_newline = text.is_empty() || text.ends_with('\n');
        let body = text.strip_suffix("\r\n").or_else(|| text.strip_suffix('\n')).unwrap_or(text);
        let lines = if body.is_empty() {
            Vec::new()
        } else {
            body.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l).to_string()).collect()
        };
        Lines { lines, final_newline, crlf, order: Vec::new() }
    }

    /// The same, adding missing tables in the order of `order`
    /// (`ensure`).
    pub(crate) fn with_order(mut self, order: impl IntoIterator<Item = impl Into<String>>) -> Lines {
        self.order = order.into_iter().map(Into::into).collect();
        self
    }

    pub(crate) fn text(&self) -> String {
        let sep = if self.crlf { "\r\n" } else { "\n" };
        let mut out = self.lines.join(sep);
        if self.final_newline && !out.is_empty() {
            out.push_str(sep);
        }
        out
    }

    /// The lines of `table`: from the line after its header to the next
    /// header (`[...]` or `[[...]]`, or the end); `None` when the file has
    /// no such header.
    pub(crate) fn section(&self, table: &str) -> Option<std::ops::Range<usize>> {
        let start = self.lines.iter().position(|l| header(l).as_deref() == Some(table))? + 1;
        let end = self.lines[start..].iter().position(|l| is_any_header(l)).map_or(self.lines.len(), |i| start + i);
        Some(start..end)
    }

    /// Removes the entries (single- or multi-line) of `table` whose
    /// `key = value` `matches`; returns where the first one was.
    pub(crate) fn remove(&mut self, table: &str, matches: impl Fn(&str, &Value) -> bool) -> Option<usize> {
        let range = self.section(table)?;
        let mut first = None;
        let mut i = range.start;
        let mut end = range.end;
        while i < end {
            if let Some((span, k, v)) = key_value_at(&self.lines, i, end) {
                if matches(&k, &v) {
                    self.lines.drain(i..i + span);
                    first.get_or_insert(i);
                    end -= span;
                } else {
                    i += span;
                }
            } else {
                i += 1;
            }
        }
        first
    }

    /// In `table`, the value of the lines `matches` selects becomes `new`
    /// (`None`: back to the default, the lines removed). See the module's
    /// comment for where the line goes. `restore` is the commented-out line
    /// put back when the default leaves the file without one. Nothing
    /// changes when the file already says `new`, on a single line.
    pub(crate) fn set(
        &mut self,
        table: &str,
        matches: impl Fn(&str, &Value) -> bool,
        new: Option<(String, Value)>,
        restore: String,
    ) -> Result<(), String> {
        // Already as asked: the line stays as the user wrote it.
        if let Some(range) = self.section(table) {
            let mut active: Vec<(usize, String, Value)> = Vec::new();
            let mut i = range.start;
            while i < range.end {
                if let Some((span, k, v)) = key_value_at(&self.lines, i, range.end) {
                    if matches(&k, &v) {
                        active.push((span, k, v));
                    }
                    i += span;
                } else {
                    i += 1;
                }
            }
            match (&new, active.as_slice()) {
                (None, []) => return Ok(()),
                (Some((key, value)), [(1, k, v)]) if same_key(k, key) && bare(v) == bare(value) => return Ok(()),
                _ => {}
            }
        } else if new.is_none() {
            return Ok(());
        }
        self.ensure(table);

        // The comment after the value of the line replaced.
        let range = self.section(table).expect("checked above, or added below");
        let suffix_of_val = |v: &Value| v.decor().suffix().and_then(|s| s.as_str()).map(str::to_string).unwrap_or_default();
        let suffix_of_line = |line: &str| {
            key_value(line)
                .or_else(|| commented(line))
                .map(|(_, v)| suffix_of_val(&v))
                .unwrap_or_default()
        };
        let mut suffix = String::new();
        {
            let mut i = range.start;
            while i < range.end {
                if let Some((span, k, v)) = key_value_at(&self.lines, i, range.end) {
                    if matches(&k, &v) {
                        suffix = suffix_of_val(&v);
                        break;
                    }
                    i += span;
                } else {
                    i += 1;
                }
            }
        }
        let at = self.remove(table, &matches);
        let range = self.section(table).expect("still there");
        let commented_at = self.lines[range.clone()]
            .iter()
            .position(|l| commented(l).is_some_and(|(k, v)| matches(&k, &v)))
            .map(|i| range.start + i);

        match new {
            Some((key, value)) => {
                let line = |suffix: &str| format!("{} = {}{suffix}", key_repr(&key), value.clone().decorated("", ""));
                match (at, commented_at) {
                    (Some(at), _) => self.lines.insert(at, line(&suffix)),
                    (None, Some(c)) => {
                        let suffix = suffix_of_line(&self.lines[c]);
                        self.lines[c] = line(&suffix);
                    }
                    (None, None) => {
                        // At the end of the table, after its last line that
                        // is not blank.
                        let mut end = range.end;
                        while end > range.start && self.lines[end - 1].trim().is_empty() {
                            end -= 1;
                        }
                        self.lines.insert(end, line(""));
                    }
                }
            }
            None => {
                if let (Some(at), None) = (at, commented_at) {
                    // Preserve any trailing inline comment (e.g. `# Todo`) on
                    // the restored commented-out default line.
                    self.lines.insert(at, format!("{restore}{suffix}"));
                }
            }
        }
        Ok(())
    }
}

/// A value as TOML, without the spaces and the comment around it.
fn bare(v: &Value) -> String {
    v.clone().decorated("", "").to_string()
}

/// Whether two keys of a file are the same key: `J` and `"J"` are.
fn same_key(a: &str, b: &str) -> bool {
    a == b || Chord::parse(a).ok().zip(Chord::parse(b).ok()).is_some_and(|(x, y)| x == y)
}

impl Lines {
    /// The index of the first commented-out line of `table` whose
    /// `key = value` `matches` (`# d = "mail.archive"`).
    pub(crate) fn find_commented(&self, table: &str, matches: impl Fn(&str, &Value) -> bool) -> Option<usize> {
        let range = self.section(table)?;
        self.lines[range.clone()].iter().position(|l| commented(l).is_some_and(|(k, v)| matches(&k, &v))).map(|i| range.start + i)
    }

    /// The `key = value` entries of `table` (multi-line ones included), in
    /// file order; empty when the file has no such table.
    pub(crate) fn entries(&self, table: &str) -> Vec<(String, Value)> {
        let Some(range) = self.section(table) else { return Vec::new() };
        let mut out = Vec::new();
        let mut i = range.start;
        while i < range.end {
            if let Some((span, k, v)) = key_value_at(&self.lines, i, range.end) {
                out.push((k, v));
                i += span;
            } else {
                i += 1;
            }
        }
        out
    }

    /// Where a line added at the end of `table` goes: after its last line
    /// that is not blank. Adds the table when missing (`ensure`).
    pub(crate) fn end_of(&mut self, table: &str) -> usize {
        self.ensure(table);
        let range = self.section(table).expect("just ensured");
        let mut end = range.end;
        while end > range.start && self.lines[end - 1].trim().is_empty() {
            end -= 1;
        }
        end
    }

    pub(crate) fn insert(&mut self, at: usize, line: String) {
        self.lines.insert(at, line);
    }

    /// Adds `[table]` when the file has none: before the first header, in
    /// the file, of the tables that follow it in `order`, with
    /// a blank line after it; else at the end of the file.
    pub(crate) fn ensure(&mut self, table: &str) {
        if self.section(table).is_some() {
            return;
        }
        // The first in the file of the tables that follow it in `order`: in
        // a file written out of order, the table still comes before all of
        // them.
        let next = self
            .order
            .iter()
            .skip_while(|t| t.as_str() != table)
            .skip(1)
            .filter_map(|t| self.lines.iter().position(|l| header(l).as_deref() == Some(t.as_str())))
            .min();
        if let Some(at) = next {
            // Rust note: `splice` replaces a range (here the empty range
            // `at..at`) with the items given, so it inserts two lines at once.
            self.lines.splice(at..at, [format!("[{table}]"), String::new()]);
            return;
        }
        if self.lines.last().is_some_and(|l| !l.trim().is_empty()) {
            self.lines.push(String::new());
        }
        self.lines.push(format!("[{table}]"));
        self.final_newline = true;
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    fn set(text: &str, table: &str, key: &str, new: Option<&str>, restore: &str) -> String {
        let mut lines = Lines::new(text).with_order(["everywhere", "mail", "compose", "menu.goto"]);
        let k = key.to_string();
        lines
            .set(table, |x, _| same_key(x, &k), new.map(|v| (k.clone(), Value::from(v))), restore.to_string())
            .unwrap();
        lines.text()
    }

    #[test]
    fn a_table_added_goes_at_its_place_in_the_order() {
        let text = "version = 1\n\n[mail]\ne = \"mail.archive\"\n\n[menu.goto]\nf = \"goto.todo\"\n";
        let out = set(text, "compose", "cmd-shift-s", Some("compose.file_and_send"), "");
        assert_eq!(
            out,
            "version = 1\n\n[mail]\ne = \"mail.archive\"\n\n[compose]\ncmd-shift-s = \"compose.file_and_send\"\n\n[menu.goto]\nf = \"goto.todo\"\n"
        );
    }

    #[test]
    fn a_table_with_nothing_after_it_goes_at_the_end() {
        let out = set("[mail]\n", "menu.goto", "f", Some("goto.todo"), "");
        assert_eq!(out, "[mail]\n\n[menu.goto]\nf = \"goto.todo\"\n");
    }

    #[test]
    fn a_quoted_key_takes_the_place_of_its_commented_line() {
        let text = "[mail]\n# \"#\" = \"none\"   # a comment\nd = \"mail.archive\"\n";
        let out = set(text, "mail", "#", Some("mail.delete"), "");
        assert_eq!(out, "[mail]\n\"#\" = \"mail.delete\"   # a comment\nd = \"mail.archive\"\n");
    }

    #[test]
    fn a_line_back_to_its_default_becomes_its_commented_line_again() {
        let text = "[mail]\nd = \"mail.delete\"   # done (archive)\n";
        let out = set(text, "mail", "d", None, "# d = \"mail.archive\"");
        assert_eq!(out, "[mail]\n# d = \"mail.archive\"   # done (archive)\n");
    }
}
