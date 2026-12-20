//! Themes of the app: `themes/<name>.toml`, next to `config.toml`
//! (`specifications/themes.md`).
//!
//! A theme sets the presentation of the app (colors, fonts, proportions,
//! animations) and chooses among the variants the app can draw (status
//! bar or toolbar, blocks shown…); the keys it can set are those of
//! [`catalog::KEYS`]. Four themes are built in, embedded in the binary
//! (`geek.toml`, `clean.toml`, `regular.toml`, `minimal.toml` next to this
//! source). They are models: nothing modifies them (`themes.md`, section
//! 4). Every file of the directory is a theme of the user that extends
//! another one, and says only what differs:
//!
//! ```toml
//! version = 1
//! extends = "clean"
//! name = "Sépia"
//!
//! [colors]
//! background = { light = "#F6F0E4", dark = "#221E18" }
//! ```
//!
//! [`parse`] reads one file into a [`Layer`], what it says; [`resolve`]
//! walks the chain of inheritance down to a built-in theme and lays the
//! layers over it, which gives a value to every key. The app receives that
//! result ([`view`], `theme_get`): it never reads a file nor walks the
//! inheritance itself.
//!
//! [`ThemeSet`] follows the directory: it reads the files again when they
//! change, keeps the last valid version of each one (an invalid file is
//! refused whole, like `keymap.toml`, and its previous version stays), and
//! says which events to emit. The editor of the Preferences changes the
//! files through it ([`edit`], `themes.md`, section 12).
//!
//! A theme is data only (`themes.md`, section 2): nothing here reads a path
//! or an address a file gives. Received themes should be imported through
//! `theme_import` (not dropped directly into the directory), which also
//! resets `reader.images = "all"` back to `on_demand`.
//!
//! Speed: a theme is a few dozen lines, read only when a file of the
//! directory changes; the app turns the result into its own values once.

pub mod catalog;
pub mod edit;
pub mod palette;
#[cfg(test)]
mod edit_tests;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use toml_edit::{Item, TableLike};

use crate::config::{self, Problem};
use catalog::{BUILTINS, DEFAULT_THEME, KEYS, Key, Kind};

/// Name of the directory of the themes, always next to `config.toml`.
pub const THEMES_DIR: &str = "themes";

/// The color of the interface's text, and that of the mails, which follows
/// it ([`resolve_with_palettes`]).
const TEXT: &str = "colors.text";
const READING_TEXT: &str = "colors.reading_text";

/// Version of the file format: the `version` key.
pub const FORMAT_VERSION: i64 = 1;

/// A bigger file is refused: a theme is a few kilobytes, and the bound
/// keeps a file that is not one from being read whole (`themes.md`,
/// section 3).
pub const MAX_FILE_BYTES: u64 = 64 * 1024;

/// The longest chain of inheritance, built-in theme included.
pub const MAX_DEPTH: usize = 8;

/// The built-in themes. Rust note: `include_str!` embeds each file in the
/// binary when it is compiled; nothing is installed or looked for at run
/// time.
const BUILTIN_TEXTS: &[(&str, &str)] = &[
    ("geek", include_str!("geek.toml")),
    ("clean", include_str!("clean.toml")),
    ("regular", include_str!("regular.toml")),
    ("minimal", include_str!("minimal.toml")),
];

/// Path of the directory of the themes: next to `config_path`, whatever its
/// name, so that `NICEMAILER_CONFIG` moves it with the other files.
pub fn dir(config_path: &Path) -> PathBuf {
    config_path.with_file_name(THEMES_DIR)
}

/// How problems name the file of `name`: `themes/clean.toml`.
pub fn file_label(name: &str) -> String {
    format!("{THEMES_DIR}/{name}.toml")
}

/// Whether `name` is a built-in theme.
pub fn is_builtin(name: &str) -> bool {
    BUILTINS.contains(&name)
}

// ---------------------------------------------------------------------------
// Values
// ---------------------------------------------------------------------------

/// A color of a theme (`themes.md`, section 5.1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Color {
    /// `#RRGGBB` or `#RRGGBBAA`, in capitals, for the light and the dark
    /// appearance; a single color in the file gives the same twice.
    Pair { light: String, dark: String },
    /// A color of macOS, by its name in [`catalog::SYSTEM_COLORS`].
    System(String),
}

/// The value of a key, of the type its [`Kind`] says.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    /// A choice or a font.
    Text(String),
    Bool(bool),
    Int(i64),
    Float(f64),
    Color(Color),
    Blocks(Vec<String>),
    /// A list of names (`reader.title_actions`).
    Names(Vec<String>),
}

/// The values of a theme, by dotted key (`colors.background`).
pub type Values = BTreeMap<String, Value>;

/// What one file says, before it is laid over its parent.
#[derive(Debug, Clone, PartialEq)]
pub struct Layer {
    /// `extends`, with its line.
    pub extends: Option<(String, Option<u32>)>,
    /// `name`, the displayed name, with its line (`themes.md`, section
    /// 12.3).
    pub display_name: Option<(String, Option<u32>)>,
    /// Optional dynamic reference to a light and dark color palette (`palette = "..."`
    /// or `palette = { light = "...", dark = "..." }`), with its line.
    pub palette: Option<(palette::PaletteRef, Option<u32>)>,
    pub values: Values,
    /// Unknown keys, ignored.
    pub warnings: Vec<Problem>,
}

/// A theme resolved: every key of the catalog has its value.
#[derive(Debug, Clone, PartialEq)]
pub struct Resolved {
    pub name: String,
    /// From the theme to the built-in one it rests on.
    pub chain: Vec<String>,
    pub values: Values,
    /// For each dotted key, the theme of the chain (or `"palette:<id>"`) that
    /// sets its value: the editor shows whether a value is the theme's own or
    /// inherited (`themes.md`, section 12.5). `"colors.text"` for a
    /// `reading_text` that follows the `text` of a theme.
    pub origins: BTreeMap<String, String>,
    /// Active light and dark palette referenced by this theme (or `ui.palette`), if any.
    pub palette: Option<palette::PaletteRef>,
    /// Which theme of the chain (or `"config"`) set `palette`.
    pub palette_origin: Option<String>,
    /// Those of the files of the chain, and a missing `extends`.
    pub warnings: Vec<Problem>,
}

fn problem(name: &str, line: Option<u32>, key: Option<String>, message: impl Into<String>) -> Problem {
    Problem { file: file_label(name), line, key, message: message.into() }
}

// ---------------------------------------------------------------------------
// Reading a file
// ---------------------------------------------------------------------------

