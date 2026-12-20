//! Changing the files of the themes: what the editor of the Preferences and
//! the commands `nicemailer theme new | set | unset | …` ask the core to do
//! (`specifications/themes.md`, section 12).
//!
//! Two layers:
//!
//! - **Text.** [`set_values`], [`unset_values`] and [`set_top`] change a
//!   file line by line and keep the rest as the user wrote it: comments,
//!   order, keys unknown to this version, layout (section 12.9). A key
//!   given a value takes the place of its commented line
//!   (`# row_height = 30` becomes `row_height = 24`), and a key brought
//!   back to its parent is commented out again, at the parent's value. Each
//!   change is checked by reading the result back: if the line-by-line
//!   change did not give exactly the values wanted (a file laid out in an
//!   unusual way), the change is made again through `toml_edit`'s
//!   document, which keeps comments too but may move a key; if that fails
//!   as well, nothing is written.
//! - **Directory.** The methods of [`ThemeSet`] below create, copy, change,
//!   rename, delete, export and import themes, then read the directory
//!   again, so that the events of the change are emitted once and the
//!   file system event that follows finds nothing new.
//!
//! A built-in theme is never written: they are models (section 4).

use std::path::{Path, PathBuf};

use toml_edit::Item;
use unicode_normalization::UnicodeNormalization;

use super::catalog::{self, BUILTINS, Key};
use super::{
    DEFAULT_THEME, Layer, MAX_FILE_BYTES, ThemeSet, Value, Values, builtin, is_builtin, new_theme_file, parse, read_value, template,
    toml_value,
};

/// The longest displayed name, in characters (section 12.3).
pub const MAX_DISPLAY_NAME: usize = 40;

// ---------------------------------------------------------------------------
// Names
// ---------------------------------------------------------------------------

/// `shown` as a displayed name: without spaces around it, 1 to 40
/// characters, no control character (a line break would break the file
/// and the lists that show it).
pub fn check_display_name(shown: &str) -> Result<String, String> {
    let trimmed = shown.trim();
    let count = trimmed.chars().count();
    if count == 0 || count > MAX_DISPLAY_NAME || trimmed.chars().any(char::is_control) {
        return Err(format!("a theme is named by 1 to {MAX_DISPLAY_NAME} characters, on one line"));
    }
    Ok(trimmed.to_string())
}

