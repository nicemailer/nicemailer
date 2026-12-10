//! Settings > Shortcuts: changing `keymap.toml` key by key, as the tab and
//! `nicemailer keymap add|remove|reset` ask (`raccourcis.md`, section 12).
//!
//! The file is the user's, with their comments: it is changed line by line
//! (`toml_lines.rs`), never rewritten from a parsed tree. A change is made
//! of a few writes of one key in one table ([`write_key`]):
//!
//! - a line for the key, in place of the one the table already has, or
//!   right after its commented-out line of the created file
//!   (`# d = "mail.archive"   # done (archive)`), which stays as it is: its
//!   comment names the default action, and would be wrong on another one;
//!   else at the end of the table, which is added at its place in the order
//!   of the defaults when the file has none;
//! - no line for the key: its line is removed, and its commented-out line is
//!   put back when it was a default key and the file has none.
//!
//! Every change is checked three times: the file must be valid before (a
//! file the core refuses is the user's to fix first), the change must make
//! sense on the keymap in effect (the key not reserved, the action not
//! already on it…), and the text written must be valid and say what was
//! asked. Nothing is written when any check fails: [`apply`] works on a
//! string, and the caller writes the result (`config_write::update`).

use std::collections::BTreeSet;
use std::fmt;

use sha2::{Digest, Sha256};
use toml_edit::Value;

use super::catalog::{self, Context};
use super::{Chord, DEFAULTS, Keymap, Refusal, defaults, parse, refusal};
use crate::config::Problem;
use crate::toml_lines::{Lines, key_repr};

/// The menus whose rows the tab changes (`raccourcis.md`, section 12.1):
/// the keys of `;` belong to Settings > Folders, the move menu has no table
/// (its keys are those of `;`), and the menus of the user stay in the file.
pub const EDITABLE_MENUS: [&str; 2] = ["save", "view"];

/// A table of the file: a context (`[mail]`) or a menu (`[menu.save]`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Table {
    Context(Context),
    Menu(String),
}

impl Table {
    /// `mail` → a context, `menu.save` → a menu. Any menu name is read
    /// here; which ones may be changed is [`apply`]'s to say.
    pub fn parse(name: &str) -> Option<Table> {
        match name.strip_prefix("menu.") {
            Some(menu) if catalog::valid_menu_name(menu) => Some(Table::Menu(menu.to_string())),
            Some(_) => None,
            None => Context::from_name(name).map(Table::Context),
        }
    }

    /// The name of its table in the file: `mail`, `menu.save`.
    pub fn name(&self) -> String {
        match self {
            Table::Context(c) => c.name().to_string(),
            Table::Menu(m) => format!("menu.{m}"),
        }
    }
}

impl fmt::Display for Table {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[{}]", self.name())
    }
}

/// One change asked by the tab or the CLI (`raccourcis.md`, section 12.9).
/// Tables and keys are given as the file writes them (`mail`, `ctrl-d`),
/// so that the contract and the CLI need no types of their own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    /// One more key for `action`, in a context where it has default keys.
    Add { table: String, action: String, key: String },
    /// Takes `key` from `action`, in a context or in a menu.
    Remove { table: String, action: String, key: String },
    /// The second key of the row `action` of `menu.save` or `menu.view`.
    SetMenuKey { menu: String, action: String, key: String },
    /// Gives `action` exactly its default keys in `table` back
    /// (section 12.8).
    Reset { table: String, action: String },
    /// Undo: writes `text` back if the file is still the one whose digest
    /// is `expected` ([`Undo`]). Alone in its call.
    Restore { text: String, expected: String },
}

/// A key an action lost to the change: `d` that no longer archives
/// (section 12.4). The key in its canonical spelling.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Displaced {
    pub table: String,
    pub key: String,
    pub action: String,
}

/// What undoes a change: the file before it, and the digest of the file it
/// wrote. A change of the file in between (by hand, by Settings > Folders)
/// changes the digest, and the undo is refused rather than erasing it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Undo {
    pub text: String,
    pub expected: String,
}

/// The result of [`apply`]: the text to write, and what the tab says.
#[derive(Debug, Clone, PartialEq)]
pub struct Applied {
    pub text: String,
    /// The keymap of `text`.
    pub keymap: Keymap,
    pub displaced: Vec<Displaced>,
    pub undo: Undo,
}

