//! Settings > Folders: the names, the order and the keys of the folders and
//! of the screens, written in `config.toml` (`[folder_names]`,
//! `[folder_order]`) and in `keymap.toml` (`[menu.goto]`)
//! (`configuration.md`, "Folder names" and "Folder order"; `keymap.md`,
//! "Folder keys").
//!
//! The two files are the user's: they edit them by hand too, with their
//! comments, and the created ones list every setting commented out. So the
//! changes are made **line by line** (`toml_lines.rs`, which states where a
//! line goes), not by rewriting the files from a parsed tree.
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

use toml_edit::Value;

use crate::config::{self, FolderOrder};
use crate::keymap::{self, Chord};
use crate::toml_lines::{key_repr, Lines};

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

#[cfg(test)]
mod tests;