/// `s` without accents, in lowercase, its spaces collapsed: two displayed
/// names that give the same are the same name (« Sépia » and « sepia »).
///
/// Rust note: `nfd()` (from the `unicode-normalization` crate) splits an
/// accented letter into the letter and its accent, a "combining mark",
/// which the filter then drops.
pub fn fold(s: &str) -> String {
    let bare: String = s.nfd().filter(|c| !unicode_normalization::char::is_combining_mark(*c)).collect();
    bare.to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The name of the file of a theme shown as `shown`, before any suffix:
/// without accents, in lowercase, every other run of characters a hyphen,
/// 40 characters at most; `theme` when nothing is left (a name in a
/// script without Latin letters). « Sépia du soir » gives `sepia-du-soir`.
pub fn file_name_base(shown: &str) -> String {
    let mut out = String::new();
    for c in fold(shown).chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            out.push(c);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    let trimmed = out.trim_matches('-');
    let cut: String = trimmed.chars().take(MAX_DISPLAY_NAME).collect();
    let cut = cut.trim_end_matches('-');
    if cut.is_empty() { "theme".to_string() } else { cut.to_string() }
}

/// `base` with the suffix `-n`, cut so that the whole stays a valid name of
/// 40 characters at most.
fn with_suffix(base: &str, n: usize) -> String {
    if n < 2 {
        return base.to_string();
    }
    let suffix = format!("-{n}");
    let keep: String = base.chars().take(MAX_DISPLAY_NAME - suffix.len()).collect();
    format!("{}{suffix}", keep.trim_end_matches('-'))
}

// ---------------------------------------------------------------------------
// Values received as JSON
// ---------------------------------------------------------------------------

/// The value `json` gives for `key`, in the form `theme_get` sends (section
/// 12.10): checked exactly as a line of a file is, by turning it into the
/// TOML it stands for and reading that.
pub fn value_from_json(key: &Key, json: &serde_json::Value) -> Result<Value, String> {
    let item = json_to_item(json)?;
    read_value(key, &item)
}

/// A JSON value as the TOML item it stands for. `{"system": "accent"}`, the
/// form `theme_get` gives a color of the system in, is the string
/// `"system.accent"` of a file.
fn json_to_item(json: &serde_json::Value) -> Result<Item, String> {
    use serde_json::Value as J;
    Ok(match json {
        J::Null => return Err("a value is expected".into()),
        J::Bool(b) => toml_edit::value(*b),
        J::Number(n) => match (n.as_i64(), n.as_f64()) {
            (Some(i), _) => toml_edit::value(i),
            (None, Some(f)) => toml_edit::value(f),
            _ => return Err(format!("{n} is not a number a theme can hold")),
        },
        J::String(s) => toml_edit::value(s.as_str()),
        J::Array(values) => {
            let mut array = toml_edit::Array::new();
            for v in values {
                match v {
                    J::String(s) => array.push(s.as_str()),
                    _ => return Err("expected a list of names".into()),
                }
            }
            toml_edit::value(array)
        }
        J::Object(map) => {
            if let Some(J::String(system)) = map.get("system") {
                return Ok(toml_edit::value(format!("system.{system}")));
            }
            let mut table = toml_edit::InlineTable::new();
            for (k, v) in map {
                let J::String(s) = v else {
                    return Err(format!("{k}: expected \"#RRGGBB\""));
                };
                table.insert(k, s.as_str().into());
            }
            toml_edit::value(table)
        }
    })
}

/// A value of a file as JSON, the form of `theme_get`: what the CLI sends
/// for `nicemailer theme set` from the TOML the user typed.
pub fn toml_text_to_json(text: &str) -> Option<serde_json::Value> {
    let doc = format!("v = {text}").parse::<toml_edit::DocumentMut>().ok()?;
    item_to_json(doc.get("v")?)
}

fn item_to_json(item: &Item) -> Option<serde_json::Value> {
    use serde_json::Value as J;
    let v = item.as_value()?;
    Some(match v {
        toml_edit::Value::String(s) => J::String(s.value().clone()),
        toml_edit::Value::Integer(i) => J::from(*i.value()),
        toml_edit::Value::Float(f) => J::from(*f.value()),
        toml_edit::Value::Boolean(b) => J::Bool(*b.value()),
        toml_edit::Value::Array(a) => J::Array(a.iter().map(|x| item_to_json(&Item::Value(x.clone()))).collect::<Option<Vec<_>>>()?),
        toml_edit::Value::InlineTable(t) => J::Object(
            t.iter()
                .map(|(k, x)| Some((k.to_string(), item_to_json(&Item::Value(x.clone()))?)))
                .collect::<Option<serde_json::Map<_, _>>>()?,
        ),
        toml_edit::Value::Datetime(_) => return None,
    })
}

// ---------------------------------------------------------------------------
// Changing the text of a file
// ---------------------------------------------------------------------------

/// The name the text functions read a file under: none of their checks
/// depend on it, but a real name would make `extends = "<it>"` a theme that
/// extends itself.
const CHECKING: &str = "#checking";

/// `text` with the root key `key` (`name` or `extends`) set to the string
/// `value`: in place when it is written, else on a line of its own after
/// `extends`, or after `version`, or before the first table.
pub fn set_top(text: &str, key: &str, value: &str) -> Result<String, String> {
    let rendered = toml_value(&Value::Text(value.to_string()));
    let doc = toml_edit::Document::parse(text).map_err(|e| e.message().lines().next().unwrap_or("invalid TOML").to_string())?;
    let root = doc.as_table();
    let out = if let Some(span) = root.get(key).and_then(Item::as_value).and_then(|v| v.span()) {
        splice(text, span, &rendered)
    } else {
        let after = ["extends", "version"].iter().find_map(|k| root.get(k).and_then(Item::as_value).and_then(|v| v.span()));
        let at = match after {
            Some(span) => end_of_line(text, span.end),
            None => first_header(text).unwrap_or(text.len()),
        };
        let mut line = format!("{key} = {rendered}\n");
        if at > 0 && !text[..at].ends_with('\n') {
            line.insert(0, '\n');
        }
        insert(text, at, &line)
    };
    // Read back: the key has its value, the rest is unchanged.
    let doc = toml_edit::Document::parse(out.as_str()).map_err(|e| format!("the file would be invalid: {}", e.message()))?;
    if doc.as_table().get(key).and_then(Item::as_str) != Some(value) {
        return Err(format!("{key} could not be written in the file"));
    }
    Ok(out)
}

/// `text` with the root key `palette` set to `palette` (a string when light
/// and dark match, or `{ light = "…", dark = "…" }` when they differ), or
/// removed when `palette` is `None`.
///
/// Placed right after `name` / `extends` / `version` (before the first table)
/// so the header of a theme file stays compact and easy to read.
pub fn set_palette_top(text: &str, palette: Option<&super::palette::PaletteRef>) -> Result<String, String> {
    let mut doc = text
        .parse::<toml_edit::DocumentMut>()
        .map_err(|e| e.message().lines().next().unwrap_or("invalid TOML").to_string())?;
    match palette {
        None => {
            doc.as_table_mut().remove("palette");
            let out = doc.to_string();
            let parsed = parse(CHECKING, &out).map_err(|p| p.to_string())?;
            if parsed.palette.is_some() {
                return Err("palette could not be removed from the file".into());
            }
            Ok(out)
        }
        Some(pref) => {
            let rendered = pref.to_toml_value().to_string();
            let parsed_doc = toml_edit::Document::parse(text)
                .map_err(|e| e.message().lines().next().unwrap_or("invalid TOML").to_string())?;
            let root = parsed_doc.as_table();
            let out = if let Some(span) = root.get("palette").and_then(Item::as_value).and_then(|v| v.span()) {
                splice(text, span, &rendered)
            } else {
                let after = ["name", "extends", "version"]
                    .iter()
                    .find_map(|k| root.get(k).and_then(Item::as_value).and_then(|v| v.span()));
                let at = match after {
                    Some(span) => end_of_line(text, span.end),
                    None => first_header(text).unwrap_or(text.len()),
                };
                let mut line = format!("palette = {rendered}\n");
                if at > 0 && !text[..at].ends_with('\n') {
                    line.insert(0, '\n');
                }
                insert(text, at, &line)
            };
            let parsed = parse(CHECKING, &out).map_err(|p| p.to_string())?;
            if parsed.palette.map(|p| p.0).as_ref() != Some(pref) {
                return Err("palette could not be written in the file".into());
            }
            Ok(out)
        }
    }
}

/// `text` with each key of `changes` given its value (section 12.9). The
/// other values, `extends` and `name` are checked unchanged.
pub fn set_values(text: &str, changes: &[(&Key, Value)]) -> Result<String, String> {
    let before = parse(CHECKING, text).map_err(|p| p.to_string())?;
    let mut expected = before.values.clone();
    for (key, value) in changes {
        expected.insert(key.dotted(), value.clone());
    }
    let mut out = text.to_string();
    for (key, value) in changes {
        out = set_one(&out, key, value);
    }
    if same(&before, &out, &expected) {
        return Ok(out);
    }
    // The line-by-line change missed: through the document instead.
    let mut doc = text.parse::<toml_edit::DocumentMut>().map_err(|e| e.to_string())?;
    for (key, value) in changes {
        set_in_document(&mut doc, key, value)?;
    }
    let out = doc.to_string();
    if same(&before, &out, &expected) { Ok(out) } else { Err("the values could not be written in the file".into()) }
}

/// `text` with each key of `keys` brought back to the value of the parent:
/// its line is commented out again, at the value `parent` gives, so that
/// the file keeps showing what can be changed (section 3).
pub fn unset_values(text: &str, keys: &[&Key], parent: &Values) -> Result<String, String> {
    let before = parse(CHECKING, text).map_err(|p| p.to_string())?;
    let mut expected = before.values.clone();
    for key in keys {
        expected.remove(&key.dotted());
    }
    let mut out = text.to_string();
    for key in keys {
        out = unset_one(&out, key, parent.get(&key.dotted()));
    }
    if same(&before, &out, &expected) {
        return Ok(out);
    }
    let mut doc = text.parse::<toml_edit::DocumentMut>().map_err(|e| e.to_string())?;
    for key in keys {
        if let Some(table) = doc.get_mut(key.table).and_then(Item::as_table_like_mut) {
            table.remove(key.name);
        }
    }
    let out = doc.to_string();
    if same(&before, &out, &expected) { Ok(out) } else { Err("the values could not be removed from the file".into()) }
}

/// Whether `out` reads back as `before` with the values `expected`.
fn same(before: &Layer, out: &str, expected: &Values) -> bool {
    match parse(CHECKING, out) {
        Ok(after) => {
            after.values == *expected
                && after.extends.map(|e| e.0) == before.extends.clone().map(|e| e.0)
                && after.display_name.map(|n| n.0) == before.display_name.clone().map(|n| n.0)
                && after.palette.map(|p| p.0) == before.palette.clone().map(|p| p.0)
        }
        Err(_) => false,
    }
}

/// Gives `key` its value, line by line (see the module's documentation).
fn set_one(text: &str, key: &Key, value: &Value) -> String {
    let rendered = toml_value(value);
    let Ok(doc) = toml_edit::Document::parse(text) else {
        return text.to_string();
    };
    let table = doc.as_table().get(key.table).and_then(Item::as_table_like);
    // Written already: only its value changes, its comments stay.
    if let Some(table) = table
        && let Some(item) = table.get(key.name)
    {
        return match item.as_value().and_then(|v| v.span()) {
            Some(span) => splice(text, span, &rendered),
            None => text.to_string(),
        };
    }
    let line = format!("{} = {rendered}", key.name);
    match section(text, key.table) {
        // The commented line of the key takes the value; without one, the
        // key goes after the last line of its table.
        Some(range) => match commented_line(text, range.clone(), key.name) {
            Some(at) => splice(text, at, &line),
            None => {
                let at = last_content_end(text, range.clone());
                let mut line = format!("{line}\n");
                if at > 0 && !text[..at].ends_with('\n') {
                    line.insert(0, '\n');
                }
                insert(text, at, &line)
            }
        },
        // A table written another way (dotted keys, inline): the document
        // does it.
        None if table.is_some() => text.to_string(),
        None => {
            let sep = if text.is_empty() || text.ends_with("\n\n") {
                ""
            } else if text.ends_with('\n') {
                "\n"
            } else {
                "\n\n"
            };
            format!("{text}{sep}[{}]\n{line}\n", key.table)
        }
    }
}

/// Brings `key` back to its parent, line by line: its line becomes
/// `# key = <parent's value>`, a comment that followed the value kept.
fn unset_one(text: &str, key: &Key, parent: Option<&Value>) -> String {
    let Ok(doc) = toml_edit::Document::parse(text) else {
        return text.to_string();
    };
    let Some(table) = doc.as_table().get(key.table).and_then(Item::as_table_like) else {
        return text.to_string();
    };
    let Some((k, item)) = table.get_key_value(key.name) else {
        return text.to_string();
    };
    let (Some(key_span), Some(value_span)) = (k.span(), item.as_value().and_then(|v| v.span())) else {
        return text.to_string();
    };
    // Only a key on lines of its own, in the table's section: anything else
    // is left to the document.
    let Some(range) = section(text, key.table) else {
        return text.to_string();
    };
    if !range.contains(&key_span.start) {
        return text.to_string();
    }
    let start = start_of_line(text, key_span.start);
    if !text[start..key_span.start].trim().is_empty() {
        return text.to_string();
    }
    let end = end_of_line(text, value_span.end);
    let rest = text[value_span.end..end].trim_end_matches('\n');
    let commented = match parent {
        Some(v) => format!("# {} = {}{rest}\n", key.name, toml_value(v)),
        None => format!("# {} ={rest}\n", key.name),
    };
    splice(text, start..end, &commented)
}

/// Sets `key` in the document, a table created if missing.
fn set_in_document(doc: &mut toml_edit::DocumentMut, key: &Key, value: &Value) -> Result<(), String> {
    let parsed: toml_edit::Value = toml_value(value).parse().map_err(|e: toml_edit::TomlError| e.to_string())?;
    if doc.get(key.table).is_none() {
        doc.insert(key.table, Item::Table(toml_edit::Table::new()));
    }
    let table = doc.get_mut(key.table).and_then(Item::as_table_like_mut).ok_or_else(|| format!("{} is not a table", key.table))?;
    table.insert(key.name, Item::Value(parsed));
    Ok(())
}

/// The bytes of the section of `[table]`: from the line after its header
/// to the next header, or the end.
fn section(text: &str, table: &str) -> Option<std::ops::Range<usize>> {
    let header = format!("[{table}]");
    let mut start = None;
    for (at, line) in lines(text) {
        let trimmed = line.trim();
        if let Some(s) = start {
            if trimmed.starts_with('[') {
                return Some(s..at);
            }
        } else if let Some(rest) = trimmed.strip_prefix(&header)
            && (rest.trim().is_empty() || rest.trim_start().starts_with('#'))
        {
            start = Some(at + line.len());
        }
    }
    start.map(|s| s..text.len())
}

/// The line `# <name> = …` in `range`, without its line break.
fn commented_line(text: &str, range: std::ops::Range<usize>, name: &str) -> Option<std::ops::Range<usize>> {
    for (at, line) in lines(&text[range.clone()]) {
        let content = line.trim_end_matches(['\n', '\r']);
        let Some(after) = content.trim_start().strip_prefix('#') else {
            continue;
        };
        let Some(after) = after.trim_start().strip_prefix(name) else {
            continue;
        };
        if after.trim_start().starts_with('=') {
            let start = range.start + at;
            return Some(start..start + content.len());
        }
    }
    None
}

/// Where the last line with something on it in `range` ends, its line
/// break included; the start of the range when it is empty.
fn last_content_end(text: &str, range: std::ops::Range<usize>) -> usize {
    let mut end = range.start;
    for (at, line) in lines(&text[range.clone()]) {
        if !line.trim().is_empty() {
            end = range.start + at + line.len();
        }
    }
    end
}

/// The start of the first header of a table, `[…]`.
fn first_header(text: &str) -> Option<usize> {
    lines(text).find(|(_, l)| l.trim_start().starts_with('[')).map(|(at, _)| at)
}

/// The lines of `text` with where each starts, line breaks included.
fn lines(text: &str) -> impl Iterator<Item = (usize, &str)> {
    let mut at = 0;
    text.split_inclusive('\n').map(move |l| {
        let start = at;
        at += l.len();
        (start, l)
    })
}

fn start_of_line(text: &str, at: usize) -> usize {
    text[..at].rfind('\n').map_or(0, |i| i + 1)
}

/// Just after the line break of the line holding `at`.
fn end_of_line(text: &str, at: usize) -> usize {
    text[at..].find('\n').map_or(text.len(), |i| at + i + 1)
}

fn splice(text: &str, range: std::ops::Range<usize>, with: &str) -> String {
    format!("{}{with}{}", &text[..range.start], &text[range.end..])
}

fn insert(text: &str, at: usize, with: &str) -> String {
    splice(text, at..at, with)
}

// ---------------------------------------------------------------------------
// The directory
// ---------------------------------------------------------------------------

/// Why a change of the editor is refused. Each one is a reason of the
/// contract (`nm_api::reason::THEME_*`).
#[derive(Debug, Clone, PartialEq)]
pub enum EditError {
    /// No theme of that name.
    Unknown(String),
    /// No palette of that name.
    PaletteUnknown(String),
    /// A built-in theme: never written.
    BuiltinReadonly(String),
    /// The displayed name of another theme.
    NameTaken(String),
    /// A displayed name empty, too long, or on several lines.
    NameInvalid(String),
    /// The file is refused as it is, or would be after the change.
    FileInvalid { theme: String, detail: String },
    /// A value out of its bounds, its choices or its type.
    ValueInvalid { key: String, detail: String },
    /// Themes extend it: it cannot be deleted.
    HasChildren(Vec<String>),
    /// A file received that the core would refuse.
    ImportInvalid(String),
    /// The disk refused: a file that cannot be written, renamed or moved.
    NotWritten(String),
}

impl std::fmt::Display for EditError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            EditError::Unknown(t) => write!(f, "no theme {t}"),
            EditError::PaletteUnknown(p) => write!(f, "no palette {p}"),
            EditError::BuiltinReadonly(t) => write!(f, "the theme {t} is built in: create a theme from it to change it"),
            EditError::NameTaken(n) => write!(f, "a theme is already named {n}"),
            EditError::NameInvalid(n) => write!(f, "{n:?} cannot name a theme: 1 to {MAX_DISPLAY_NAME} characters"),
            EditError::FileInvalid { theme, detail } => {
                write!(f, "the file of the theme {theme} is refused: {detail}")
            }
            EditError::ValueInvalid { key, detail } => write!(f, "{key}: {detail}"),
            EditError::HasChildren(t) => write!(f, "{} extend this theme: it cannot be deleted", t.join(", ")),
            EditError::ImportInvalid(d) => write!(f, "the theme cannot be imported: {d}"),
            EditError::NotWritten(d) => write!(f, "the theme was not changed: {d}"),
        }
    }
}