/// Reads the text of the file of the theme `name` (`""` for an empty file);
/// the first problem refuses the whole file. Each value is checked against
/// the catalog; nothing is resolved here.
pub fn parse(name: &str, text: &str) -> Result<Layer, Problem> {
    let doc = toml_edit::Document::parse(text).map_err(|e| {
        problem(
            name,
            e.span().map(|s| config::line_of(text, s.start)),
            None,
            e.message().lines().next().unwrap_or("invalid TOML").to_string(),
        )
    })?;
    let line = |span: Option<std::ops::Range<usize>>| span.map(|s| config::line_of(text, s.start));
    let root = doc.as_table();
    let mut layer = Layer { extends: None, display_name: None, palette: None, values: BTreeMap::new(), warnings: Vec::new() };

    for (top, item) in root.iter() {
        let key_line = line(root.get_key_value(top).and_then(|(k, _)| k.span())).or(line(item.span()));
        match top {
            "version" => {
                if item.as_integer() != Some(FORMAT_VERSION) {
                    return Err(problem(name, key_line, Some("version".into()), format!("expected {FORMAT_VERSION}")));
                }
            }
            "extends" => {
                let parent =
                    item.as_str().ok_or_else(|| problem(name, key_line, Some("extends".into()), "expected the name of a theme"))?;
                if !catalog::valid_name(parent) {
                    return Err(problem(name, key_line, Some("extends".into()), "a theme is named by lowercase letters, digits and hyphens"));
                }
                if parent == name {
                    return Err(problem(name, key_line, Some("extends".into()), "a theme cannot extend itself"));
                }
                layer.extends = Some((parent.to_string(), key_line));
            }
            "name" => {
                let shown = item
                    .as_str()
                    .ok_or_else(|| problem(name, key_line, Some("name".into()), "expected the displayed name of the theme"))?;
                let shown = edit::check_display_name(shown).map_err(|m| problem(name, key_line, Some("name".into()), m))?;
                layer.display_name = Some((shown, key_line));
            }
            "palette" => {
                let p = palette::parse_ref(item).map_err(|m| problem(name, key_line, Some("palette".into()), m))?;
                layer.palette = Some((p, key_line));
            }
            table_name if catalog::TABLES.contains(&table_name) => {
                let table = item
                    .as_table_like()
                    .ok_or_else(|| problem(name, key_line, Some(table_name.into()), "expected a table"))?;
                read_table(name, table_name, table, text, &mut layer)?;
            }
            other if item.is_table_like() => {
                return Err(problem(
                    name,
                    key_line,
                    Some(other.into()),
                    format!("unknown table; the tables are {}", catalog::TABLES.join(", ")),
                ));
            }
            other => layer.warnings.push(problem(name, key_line, Some(other.into()), "unknown key, ignored")),
        }
    }
    Ok(layer)
}

/// Reads the keys of one table of a file into `layer`.
fn read_table(name: &str, table_name: &str, table: &dyn TableLike, text: &str, layer: &mut Layer) -> Result<(), Problem> {
    for (k, item) in table.iter() {
        let span = table.get_key_value(k).and_then(|(key, _)| key.span()).or_else(|| item.span());
        let key_line = span.map(|s| config::line_of(text, s.start));
        let dotted = format!("{table_name}.{k}");
        let Some(key) = catalog::key(table_name, k) else {
            layer.warnings.push(problem(name, key_line, Some(dotted), "unknown key, ignored"));
            continue;
        };
        let value = read_value(key, item).map_err(|message| problem(name, key_line, Some(dotted.clone()), message))?;
        layer.values.insert(dotted, value);
    }
    Ok(())
}

/// The value of `item` for `key`, or why it is refused.
fn read_value(key: &Key, item: &Item) -> Result<Value, String> {
    match key.kind {
        Kind::Choice(choices) => {
            let v = item.as_str().ok_or_else(|| format!("expected one of: {}", choices.join(", ")))?;
            if choices.contains(&v) { Ok(Value::Text(v.into())) } else { Err(format!("must be one of: {}", choices.join(", "))) }
        }
        Kind::Bool => item.as_bool().map(Value::Bool).ok_or_else(|| "expected true or false".into()),
        Kind::Int(min, max) => {
            let v = item.as_integer().ok_or_else(|| format!("expected an integer from {min} to {max}"))?;
            if (min..=max).contains(&v) { Ok(Value::Int(v)) } else { Err(format!("must be from {min} to {max}")) }
        }
        Kind::IntOrZero(min, max) => {
            let v = item.as_integer().ok_or_else(|| format!("expected 0, or an integer from {min} to {max}"))?;
            if v == 0 || (min..=max).contains(&v) { Ok(Value::Int(v)) } else { Err(format!("must be 0, or from {min} to {max}")) }
        }
        Kind::Float(min, max) => {
            // An integer is accepted: `reading_scale = 1` means 1.0.
            let v = item
                .as_float()
                .or_else(|| item.as_integer().map(|i| i as f64))
                .ok_or_else(|| format!("expected a number from {min} to {max}"))?;
            if v.is_finite() && v >= min && v <= max { Ok(Value::Float(v)) } else { Err(format!("must be from {min} to {max}")) }
        }
        Kind::Color => read_color(item).map(Value::Color),
        Kind::Font => {
            let v = item.as_str().ok_or("expected the name of a font, or system, system-mono, system-serif, system-rounded")?;
            let v = v.trim();
            if v.is_empty() || v.chars().count() > 100 || v.chars().any(char::is_control) {
                return Err("expected the name of a font (100 characters at most)".into());
            }
            Ok(Value::Text(v.into()))
        }
        Kind::Blocks => read_blocks(item).map(Value::Blocks),
        Kind::Names(known) => read_names(item, known).map(Value::Names),
    }
}

/// A list of known names, in order, each at most once (section 6.6):
/// the controls of the reader's title line, with the gap `|` as often as
/// wanted and the spring `->` once.
fn read_names(item: &Item, known: &[&str]) -> Result<Vec<String>, String> {
    let array = item.as_array().ok_or("expected a list of names: [\"reply_all\", \u{2026}]")?;
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for v in array.iter() {
        let n = v.as_str().ok_or("expected a list of names")?;
        // The gap between two groups, as in the bar (section 6.1): as
        // often as wanted.
        if n == catalog::BLOCK_GAP {
            out.push(n.to_string());
            continue;
        }
        // The spring splits the line in two: what comes before it after the
        // subject, what follows at the right end. A second one would only
        // split the room left between them, so it is refused.
        if n == catalog::BLOCK_SPRING {
            if out.iter().any(|o| o == catalog::BLOCK_SPRING) {
                return Err(format!("the spring \"{}\" is listed twice", catalog::BLOCK_SPRING));
            }
            out.push(n.to_string());
            continue;
        }
        if !known.contains(&n) {
            return Err(format!(
                "unknown name {n:?}; they are {}, the gap \"{}\" and the spring \"{}\"",
                known.join(", "),
                catalog::BLOCK_GAP,
                catalog::BLOCK_SPRING
            ));
        }
        if !seen.insert(n) {
            return Err(format!("the name {n:?} is listed twice"));
        }
        out.push(n.to_string());
    }
    Ok(out)
}

/// A color: `"#RRGGBB"`, `"#RRGGBBAA"`, `"system.<name>"`, or a table
/// `{ light = …, dark = … }` of two hexadecimal colors (section 5.1).
fn read_color(item: &Item) -> Result<Color, String> {
    const EXPECTED: &str = "expected \"#RRGGBB\", \"#RRGGBBAA\", \"system.<name>\" or { light = \"#…\", dark = \"#…\" }";
    if let Some(s) = item.as_str() {
        if let Some(system) = s.strip_prefix("system.") {
            return if catalog::SYSTEM_COLORS.contains(&system) {
                Ok(Color::System(system.into()))
            } else {
                Err(format!("unknown color of the system; they are {}", catalog::SYSTEM_COLORS.join(", ")))
            };
        }
        let hex = hex_color(s).ok_or(EXPECTED)?;
        return Ok(Color::Pair { light: hex.clone(), dark: hex });
    }
    let table = item.as_table_like().ok_or(EXPECTED)?;
    for (k, _) in table.iter() {
        if k != "light" && k != "dark" {
            return Err(format!("unknown key {k}: a pair of colors has light and dark"));
        }
    }
    let side = |which: &str| -> Result<String, String> {
        let v = table.get(which).ok_or_else(|| format!("a pair of colors needs both light and dark; {which} is missing"))?;
        v.as_str().and_then(hex_color).ok_or_else(|| format!("{which}: expected \"#RRGGBB\" or \"#RRGGBBAA\""))
    };
    Ok(Color::Pair { light: side("light")?, dark: side("dark")? })
}

/// `#rrggbb` or `#rrggbbaa`, in capitals; `None` for anything else.
/// Validates a `#RRGGBB` or `#RRGGBBAA` hex color and returns it uppercased.
/// Shared by theme parsing and `accounts.toml` account colors.
pub fn hex_color(s: &str) -> Option<String> {
    let digits = s.strip_prefix('#')?;
    if (digits.len() == 6 || digits.len() == 8) && digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(format!("#{}", digits.to_ascii_uppercase()))
    } else {
        None
    }
}