/// Why a change is refused. Each case is one reason of the contract, which
/// the app translates (`raccourcis.md`, section 12.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditError {
    /// The file is refused as it is: the user fixes it first.
    FileRefused(Problem),
    UnknownTable(String),
    UnknownAction(String),
    /// A table where the tab does not change this action: not one of the
    /// tables of its default keys, or a menu it leaves to the file or to
    /// Settings > Folders.
    NotEditable { table: String, action: String },
    Refused { refusal: Refusal, table: String, key: String },
    AlreadyBound { table: String, key: String, action: String },
    /// `Remove` of a key the action does not have in that table.
    NotBound { table: String, key: String, action: String },
    /// A key badly written.
    BadKey { key: String, message: String },
    /// The change would make the file invalid (a menu left without a row).
    Invalid(Problem),
    /// The table is written in a form these lines do not handle (an inline
    /// table): the change could not be made as asked.
    Unwritable { table: String },
    /// Undo after the file changed.
    Changed,
    /// `Restore` together with other changes.
    RestoreNotAlone,
}

impl fmt::Display for EditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EditError::FileRefused(p) => write!(f, "keymap.toml is refused, fix it first: {p}"),
            EditError::UnknownTable(t) => write!(f, "{t:?} is neither a context nor menu.<name>"),
            EditError::UnknownAction(a) => write!(f, "unknown action {a:?}"),
            EditError::NotEditable { table, action } => {
                write!(f, "{action} cannot be changed in [{table}] here: edit keymap.toml")
            }
            EditError::Refused { refusal, table, key } => {
                let chord = Chord::parse(key).ok();
                let context = Context::from_name(table);
                match chord {
                    Some(c) => write!(f, "{}", refusal.message(&c, context)),
                    None => write!(f, "{key} cannot be bound in [{table}]"),
                }
            }
            EditError::AlreadyBound { table, key, action } => write!(f, "{key} already runs {action} in [{table}]"),
            EditError::NotBound { table, key, action } => write!(f, "{key} does not run {action} in [{table}]"),
            EditError::BadKey { key, message } => write!(f, "{key:?}: {message}"),
            EditError::Invalid(p) => write!(f, "the change would make keymap.toml invalid: {p}"),
            EditError::Unwritable { table } => {
                write!(f, "keymap.toml: [{table}] is written in a form Settings cannot change: write it as a [{table}] table")
            }
            EditError::Changed => write!(f, "keymap.toml changed since: the change cannot be undone"),
            EditError::RestoreNotAlone => write!(f, "an undo is sent alone"),
        }
    }
}