/// The events a change gives, to emit once it is done.
pub type Events = Vec<nm_api::Event>;

impl ThemeSet {
    /// A theme of the user that can be written: neither built in, nor
    /// unknown, nor refused as its file is.
    fn writable(&self, name: &str) -> Result<(), EditError> {
        if is_builtin(name) {
            return Err(EditError::BuiltinReadonly(name.into()));
        }
        if !self.files.contains_key(name) {
            return Err(EditError::Unknown(name.into()));
        }
        if let Some(p) = self.file_error(name) {
            return Err(EditError::FileInvalid { theme: name.into(), detail: p.to_string() });
        }
        Ok(())
    }

    /// A displayed name that can be given to `name` (or to a new theme).
    fn free_display_name(&self, shown: &str, name: Option<&str>) -> Result<String, EditError> {
        let shown = check_display_name(shown).map_err(|_| EditError::NameInvalid(shown.into()))?;
        if self.name_owner(&shown, name).is_some() {
            return Err(EditError::NameTaken(shown));
        }
        Ok(shown)
    }

    /// The first name of file free for `base`: `base`, `base-2`, `base-3`…
    /// Neither a built-in theme, nor a file known, nor a file on disk the
    /// set has not read yet.
    fn free_file_name(&self, base: &str) -> String {
        (1..)
            .map(|n| with_suffix(base, n))
            .find(|n| !is_builtin(n) && !self.files.contains_key(n) && std::fs::symlink_metadata(self.path_of(n)).is_err())
            .expect("an infinite range finds a free name")
    }

