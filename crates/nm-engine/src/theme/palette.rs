//! Reusable color palettes: `palettes/<name>.toml`, next to `themes/` and
//! `config.toml` (`docs/themes.md`, "Color palettes").
//!
//! A palette defines the `[colors]` table independently from a theme's layout,
//! fonts and chrome. Themes reference palettes dynamically by name (`palette =
//! "catppuccin"` or `palette = { light = "github", dark = "dracula" }`), and
//! may still override individual keys in their own `[colors]` table without
//! altering the palette file.
//!
//! Built-in palettes are embedded in the binary (`palettes/*.toml`); users add
//! their own or shared palettes by dropping `.toml` files into `palettes/`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use toml_edit::{InlineTable, Item};

use crate::config::{self, Problem};

use super::catalog::{self, KEYS};
use super::{Color, FORMAT_VERSION, MAX_FILE_BYTES, Value, contrast_warnings, edit, read_color};

/// Directory of user color palettes, next to `config.toml` and `themes/`.
pub const PALETTES_DIR: &str = "palettes";

/// Built-in palette ids, in the curated order shown by `palette_list`.
pub const BUILTIN_PALETTES: &[&str] = &[
    "macos",
    "clean",
    "geek",
    "github",
    "catppuccin",
    "nord",
    "tokyo-night",
    "solarized",
    "gruvbox",
    "one",
    "rose-pine",
    "dracula",
    "sepia",
];

const BUILTIN_PALETTE_TEXTS: &[(&str, &str)] = &[
    ("macos", include_str!("palettes/macos.toml")),
    ("clean", include_str!("palettes/clean.toml")),
    ("geek", include_str!("palettes/geek.toml")),
    ("github", include_str!("palettes/github.toml")),
    ("catppuccin", include_str!("palettes/catppuccin.toml")),
    ("nord", include_str!("palettes/nord.toml")),
    ("tokyo-night", include_str!("palettes/tokyo-night.toml")),
    ("solarized", include_str!("palettes/solarized.toml")),
    ("gruvbox", include_str!("palettes/gruvbox.toml")),
    ("one", include_str!("palettes/one.toml")),
    ("rose-pine", include_str!("palettes/rose-pine.toml")),
    ("dracula", include_str!("palettes/dracula.toml")),
    ("sepia", include_str!("palettes/sepia.toml")),
];

/// Color keys required in every palette file. Secondary keys (`reading_text`,
/// `sidebar`, `list`, `bar`, `popup`, `selection_text`, `virtual_folder`, `marked`,
/// `marked_bar`, `separator`, `unread`, `flag`, `error`) fall back cleanly to
/// core keys when omitted in a hand-written user palette.
const CORE_COLOR_KEYS: &[&str] = &["background", "text", "muted", "accent", "accent_text", "selection"];

/// Six colors extracted for preview swatches in `palette_list`.
const PREVIEW_KEYS: &[&str] = &["background", "sidebar", "text", "accent", "selection", "unread"];

/// Path of the user `palettes/` directory, next to `config_path`.
pub fn dir(config_path: &Path) -> PathBuf {
    config_path.with_file_name(PALETTES_DIR)
}

/// How problems name a palette file: `palettes/mine.toml`.
pub fn file_label(name: &str) -> String {
    format!("{PALETTES_DIR}/{name}.toml")
}

/// Whether `name` is a built-in palette.
pub fn is_builtin(name: &str) -> bool {
    BUILTIN_PALETTES.contains(&name)
}

/// Dynamic reference from a theme (or `ui.palette`) to a light palette and a
/// dark palette. Written as `"name"` when both match, or `{ light = "a", dark = "b" }`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct PaletteRef {
    pub light: String,
    pub dark: String,
}

impl PaletteRef {
    pub fn same(name: impl Into<String>) -> Self {
        let s = name.into();
        Self { light: s.clone(), dark: s }
    }

