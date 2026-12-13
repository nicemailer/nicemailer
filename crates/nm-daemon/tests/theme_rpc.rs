//! End to end: the core creates the directory of the themes, sends the
//! theme `ui.theme` names with `theme_get`, follows the directory, refuses
//! an invalid file on its own, writes `ui.theme` for the Preferences
//! (`themes.md`, section 11), changes the themes for the editor, and
//! migrates the files of the built-in themes from before (section 12).

mod common;

use std::path::Path;
use std::time::Duration;

use common::{Client, start, write_config};
use serde_json::json;

/// Writes `file` (relative to `dir`) as editors do: a temporary file
/// renamed over it. The events received before are forgotten.
fn save(c: &mut Client, dir: &Path, file: &str, text: &str) {
    c.clear_events();
    let path = dir.join(file);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, text).unwrap();
    std::fs::rename(&tmp, &path).unwrap();
}

#[test]
fn the_directory_is_created_empty_and_clean_is_sent() {
    let dir = tempfile::tempdir().unwrap();
    let _core = start(dir.path());
    let mut c = Client::connect(dir.path());
    // The built-in themes are models: no file of theirs (section 3).
    assert_eq!(std::fs::read_dir(dir.path().join("themes")).unwrap().count(), 0);
    let t = c.call("theme_get", json!({})).unwrap();
    assert_eq!(t["name"], "clean", "the default of a new install");
    assert_eq!(t["chain"], json!(["clean"]));
    assert!(t["path"].as_str().unwrap().ends_with("/themes"));
    assert_eq!(t["layout"]["row_height"], 30);
    assert_eq!(t["colors"]["background"], json!({"light": "#FFFFFF", "dark": "#1B1D1F"}));
    assert!(t["error"].is_null());

    let l = c.call("theme_list", json!({})).unwrap();
    assert_eq!(l["selected"], "clean");
    let names: Vec<_> =
        l["themes"].as_array().unwrap().iter().map(|t| (t["name"].clone(), t["display_name"].clone(), t["origin"].clone())).collect();
    assert_eq!(
        names,
        vec![
            (json!("geek"), json!("Geek"), json!("builtin")),
            (json!("clean"), json!("Clean"), json!("builtin")),
            (json!("regular"), json!("Regular"), json!("builtin")),
            (json!("minimal"), json!("Minimal"), json!("builtin")),
        ]
    );
    assert_eq!(t["display_name"], "Clean");
    assert!(t["file"].is_null());
    assert_eq!(t["origins"]["layout.row_height"], "clean");
}

#[test]
fn the_theme_of_config_toml_is_followed() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("config.toml"), "[ui]\ntheme = \"clean\"\n").unwrap();
    let _core = start(dir.path());
    let mut c = Client::connect(dir.path());
    assert_eq!(c.call("theme_get", json!({})).unwrap()["name"], "clean");
    assert_eq!(c.call("config_status", json!({})).unwrap()["ui"]["theme"], "clean");
    c.call("subscribe", json!({})).unwrap();
    std::thread::sleep(Duration::from_millis(500));

    save(&mut c, dir.path(), "config.toml", "[ui]\ntheme = \"regular\"\n");
    c.event("ThemeChanged", 15);
    let t = c.call("theme_get", json!({})).unwrap();
    assert_eq!(t["window"]["bar_type"], "toolbar");
    assert_eq!(t["colors"]["unread"], json!({"system": "accent"}));

    // A name that names no theme: the default, clean, with a warning; config.toml is
    // still applied (its accounts stay on).
    save(&mut c, dir.path(), "config.toml", "[ui]\ntheme = \"nowhere\"\n");
    c.event("ThemeChanged", 15);
    let t = c.call("theme_get", json!({})).unwrap();
    assert_eq!(t["name"], "clean");
    assert!(t["warnings"].as_array().unwrap().iter().any(|w| w["key"] == "ui.theme"), "{t}");
    assert!(c.call("config_status", json!({})).unwrap()["error"].is_null());
}