    /// The text on disk of the file of `name`.
    fn read(&self, name: &str) -> Result<String, EditError> {
        let path = self.path_of(name);
        std::fs::read_to_string(&path).map_err(|e| EditError::NotWritten(format!("{}: {e}", path.display())))
    }

    /// Checks `text` as the file of `name`, then writes it in place.
    fn write_checked(&self, name: &str, text: &str) -> Result<(), EditError> {
        self.check(name, text).map_err(|p| EditError::FileInvalid { theme: name.into(), detail: p.to_string() })?;
        crate::config_write::update(&self.path_of(name), |_| Ok(text.to_string())).map_err(EditError::NotWritten)?;
        Ok(())
    }

    /// Creates the file of `name`, refused if something is there already.
    fn create_file(&self, name: &str, text: &str) -> Result<(), EditError> {
        let path = self.path_of(name);
        match crate::config_write::create_if_missing(&path, text) {
            Ok(true) => Ok(()),
            Ok(false) => Err(EditError::NotWritten(format!("{} exists already", path.display()))),
            Err(e) => Err(EditError::NotWritten(e)),
        }
    }

    /// `theme_create`: a theme shown as `shown` that extends `parent`, its
    /// file listing every key commented out at the parent's value
    /// (section 12.3). Returns its name.
    pub fn create(&mut self, shown: &str, parent: &str) -> Result<(String, Events), EditError> {
        let shown = self.free_display_name(shown, None)?;
        if !self.exists(parent) {
            return Err(EditError::Unknown(parent.into()));
        }
        let values = self.resolve(parent).map_err(|p| EditError::FileInvalid { theme: parent.into(), detail: p.to_string() })?.values;
        let name = self.free_file_name(&file_name_base(&shown));
        self.create_file(&name, &new_theme_file(&name, &shown, parent, &values))?;
        Ok((name.clone(), self.reload(false)))
    }