    pub fn to_api(&self) -> nm_api::ThemePaletteRef {
        nm_api::ThemePaletteRef { light: self.light.clone(), dark: self.dark.clone() }
    }

    /// Formats this reference as a TOML value: `"name"` when both appearances
    /// use the same palette, else `{ light = "…", dark = "…" }`.
    pub fn to_toml_value(&self) -> toml_edit::Value {
        if self.light == self.dark {
            toml_edit::Value::from(self.light.as_str())
        } else {
            let mut t = InlineTable::new();
            t.insert("light", toml_edit::Value::from(self.light.as_str()));
            t.insert("dark", toml_edit::Value::from(self.dark.as_str()));
            toml_edit::Value::InlineTable(t)
        }
    }
}

/// Parses a `palette` key from a theme file or `config.toml`: either a single
/// palette name (`"catppuccin"`) or `{ light = "github", dark = "dracula" }`.
pub fn parse_ref(item: &Item) -> Result<PaletteRef, String> {
    const EXPECTED: &str = "expected a palette name or { light = \"…\", dark = \"…\" }";
    if let Some(s) = item.as_str() {
        if !catalog::valid_name(s) {
            return Err("a palette is named by lowercase letters, digits and hyphens".into());
        }
        return Ok(PaletteRef::same(s));
    }
    let Some(t) = item.as_table_like() else { return Err(EXPECTED.into()) };
    for (k, _) in t.iter() {
        if k != "light" && k != "dark" {
            return Err(format!("unknown key {k}: expected light and dark"));
        }
    }
    let read_side = |side: &str| -> Result<String, String> {
        let s = t
            .get(side)
            .and_then(Item::as_str)
            .ok_or_else(|| format!("{side}: expected the name of a palette"))?;
        if !catalog::valid_name(s) {
            return Err(format!("{side}: a palette is named by lowercase letters, digits and hyphens"));
        }
        Ok(s.to_string())
    };
    Ok(PaletteRef { light: read_side("light")?, dark: read_side("dark")? })
}

/// One parsed, validated color palette holding all 19 `[colors]` keys.
#[derive(Debug, Clone, PartialEq)]
pub struct Palette {
    pub name: String,
    pub display_name: String,
    /// Map of color key name (`background`, `text`…) to its resolved [`Color`].
    pub colors: BTreeMap<String, Color>,
    pub warnings: Vec<Problem>,
}

impl Palette {
    /// Preview swatches for Light and Dark modes (six representative colors).
    pub fn preview(&self) -> (Vec<String>, Vec<String>) {
        let mut light = Vec::with_capacity(PREVIEW_KEYS.len());
        let mut dark = Vec::with_capacity(PREVIEW_KEYS.len());
        for key in PREVIEW_KEYS {
            if let Some(c) = self.colors.get(*key) {
                light.push(color_half(c, false));
                dark.push(color_half(c, true));
            }
        }
        (light, dark)
    }

    /// Returns this palette's colors as a dotted-key `Values` map (`colors.text`…),
    /// for WCAG contrast verification.
    pub fn as_values(&self) -> BTreeMap<String, Value> {
        self.colors.iter().map(|(k, c)| (format!("colors.{k}"), Value::Color(c.clone()))).collect()
    }
}

fn palette_problem(name: &str, line: Option<u32>, key: Option<String>, message: impl Into<String>) -> Problem {
    Problem { file: file_label(name), line, key, message: message.into() }
}