#[test]
fn a_theme_file_is_followed_and_refused_alone() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("config.toml"), "[ui]\ntheme = \"sepia\"\n").unwrap();
    std::fs::create_dir(dir.path().join("themes")).unwrap();
    std::fs::write(dir.path().join("themes/sepia.toml"), "extends = \"clean\"\n[layout]\nzebra = true\n").unwrap();
    let _core = start(dir.path());
    let mut c = Client::connect(dir.path());
    let t = c.call("theme_get", json!({})).unwrap();
    assert_eq!(t["chain"], json!(["sepia", "clean"]));
    assert_eq!(t["layout"]["zebra"], true);
    c.call("subscribe", json!({})).unwrap();
    std::thread::sleep(Duration::from_millis(500));

    save(&mut c, dir.path(), "themes/sepia.toml", "extends = \"clean\"\n[layout]\nrow_height = 40\n");
    c.event("ThemeChanged", 15);
    let t = c.call("theme_get", json!({})).unwrap();
    assert_eq!(t["layout"]["row_height"], 40);
    assert_eq!(t["layout"]["zebra"], false);

    // Invalid: refused with its line, the previous version stays, the
    // other files are still applied.
    save(&mut c, dir.path(), "themes/sepia.toml", "extends = \"clean\"\n[layout]\nrow_height = \"tall\"\n");
    let e = c.event("ConfigError", 15);
    assert_eq!(e["file"], "themes/sepia.toml");
    assert_eq!(e["line"], 3);
    let t = c.call("theme_get", json!({})).unwrap();
    assert_eq!(t["layout"]["row_height"], 40);
    assert_eq!(t["error"]["file"], "themes/sepia.toml");
    assert!(c.call("config_status", json!({})).unwrap()["error"].is_null());
    assert!(c.call("keymap_get", json!({})).unwrap()["error"].is_null());

    // Fixed: announced, the error is gone.
    save(&mut c, dir.path(), "themes/sepia.toml", "extends = \"clean\"\n[layout]\nrow_height = 36\n");
    c.event("ThemeChanged", 15);
    let t = c.call("theme_get", json!({})).unwrap();
    assert!(t["error"].is_null());
    assert_eq!(t["layout"]["row_height"], 36);

    // A theme added to the directory is listed.
    save(&mut c, dir.path(), "themes/amber.toml", "extends = \"regular\"\n");
    std::thread::sleep(Duration::from_millis(1500));
    let l = c.call("theme_list", json!({})).unwrap();
    assert!(l["themes"].as_array().unwrap().iter().any(|t| t["name"] == "amber" && t["parent"] == "regular"), "{l}");
}

#[test]
fn config_set_theme_writes_the_file_and_applies_it() {
    let dir = tempfile::tempdir().unwrap();
    let mine = "# my settings\n[ui]\ntext_size = 14   # my eyes\n";
    std::fs::write(dir.path().join("config.toml"), mine).unwrap();
    let _core = start(dir.path());
    let mut c = Client::connect(dir.path());
    c.call("subscribe", json!({})).unwrap();

    let t = c.call("config_set_theme", json!({"name": "clean"})).unwrap();
    assert_eq!(t["name"], "clean", "the theme now in effect is returned");
    c.event("ThemeChanged", 15);
    let text = std::fs::read_to_string(dir.path().join("config.toml")).unwrap();
    assert_eq!(text, format!("{mine}theme = \"clean\"\n"), "the rest of the file is kept");
    assert_eq!(c.call("theme_get", json!({})).unwrap()["name"], "clean");

    // An unknown theme: refused, nothing written.
    let e = c.call("config_set_theme", json!({"name": "nowhere"})).unwrap_err();
    assert_eq!(e["data"]["reason"], "theme_unknown");
    assert_eq!(std::fs::read_to_string(dir.path().join("config.toml")).unwrap(), text);

    // A config.toml refused as it is: not touched.
    std::fs::write(dir.path().join("config.toml"), "[sync]\npoll_interval_secs = 1\n").unwrap();
    let e = c.call("config_set_theme", json!({"name": "regular"})).unwrap_err();
    assert_eq!(e["data"]["reason"], "config_not_written");
    assert_eq!(std::fs::read_to_string(dir.path().join("config.toml")).unwrap(), "[sync]\npoll_interval_secs = 1\n");
}