    /// `theme_duplicate`: from a built-in theme, a theme that extends it;
    /// from a theme of the user, a copy of its file (comments and unknown
    /// keys included) under another name, with the same parent.
    pub fn duplicate(&mut self, name: &str, shown: &str) -> Result<(String, Events), EditError> {
        if is_builtin(name) {
            return self.create(shown, name);
        }
        self.writable(name)?;
        let shown = self.free_display_name(shown, None)?;
        let text = set_top(&self.read(name)?, "name", &shown).map_err(|detail| EditError::FileInvalid { theme: name.into(), detail })?;
        let copy = self.free_file_name(&file_name_base(&shown));
        self.check(&copy, &text).map_err(|p| EditError::FileInvalid { theme: name.into(), detail: p.to_string() })?;
        self.create_file(&copy, &text)?;
        Ok((copy.clone(), self.reload(false)))
    }

    /// `theme_set`: gives each key its value, all or none (section 12.9).
    pub fn set(&mut self, name: &str, values: &[(String, serde_json::Value)]) -> Result<Events, EditError> {
        self.writable(name)?;
        let mut changes = Vec::new();
        for (dotted, json) in values {
            let key = key_of(dotted)?;
            let value = value_from_json(key, json).map_err(|detail| EditError::ValueInvalid { key: dotted.clone(), detail })?;
            changes.push((key, value));
        }
        if changes.is_empty() {
            return Ok(Vec::new());
        }
        let text = set_values(&self.read(name)?, &changes).map_err(|detail| EditError::FileInvalid { theme: name.into(), detail })?;
        self.write_checked(name, &text)?;
        Ok(self.reload(false))
    }

    /// `theme_unset`: brings each key back to the value of the parent (or
    /// the theme's active palette for `[colors]` keys).
    pub fn unset(&mut self, name: &str, keys: &[String]) -> Result<Events, EditError> {
        self.writable(name)?;
        let keys = keys.iter().map(|k| key_of(k)).collect::<Result<Vec<_>, _>>()?;
        let parent = self.parent(name).unwrap_or_else(|| DEFAULT_THEME.to_string());
        let mut values = self.resolve(&parent).map_err(|p| EditError::FileInvalid { theme: parent.clone(), detail: p.to_string() })?.values;
        // If this theme references a palette, commented-out color lines take
        // the palette's colors rather than the parent's.
        if let Some((ref pref, _)) = self.files.get(name).and_then(|f| f.layer.as_ref()).and_then(|l| l.palette.clone())
            && let (Some(lp), Some(dp)) = (self.palettes.get(&pref.light), self.palettes.get(&pref.dark))
        {
            for (k, c) in super::palette::combine(lp, dp) {
                values.insert(k, Value::Color(c));
            }
        }
        let text =
            unset_values(&self.read(name)?, &keys, &values).map_err(|detail| EditError::FileInvalid { theme: name.into(), detail })?;
        self.write_checked(name, &text)?;
        Ok(self.reload(false))
    }