/// Parses a palette TOML file (`palettes/<name>.toml`).
pub fn parse_palette(name: &str, text: &str) -> Result<Palette, Problem> {
    let doc = toml_edit::Document::parse(text).map_err(|e| {
        palette_problem(
            name,
            e.span().map(|s| config::line_of(text, s.start)),
            None,
            e.message().lines().next().unwrap_or("invalid TOML").to_string(),
        )
    })?;
    let line = |span: Option<std::ops::Range<usize>>| span.map(|s| config::line_of(text, s.start));
    let root = doc.as_table();
    let mut display_name: Option<String> = None;
    let mut colors: BTreeMap<String, Color> = BTreeMap::new();
    let mut warnings = Vec::new();
    let mut has_colors = false;

    for (top, item) in root.iter() {
        let key_line = line(root.get_key_value(top).and_then(|(k, _)| k.span())).or(line(item.span()));
        match top {
            "version" => {
                if item.as_integer() != Some(FORMAT_VERSION) {
                    return Err(palette_problem(name, key_line, Some("version".into()), format!("expected {FORMAT_VERSION}")));
                }
            }
            "name" => {
                let shown = item
                    .as_str()
                    .ok_or_else(|| palette_problem(name, key_line, Some("name".into()), "expected the displayed name of the palette"))?;
                let shown = edit::check_display_name(shown).map_err(|m| palette_problem(name, key_line, Some("name".into()), m))?;
                display_name = Some(shown);
            }
            "colors" => {
                let table = item
                    .as_table_like()
                    .ok_or_else(|| palette_problem(name, key_line, Some("colors".into()), "expected a table"))?;
                has_colors = true;
                for (k, v) in table.iter() {
                    let c_line = line(table.get_key_value(k).and_then(|(key, _)| key.span())).or(line(v.span()));
                    if catalog::key("colors", k).is_none() {
                        warnings.push(palette_problem(name, c_line, Some(format!("colors.{k}")), "unknown key, ignored"));
                        continue;
                    }
                    let c = read_color(v).map_err(|m| palette_problem(name, c_line, Some(format!("colors.{k}")), m))?;
                    colors.insert(k.to_string(), c);
                }
            }
            other if item.is_table_like() => {
                return Err(palette_problem(name, key_line, Some(other.into()), "unknown table; expected [colors]"));
            }
            other => warnings.push(palette_problem(name, key_line, Some(other.into()), "unknown key, ignored")),
        }
    }

    if !has_colors {
        return Err(palette_problem(name, None, Some("colors".into()), "missing [colors] table"));
    }
    for req in CORE_COLOR_KEYS {
        if !colors.contains_key(*req) {
            return Err(palette_problem(name, None, Some(format!("colors.{req}")), format!("missing required color {req}")));
        }
    }

    // Derive any omitted secondary colors from core colors so hand-written
    // user palettes stay concise while always resolving all 19 keys.
    let fallbacks: &[(&str, &str)] = &[
        ("reading_text", "text"),
        ("sidebar", "background"),
        ("list", "background"),
        ("bar", "sidebar"),
        ("popup", "background"),
        ("selection_text", "text"),
        ("virtual_folder", "accent_text"),
        ("marked", "selection"),
        ("marked_bar", "accent"),
        ("separator", "muted"),
        ("unread", "accent"),
        ("flag", "accent"),
        ("error", "accent"),
    ];
    for (k, fallback) in fallbacks {
        if !colors.contains_key(*k)
            && let Some(c) = colors.get(*fallback).cloned()
        {
            colors.insert((*k).to_string(), c);
        }
    }

    Ok(Palette {
        name: name.to_string(),
        display_name: display_name.unwrap_or_else(|| name.to_string()),
        colors,
        warnings,
    })
}

/// Extracts one appearance (`light` or `dark`) of a [`Color`] as either `#RRGGBB[AA]`
/// or `"system.<name>"`.
fn color_half(c: &Color, dark: bool) -> String {
    match c {
        Color::Pair { light, dark: d } => {
            if dark { d.clone() } else { light.clone() }
        }
        Color::System(s) => format!("system.{s}"),
    }
}