#[test]
fn config_set_compose_format_writes_the_file_and_applies_it() {
    // edition.md, section 3: ⇧⌘T makes the mode it converts a draft to the
    // mode of the next mails.
    let dir = tempfile::tempdir().unwrap();
    let mine = "# my settings\n[compose]\nundo_send_seconds = 5   # time to think\n";
    write_config(dir.path(), mine);
    let _core = start(dir.path());
    let mut c = Client::connect(dir.path());
    assert_eq!(c.call("compose_formats", json!({})).unwrap()["default_format"], "text");

    let f = c.call("config_set_compose_format", json!({"format": "html"})).unwrap();
    assert_eq!(f["default_format"], "html", "the new default is returned");
    assert!(f["fonts"].as_array().is_some_and(|a| !a.is_empty()), "with the lists of the formatted mode");
    let text = std::fs::read_to_string(dir.path().join("config.toml")).unwrap();
    assert_eq!(text, format!("{mine}format = \"html\"\n"), "the rest of the file is kept");
    assert_eq!(c.call("compose_formats", json!({})).unwrap()["default_format"], "html");

    // Back to text: the same line, replaced.
    c.call("config_set_compose_format", json!({"format": "text"})).unwrap();
    let text = std::fs::read_to_string(dir.path().join("config.toml")).unwrap();
    assert_eq!(text, format!("{mine}format = \"text\"\n"));

    // A mode the editor does not have: refused, nothing written.
    let e = c.call("config_set_compose_format", json!({"format": "rtf"})).unwrap_err();
    assert_eq!(e["data"]["reason"], "compose_format_unknown");
    assert_eq!(std::fs::read_to_string(dir.path().join("config.toml")).unwrap(), text);

    // A config.toml refused as it is: not touched.
    std::fs::write(dir.path().join("config.toml"), "[sync]\npoll_interval_secs = 1\n").unwrap();
    let e = c.call("config_set_compose_format", json!({"format": "html"})).unwrap_err();
    assert_eq!(e["data"]["reason"], "config_not_written");
    assert_eq!(std::fs::read_to_string(dir.path().join("config.toml")).unwrap(), "[sync]\npoll_interval_secs = 1\n");
}

/// The value of `name` in `ThemesChanged` events until one names it.
fn themes_changed(c: &mut Client, name: &str) {
    loop {
        let e = c.event("ThemesChanged", 15);
        if e["names"].as_array().unwrap().iter().any(|n| n == name) {
            return;
        }
    }
}