    /// `theme_set_palette`: sets (or clears when `None`) the light/dark palette
    /// of a user theme, resetting any manually customized `[colors]` keys so
    /// the newly chosen palette applies cleanly.
    pub fn set_palette(&mut self, name: &str, palette: Option<super::palette::PaletteRef>) -> Result<Events, EditError> {
        self.writable(name)?;
        if let Some(ref pref) = palette {
            if !self.palettes.is_valid(&pref.light) {
                return Err(EditError::PaletteUnknown(pref.light.clone()));
            }
            if !self.palettes.is_valid(&pref.dark) {
                return Err(EditError::PaletteUnknown(pref.dark.clone()));
            }
        }
        let parent = self.parent(name).unwrap_or_else(|| DEFAULT_THEME.to_string());
        let mut base = self.resolve(&parent).map_err(|p| EditError::FileInvalid { theme: parent.clone(), detail: p.to_string() })?.values;
        if let Some(ref pref) = palette
            && let (Some(lp), Some(dp)) = (self.palettes.get(&pref.light), self.palettes.get(&pref.dark))
        {
            for (k, c) in super::palette::combine(lp, dp) {
                base.insert(k, Value::Color(c));
            }
        }
        let original = self.read(name)?;
        let color_keys: Vec<&Key> = catalog::KEYS.iter().filter(|k| k.table == "colors").collect();
        let cleared = unset_values(&original, &color_keys, &base)
            .map_err(|detail| EditError::FileInvalid { theme: name.into(), detail })?;
        let text = set_palette_top(&cleared, palette.as_ref())
            .map_err(|detail| EditError::FileInvalid { theme: name.into(), detail })?;
        self.write_checked(name, &text)?;
        Ok(self.reload(false))
    }

    /// `theme_rename`: the new displayed name, and the file named after it.
    /// In this order, so that a failure halfway loses nothing (section
    /// 12.3): the new file, the `extends` of the themes that extend it,
    /// `ui.theme` through `select` when it is the theme in effect, then the
    /// old file goes. Returns the new name.
    ///
    /// `select` writes `ui.theme` in `config.toml`; it must not read the
    /// theme set again, which the caller holds (the core applies
    /// `config.toml` once the set is released).
    pub fn rename(
        &mut self,
        name: &str,
        shown: &str,
        select: &mut dyn FnMut(&str) -> Result<(), String>,
    ) -> Result<(String, Events), EditError> {
        self.writable(name)?;
        let shown = self.free_display_name(shown, Some(name))?;
        let text = set_top(&self.read(name)?, "name", &shown).map_err(|detail| EditError::FileInvalid { theme: name.into(), detail })?;
        let base = file_name_base(&shown);
        if base == name {
            self.write_checked(name, &text)?;
            return Ok((name.to_string(), self.reload(false)));
        }
        let new = self.free_file_name(&base);
        self.check(&new, &text).map_err(|p| EditError::FileInvalid { theme: name.into(), detail: p.to_string() })?;
        self.create_file(&new, &text)?;
        for child in self.children(name) {
            let child_text =
                set_top(&self.read(&child)?, "extends", &new).map_err(|detail| EditError::FileInvalid { theme: child.clone(), detail })?;
            crate::config_write::update(&self.path_of(&child), |_| Ok(child_text)).map_err(EditError::NotWritten)?;
        }
        if self.selected == name {
            select(&new).map_err(EditError::NotWritten)?;
            self.selected = new.clone();
        }
        let old = self.path_of(name);
        std::fs::remove_file(&old).map_err(|e| EditError::NotWritten(format!("{}: {e}", old.display())))?;
        Ok((new, self.reload(false)))
    }

    /// `theme_delete`: puts the file in the Trash `trash`, after making
    /// the parent the theme in effect if it was this one (section 12.4).
    /// Refused while a theme extends it.
    pub fn delete(&mut self, name: &str, trash: &Path, select: &mut dyn FnMut(&str) -> Result<(), String>) -> Result<Events, EditError> {
        if is_builtin(name) {
            return Err(EditError::BuiltinReadonly(name.into()));
        }
        if !self.files.contains_key(name) {
            return Err(EditError::Unknown(name.into()));
        }
        let children = self.children(name);
        if !children.is_empty() {
            return Err(EditError::HasChildren(children.iter().map(|c| self.display_name(c)).collect()));
        }
        if self.selected == name {
            let parent = self.parent(name).unwrap_or_else(|| DEFAULT_THEME.to_string());
            select(&parent).map_err(EditError::NotWritten)?;
            self.selected = parent;
        }
        move_to_trash(&self.path_of(name), trash).map_err(EditError::NotWritten)?;
        Ok(self.reload(false))
    }

    /// `theme_export`: the text of the file, as it is. With `flatten`, a
    /// theme whose parent is a theme of the user becomes a file that
    /// extends the built-in theme at the end of its chain, with every value
    /// the chain sets above it: the one who receives it has not the parent
    /// (section 12.8). A built-in theme gives its file of defaults.
    pub fn export(&self, name: &str, flatten: bool) -> Result<nm_api::ThemeExportResult, EditError> {
        let file_name = format!("{name}.toml");
        if let Some(text) = template(name) {
            return Ok(nm_api::ThemeExportResult { text, file_name });
        }
        if !self.files.contains_key(name) {
            return Err(EditError::Unknown(name.into()));
        }
        let parent_builtin = self.parent(name).is_some_and(|p| is_builtin(&p));
        let resolved_for_check = self.resolve(name).ok();
        let uses_user_palette = resolved_for_check.as_ref().and_then(|r| r.palette.as_ref()).is_some_and(|p| {
            !super::palette::is_builtin(&p.light) || !super::palette::is_builtin(&p.dark)
        });
        if !flatten || (parent_builtin && !uses_user_palette) {
            return Ok(nm_api::ThemeExportResult { text: self.read(name)?, file_name });
        }
        let resolved = self.resolve(name).map_err(|p| EditError::FileInvalid { theme: name.into(), detail: p.to_string() })?;
        let root = resolved.chain.last().expect("a chain has its root").clone();
        let base = builtin(&root).expect("a chain rests on a built-in theme");
        let mut text = new_theme_file(name, &self.display_name(name), &root, base);
        let keep_builtin_palette = resolved.palette.as_ref().filter(|p| {
            super::palette::is_builtin(&p.light) && super::palette::is_builtin(&p.dark)
        });
        if let Some(pref) = keep_builtin_palette {
            text = set_palette_top(&text, Some(pref)).map_err(|detail| EditError::FileInvalid { theme: name.into(), detail })?;
        }
        let own: Vec<(&Key, Value)> = catalog::KEYS
            .iter()
            .filter(|k| {
                let origin = resolved.origins.get(&k.dotted()).map(String::as_str);
                // `colors.text`: the text of the mails follows the text,
                // in the file exported too.
                if origin == Some(root.as_str()) || origin == Some("colors.text") {
                    return false;
                }
                if keep_builtin_palette.is_some() && origin.is_some_and(|o| o.starts_with("palette:")) {
                    return false;
                }
                true
            })
            .map(|k| (k, resolved.values[&k.dotted()].clone()))
            .collect();
        if !own.is_empty() {
            text = set_values(&text, &own).map_err(|detail| EditError::FileInvalid { theme: name.into(), detail })?;
        }
        Ok(nm_api::ThemeExportResult { text, file_name })
    }