/// Combines the light half of `light_palette` with the dark half of
/// `dark_palette` for every key in `[colors]`. When both sides refer to the
/// exact same macOS system color, preserves `Color::System` cleanly.
pub fn combine(light_palette: &Palette, dark_palette: &Palette) -> BTreeMap<String, Color> {
    let mut out = BTreeMap::new();
    for k in KEYS.iter().filter(|k| k.table == "colors") {
        let Some(lc) = light_palette.colors.get(k.name) else { continue };
        let Some(dc) = dark_palette.colors.get(k.name) else { continue };
        let merged = match (lc, dc) {
            (Color::System(a), Color::System(b)) if a == b => Color::System(a.clone()),
            _ => Color::Pair { light: color_half(lc, false), dark: color_half(dc, true) },
        };
        out.insert(k.dotted(), merged);
    }
    out
}

/// Built-in palettes, parsed once and cached for the process.
pub fn builtins() -> &'static BTreeMap<String, Palette> {
    static CACHE: OnceLock<BTreeMap<String, Palette>> = OnceLock::new();
    CACHE.get_or_init(|| {
        BUILTIN_PALETTE_TEXTS
            .iter()
            .map(|(name, text)| {
                let p = parse_palette(name, text).unwrap_or_else(|e| panic!("built-in palette {name}: {e}"));
                ((*name).to_string(), p)
            })
            .collect()
    })
}

/// One user palette file on disk: its last valid version, and any current error.
#[derive(Debug, Clone)]
struct PaletteFile {
    palette: Option<Palette>,
    error: Option<Problem>,
    text: Option<String>,
}

/// Tracks built-in palettes and user files in `palettes/` next to `themes/`.
#[derive(Debug, Clone)]
pub struct PaletteSet {
    dir: PathBuf,
    files: BTreeMap<String, PaletteFile>,
}