#[test]
fn the_editor_creates_changes_and_deletes_a_theme() {
    let dir = tempfile::tempdir().unwrap();
    write_config(dir.path(), "[ui]\ntext_size = 13\n");
    let _core = start(dir.path());
    let mut c = Client::connect(dir.path());
    c.call("subscribe", json!({})).unwrap();

    let catalog = c.call("theme_catalog", json!({})).unwrap();
    let keys = catalog["keys"].as_array().unwrap();
    assert_eq!(keys.len(), nm_engine::theme::catalog::KEYS.len());
    let row = keys.iter().find(|k| k["key"] == "layout.row_height").unwrap();
    assert_eq!((row["kind"].clone(), row["min"].clone(), row["max"].clone()), (json!("int"), json!(14.0), json!(48.0)));
    assert!(catalog["system_colors"].as_array().unwrap().contains(&json!("accent")));

    // Create: the file is named after the name shown.
    let r = c.call("theme_create", json!({"display_name": "Sépia du soir", "extends": "clean"})).unwrap();
    assert_eq!(r["name"], "sepia-du-soir");
    themes_changed(&mut c, "sepia-du-soir");
    assert!(dir.path().join("themes/sepia-du-soir.toml").exists());
    let e = c.call("theme_create", json!({"display_name": "SEPIA du soir", "extends": "clean"})).unwrap_err();
    assert_eq!(e["data"]["reason"], "theme_name_taken");

    // Set: the theme as it now is is answered; the one in effect is not it.
    let t = c
        .call(
            "theme_set",
            json!({"name": "sepia-du-soir", "values": [
                {"key": "layout.row_height", "value": 22},
                {"key": "colors.background", "value": {"light": "#F6F0E4", "dark": "#221E18"}},
            ]}),
        )
        .unwrap();
    assert_eq!(t["layout"]["row_height"], 22);
    assert_eq!(t["origins"]["layout.row_height"], "sepia-du-soir");
    assert_eq!(t["colors"]["background"], json!({"light": "#F6F0E4", "dark": "#221E18"}));
    assert_eq!(c.call("theme_get", json!({})).unwrap()["name"], "clean");
    let other = c.call("theme_get", json!({"name": "sepia-du-soir"})).unwrap();
    assert_eq!(other["display_name"], "Sépia du soir");
    assert_eq!(other["parent"], "clean");
    let e = c.call("theme_set", json!({"name": "sepia-du-soir", "values": [{"key": "layout.row_height", "value": 4}]})).unwrap_err();
    assert_eq!(e["data"]["reason"], "theme_value_invalid");
    assert_eq!(e["data"]["key"], "layout.row_height");
    let e = c.call("theme_set", json!({"name": "clean", "values": [{"key": "layout.zebra", "value": true}]})).unwrap_err();
    assert_eq!(e["data"]["reason"], "theme_builtin_readonly");

    // Unset: back to clean's value.
    let t = c.call("theme_unset", json!({"name": "sepia-du-soir", "keys": ["layout.row_height"]})).unwrap();
    assert_eq!(t["layout"]["row_height"], 30);
    assert_eq!(t["origins"]["layout.row_height"], "clean");

    // Chosen, then renamed: ui.theme follows.
    c.call("config_set_theme", json!({"name": "sepia-du-soir"})).unwrap();
    let r = c.call("theme_rename", json!({"name": "sepia-du-soir", "display_name": "Ambre"})).unwrap();
    assert_eq!(r["name"], "ambre");
    let config = std::fs::read_to_string(dir.path().join("config.toml")).unwrap();
    assert!(config.contains("theme = \"ambre\""), "{config}");
    assert!(!dir.path().join("themes/sepia-du-soir.toml").exists());
    let t = c.call("theme_get", json!({})).unwrap();
    assert_eq!((t["name"].clone(), t["display_name"].clone()), (json!("ambre"), json!("Ambre")));

    // Exported, imported under another name.
    let exported = c.call("theme_export", json!({"name": "ambre"})).unwrap();
    assert_eq!(exported["file_name"], "ambre.toml");
    let r = c.call("theme_import", json!({"text": exported["text"], "file_name": "ambre.toml"})).unwrap();
    assert_eq!(r["name"], "ambre-2");
    let e = c.call("theme_import", json!({"text": "zebra =", "file_name": "x.toml"})).unwrap_err();
    assert_eq!(e["data"]["reason"], "theme_import_invalid");

    // Deleted while in effect: its parent takes its place, the file is in
    // the Trash.
    c.call("theme_delete", json!({"name": "ambre"})).unwrap();
    assert!(dir.path().join("Trash/ambre.toml").exists());
    assert!(!dir.path().join("themes/ambre.toml").exists());
    assert_eq!(c.call("theme_get", json!({})).unwrap()["name"], "clean");
    let config = std::fs::read_to_string(dir.path().join("config.toml")).unwrap();
    assert!(config.contains("theme = \"clean\""), "{config}");
    let e = c.call("theme_delete", json!({"name": "geek"})).unwrap_err();
    assert_eq!(e["data"]["reason"], "theme_builtin_readonly");
}

#[test]
fn the_files_of_builtin_themes_are_migrated_at_start() {
    let dir = tempfile::tempdir().unwrap();
    write_config(dir.path(), "[ui]\ntheme = \"regular\"\n");
    let themes = dir.path().join("themes");
    std::fs::write(themes.join("clean.toml"), nm_engine::theme::template("clean").unwrap()).unwrap();
    std::fs::write(themes.join("regular.toml"), "version = 1\n[layout]\nzebra = false\n").unwrap();
    std::fs::write(themes.join("child.toml"), "version = 1\nextends = \"regular\"\n").unwrap();
    let _core = start(dir.path());
    let mut c = Client::connect(dir.path());
    // Untouched: in the Trash. Modified: a theme of the user, in effect.
    assert!(dir.path().join("Trash/clean.toml").exists());
    assert!(!themes.join("regular.toml").exists());
    let t = c.call("theme_get", json!({})).unwrap();
    assert_eq!(t["name"], "regular-perso");
    assert_eq!(t["display_name"], "Regular (perso)");
    assert_eq!(t["layout"]["zebra"], false);
    assert_eq!(t["notices"][0], "Your changes to the theme regular are now the theme \u{201C}Regular (perso)\u{201D}");
    let config = std::fs::read_to_string(dir.path().join("config.toml")).unwrap();
    assert_eq!(config, "[ui]\ntheme = \"regular-perso\"\n");
    let child = c.call("theme_get", json!({"name": "child"})).unwrap();
    assert_eq!(child["parent"], "regular-perso");
    assert_eq!(child["layout"]["zebra"], false);
}