    /// `theme_import`: adds the theme of a file received as `file_name`
    /// (section 12.8). Its displayed name is its `name`, or the name of the
    /// file, made free with « (2) »… A file named like a built-in theme
    /// without `extends` (one that modified it, before December 2026)
    /// extends that theme. `reader.images = "all"` goes back to
    /// `on_demand`: loading the remote images of every mail tells the
    /// senders when it was opened and from where, which the user accepts in
    /// the editor, under its warning, never by taking someone's colours.
    /// Returns the name given.
    pub fn import(&mut self, text: &str, file_name: &str) -> Result<(String, Events), EditError> {
        if text.len() as u64 > MAX_FILE_BYTES {
            return Err(EditError::ImportInvalid(format!("the file is bigger than {} KB", MAX_FILE_BYTES / 1024)));
        }
        let stem = Path::new(file_name).file_stem().and_then(|s| s.to_str()).unwrap_or("").to_string();
        let layer = parse(CHECKING, text).map_err(|p| EditError::ImportInvalid(located(&p)))?;
        let mut text = text.to_string();
        if layer.extends.is_none() && is_builtin(&stem) {
            text = set_top(&text, "extends", &stem).map_err(EditError::ImportInvalid)?;
        }
        let wanted = layer.display_name.map(|(n, _)| n).unwrap_or_else(|| {
            let s = stem.trim();
            if s.is_empty() { "Imported theme".to_string() } else { s.chars().take(MAX_DISPLAY_NAME).collect() }
        });
        let shown =
            (1..).map(|n| numbered(&wanted, n)).find(|s| self.name_owner(s, None).is_none()).expect("an infinite range finds a free name");
        text = set_top(&text, "name", &shown).map_err(EditError::ImportInvalid)?;
        let name = self.free_file_name(&file_name_base(&shown));
        // Validate before checking the resolved `reader.images`: an imported
        // theme must never resolve to `"all"`, whether it set `reader.images =
        // "all"` directly or omitted it while extending a local theme that did.
        let mut resolved_all = layer.values.get("reader.images") == Some(&Value::Text("all".into()));
        let check = self.check(&name, &text);
        if let Err(p) = check {
            if p.key.as_deref() == Some("extends")
                && let Some(parent) = p.message.strip_prefix("no theme named ")
            {
                return Err(EditError::Unknown(parent.to_string()));
            }
            return Err(EditError::ImportInvalid(located(&p)));
        }
        if !resolved_all && layer.values.get("reader.images").is_none() {
            let parent = layer
                .extends
                .as_ref()
                .map(|(s, _)| s.as_str())
                .unwrap_or(if is_builtin(&stem) { stem.as_str() } else { DEFAULT_THEME });
            if let Ok(r) = self.resolve(parent)
                && r.values.get("reader.images") == Some(&Value::Text("all".into()))
            {
                resolved_all = true;
            }
        }
        if resolved_all {
            let key = key_of("reader.images")?;
            text = set_values(&text, &[(key, Value::Text("on_demand".into()))]).map_err(EditError::ImportInvalid)?;
            self.check(&name, &text).map_err(|p| EditError::ImportInvalid(located(&p)))?;
        }
        self.create_file(&name, &text)?;
        Ok((name.clone(), self.reload(false)))
    }
}

/// `shown`, then `shown (2)`, `shown (3)`…, cut to stay 40 characters.
fn numbered(shown: &str, n: usize) -> String {
    if n < 2 {
        return shown.to_string();
    }
    let suffix = format!(" ({n})");
    let keep: String = shown.chars().take(MAX_DISPLAY_NAME - suffix.chars().count()).collect();
    format!("{}{suffix}", keep.trim_end())
}

/// A problem of a file received, with its line, without the name the core
/// read it under.
fn located(p: &crate::config::Problem) -> String {
    let at = match (p.line, &p.key) {
        (Some(l), Some(k)) => format!("line {l}, {k}: "),
        (Some(l), None) => format!("line {l}: "),
        (None, Some(k)) => format!("{k}: "),
        (None, None) => String::new(),
    };
    format!("{at}{}", p.message)
}

/// The key of the catalog named `dotted` (`layout.row_height`).
fn key_of(dotted: &str) -> Result<&'static Key, EditError> {
    dotted
        .split_once('.')
        .and_then(|(t, n)| catalog::key(t, n))
        .ok_or_else(|| EditError::ValueInvalid { key: dotted.into(), detail: "no such key in a theme".into() })
}

// ---------------------------------------------------------------------------
// The Trash
// ---------------------------------------------------------------------------

/// The Trash of the user: `NICEMAILER_TRASH_DIR` when set (the tests, which
/// must not fill the real one), else `~/.Trash`.
pub fn trash_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("NICEMAILER_TRASH_DIR") {
        return PathBuf::from(dir);
    }
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/tmp"));
    home.join(".Trash")
}