/// The SHA-256 of `text`, in hexadecimal: the digest of [`Undo`].
pub fn digest(text: &str) -> String {
    Sha256::digest(text.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// The tables where `action` has default keys: those where the tab shows
/// it, and where [`Change::Add`] and [`Change::Reset`] may go
/// (`raccourcis.md`, section 12.1). `menu.save` has two (`[mail]` and
/// `[files]`); `save.text` one (`[menu.save]`); `move.todo` none.
pub fn tables_of(action: &str) -> Vec<Table> {
    let d = defaults();
    let contexts = d
        .contexts
        .iter()
        .filter(|(_, list)| list.iter().any(|b| b.action.as_deref() == Some(action)))
        .map(|(c, _)| Table::Context(*c));
    let menus = EDITABLE_MENUS
        .iter()
        .filter(|m| d.menu(m).is_some_and(|m| m.entries.iter().any(|(_, a)| a == action)))
        .map(|m| Table::Menu(m.to_string()));
    contexts.chain(menus).collect()
}

/// `text` (the file, `""` when missing) with `changes` applied, in order,
/// all or none.
pub fn apply(text: &str, changes: &[Change]) -> Result<Applied, EditError> {
    let before = parse(text).map_err(EditError::FileRefused)?.keymap;
    if let Some(Change::Restore { text: old, expected }) = changes.first() {
        if changes.len() > 1 {
            return Err(EditError::RestoreNotAlone);
        }
        if digest(text) != *expected {
            return Err(EditError::Changed);
        }
        let keymap = parse(old).map_err(EditError::Invalid)?.keymap;
        let displaced = displaced(&before, &keymap, &BTreeSet::new());
        return Ok(Applied { text: old.clone(), keymap, displaced, undo: Undo { text: text.to_string(), expected: digest(old) } });
    }

    let mut out = text.to_string();
    let mut keymap = before.clone();
    let mut edited: BTreeSet<String> = BTreeSet::new();
    for change in changes {
        let (next, action) = apply_one(&out, &keymap, change)?;
        keymap = parse(&next).map_err(EditError::Invalid)?.keymap;
        check_written(&keymap, change)?;
        edited.insert(action);
        out = next;
    }
    let displaced = displaced(&before, &keymap, &edited);
    let undo = Undo { text: text.to_string(), expected: digest(&out) };
    Ok(Applied { text: out, keymap, displaced, undo })
}

/// One change on `text`, whose keymap is `keymap`. Returns the new text
/// and the action changed.
fn apply_one(text: &str, keymap: &Keymap, change: &Change) -> Result<(String, String), EditError> {
    let mut lines = Lines::new(text).with_order(table_order());
    match change {
        Change::Add { table, action, key } => {
            let (t, chord) = checked(table, action, key)?;
            let Table::Context(c) = t else {
                // A row of a menu has one key: it is set, not added.
                return Err(EditError::NotEditable { table: table.clone(), action: action.clone() });
            };
            editable_here(&t, action)?;
            refuse(Some(c), &chord, table)?;
            if keymap.get(c, &chord) == Some(Some(action.as_str())) {
                return Err(EditError::AlreadyBound { table: table.clone(), key: chord.canonical(), action: action.clone() });
            }
            let back_to_default = defaults().get(c, &chord) == Some(Some(action.as_str()));
            write_key(&mut lines, &t, &chord, (!back_to_default).then_some(action.as_str()));
        }
        Change::Remove { table, action, key } => {
            let (t, chord) = checked(table, action, key)?;
            let not_bound = || EditError::NotBound { table: table.clone(), key: chord.canonical(), action: action.clone() };
            match &t {
                Table::Context(c) => {
                    if keymap.get(*c, &chord) != Some(Some(action.as_str())) {
                        return Err(not_bound());
                    }
                    // The key then does nothing here: `"none"` on a key the
                    // table has by default (whatever its default action:
                    // another action does not get it back unasked), else
                    // the line goes, and a parent's key shows through again,
                    // as before it was added.
                    let has_default = defaults().get(*c, &chord).is_some();
                    write_key(&mut lines, &t, &chord, has_default.then_some("none"));
                }
                Table::Menu(m) => {
                    editable_menu(m, table, action)?;
                    let row = keymap.menu(m).and_then(|menu| menu.entries.iter().find(|(_, a)| a == action));
                    if row.is_none_or(|(c, _)| *c != chord) {
                        return Err(not_bound());
                    }
                    // A row is the action, whatever its key: its lines go,
                    // and its default key, if no line took it, gets
                    // `"none"`, so the row leaves the menu (section 12.5).
                    remove_action_lines(&mut lines, &t, action);
                    if let Some(default) = menu_default_key(m, action) {
                        let taken = lines.entries(&t.name()).iter().any(|(k, _)| Chord::parse(k).ok() == Some(default));
                        if !taken {
                            write_key(&mut lines, &t, &default, Some("none"));
                        }
                    }
                }
            }
        }
        Change::SetMenuKey { menu, action, key } => {
            let table = format!("menu.{menu}");
            let (t, chord) = checked(&table, action, key)?;
            editable_menu(menu, &table, action)?;
            refuse(None, &chord, &table)?;
            let current = keymap.menu(menu).and_then(|m| m.entries.iter().find(|(_, a)| a == action)).map(|(c, _)| *c);
            if current == Some(chord) {
                return Err(EditError::AlreadyBound { table, key: chord.canonical(), action: action.clone() });
            }
            // The row's other lines go: a menu shows an action once.
            remove_action_lines(&mut lines, &t, action);
            let default = menu_default_key(menu, action);
            if default == Some(chord) {
                write_key(&mut lines, &t, &chord, None);
            } else {
                write_key(&mut lines, &t, &chord, Some(action));
                // The default key, freed, is not given back to the action:
                // the line of `chord` replaces it (`merge_menu`).
            }
        }
        Change::Reset { table, action } => {
            let t = Table::parse(table).ok_or_else(|| EditError::UnknownTable(table.clone()))?;
            known_action(action)?;
            editable_here(&t, action)?;
            remove_action_lines(&mut lines, &t, action);
            // Its default keys, back to their default lines: a `"none"` on
            // them goes, and so does another action's line (that action
            // loses the key: `displaced`).
            for chord in default_keys(&t, action) {
                write_key(&mut lines, &t, &chord, None);
            }
        }
        Change::Restore { .. } => return Err(EditError::RestoreNotAlone),
    }
    let action = match change {
        Change::Add { action, .. }
        | Change::Remove { action, .. }
        | Change::SetMenuKey { action, .. }
        | Change::Reset { action, .. } => action.clone(),
        Change::Restore { .. } => unreachable!("returned above"),
    };
    Ok((lines.text(), action))
}

/// The table, the action and the key of a change, read and known.
fn checked(table: &str, action: &str, key: &str) -> Result<(Table, Chord), EditError> {
    let t = Table::parse(table).ok_or_else(|| EditError::UnknownTable(table.to_string()))?;
    known_action(action)?;
    let chord = Chord::parse(key).map_err(|message| EditError::BadKey { key: key.to_string(), message })?;
    Ok((t, chord))
}

fn known_action(action: &str) -> Result<(), EditError> {
    match catalog::action(action) {
        Some(_) => Ok(()),
        None => Err(EditError::UnknownAction(action.to_string())),
    }
}

/// `action` is one the tab changes in `table`: a table of its default keys.
fn editable_here(table: &Table, action: &str) -> Result<(), EditError> {
    if let Table::Menu(m) = table {
        editable_menu(m, &table.name(), action)?;
    }
    if tables_of(action).contains(table) {
        Ok(())
    } else {
        Err(EditError::NotEditable { table: table.name(), action: action.to_string() })
    }
}

fn editable_menu(menu: &str, table: &str, action: &str) -> Result<(), EditError> {
    let has_row = defaults().menu(menu).is_some_and(|m| m.entries.iter().any(|(_, a)| a == action));
    if EDITABLE_MENUS.contains(&menu) && has_row {
        Ok(())
    } else {
        Err(EditError::NotEditable { table: table.to_string(), action: action.to_string() })
    }
}

fn refuse(context: Option<Context>, chord: &Chord, table: &str) -> Result<(), EditError> {
    match refusal(context, chord) {
        Some(refusal) => Err(EditError::Refused { refusal, table: table.to_string(), key: chord.canonical() }),
        None => Ok(()),
    }
}

/// The default keys of `action` in `table`, in the order of the defaults.
fn default_keys(table: &Table, action: &str) -> Vec<Chord> {
    match table {
        Table::Context(c) => defaults()
            .contexts
            .get(c)
            .map(|list| list.iter().filter(|b| b.action.as_deref() == Some(action)).map(|b| b.chord).collect())
            .unwrap_or_default(),
        Table::Menu(m) => menu_default_key(m, action).into_iter().collect(),
    }
}

fn menu_default_key(menu: &str, action: &str) -> Option<Chord> {
    defaults().menu(menu)?.entries.iter().find(|(_, a)| a == action).map(|(c, _)| *c)
}

/// The default action of `chord` in `table`, as the file of defaults
/// writes it: `Some("none")` never, `None` when the table has no such
/// default key.
fn default_action(table: &Table, chord: &Chord) -> Option<String> {
    match table {
        Table::Context(c) => defaults().get(*c, chord).flatten().map(str::to_string),
        Table::Menu(m) => defaults().menu(m)?.entries.iter().find(|(c, _)| c == chord).map(|(_, a)| a.clone()),
    }
}

/// Removes every line of `table` that runs `action`, each back to its
/// default (its commented-out line put back where it was a default key).
fn remove_action_lines(lines: &mut Lines, table: &Table, action: &str) {
    let chords: Vec<Chord> = lines
        .entries(&table.name())
        .into_iter()
        .filter(|(_, v)| v.as_str() == Some(action))
        .filter_map(|(k, _)| Chord::parse(&k).ok())
        .collect();
    for chord in chords {
        write_key(lines, table, &chord, None);
    }
}

/// Writes the line of `chord` in `table`: `value` is the action (or
/// `"none"`); `None` leaves no line, so the key is back to its default.
/// See the module's comment for where the line goes.
fn write_key(lines: &mut Lines, table: &Table, chord: &Chord, value: Option<&str>) {
    let name = table.name();
    // Rust note: `move` gives the closure its own copy of `chord` (a
    // `Copy` type), so it can be passed on while `lines` is borrowed.
    let chord = *chord;
    let same_key = move |k: &str, _: &Value| Chord::parse(k).ok() == Some(chord);
    let at = lines.remove(&name, same_key);
    let commented = lines.find_commented(&name, same_key);
    let key = key_for_file(&chord);
    match value {
        Some(value) => {
            let line = format!("{key} = {}", Value::from(value));
            let at = match (at, commented) {
                (Some(at), _) => at,
                (None, Some(c)) => c + 1,
                (None, None) => lines.end_of(&name),
            };
            lines.insert(at, line);
        }
        None => {
            if let (Some(at), None, Some(default)) = (at, commented, default_action(table, &chord)) {
                lines.insert(at, format!("# {key} = {}", Value::from(default.as_str())));
            }
        }
    }
}

/// A key as the file of defaults writes it: quoted when it has a modifier
/// (`"ctrl-d"`, `"shift-down"`), though TOML would take it bare, and when
/// TOML needs it (`"?"`); bare otherwise (`j`, `down`).
fn key_for_file(chord: &Chord) -> String {
    let key = chord.canonical();
    if key.contains('-') && key.len() > 1 { format!("{}", Value::from(key.as_str())) } else { key_repr(&key) }
}

/// The tables in the order of the file of defaults, where a table missing
/// from the file is added.
fn table_order() -> Vec<String> {
    DEFAULTS
        .lines()
        .filter_map(|l| l.strip_prefix('[')?.split(']').next().map(str::to_string))
        .collect()
}

/// The keymap of the text written says what `change` asked; else the table
/// is written in a form the lines above do not handle.
fn check_written(keymap: &Keymap, change: &Change) -> Result<(), EditError> {
    let ok = match change {
        Change::Add { table, action, key } | Change::Remove { table, action, key } => {
            let (t, chord) = checked(table, action, key)?;
            let has = match &t {
                Table::Context(c) => keymap.get(*c, &chord) == Some(Some(action.as_str())),
                Table::Menu(m) => keymap.menu(m).is_some_and(|menu| menu.entries.iter().any(|(_, a)| a == action)),
            };
            has == matches!(change, Change::Add { .. })
        }
        Change::SetMenuKey { menu, action, key } => {
            let chord = Chord::parse(key).map_err(|message| EditError::BadKey { key: key.clone(), message })?;
            keymap.menu(menu).is_some_and(|m| m.entries.contains(&(chord, action.clone())))
        }
        Change::Reset { table, action } => {
            let t = Table::parse(table).ok_or_else(|| EditError::UnknownTable(table.clone()))?;
            let keys: BTreeSet<Chord> = match &t {
                Table::Context(c) => keymap
                    .contexts
                    .get(c)
                    .map(|l| l.iter().filter(|b| b.action.as_deref() == Some(action)).map(|b| b.chord).collect())
                    .unwrap_or_default(),
                Table::Menu(m) => keymap
                    .menu(m)
                    .map(|menu| menu.entries.iter().filter(|(_, a)| a == action).map(|(c, _)| *c).collect())
                    .unwrap_or_default(),
            };
            keys == default_keys(&t, action).into_iter().collect()
        }
        Change::Restore { .. } => true,
    };
    if ok {
        Ok(())
    } else {
        let table = match change {
            Change::SetMenuKey { menu, .. } => format!("menu.{menu}"),
            Change::Add { table, .. } | Change::Remove { table, .. } | Change::Reset { table, .. } => table.clone(),
            Change::Restore { .. } => String::new(),
        };
        Err(EditError::Unwritable { table })
    }
}

/// The keys an action other than those `edited` had in a table before and
/// no longer has after: those the change took (section 12.4). A context's
/// own keys only: what a parent's key does under a child is the app's to
/// tell, from the keymap.
fn displaced(before: &Keymap, after: &Keymap, edited: &BTreeSet<String>) -> Vec<Displaced> {
    let mut out = Vec::new();
    for (context, list) in &before.contexts {
        for b in list {
            let Some(action) = &b.action else { continue };
            if edited.contains(action) || after.get(*context, &b.chord) == Some(Some(action.as_str())) {
                continue;
            }
            out.push(Displaced { table: context.name().to_string(), key: b.chord.canonical(), action: action.clone() });
        }
    }
    for menu in &before.menus {
        let rows = after.menu(&menu.name).map(|m| m.entries.as_slice()).unwrap_or_default();
        for (chord, action) in &menu.entries {
            if edited.contains(action) || rows.contains(&(*chord, action.clone())) {
                continue;
            }
            out.push(Displaced { table: format!("menu.{}", menu.name), key: chord.canonical(), action: action.clone() });
        }
    }
    out
}

#[cfg(test)]
#[path = "edit_tests.rs"]
mod tests;
