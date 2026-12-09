//! Settings > Folders: the names, the order and the keys of the folders and
//! of the screens, written in `config.toml` (`[folder_names]`,
//! `[folder_order]`) and in `keymap.toml` (`[menu.goto]`)
//! (`configuration.md`, "Folder names" and "Folder order"; `keymap.md`,
//! "Folder keys").
//!
//! The two files are the user's: they edit them by hand too, with their
//! comments, and the created ones list every setting commented out. So the
//! changes are made **line by line**, not by rewriting the files from a
//! parsed tree:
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
//! Each change is checked twice: the file must be valid before (a file the
//! core refuses is not touched: the user's edit in progress is theirs to
//! finish) and after, and the file written must say what was asked; a
//! table written in a form these lines do not handle (an inline table,
//! dotted keys at the root) is refused rather than changed wrongly.
//!
//! Only what differs from the file is written: the Preferences send their
//! whole state at each change, and a value already as asked keeps its line
//! untouched.

use std::collections::BTreeMap;

use toml_edit::{DocumentMut, Value};

use crate::config::{self, FolderOrder};
use crate::keymap::{self, Chord};

/// What Settings > Folders asks for. An id left out of a map, or a list
/// left out, is not changed.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FolderSettings {
    /// The name of a folder, virtual folder or screen, by id (`waiting`,
    /// `all_mail`, `history`); `None`, an empty name or the English name
    /// go back to the English name (the key is removed).
    pub names: BTreeMap<String, Option<String>>,
    /// The key of a folder or a screen in the menu `;`, by id; `None` or
    /// its default key go back to the default key.
    pub keys: BTreeMap<String, Option<String>>,
    /// `[folder_order] folders`, whole.
    pub folders: Option<Vec<String>>,
    /// `[folder_order] screens`, whole.
    pub screens: Option<Vec<String>>,
}

// ---------------------------------------------------------------------------
// config.toml
// ---------------------------------------------------------------------------

/// `config.toml` (`text`) with the names and the order of `s` written.
pub fn apply_config(text: &str, s: &FolderSettings) -> Result<String, String> {
    const FILE: &str = config::CONFIG_FILE;
    config::parse(text, "").map_err(|p| format!("{FILE} is refused, fix it first: {p}"))?;
    let mut lines = Lines::new(text);

    for (id, name) in &s.names {
        let english = config::named_folders()
            .find(|(i, _)| i == id)
            .map(|(_, english)| english)
            .ok_or_else(|| format!("{id:?} names no folder nor screen"))?;
        let name = name.as_deref().map(str::trim).filter(|n| !n.is_empty() && *n != english);
        let proposed = config::template_value(&format!("folder_names.{id}"))
            .unwrap_or_else(|| Value::from(english).to_string());
        lines.set(
            "folder_names",
            |k, _| k == id,
            name.map(|n| (id.clone(), Value::from(n))),
            format!("# {} = {proposed}", key_repr(id)),
        )?;
    }

    let defaults = FolderOrder::default();
    for (key, list, ids, default) in [
        ("folders", &s.folders, FolderOrder::folder_ids().collect::<Vec<_>>(), &defaults.folders),
        ("screens", &s.screens, FolderOrder::screen_ids().collect::<Vec<_>>(), &defaults.screens),
    ] {
        let Some(list) = list else { continue };
        let list = FolderOrder::complete(list, ids.into_iter()).map_err(|e| format!("folder_order.{key}: {e}"))?;
        let new = (list != *default).then(|| (key.to_string(), array(&list)));
        lines.set("folder_order", |k, _| k == key, new, format!("# {key} = {}", array(default)))?;
    }

    let out = lines.text();
    let parsed = config::parse(&out, "").map_err(|p| format!("the change would make {FILE} invalid: {p}"))?;
    // The file says what was asked: else a table was written in a form
    // the lines above do not handle.
    for (id, name) in &s.names {
        let english = config::named_folders().find(|(i, _)| i == id).map(|(_, e)| e).unwrap_or_default();
        let wanted = name.as_deref().map(str::trim).filter(|n| !n.is_empty()).unwrap_or(english);
        if parsed.config.folder_names.name(id) != Some(wanted) {
            return Err(format!("{FILE}: [folder_names] is written in a form Settings cannot change: write it as a [folder_names] table"));
        }
    }
    let order = &parsed.config.folder_order;
    let complete = |list: &[String], ids: Vec<&'static str>| FolderOrder::complete(list, ids.into_iter()).unwrap_or_default();
    if s.folders.as_ref().is_some_and(|l| complete(l, FolderOrder::folder_ids().collect()) != order.folders)
        || s.screens.as_ref().is_some_and(|l| complete(l, FolderOrder::screen_ids().collect()) != order.screens)
    {
        return Err(format!("{FILE}: [folder_order] is written in a form Settings cannot change: write it as a [folder_order] table"));
    }
    Ok(out)
}