/// Moves `path` into the Trash `trash`, under a free name as the Finder
/// gives one (`sepia.toml`, `sepia 2.toml`…): the file can be taken back
/// from there (section 12.4). Copied then removed when the Trash is on
/// another volume.
pub fn move_to_trash(path: &Path, trash: &Path) -> Result<PathBuf, String> {
    std::fs::create_dir_all(trash).map_err(|e| format!("{}: {e}", trash.display()))?;
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("theme");
    let ext = path.extension().and_then(|s| s.to_str()).map(|e| format!(".{e}")).unwrap_or_default();
    let dest = (1..)
        .map(|n| if n < 2 { trash.join(format!("{stem}{ext}")) } else { trash.join(format!("{stem} {n}{ext}")) })
        .find(|p| std::fs::symlink_metadata(p).is_err())
        .expect("an infinite range finds a free name");
    if std::fs::rename(path, &dest).is_err() {
        std::fs::copy(path, &dest).map_err(|e| format!("{}: {e}", path.display()))?;
        std::fs::remove_file(path).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    Ok(dest)
}

// ---------------------------------------------------------------------------
// The files of the built-in themes, from before December 2026
// ---------------------------------------------------------------------------

/// What [`migrate_builtin_files`] did with the file of a built-in theme.
#[derive(Debug, Clone, PartialEq)]
pub struct Migration {
    /// The built-in theme the file modified.
    pub builtin: String,
    /// The theme of the user it became; `None`: the file changed nothing,
    /// and went to the Trash.
    pub name: Option<String>,
    pub display_name: Option<String>,
    /// The file was refused: it stays refused under its new name, and
    /// `ui.theme` stays on the built-in theme.
    pub refused: bool,
}

impl Migration {
    /// What `theme_get` says once about it.
    pub fn notice(&self) -> Option<String> {
        let shown = self.display_name.as_ref()?;
        Some(format!("Your changes to the theme {} are now the theme \u{201C}{shown}\u{201D}", self.builtin))
    }
}

/// Turns each file of `dir` named like a built-in theme, which modified it
/// before December 2026, into a theme of the user (section 12.11), before
/// the directory is read:
///
/// - a file that sets nothing (the one the core created, never touched)
///   goes to the Trash `trash`;
/// - a file that sets values becomes `<theme>-perso.toml`, shown as
///   « Clean (perso) », which extends the built-in theme; the themes that
///   extended the built-in theme extend it instead, so that nothing looks
///   different. `ui.theme` is the caller's to change ([`Migration`]).
pub fn migrate_builtin_files(dir: &Path, trash: &Path) -> Vec<Result<Migration, String>> {
    let mut out = Vec::new();
    for builtin_name in BUILTINS {
        let path = dir.join(format!("{builtin_name}.toml"));
        if std::fs::symlink_metadata(&path).is_err() {
            continue;
        }
        out.push(migrate_one(dir, builtin_name, &path, trash));
    }
    out
}

fn migrate_one(dir: &Path, builtin_name: &str, path: &Path, trash: &Path) -> Result<Migration, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let parsed = parse(CHECKING, &text);
    if parsed.as_ref().is_ok_and(|l| l.values.is_empty()) {
        move_to_trash(path, trash)?;
        return Ok(Migration { builtin: builtin_name.into(), name: None, display_name: None, refused: false });
    }
    // The other files, as they are: their names and their parents.
    let others: Vec<(String, PathBuf, Option<Layer>)> = std::fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "toml"))
        .filter_map(|p| {
            let stem = p.file_stem()?.to_str()?.to_string();
            if is_builtin(&stem) || !catalog::valid_name(&stem) {
                return None;
            }
            let layer = std::fs::read_to_string(&p).ok().and_then(|t| parse(&stem, &t).ok());
            Some((stem, p, layer))
        })
        .collect();
    let taken_shown: Vec<String> = others
        .iter()
        .map(|(n, _, l)| l.as_ref().and_then(|l| l.display_name.as_ref()).map_or(n.clone(), |(s, _)| s.clone()))
        .map(|s| fold(&s))
        .chain(catalog::BUILTIN_DISPLAY_NAMES.iter().map(|s| fold(s)))
        .collect();
    let base_shown = format!("{} (perso)", catalog::builtin_display_name(builtin_name).unwrap_or(builtin_name));
    let shown = (1..)
        .map(|n| if n < 2 { base_shown.clone() } else { format!("{base_shown} {n}") })
        .find(|s| !taken_shown.contains(&fold(s)))
        .expect("an infinite range finds a free name");
    let name = (1..)
        .map(|n| with_suffix(&format!("{builtin_name}-perso"), n))
        .find(|n| std::fs::symlink_metadata(dir.join(format!("{n}.toml"))).is_err())
        .expect("an infinite range finds a free name");
    let refused = parsed.is_err();
    let new_text = match set_top(&text, "extends", builtin_name).and_then(|t| set_top(&t, "name", &shown)) {
        Ok(t) => t,
        // A file TOML cannot read: the two keys go in front, where root
        // keys belong; it stays refused for what it was refused for.
        Err(_) => format!(
            "extends = {}\nname = {}\n{text}",
            toml_value(&Value::Text(builtin_name.into())),
            toml_value(&Value::Text(shown.clone()))
        ),
    };
    let new_path = dir.join(format!("{name}.toml"));
    if !crate::config_write::create_if_missing(&new_path, &new_text)? {
        return Err(format!("{} exists already", new_path.display()));
    }
    std::fs::remove_file(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if !refused {
        for (_, child_path, layer) in &others {
            if layer.as_ref().and_then(|l| l.extends.as_ref()).is_some_and(|(p, _)| p == builtin_name) {
                crate::config_write::update(child_path, |t| set_top(t, "extends", &name))?;
            }
        }
    }
    Ok(Migration { builtin: builtin_name.into(), name: Some(name), display_name: Some(shown), refused })
}