#[test]
fn palettes_rpc_and_live_folder() {
    let dir = tempfile::tempdir().unwrap();
    let _core = start(dir.path());
    let mut c = Client::connect(dir.path());
    c.call("subscribe", json!({})).unwrap();
    std::thread::sleep(Duration::from_millis(400));

    // Built-in palettes are listed with 6 preview swatches for light and dark.
    let list = c.call("palette_list", json!({})).unwrap();
    assert!(list["path"].as_str().unwrap().ends_with("/palettes"));
    let palettes = list["palettes"].as_array().unwrap();
    assert!(palettes.len() >= 13);
    assert!(palettes.iter().any(|p| p["name"] == "catppuccin" && p["preview_light"].as_array().unwrap().len() == 6));

    // On a built-in theme (`clean`), `config_set_palette` stores `ui.palette` in config.toml.
    let view = c.call("config_set_palette", json!({"light": "github", "dark": "dracula"})).unwrap();
    assert_eq!(view["name"], "clean");
    assert_eq!(view["palette"], json!({"light": "github", "dark": "dracula"}));
    assert_eq!(view["colors"]["background"], json!({"light": "#FFFFFF", "dark": "#282A36"}));
    let config = std::fs::read_to_string(dir.path().join("config.toml")).unwrap();
    assert!(config.contains("palette = { light = \"github\", dark = \"dracula\" }"), "{config}");

    // Switching theme clears `ui.palette`.
    let switched = c.call("config_set_theme", json!({"name": "geek"})).unwrap();
    assert!(switched["palette"].is_null());
    let config = std::fs::read_to_string(dir.path().join("config.toml")).unwrap();
    assert!(!config.lines().any(|l| l.trim_start().starts_with("palette =")), "{config}");

    // Unknown palette is refused with `palette_unknown`.
    let err = c.call("config_set_palette", json!({"light": "does-not-exist", "dark": "does-not-exist"})).unwrap_err();
    assert_eq!(err["data"]["reason"], "palette_unknown");

    // User theme: `theme_set_palette` resets manual colors; `config_set_palette` writes the user theme directly.
    let created = c.call("theme_create", json!({"display_name": "Atelier", "extends": "clean"})).unwrap();
    let tname = created["name"].as_str().unwrap().to_string();
    c.call("theme_set", json!({"name": tname, "values": [{"key": "colors.accent", "value": "#123456"}]})).unwrap();
    let updated = c.call("theme_set_palette", json!({"name": tname, "light": "nord", "dark": "nord"})).unwrap();
    assert_eq!(updated["palette"], json!({"light": "nord", "dark": "nord"}));
    assert_eq!(updated["origins"]["colors.accent"], "palette:nord");

    c.call("config_set_theme", json!({"name": tname})).unwrap();
    let updated2 = c.call("config_set_palette", json!({"light": "sepia", "dark": "tokyo-night"})).unwrap();
    assert_eq!(updated2["palette"], json!({"light": "sepia", "dark": "tokyo-night"}));
    let theme_text = std::fs::read_to_string(dir.path().join(format!("themes/{tname}.toml"))).unwrap();
    assert!(theme_text.contains("palette = { light = \"sepia\", dark = \"tokyo-night\" }"), "{theme_text}");

    // Dropping a custom palette file into `palettes/` emits `PalettesChanged` live.
    save(
        &mut c,
        dir.path(),
        "palettes/custom.toml",
        "version = 1\nname = \"Custom Live\"\n[colors]\n\
         background = { light = \"#FAFAFA\", dark = \"#181818\" }\n\
         text = { light = \"#1A1A1A\", dark = \"#EAEAEA\" }\n\
         muted = { light = \"#555555\", dark = \"#999999\" }\n\
         accent = { light = \"#0055AA\", dark = \"#66AAFF\" }\n\
         accent_text = { light = \"#FFFFFF\", dark = \"#101010\" }\n\
         selection = { light = \"#D8E8F8\", dark = \"#26384C\" }\n",
    );
    c.event("PalettesChanged", 15);
    let list2 = c.call("palette_list", json!({})).unwrap();
    assert!(list2["palettes"].as_array().unwrap().iter().any(|p| p["name"] == "custom" && p["origin"] == "user"));
}