/// A list of ids as TOML, on one line: `["inbox", "todo", "|", …]`.
fn array(list: &[String]) -> Value {
    Value::from(toml_edit::Array::from_iter(list.iter().map(String::as_str)))
}

// ---------------------------------------------------------------------------
// keymap.toml
// ---------------------------------------------------------------------------

/// Whether `key` can be the key of a folder in the menu `;` from the
/// Preferences: one character that is typed, with or without Shift (`t`,
/// `T`, `3`, `;`), no other modifier (`keymap.md`, "Folder keys"). A file
/// written by hand may give more (`ctrl-x`); the Preferences keep to what a
/// second key after `;` is for.
pub fn valid_folder_key(key: &str) -> bool {
    let mut chars = key.chars();
    matches!((chars.next(), chars.next()), (Some(c), None) if !c.is_control() && !c.is_whitespace())
}

/// The default key of `goto.<id>` in the menu `;`, as written in the
/// defaults (`t`).
pub fn default_key(id: &str) -> Option<String> {
    let action = format!("goto.{id}");
    keymap::defaults()
        .menu("goto")?
        .entries
        .iter()
        .find(|(_, a)| *a == action)
        .map(|(c, _)| c.canonical())
}

/// `keymap.toml` (`text`, `""` when missing) with the keys of `s` written
/// in `[menu.goto]`.
///
/// For each folder or screen: its lines in `[menu.goto]` (`k = "goto.<id>"`)
/// are removed, and so is a line giving its new key to another action;
/// then, unless the key is the default one, the new line goes where its
/// first line was, or in place of its commented-out line of the created
/// file (`# t = "goto.todo"`), keeping the comment that names the folder.
/// That two folders do not share a key is the caller's to check (the
/// Preferences check it as the user types); the merge of the menu would
/// give the key to one of them.
pub fn apply_keymap(text: &str, s: &FolderSettings) -> Result<String, String> {
    const FILE: &str = keymap::KEYMAP_FILE;
    keymap::parse(text).map_err(|p| format!("{FILE} is refused, fix it first: {p}"))?;
    // Detect conflicts where two folders in this batch ask for the same key
    // before modifying anything.
    let mut assigned: BTreeMap<Chord, String> = BTreeMap::new();
    for (id, key) in &s.keys {
        if !FolderOrder::folder_ids().chain(FolderOrder::screen_ids()).any(|i| i == id) {
            return Err(format!("{id:?} names no folder nor screen"));
        }
        let default = default_key(id).ok_or_else(|| format!("goto.{id} has no default key"))?;
        let effective = key.as_deref().unwrap_or(&default);
        if key.is_some() && !valid_folder_key(effective) {
            return Err(format!("{effective:?} cannot be the key of a folder: one character, without ctrl, alt or cmd"));
        }
        let chord = Chord::parse(effective).map_err(|e| format!("{effective:?}: {e}"))?;
        if let Some(prev) = assigned.insert(chord, id.clone()) {
            return Err(format!("key {effective:?} cannot be assigned to both {prev} and {id}"));
        }
    }
    let mut lines = Lines::new(text);
    for (id, key) in &s.keys {
        let action = format!("goto.{id}");
        let default = default_key(id).ok_or_else(|| format!("{action} has no default key"))?;
        let key = key.as_deref().filter(|k| *k != default);
        let chord = match key {
            None => None,
            Some(k) => Some(Chord::parse(k).map_err(|e| format!("{k:?}: {e}"))?),
        };
        // Another action's line on the new key: the key is now this one's.
        if let Some(chord) = chord {
            lines.remove("menu.goto", |k, v| Chord::parse(k).ok() == Some(chord) && v.as_str() != Some(action.as_str()));
        }
        lines.set(
            "menu.goto",
            |_, v| v.as_str() == Some(action.as_str()),
            key.map(|k| (k.to_string(), Value::from(action.as_str()))),
            format!("# {} = {}", key_repr(&default), Value::from(action.as_str())),
        )?;
    }

    let out = lines.text();
    let parsed = keymap::parse(&out).map_err(|p| format!("the change would make {FILE} invalid: {p}"))?;
    let goto = parsed.keymap.menu("goto").map(|m| m.entries.clone()).unwrap_or_default();
    for (id, key) in &s.keys {
        let action = format!("goto.{id}");
        let wanted = key.clone().or_else(|| default_key(id));
        let first = goto.iter().find(|(_, a)| *a == action).map(|(c, _)| c.canonical());
        let wanted = wanted.and_then(|k| Chord::parse(&k).ok()).map(|c| c.canonical());
        if first != wanted {
            return Err(format!("{FILE}: [menu.goto] is written in a form Settings cannot change: write it as a [menu.goto] table"));
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// The lines of a file
// ---------------------------------------------------------------------------

/// A key as TOML writes it: bare when it can be (`t`, `waiting`), quoted
/// otherwise (`";"`, `"?"`).
fn key_repr(key: &str) -> String {
    toml_edit::Key::new(key).display_repr().into_owned()
}

/// The `key = value` of one line, with the comment after the value in the
/// value's decoration, or `None` for a line that is not one (a header, a
/// comment, a blank line, a line of a multi-line value).
fn key_value(line: &str) -> Option<(String, Value)> {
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
fn commented(line: &str) -> Option<(String, Value)> {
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
struct Lines {
    lines: Vec<String>,
    /// The file ended with a line break.
    final_newline: bool,
    /// Preserve CRLF when the input used Windows line endings.
    crlf: bool,
}

impl Lines {
    fn new(text: &str) -> Lines {
        let crlf = text.contains("\r\n");
        let final_newline = text.is_empty() || text.ends_with('\n');
        let body = text.strip_suffix("\r\n").or_else(|| text.strip_suffix('\n')).unwrap_or(text);
        let lines = if body.is_empty() {
            Vec::new()
        } else {
            body.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l).to_string()).collect()
        };
        Lines { lines, final_newline, crlf }
    }

    fn text(&self) -> String {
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
    fn section(&self, table: &str) -> Option<std::ops::Range<usize>> {
        let start = self.lines.iter().position(|l| header(l).as_deref() == Some(table))? + 1;
        let end = self.lines[start..].iter().position(|l| is_any_header(l)).map_or(self.lines.len(), |i| start + i);
        Some(start..end)
    }

    /// Removes the entries (single- or multi-line) of `table` whose
    /// `key = value` `matches`; returns where the first one was.
    fn remove(&mut self, table: &str, matches: impl Fn(&str, &Value) -> bool) -> Option<usize> {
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
    fn set(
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
    /// Adds `[table]` at the end of the file when it has none.
    fn ensure(&mut self, table: &str) {
        if self.section(table).is_some() {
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
mod tests;