/// The list of blocks (section 6.1): known names, each at most once, the
/// separators `|` (several allowed) and `->` (once).
fn read_blocks(item: &Item) -> Result<Vec<String>, String> {
    let array = item.as_array().ok_or("expected a list of blocks: [\"account\", \"folder\", …]")?;
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for v in array.iter() {
        let b = v.as_str().ok_or("expected a list of names of blocks")?;
        let known = catalog::BLOCKS.contains(&b) || b == catalog::BLOCK_GAP || b == catalog::BLOCK_SPRING;
        if !known {
            return Err(format!(
                "unknown block {b:?}; the blocks are {}, and the separators \"{}\" and \"{}\"",
                catalog::BLOCKS.join(", "),
                catalog::BLOCK_GAP,
                catalog::BLOCK_SPRING
            ));
        }
        if b != catalog::BLOCK_GAP && !seen.insert(b) {
            return Err(format!("the block {b:?} is listed twice"));
        }
        out.push(b.to_string());
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// The built-in themes
// ---------------------------------------------------------------------------

/// The values of the built-in theme `name`, read once. Each one gives a
/// value to every key of the catalog: it is the base the inheritance lays
/// the files over (checked by a test, and here at the first use).
///
/// Rust note: `OnceLock` runs its closure the first time `get_or_init` is
/// called, from whichever thread, and hands out the same value after.
pub fn builtin(name: &str) -> Option<&'static Values> {
    static BUILT: OnceLock<BTreeMap<&'static str, Values>> = OnceLock::new();
    BUILT
        .get_or_init(|| {
            BUILTIN_TEXTS
                .iter()
                .map(|(name, text)| {
                    let layer = parse(name, text).unwrap_or_else(|p| panic!("built-in theme {name} is invalid: {p}"));
                    assert!(layer.warnings.is_empty(), "built-in theme {name} has warnings: {:?}", layer.warnings);
                    for key in KEYS {
                        assert!(layer.values.contains_key(&key.dotted()), "built-in theme {name} has no {}", key.dotted());
                    }
                    (*name, layer.values)
                })
                .collect()
        })
        .get(name)
}

// ---------------------------------------------------------------------------
// Inheritance
// ---------------------------------------------------------------------------

/// Resolves the theme `name` with the `layers` of the files (the last
/// valid version of each one): walks its chain down to a built-in theme,
/// then lays each layer (first its `palette` if set, then its explicit keys)
/// over its parent, key by key (section 4).
pub fn resolve(name: &str, layers: &BTreeMap<String, Layer>) -> Result<Resolved, Problem> {
    resolve_with_palettes(name, layers, &palette::PaletteSet::new(PathBuf::new()))
}

/// Same as [`resolve`], resolving `palette` references against `palettes`
/// (both built-in palettes and user files in `palettes/`).
pub fn resolve_with_palettes(name: &str, layers: &BTreeMap<String, Layer>, palettes: &palette::PaletteSet) -> Result<Resolved, Problem> {
    let mut chain: Vec<String> = Vec::new();
    // The layers to lay, from the theme to its root.
    let mut stack: Vec<&Layer> = Vec::new();
    let mut warnings = Vec::new();
    let mut current = name.to_string();
    // The file whose `extends` led to `current`, with its line: where a
    // problem of the chain is reported.
    let mut from: Option<(String, Option<u32>)> = None;
    let base = loop {
        if chain.contains(&current) {
            let (file, line) = from.clone().unwrap_or((name.to_string(), None));
            return Err(problem(&file, line, Some("extends".into()), format!("circular inheritance: {} -> {current}", chain.join(" -> "))));
        }
        if chain.len() == MAX_DEPTH {
            let (file, line) = from.clone().unwrap_or((name.to_string(), None));
            return Err(problem(&file, line, Some("extends".into()), format!("more than {MAX_DEPTH} levels of inheritance")));
        }
        chain.push(current.clone());
        // A built-in theme ends the chain as it is: no file modifies it
        // (section 4), even one in `layers` under its name.
        if let Some(values) = builtin(&current) {
            break values;
        }
        let Some(layer) = layers.get(&current) else {
            return Err(match &from {
                Some((file, line)) => problem(file, *line, Some("extends".into()), format!("no theme named {current}")),
                None => problem(name, None, None, format!("no theme named {current}")),
            });
        };
        stack.push(layer);
        let parent = match &layer.extends {
            Some((parent, line)) => {
                from = Some((current.clone(), *line));
                parent.clone()
            }
            None => {
                warnings.push(problem(&current, None, Some("extends".into()), format!("no extends: the parent is {DEFAULT_THEME}")));
                from = Some((current.clone(), None));
                DEFAULT_THEME.to_string()
            }
        };
        current = parent;
    };
    let mut values = base.clone();
    // The root of the chain sets every key; each layer, from the root up,
    // lays its palette (if any) and then takes over the explicit keys it writes.
    // `stack[i]` is the layer of `chain[i]` (a built-in theme has no layer).
    let root = chain.last().expect("a chain has its root").clone();
    let mut origins: BTreeMap<String, String> = values.keys().map(|k| (k.clone(), root.clone())).collect();
    let mut active_palette: Option<palette::PaletteRef> = None;
    let mut palette_origin: Option<String> = None;
    for (i, layer) in stack.iter().enumerate().rev() {
        if let Some((ref pref, line)) = layer.palette {
            apply_palette_ref(pref, &chain[i], line, palettes, &mut values, &mut origins, &mut warnings);
            active_palette = Some(pref.clone());
            palette_origin = Some(chain[i].clone());
        }
        for (k, v) in &layer.values {
            values.insert(k.clone(), v.clone());
            origins.insert(k.clone(), chain[i].clone());
        }
        // The text of the mails follows `text` (section 6.5): a theme that
        // changes `text` alone, as every theme written before
        // `reading_text`, changes the mails too, rather than leave them in
        // the color of its parent. Its origin is the key it follows, not
        // the theme: the file does not write it.
        if layer.values.contains_key(TEXT) && !layer.values.contains_key(READING_TEXT) {
            values.insert(READING_TEXT.into(), layer.values[TEXT].clone());
            origins.insert(READING_TEXT.into(), TEXT.into());
        }
    }
    for layer in &stack {
        warnings.extend(layer.warnings.iter().cloned());
    }
    Ok(Resolved {
        name: name.to_string(),
        chain,
        values,
        origins,
        palette: active_palette,
        palette_origin,
        warnings,
    })
}

/// Applies `pref` (`light` and `dark` palettes) onto `values` and `origins`.
/// Missing palettes produce a warning and leave the existing colors intact
/// rather than refusing the whole theme.
fn apply_palette_ref(
    pref: &palette::PaletteRef,
    owner: &str,
    line: Option<u32>,
    palettes: &palette::PaletteSet,
    values: &mut Values,
    origins: &mut BTreeMap<String, String>,
    warnings: &mut Vec<Problem>,
) {
    let lp = palettes.get(&pref.light);
    let dp = palettes.get(&pref.dark);
    if lp.is_none() {
        warnings.push(problem(owner, line, Some("palette".into()), format!("no palette named {}", pref.light)));
    }
    if dp.is_none() && pref.dark != pref.light {
        warnings.push(problem(owner, line, Some("palette".into()), format!("no palette named {}", pref.dark)));
    }
    let (Some(lp), Some(dp)) = (lp, dp) else { return };
    let origin = if pref.light == pref.dark {
        format!("palette:{}", pref.light)
    } else {
        format!("palette:{}/{}", pref.light, pref.dark)
    };
    for (k, c) in palette::combine(lp, dp) {
        values.insert(k.clone(), Value::Color(c));
        origins.insert(k, origin.clone());
    }
}

// ---------------------------------------------------------------------------
// Contrast
// ---------------------------------------------------------------------------

/// Parses the RGB channels of `#RRGGBB` or `#RRGGBBAA` without panicking on
/// short, non-ASCII, or malformed strings.
fn parse_rgb(hex: &str) -> Option<(u8, u8, u8)> {
    let b = hex.as_bytes();
    if b.first() != Some(&b'#') || (b.len() != 7 && b.len() != 9) {
        return None;
    }
    let hex_byte = |i: usize| {
        let s = std::str::from_utf8(&b[i..i + 2]).ok()?;
        u8::from_str_radix(s, 16).ok()
    };
    Some((hex_byte(1)?, hex_byte(3)?, hex_byte(5)?))
}

/// Whether `#RRGGBB` or `#RRGGBBAA` is fully opaque (no alpha channel, or
/// alpha channel equal to `FF`). Returns `false` for `system.*` specs and
/// malformed strings so mixed system/hex pairs skip contrast checks on the
/// system side.
fn is_opaque(hex: &str) -> bool {
    let b = hex.as_bytes();
    b.first() == Some(&b'#') && (b.len() == 7 || (b.len() == 9 && b[7..9].eq_ignore_ascii_case(b"ff")))
}

/// Relative luminance of `#RRGGBB…` (WCAG 2), alpha ignored.
fn luminance(hex: &str) -> Option<f64> {
    let (r, g, b) = parse_rgb(hex)?;
    let channel = |byte: u8| {
        let v = byte as f64 / 255.0;
        if v <= 0.039_28 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    Some(0.2126 * channel(r) + 0.7152 * channel(g) + 0.0722 * channel(b))
}

/// Contrast ratio of two colors (WCAG 2), from 1 to 21. Returns `1.0` if
/// either string is not a valid `#RRGGBB` / `#RRGGBBAA` hex color.
pub fn contrast(a: &str, b: &str) -> f64 {
    let (Some(x), Some(y)) = (luminance(a), luminance(b)) else {
        return 1.0;
    };
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

/// A warning for each text color below [`catalog::MIN_CONTRAST`] on its
/// background, in each appearance (section 6.5). A color of the system is
/// not checked (macOS answers for it), nor a color with transparency, whose
/// contrast depends on what is behind it.
pub fn contrast_warnings(name: &str, values: &Values) -> Vec<Problem> {
    contrast_pairs(values)
        .into_iter()
        .map(|c| {
            problem(
                name,
                None,
                Some(c.key.clone()),
                format!(
                    "contrast {:.1}:1 on {} in the {} appearance, below {}:1 (WCAG AA)",
                    (c.ratio * 10.0).floor() / 10.0,
                    c.other_key,
                    c.appearance,
                    catalog::MIN_CONTRAST
                ),
            )
        })
        .collect()
}

/// The pairs of colors below [`catalog::MIN_CONTRAST`], each with its two
/// keys, its appearance and its ratio: the editor marks both lines
/// (`themes.md`, section 12.6). Same rules as [`contrast_warnings`].
pub fn contrast_pairs(values: &Values) -> Vec<nm_api::ThemeContrast> {
    let mut out = Vec::new();
    let pair = |k: &str| match values.get(&format!("colors.{k}")) {
        Some(Value::Color(Color::Pair { light, dark })) => Some((light.as_str(), dark.as_str())),
        _ => None,
    };
    for (fg, bg) in catalog::CONTRAST_PAIRS {
        // The same color as `text`: already said for it.
        if *fg == "reading_text" && pair(fg) == pair("text") {
            continue;
        }
        let (Some(f), Some(b)) = (pair(fg), pair(bg)) else { continue };
        for (appearance, f, b) in [("light", f.0, b.0), ("dark", f.1, b.1)] {
            if !is_opaque(f) || !is_opaque(b) {
                continue;
            }
            let ratio = contrast(f, b);
            if ratio < catalog::MIN_CONTRAST {
                out.push(nm_api::ThemeContrast {
                    key: format!("colors.{fg}"),
                    other_key: format!("colors.{bg}"),
                    appearance: appearance.into(),
                    ratio,
                });
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------
// The view sent to the app
// ---------------------------------------------------------------------------

fn text(values: &Values, key: &str) -> String {
    match values.get(key) {
        Some(Value::Text(s)) => s.clone(),
        other => panic!("theme key {key}: expected a text, found {other:?}"),
    }
}

fn boolean(values: &Values, key: &str) -> bool {
    match values.get(key) {
        Some(Value::Bool(b)) => *b,
        other => panic!("theme key {key}: expected a boolean, found {other:?}"),
    }
}

fn int(values: &Values, key: &str) -> i64 {
    match values.get(key) {
        Some(Value::Int(i)) => *i,
        other => panic!("theme key {key}: expected an integer, found {other:?}"),
    }
}

fn float(values: &Values, key: &str) -> f64 {
    match values.get(key) {
        Some(Value::Float(f)) => *f,
        other => panic!("theme key {key}: expected a number, found {other:?}"),
    }
}

/// What [`view`] adds to a resolved theme: where its file is and what it
/// is called, which the theme set knows and [`resolve`] does not.
#[derive(Debug, Clone, Default)]
pub struct ViewExtras {
    pub display_name: String,
    pub file: Option<String>,
    pub parent: Option<String>,
    pub notices: Vec<String>,
}

impl ViewExtras {
    /// The extras of a built-in theme.
    pub fn builtin(name: &str) -> ViewExtras {
        ViewExtras { display_name: catalog::builtin_display_name(name).unwrap_or(name).to_string(), ..ViewExtras::default() }
    }
}

/// The view of a resolved theme (`theme_get`). The keys are those of the
/// catalog, all present in a resolved theme: a missing one is a bug of the
/// core, hence the panics of the accessors above.
pub fn view(resolved: &Resolved, dir: &Path, error: Option<&Problem>, warnings: &[Problem], extras: ViewExtras) -> nm_api::ThemeView {
    let v = &resolved.values;
    let blocks = match v.get("window.blocks") {
        Some(Value::Blocks(b)) => b.clone(),
        other => panic!("theme key window.blocks: expected blocks, found {other:?}"),
    };
    let colors = KEYS
        .iter()
        .filter(|k| k.table == "colors")
        .map(|k| {
            let c = match v.get(&k.dotted()) {
                Some(Value::Color(Color::Pair { light, dark })) => nm_api::ThemeColor::Pair { light: light.clone(), dark: dark.clone() },
                Some(Value::Color(Color::System(s))) => nm_api::ThemeColor::System { system: s.clone() },
                other => panic!("theme key {}: expected a color, found {other:?}", k.dotted()),
            };
            (k.name.to_string(), c)
        })
        .collect();
    nm_api::ThemeView {
        name: resolved.name.clone(),
        display_name: extras.display_name,
        file: extras.file,
        parent: extras.parent,
        chain: resolved.chain.clone(),
        path: dir.display().to_string(),
        window: nm_api::ThemeWindow {
            bar_type: text(v, "window.bar_type"),
            title_bar: text(v, "window.title_bar"),
            key_hints: boolean(v, "window.key_hints"),
            block_labels: boolean(v, "window.block_labels"),
            bar_height: int(v, "window.bar_height") as u32,
            bar_size: text(v, "window.bar_size"),
            block_style: text(v, "window.block_style"),
            bar_line: boolean(v, "window.bar_line"),
            blocks,
            default_columns: int(v, "window.default_columns") as u8,
            list_layout: text(v, "window.list_layout"),
        },
        fonts: nm_api::ThemeFonts {
            interface: text(v, "fonts.interface"),
            reading: text(v, "fonts.reading"),
            reading_scale: float(v, "fonts.reading_scale"),
            reading_line_spacing: int(v, "fonts.reading_line_spacing") as u32,
            title_scale: float(v, "fonts.title_scale"),
        },
        layout: nm_api::ThemeLayout {
            row_height: int(v, "layout.row_height") as u32,
            row_radius: int(v, "layout.row_radius") as u32,
            row_inset: int(v, "layout.row_inset") as u32,
            zebra: boolean(v, "layout.zebra"),
            menu_row_height: int(v, "layout.menu_row_height") as u32,
            popup_radius: int(v, "layout.popup_radius") as u32,
            popup_shadow: boolean(v, "layout.popup_shadow"),
            popup_padding: int(v, "layout.popup_padding") as u32,
            menu_keys: text(v, "layout.menu_keys"),
            message_cards: boolean(v, "layout.message_cards"),
            avatars: boolean(v, "layout.avatars"),
            attachments: text(v, "layout.attachments"),
            reader_max_width: int(v, "layout.reader_max_width") as u32,
            reader_title_padding: int(v, "layout.reader_title_padding") as u32,
            scrollers: text(v, "layout.scrollers"),
            separators: text(v, "layout.separators"),
            account_colors: text(v, "layout.account_colors"),
            account_color_style: text(v, "layout.account_color_style"),
            show_account_name: boolean(v, "layout.show_account_name"),
            folder_icons: boolean(v, "layout.folder_icons"),
        },
        motion: nm_api::ThemeMotion {
            sidebar_ms: int(v, "motion.sidebar_ms") as u32,
            popup_ms: int(v, "motion.popup_ms") as u32,
        },
        colors,
        reader: nm_api::ThemeReader {
            body_format: text(v, "reader.body_format"),
            images: text(v, "reader.images"),
            html_min_font_size: int(v, "reader.html_min_font_size") as u32,
            transparent_background: text(v, "reader.transparent_background"),
            title_actions: match v.get("reader.title_actions") {
                Some(Value::Names(n)) => n.clone(),
                other => panic!("theme key reader.title_actions: expected names, found {other:?}"),
            },
            title_button_size: text(v, "reader.title_button_size"),
            title_button_visibility: text(v, "reader.title_button_visibility"),
            title_text: text(v, "reader.title_text"),
        },
        error: error.map(crate::problem_view),
        warnings: warnings.iter().map(crate::problem_view).collect(),
        origins: resolved.origins.clone(),
        contrast: contrast_pairs(&resolved.values),
        notices: extras.notices,
        palette: resolved.palette.as_ref().map(palette::PaletteRef::to_api),
        palette_origin: resolved.palette_origin.clone(),
    }
}

/// The four built-in themes resolved, as the app embeds them (a JSON
/// object by name): its fallback until the core answers, and the themes of
/// `FakeCore` in the tests (`themes.md`, section 7).
pub fn builtins_json() -> String {
    let dir = Path::new("~/.config/nicemailer/themes");
    let themes: BTreeMap<&str, nm_api::ThemeView> = BUILTINS
        .iter()
        .map(|name| {
            let resolved = resolve(name, &BTreeMap::new()).expect("a built-in theme resolves");
            let warnings = contrast_warnings(name, &resolved.values);
            (*name, view(&resolved, dir, None, &warnings, ViewExtras::builtin(name)))
        })
        .collect();
    serde_json::to_string_pretty(&themes).expect("JSON") + "\n"
}

// ---------------------------------------------------------------------------
// Writing a theme file
// ---------------------------------------------------------------------------

/// `value` as TOML.
fn toml_value(value: &Value) -> String {
    let quoted = |s: &str| format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""));
    match value {
        Value::Text(s) => quoted(s),
        Value::Bool(b) => b.to_string(),
        Value::Int(i) => i.to_string(),
        // `1.0` rather than `1`: the file then says it is a number with
        // decimals, as the comment of the key does.
        Value::Float(f) if f.fract() == 0.0 => format!("{f:.1}"),
        Value::Float(f) => f.to_string(),
        Value::Color(Color::System(s)) => quoted(&format!("system.{s}")),
        Value::Color(Color::Pair { light, dark }) if light == dark => quoted(light),
        Value::Color(Color::Pair { light, dark }) => format!("{{ light = {}, dark = {} }}", quoted(light), quoted(dark)),
        Value::Blocks(b) => format!("[{}]", b.iter().map(|s| quoted(s)).collect::<Vec<_>>().join(", ")),
        Value::Names(n) => format!("[{}]", n.iter().map(|s| quoted(s)).collect::<Vec<_>>().join(", ")),
    }
}

/// A theme file with every key of `values` commented out, each after the
/// line that says its role: removing the `# ` in front of a value changes
/// it (`themes.md`, section 3). `extends`, when given, is written
/// uncommented: it is what makes the file a theme of its own.
fn commented_file(header: &str, extends: Option<&str>, values: &Values) -> String {
    let mut out = String::new();
    for line in header.lines() {
        out.push_str(format!("# {line}").trim_end());
        out.push('\n');
    }
    out.push_str(&format!("version = {FORMAT_VERSION}\n"));
    if let Some(parent) = extends {
        out.push_str(&format!("extends = \"{parent}\"\n"));
    }
    for table in catalog::TABLES {
        out.push_str(&format!("\n[{table}]\n"));
        for key in KEYS.iter().filter(|k| k.table == *table) {
            out.push_str(&format!("# {}\n", key.role));
            out.push_str(&format!("# {} = {}\n", key.name, toml_value(&values[&key.dotted()])));
        }
    }
    out
}

/// What `nicemailer theme defaults <name>` prints for the built-in theme
/// `name`, and what `theme_export` gives for it: every key commented out at
/// its value, to read what the theme sets. A built-in theme is not
/// modified by a file any more (`themes.md`, section 4): to change it,
/// create a theme from it.
pub fn template(name: &str) -> Option<String> {
    let values = builtin(name)?;
    let header = format!(
        "NiceMailer, the built-in theme \"{name}\" (docs/themes.md).\n\
         \n\
         Every key of the theme is listed below, commented out, at its value.\n\
         A built-in theme cannot be changed: to make one of your own, run\n\
         `nicemailer theme new \"My theme\" --extends {name}`, or use\n\
         Settings > Appearance.\n\
         \n\
         A color is \"#RRGGBB\", \"#RRGGBBAA\", {{ light = \"#…\", dark = \"#…\" }}\n\
         for the two appearances of macOS, or a color of the system,\n\
         \"system.accent\". Lengths are in points for a 12 pt text: they\n\
         grow with ui.text_size of config.toml."
    );
    Some(commented_file(&header, None, values))
}

/// The file of a new theme `name`, shown as `display_name`, that extends
/// `parent`, whose resolved values are `values` (`theme_create`): `extends`
/// and `name`, then every key commented out at the parent's value.
pub fn new_theme_file(name: &str, display_name: &str, parent: &str, values: &Values) -> String {
    let header = format!(
        "NiceMailer, the theme \"{display_name}\" (docs/themes.md), which extends \"{parent}\".\n\
         \n\
         Every key is listed below, commented out, at the value of {parent}:\n\
         a key left commented follows {parent}, even when it changes. Remove\n\
         the \"# \" in front of a key to give it a value of this theme. Choose\n\
         the theme with `theme = \"{name}\"` in the [ui] table of config.toml."
    );
    let text = commented_file(&header, Some(parent), values);
    // `name` right after `extends`: [`edit::set_top`] writes it as the
    // editor does, quoted the TOML way.
    edit::set_top(&text, "name", display_name).expect("a file of the core takes its name")
}

// ---------------------------------------------------------------------------
// The directory
// ---------------------------------------------------------------------------

/// What the core knows of one file of the directory.
#[derive(Debug, Clone, Default)]
struct FileState {
    /// The text last read, to skip a reload that changes nothing (one save
    /// gives several file system events, and the core's own writes are
    /// read back once).
    text: Option<String>,
    /// The last valid version; kept while the file on disk is refused.
    layer: Option<Layer>,
    /// Why the file on disk is refused.
    error: Option<Problem>,
    /// Why its displayed name is refused: taken by a built-in theme or by
    /// a file that comes first by name (section 3). Worked out again at
    /// each reading, as it depends on the other files.
    name_error: Option<Problem>,
    /// Why the theme cannot be resolved (a parent missing, a cycle), with
    /// the last valid versions of the files.
    chain_error: Option<Problem>,
}

impl FileState {
    /// Why the file is refused, by itself or for its name.
    fn refusal(&self) -> Option<&Problem> {
        self.error.as_ref().or(self.name_error.as_ref())
    }
}

/// The theme in effect, as the app sees it.
#[derive(Debug, Clone, PartialEq)]
struct Applied {
    resolved: Resolved,
    error: Option<Problem>,
    warnings: Vec<Problem>,
}

/// The directory of the themes, followed while the core runs
/// (`themes.md`, section 3).
pub struct ThemeSet {
    dir: PathBuf,
    files: BTreeMap<String, FileState>,
    /// Files that cannot be themes: a name that cannot name one, or that of
    /// a built-in theme. Ignored, with a warning.
    ignored: Vec<Problem>,
    /// `ui.theme` of `config.toml`.
    selected: String,
    /// Optional `ui.palette` override from `config.toml` (used when choosing a
    /// palette from the Show menu while a built-in theme is active).
    ui_palette: Option<palette::PaletteRef>,
    /// Built-in and user color palettes (`palettes/` next to `themes/`).
    palettes: palette::PaletteSet,
    applied: Applied,
    /// What to say once, in `theme_get`: the files of built-in themes
    /// turned into themes of the user at start (section 12.11).
    notices: Vec<String>,
}

impl ThemeSet {
    /// The set of `dir`, before any reading: the default theme, built in.
    pub fn new(dir: PathBuf, selected: &str) -> ThemeSet {
        let palettes_dir = dir.with_file_name(palette::PALETTES_DIR);
        let palettes = palette::PaletteSet::new(palettes_dir);
        let resolved = resolve_with_palettes(DEFAULT_THEME, &BTreeMap::new(), &palettes).expect("the default theme resolves");
        ThemeSet {
            dir,
            files: BTreeMap::new(),
            ignored: Vec::new(),
            selected: selected.to_string(),
            ui_palette: None,
            palettes,
            applied: Applied { resolved, error: None, warnings: Vec::new() },
            notices: Vec::new(),
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn palettes(&self) -> &palette::PaletteSet {
        &self.palettes
    }

    pub fn palettes_dir(&self) -> &Path {
        self.palettes.dir()
    }

    pub fn ui_palette(&self) -> Option<&palette::PaletteRef> {
        self.ui_palette.as_ref()
    }

    pub fn selected(&self) -> &str {
        &self.selected
    }

    /// Adds what `theme_get` says once (section 12.11).
    pub fn add_notices(&mut self, notices: impl IntoIterator<Item = String>) {
        self.notices.extend(notices);
    }

    /// The theme in effect, as `theme_get` gives it.
    pub fn view(&self) -> nm_api::ThemeView {
        let name = &self.applied.resolved.name;
        let mut extras = self.extras(name);
        extras.notices = self.notices.clone();
        view(&self.applied.resolved, &self.dir, self.applied.error.as_ref(), &self.applied.warnings, extras)
    }

    /// The theme `name`, as `theme_get {name}` gives it: the last valid
    /// version of its files, the error of the first one refused, and its
    /// warnings. The editor reads any theme this way, the one in effect or
    /// not (`themes.md`, section 12.2).
    pub fn view_of(&self, name: &str) -> Result<nm_api::ThemeView, Problem> {
        if name == self.applied.resolved.name {
            return Ok(self.view());
        }
        let resolved = self.resolve(name)?;
        // As for the theme in effect (`apply`): a file refused, or whose
        // chain broke while its last valid version stands.
        let error = resolved
            .chain
            .iter()
            .find_map(|n| self.files.get(n).and_then(|f| f.refusal().or(f.chain_error.as_ref()).cloned()));
        let mut warnings = resolved.warnings.clone();
        warnings.extend(contrast_warnings(name, &resolved.values));
        Ok(view(&resolved, &self.dir, error.as_ref(), &warnings, self.extras(name)))
    }

    /// Displayed name, file and parent of `name`.
    fn extras(&self, name: &str) -> ViewExtras {
        if is_builtin(name) {
            return ViewExtras::builtin(name);
        }
        ViewExtras {
            display_name: self.display_name(name),
            file: self.files.contains_key(name).then(|| self.path_of(name).display().to_string()),
            parent: self.parent(name),
            notices: Vec::new(),
        }
    }

    /// Path of the file of the theme `name`.
    pub fn path_of(&self, name: &str) -> PathBuf {
        self.dir.join(format!("{name}.toml"))
    }

    /// The displayed name of `name`: `name` of its file, that of a built-in
    /// theme, or else the name of its file (section 12.3).
    pub fn display_name(&self, name: &str) -> String {
        if let Some(shown) = catalog::builtin_display_name(name) {
            return shown.to_string();
        }
        self.files
            .get(name)
            .and_then(|f| f.layer.as_ref())
            .and_then(|l| l.display_name.as_ref())
            .map(|(n, _)| n.clone())
            .unwrap_or_else(|| name.to_string())
    }

    /// What `name` extends, from the last valid version of its file;
    /// `None` for a built-in theme or a file never valid.
    pub fn parent(&self, name: &str) -> Option<String> {
        let layer = self.files.get(name)?.layer.as_ref()?;
        Some(layer.extends.as_ref().map(|(p, _)| p.clone()).unwrap_or_else(|| DEFAULT_THEME.to_string()))
    }

    /// The themes of the user whose file extends `name` directly.
    pub fn children(&self, name: &str) -> Vec<String> {
        self.files.keys().filter(|n| self.parent(n).as_deref() == Some(name)).cloned().collect()
    }

    /// The theme in effect: name, chain and values.
    pub fn applied(&self) -> &Resolved {
        &self.applied.resolved
    }

    /// Why a file of the chain of the theme in effect is refused.
    pub fn error(&self) -> Option<&Problem> {
        self.applied.error.as_ref()
    }

    pub fn warnings(&self) -> &[Problem] {
        &self.applied.warnings
    }

    /// The last valid version of each file.
    fn layers(&self) -> BTreeMap<String, Layer> {
        self.files.iter().filter_map(|(n, f)| f.layer.clone().map(|l| (n.clone(), l))).collect()
    }

    /// Resolves the theme `name` with the last valid version of each file:
    /// what `nicemailer theme show` prints.
    pub fn resolve(&self, name: &str) -> Result<Resolved, Problem> {
        resolve_with_palettes(name, &self.layers(), &self.palettes)
    }

    /// Checks `text` as the file of the theme `name`, with the other files
    /// of the directory as they are (`nicemailer theme check`): the theme
    /// it gives and every warning, contrast included, or the problem that
    /// refuses it. A displayed name that another theme has is refused too.
    pub fn check(&self, name: &str, text: &str) -> Result<(Resolved, Vec<Problem>), Problem> {
        if is_builtin(name) {
            return Err(problem(name, None, None, reserved_message(name)));
        }
        let layer = parse(name, text)?;
        if let Some((shown, line)) = &layer.display_name
            && let Some(other) = self.name_owner(shown, Some(name))
        {
            return Err(problem(name, *line, Some("name".into()), format!("the theme {other} is already named {shown:?}")));
        }
        let mut layers = self.layers();
        layers.insert(name.to_string(), layer);
        let resolved = resolve_with_palettes(name, &layers, &self.palettes)?;
        let mut warnings = resolved.warnings.clone();
        warnings.extend(contrast_warnings(name, &resolved.values));
        Ok((resolved, warnings))
    }

    /// The theme, other than `except`, whose displayed name is `shown`,
    /// case and accents aside (section 12.3).
    pub fn name_owner(&self, shown: &str, except: Option<&str>) -> Option<String> {
        let wanted = edit::fold(shown);
        BUILTINS
            .iter()
            .map(|b| b.to_string())
            .chain(self.files.keys().cloned())
            .filter(|n| Some(n.as_str()) != except)
            .find(|n| edit::fold(&self.display_name(n)) == wanted)
    }

    /// Whether a theme named `name` exists: built in, or a file of the
    /// directory (valid or not).
    pub fn exists(&self, name: &str) -> bool {
        is_builtin(name) || self.files.contains_key(name)
    }

    /// Whether the file of `name` is refused as it is on disk.
    pub fn file_error(&self, name: &str) -> Option<&Problem> {
        self.files.get(name).and_then(|f| f.error.as_ref())
    }

    /// The text of the file of `name` as last read.
    pub fn file_text(&self, name: &str) -> Option<&str> {
        self.files.get(name).and_then(|f| f.text.as_deref())
    }

    /// The themes that can be chosen (`theme_list`).
    pub fn list(&self) -> nm_api::ThemeListView {
        let mut themes = Vec::new();
        for name in BUILTINS {
            themes.push(nm_api::ThemeEntry {
                name: name.to_string(),
                display_name: self.display_name(name),
                origin: "builtin".into(),
                file: None,
                parent: None,
                error: None,
            });
        }
        for (name, file) in &self.files {
            let error = file
                .refusal()
                .or(file.chain_error.as_ref())
                .cloned()
                .or_else(|| file.layer.is_none().then(|| problem(name, None, None, "the file is refused")));
            themes.push(nm_api::ThemeEntry {
                name: name.clone(),
                display_name: self.display_name(name),
                origin: "user".into(),
                file: Some(self.path_of(name).display().to_string()),
                parent: self.parent(name),
                error: error.as_ref().map(crate::problem_view),
            });
        }
        nm_api::ThemeListView { path: self.dir.display().to_string(), selected: self.selected.clone(), themes }
    }

    /// Reads the directory again. Returns the events to emit:
    /// `ConfigError` for each file newly refused or whose chain broke,
    /// `ThemesChanged` for the themes whose file changed, appeared or went,
    /// with those that extend them, and `ThemeChanged` when the theme in
    /// effect changed. At start (`startup`), the first reading is no
    /// change: only the refusals are returned.
    pub fn reload(&mut self, startup: bool) -> Vec<nm_api::Event> {
        let mut events = Vec::new();
        if startup {
            let (_, palette_errors) = self.palettes.reload(true);
            for p in &palette_errors {
                events.push(error_event(p));
            }
        }
        let mut seen = BTreeSet::new();
        let mut touched: BTreeSet<String> = BTreeSet::new();
        let ignored_before = std::mem::take(&mut self.ignored);
        let mut staged: BTreeMap<String, Layer> = BTreeMap::new();
        for (name, path) in self.list_files() {
            let label = file_label(&name);
            if !catalog::valid_name(&name) {
                self.ignored.push(Problem {
                    file: format!("{THEMES_DIR}/{name}.toml"),
                    line: None,
                    key: None,
                    message: "ignored: a theme file is named by lowercase letters, digits and hyphens".into(),
                });
                continue;
            }
            if is_builtin(&name) {
                // A built-in theme is not modified by a file any more
                // (section 4): such a file is migrated at start (section
                // 12.11), and refused when it comes while the core runs.
                let p = problem(&name, None, None, reserved_message(&name));
                if !ignored_before.contains(&p) {
                    events.push(error_event(&p));
                }
                self.ignored.push(p);
                continue;
            }
            seen.insert(name.clone());
            let state = self.files.entry(name.clone()).or_default();
            let text = match read_file(&path, &label) {
                Ok(t) => t,
                Err(p) => {
                    state.text = None;
                    if state.error.as_ref() != Some(&p) {
                        events.push(error_event(&p));
                        touched.insert(name.clone());
                    }
                    state.error = Some(p);
                    continue;
                }
            };
            if state.text.as_ref() == Some(&text) {
                continue;
            }
            state.text = Some(text.clone());
            touched.insert(name.clone());
            match parse(&name, &text) {
                Ok(layer) => {
                    staged.insert(name, layer);
                    state.error = None;
                }
                Err(p) => {
                    if state.error.as_ref() != Some(&p) {
                        events.push(error_event(&p));
                    }
                    state.error = Some(p);
                }
            }
        }
        // A file deleted: its theme is gone.
        touched.extend(self.files.keys().filter(|n| !seen.contains(*n)).cloned());
        self.files.retain(|name, _| seen.contains(name));

        // Validate inheritance chains against the candidate set BEFORE
        // overwriting `state.layer`, so a broken `extends` (missing parent or
        // cycle) does not corrupt dependent themes that rely on this file's
        // last valid version.
        let mut candidate_layers = self.layers();
        for (name, layer) in &staged {
            candidate_layers.insert(name.clone(), layer.clone());
        }
        let mut rejected_staged = BTreeSet::new();
        for (name, layer) in staged {
            match resolve_with_palettes(&name, &candidate_layers, &self.palettes) {
                Ok(_) => {
                    if let Some(state) = self.files.get_mut(&name) {
                        state.layer = Some(layer);
                    }
                }
                Err(p) => {
                    rejected_staged.insert(name.clone());
                    if let Some(state) = self.files.get_mut(&name) {
                        if state.chain_error.as_ref() != Some(&p) {
                            events.push(error_event(&p));
                        }
                        state.chain_error = Some(p);
                    }
                }
            }
        }

        // The displayed names, once the layers are those kept: a name read
        // from a file whose chain broke is not taken.
        self.check_names(&mut events, &mut touched);

        // The chains, with the last valid versions: a parent deleted or a
        // cycle makes a theme unusable, which `theme_list` says.
        let layers = self.layers();
        for (name, state) in self.files.iter_mut() {
            if rejected_staged.contains(name) {
                continue;
            }
            let chain_error = if state.layer.is_some() { resolve_with_palettes(name, &layers, &self.palettes).err() } else { None };
            if chain_error != state.chain_error {
                touched.insert(name.clone());
            }
            if let Some(p) = &chain_error
                && state.chain_error.as_ref() != Some(p)
            {
                events.push(error_event(p));
            }
            state.chain_error = chain_error;
        }

        if !startup && !touched.is_empty() {
            // Those that extend a theme touched see it change too.
            let names: BTreeSet<String> = self
                .files
                .keys()
                .filter(|n| self.resolve(n).is_ok_and(|r| r.chain.iter().any(|c| touched.contains(c))))
                .cloned()
                .chain(touched.iter().cloned())
                .collect();
            events.push(nm_api::Event::ThemesChanged { names: names.into_iter().collect() });
        }
        if self.apply() && !startup {
            events.push(nm_api::Event::ThemeChanged {});
        }
        events
    }

    /// Refuses a displayed name already taken: by a built-in theme, or by
    /// a file that comes first by name, case and accents aside (section 3).
    fn check_names(&mut self, events: &mut Vec<nm_api::Event>, touched: &mut BTreeSet<String>) {
        let mut owners: BTreeMap<String, String> =
            BUILTINS.iter().map(|b| (edit::fold(catalog::builtin_display_name(b).unwrap_or(b)), b.to_string())).collect();
        let names: Vec<String> = self.files.keys().cloned().collect();
        for name in names {
            let shown = self.display_name(&name);
            let line = self.files[&name].layer.as_ref().and_then(|l| l.display_name.as_ref()).and_then(|(_, l)| *l);
            let error = match owners.get(&edit::fold(&shown)) {
                Some(other) => Some(problem(&name, line, Some("name".into()), format!("the theme {other} is already named {shown:?}"))),
                None => {
                    owners.insert(edit::fold(&shown), name.clone());
                    None
                }
            };
            let state = self.files.get_mut(&name).expect("a file listed");
            if error != state.name_error {
                touched.insert(name.clone());
                if let Some(p) = &error {
                    events.push(error_event(p));
                }
            }
            state.name_error = error;
        }
    }

    /// Reloads user palettes from `palettes/` on disk. Emits `ConfigError` for
    /// newly refused palette files, `PalettesChanged` when the list changed,
    /// and `ThemeChanged` when the active theme's resolved colors changed.
    pub fn reload_palettes(&mut self, startup: bool) -> Vec<nm_api::Event> {
        let (changed, errors) = self.palettes.reload(startup);
        let mut events: Vec<nm_api::Event> = errors.iter().map(error_event).collect();
        if changed && !startup {
            events.push(nm_api::Event::PalettesChanged {});
        }
        if self.apply() && !startup {
            events.push(nm_api::Event::ThemeChanged {});
        }
        events
    }

    /// Updates `ui.palette` (from `config.toml`), re-applying the active theme
    /// and emitting `ThemeChanged` if its resolved colors changed.
    pub fn set_ui_palette(&mut self, palette: Option<palette::PaletteRef>) -> Vec<nm_api::Event> {
        if self.ui_palette == palette {
            return Vec::new();
        }
        self.ui_palette = palette;
        if self.apply() { vec![nm_api::Event::ThemeChanged {}] } else { Vec::new() }
    }

    /// Changes the theme chosen (`ui.theme` of a new `config.toml`).
    /// Returns `ThemeChanged` when the theme in effect changed.
    pub fn set_selected(&mut self, name: &str) -> Vec<nm_api::Event> {
        if name == self.selected {
            return Vec::new();
        }
        self.selected = name.to_string();
        if self.apply() { vec![nm_api::Event::ThemeChanged {}] } else { Vec::new() }
    }

    /// Works out the theme in effect from `selected`, `ui_palette` and the
    /// files; returns whether it changed.
    fn apply(&mut self) -> bool {
        let layers = self.layers();
        let name = self.selected.clone();
        let mut warnings = Vec::new();
        let (mut resolved, error) = match resolve_with_palettes(&name, &layers, &self.palettes) {
            Ok(r) => {
                // The first refusal of a file of the chain: the theme is
                // made of its last valid version, and the app says why.
                let error = r
                    .chain
                    .iter()
                    .find_map(|n| self.files.get(n).and_then(|f| f.refusal().or(f.chain_error.as_ref()).cloned()));
                (r, error)
            }
            Err(p) => {
                // The theme cannot be resolved. If its file still exists on
                // disk (e.g. a broken parent or invalid edit) and it was the
                // active theme, keep its last applied version with the error.
                // If the active user theme's file was deleted from disk
                // (`known` is `None`), fall back cleanly to `DEFAULT_THEME`.
                let known = self
                    .files
                    .get(&name)
                    .map(|f| f.refusal().or(f.chain_error.as_ref()).cloned().unwrap_or_else(|| p.clone()));
                if self.applied.resolved.name == name && known.is_some() {
                    (self.applied.resolved.clone(), known)
                } else {
                    let message = match &known {
                        Some(_) => format!("the theme {name} cannot be used: {DEFAULT_THEME} is applied"),
                        None => format!("no theme named {name}: {DEFAULT_THEME} is applied"),
                    };
                    warnings.push(Problem { file: config::CONFIG_FILE.into(), line: None, key: Some("ui.theme".into()), message });
                    let fallback = resolve_with_palettes(DEFAULT_THEME, &layers, &self.palettes)
                        .unwrap_or_else(|_| resolve(DEFAULT_THEME, &BTreeMap::new()).expect("the default theme resolves"));
                    (fallback, known)
                }
            }
        };
        // Optional `ui.palette` override from `config.toml` (used when picking
        // a palette from the Show menu on a built-in read-only theme).
        if let Some(ref ui_p) = self.ui_palette {
            let lp = self.palettes.get(&ui_p.light);
            let dp = self.palettes.get(&ui_p.dark);
            if lp.is_none() {
                warnings.push(Problem {
                    file: config::CONFIG_FILE.into(),
                    line: None,
                    key: Some("ui.palette".into()),
                    message: format!("no palette named {}", ui_p.light),
                });
            }
            if dp.is_none() && ui_p.dark != ui_p.light {
                warnings.push(Problem {
                    file: config::CONFIG_FILE.into(),
                    line: None,
                    key: Some("ui.palette".into()),
                    message: format!("no palette named {}", ui_p.dark),
                });
            }
            if let (Some(lp), Some(dp)) = (lp, dp) {
                let origin = if ui_p.light == ui_p.dark {
                    format!("palette:{}", ui_p.light)
                } else {
                    format!("palette:{}/{}", ui_p.light, ui_p.dark)
                };
                for (k, c) in palette::combine(lp, dp) {
                    resolved.values.insert(k.clone(), Value::Color(c));
                    resolved.origins.insert(k, origin.clone());
                }
                resolved.palette = Some(ui_p.clone());
                resolved.palette_origin = Some("config".into());
            }
        }
        warnings.extend(resolved.warnings.iter().cloned());
        warnings.extend(contrast_warnings(&resolved.name, &resolved.values));
        warnings.extend(self.ignored.iter().cloned());
        let applied = Applied { resolved, error, warnings };
        let changed = applied != self.applied;
        self.applied = applied;
        changed
    }

    /// The `.toml` files of the directory, by the name of their theme. A
    /// missing directory has none: the built-in themes alone.
    fn list_files(&self) -> Vec<(String, PathBuf)> {
        let Ok(entries) = std::fs::read_dir(&self.dir) else { return Vec::new() };
        let mut out: Vec<(String, PathBuf)> = entries
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "toml"))
            .filter_map(|p| Some((p.file_stem()?.to_str()?.to_string(), p)))
            .collect();
        out.sort();
        out
    }
}

/// Reads a theme file, at most [`MAX_FILE_BYTES`].
///
/// Checks `is_file()` before and after opening (refusing directories, FIFOs,
/// sockets and devices so `File::open` cannot hang under the themes mutex) and
/// bounds the read with `Read::take(MAX_FILE_BYTES + 1)` so a file growing
/// concurrently cannot bypass the limit.
fn read_file(path: &Path, label: &str) -> Result<String, Problem> {
    use std::io::Read as _;
    let refuse = |message: String| Problem { file: label.to_string(), line: None, key: None, message };
    let too_big = || refuse(format!("the file is bigger than {} KB: a theme holds a few", MAX_FILE_BYTES / 1024));
    let meta = std::fs::metadata(path).map_err(|e| refuse(format!("cannot read {}: {e}", path.display())))?;
    if !meta.is_file() {
        return Err(refuse("not a regular file".into()));
    }
    if meta.len() > MAX_FILE_BYTES {
        return Err(too_big());
    }
    let file = std::fs::File::open(path).map_err(|e| refuse(format!("cannot read {}: {e}", path.display())))?;
    let fmeta = file.metadata().map_err(|e| refuse(format!("cannot read {}: {e}", path.display())))?;
    if !fmeta.is_file() {
        return Err(refuse("not a regular file".into()));
    }
    if fmeta.len() > MAX_FILE_BYTES {
        return Err(too_big());
    }
    let mut bytes = Vec::with_capacity((fmeta.len() as usize).min(MAX_FILE_BYTES as usize + 1));
    file.take(MAX_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| refuse(format!("cannot read {}: {e}", path.display())))?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(too_big());
    }
    String::from_utf8(bytes).map_err(|_| refuse("the file is not valid UTF-8".into()))
}

/// Why a file named like a built-in theme is refused (section 3).
fn reserved_message(name: &str) -> String {
    format!("{name} is the name of a built-in theme, which a file no longer modifies: rename the file, and give it extends = \"{name}\"")
}

fn error_event(p: &Problem) -> nm_api::Event {
    nm_api::Event::ConfigError { file: p.file.clone(), line: p.line, key: p.key.clone(), message: p.message.clone() }
}