impl PaletteSet {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir, files: BTreeMap::new() }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn path_of(&self, name: &str) -> PathBuf {
        self.dir.join(format!("{name}.toml"))
    }

    /// Looks up a valid palette by id (built-in or user file).
    pub fn get(&self, name: &str) -> Option<&Palette> {
        if let Some(b) = builtins().get(name) {
            return Some(b);
        }
        self.files.get(name).and_then(|f| f.palette.as_ref())
    }

    /// Whether a valid palette named `name` exists (usable in `theme_set_palette`
    /// or `config_set_palette`).
    pub fn is_valid(&self, name: &str) -> bool {
        self.get(name).is_some()
    }

    /// Lists all built-in palettes (in curated order) followed by user palettes
    /// (sorted alphabetically), including refused user files with their error.
    pub fn list(&self) -> nm_api::PaletteListView {
        let mut palettes = Vec::new();
        for name in BUILTIN_PALETTES {
            let p = &builtins()[*name];
            let (preview_light, preview_dark) = p.preview();
            palettes.push(nm_api::PaletteEntry {
                name: p.name.clone(),
                display_name: p.display_name.clone(),
                origin: "builtin".into(),
                file: None,
                preview_light,
                preview_dark,
                colors: Some(api_colors(p)),
                error: None,
            });
        }
        for (name, file) in &self.files {
            let (display_name, preview_light, preview_dark, colors) = match &file.palette {
                Some(p) => {
                    let (l, d) = p.preview();
                    (p.display_name.clone(), l, d, Some(api_colors(p)))
                }
                None => (name.clone(), Vec::new(), Vec::new(), None),
            };
            palettes.push(nm_api::PaletteEntry {
                name: name.clone(),
                display_name,
                origin: "user".into(),
                file: Some(self.path_of(name).display().to_string()),
                preview_light,
                preview_dark,
                colors,
                error: file.error.as_ref().map(crate::problem_view),
            });
        }
        nm_api::PaletteListView { path: self.dir.display().to_string(), palettes }
    }

    /// Checks a palette file text (for `nicemailer palette check`), returning
    /// the parsed palette and all warnings (including WCAG AA contrast warnings).
    pub fn check(&self, name: &str, text: &str) -> Result<(Palette, Vec<Problem>), Problem> {
        if is_builtin(name) {
            return Err(palette_problem(name, None, None, format!("the name {name:?} is reserved for a built-in palette")));
        }
        let palette = parse_palette(name, text)?;
        let mut warnings = palette.warnings.clone();
        warnings.extend(contrast_warnings(name, &palette.as_values()));
        Ok((palette, warnings))
    }

    fn list_files(&self) -> Vec<(String, PathBuf)> {
        let Ok(entries) = std::fs::read_dir(&self.dir) else { return Vec::new() };
        let mut out = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("toml") {
                continue;
            }
            if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                out.push((stem.to_string(), path));
            }
        }
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    }

    /// Reloads `palettes/` from disk. Returns `(changed, new_errors)` so the
    /// caller can emit `PalettesChanged`, `ThemeChanged` and `ConfigError`.
    pub fn reload(&mut self, startup: bool) -> (bool, Vec<Problem>) {
        let mut changed = false;
        let mut errors = Vec::new();
        let mut seen = BTreeSet::new();

        for (name, path) in self.list_files() {
            if !catalog::valid_name(&name) {
                continue;
            }
            seen.insert(name.clone());
            let prev = self.files.get(&name);

            if is_builtin(&name) {
                let err = palette_problem(&name, None, None, format!("the name {name:?} is reserved for a built-in palette"));
                if prev.and_then(|p| p.error.as_ref()) != Some(&err) {
                    errors.push(err.clone());
                    changed = true;
                }
                self.files.insert(name, PaletteFile { palette: None, error: Some(err), text: None });
                continue;
            }

            let meta = std::fs::metadata(&path);
            let read_res: Result<String, Problem> = match meta {
                Ok(m) if m.len() > MAX_FILE_BYTES => {
                    Err(palette_problem(&name, None, None, format!("file larger than {} KB", MAX_FILE_BYTES / 1024)))
                }
                _ => std::fs::read_to_string(&path).map_err(|e| palette_problem(&name, None, None, format!("cannot read: {e}"))),
            };
            match read_res {
                Err(err) => {
                    if prev.and_then(|p| p.error.as_ref()) != Some(&err) {
                        errors.push(err.clone());
                        changed = true;
                    }
                    let kept = prev.and_then(|p| p.palette.clone());
                    self.files.insert(name, PaletteFile { palette: kept, error: Some(err), text: None });
                }
                Ok(text) => {
                    if prev.and_then(|p| p.text.as_deref()) == Some(text.as_str()) {
                        continue;
                    }
                    match parse_palette(&name, &text) {
                        Ok(p) => {
                            if prev.and_then(|f| f.palette.as_ref()) != Some(&p) || prev.and_then(|f| f.error.as_ref()).is_some() {
                                changed = true;
                            }
                            self.files.insert(name, PaletteFile { palette: Some(p), error: None, text: Some(text) });
                        }
                        Err(err) => {
                            if prev.and_then(|p| p.error.as_ref()) != Some(&err) {
                                errors.push(err.clone());
                                changed = true;
                            }
                            let kept = prev.and_then(|p| p.palette.clone());
                            self.files.insert(name, PaletteFile { palette: kept, error: Some(err), text: Some(text) });
                        }
                    }
                }
            }
        }

        let removed: Vec<String> = self.files.keys().filter(|k| !seen.contains(*k)).cloned().collect();
        for r in removed {
            self.files.remove(&r);
            changed = true;
        }
        if startup {
            // At startup only refusals are reported as events.
            (false, errors)
        } else {
            (changed, errors)
        }
    }
}

/// Converts a palette's resolved `[colors]` table to `nm_api::ThemeColor` entries
/// for `palette_list`, so clients can live-preview any palette instantaneously.
fn api_colors(p: &Palette) -> BTreeMap<String, nm_api::ThemeColor> {
    p.colors
        .iter()
        .map(|(k, c)| {
            let color = match c {
                Color::Pair { light, dark } => nm_api::ThemeColor::Pair { light: light.clone(), dark: dark.clone() },
                Color::System(s) => nm_api::ThemeColor::System { system: s.clone() },
            };
            (k.clone(), color)
        })
        .collect()
}
