//! Tests of the editor's changes to the files of the themes (`themes.md`,
//! section 12.13, "Noyau").

use std::path::{Path, PathBuf};

use serde_json::json;

use super::catalog::{self, KEYS};
use super::edit::*;
use super::*;

fn key(dotted: &str) -> &'static catalog::Key {
    let (t, n) = dotted.split_once('.').unwrap();
    catalog::key(t, n).unwrap()
}

/// A set over a new directory `themes/`, with the Trash next to it.
struct Dir {
    _tmp: tempfile::TempDir,
    themes: PathBuf,
    trash: PathBuf,
}

impl Dir {
    fn new() -> Dir {
        let tmp = tempfile::tempdir().unwrap();
        let themes = tmp.path().join("themes");
        let trash = tmp.path().join("Trash");
        std::fs::create_dir_all(&themes).unwrap();
        Dir { _tmp: tmp, themes, trash }
    }

    fn write(&self, name: &str, text: &str) {
        std::fs::write(self.themes.join(format!("{name}.toml")), text).unwrap();
    }

    fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.themes.join(format!("{name}.toml"))).unwrap()
    }

    fn exists(&self, name: &str) -> bool {
        self.themes.join(format!("{name}.toml")).exists()
    }

    fn set(&self, selected: &str) -> ThemeSet {
        let mut set = ThemeSet::new(self.themes.clone(), selected);
        set.reload(true);
        set
    }
}

fn themes_changed(events: &[nm_api::Event]) -> Vec<String> {
    events
        .iter()
        .find_map(|e| match e {
            nm_api::Event::ThemesChanged { names } => Some(names.clone()),
            _ => None,
        })
        .unwrap_or_default()
}

/// `select` for rename and delete: records what `ui.theme` became.
fn recorder(into: &mut Vec<String>) -> impl FnMut(&str) -> Result<(), String> + '_ {
    move |n: &str| {
        into.push(n.to_string());
        Ok(())
    }
}

// --- Names -----------------------------------------------------------------

#[test]
fn the_file_name_comes_from_the_displayed_name() {
    assert_eq!(file_name_base("Sépia du soir"), "sepia-du-soir");
    assert_eq!(file_name_base("  Été — 2026!  "), "ete-2026");
    assert_eq!(file_name_base("Œuvre"), "uvre", "a letter NFD does not split is dropped");
    assert_eq!(file_name_base("夜"), "theme");
    assert_eq!(file_name_base("---"), "theme");
    let long = file_name_base(&"a b ".repeat(30));
    assert!(long.len() <= 40 && catalog::valid_name(&long), "{long}");
    assert_eq!(fold("  Sépia   DU soir "), "sepia du soir");
}

#[test]
fn a_displayed_name_is_checked() {
    assert_eq!(check_display_name("  Sépia ").unwrap(), "Sépia");
    assert!(check_display_name("   ").is_err());
    assert!(check_display_name(&"é".repeat(41)).is_err());
    assert!(check_display_name(&"é".repeat(40)).is_ok(), "characters, not bytes");
    assert!(check_display_name("a\tb").is_err());
}

// --- Values received ---------------------------------------------------------

#[test]
fn json_values_are_checked_as_lines_of_a_file() {
    assert_eq!(value_from_json(key("layout.row_height"), &json!(24)).unwrap(), Value::Int(24));
    assert!(value_from_json(key("layout.row_height"), &json!(99)).unwrap_err().contains("from 14 to 48"));
    assert_eq!(value_from_json(key("layout.menu_row_height"), &json!(0)).unwrap(), Value::Int(0));
    assert_eq!(value_from_json(key("fonts.reading_scale"), &json!(1)).unwrap(), Value::Float(1.0));
    assert_eq!(value_from_json(key("fonts.reading_scale"), &json!(1.15)).unwrap(), Value::Float(1.15));
    assert_eq!(value_from_json(key("layout.zebra"), &json!(true)).unwrap(), Value::Bool(true));
    assert!(value_from_json(key("layout.zebra"), &json!("yes")).is_err());
    assert!(value_from_json(key("window.bar_type"), &json!("ribbon")).unwrap_err().contains("status_bar"));
    assert_eq!(
        value_from_json(key("colors.text"), &json!("#3b3025")).unwrap(),
        Value::Color(Color::Pair { light: "#3B3025".into(), dark: "#3B3025".into() })
    );
    assert_eq!(
        value_from_json(key("colors.text"), &json!({"light": "#111111", "dark": "#EEEEEE"})).unwrap(),
        Value::Color(Color::Pair { light: "#111111".into(), dark: "#EEEEEE".into() })
    );
    // The two forms of a color of the system: that of a file, that of theme_get.
    let accent = Value::Color(Color::System("accent".into()));
    assert_eq!(value_from_json(key("colors.text"), &json!("system.accent")).unwrap(), accent);
    assert_eq!(value_from_json(key("colors.text"), &json!({"system": "accent"})).unwrap(), accent);
    assert!(value_from_json(key("colors.text"), &json!({"light": "#111111"})).unwrap_err().contains("dark is missing"));
    assert_eq!(
        value_from_json(key("window.blocks"), &json!(["account", "|", "->", "|", "help"])).unwrap(),
        Value::Blocks(vec!["account".into(), "|".into(), "->".into(), "|".into(), "help".into()])
    );
    assert!(value_from_json(key("window.blocks"), &json!(["help", "help"])).unwrap_err().contains("twice"));
    assert!(value_from_json(key("reader.title_actions"), &json!(["flag", 3])).is_err());
    assert!(value_from_json(key("layout.zebra"), &json!(null)).is_err());
}

#[test]
fn the_cli_turns_toml_into_json() {
    assert_eq!(toml_text_to_json("24"), Some(json!(24)));
    assert_eq!(toml_text_to_json("true"), Some(json!(true)));
    assert_eq!(toml_text_to_json("\"#F6F0E4\""), Some(json!("#F6F0E4")));
    assert_eq!(toml_text_to_json("{ light = \"#F6F0E4\", dark = \"#221E18\" }"), Some(json!({"light": "#F6F0E4", "dark": "#221E18"})));
    assert_eq!(toml_text_to_json("[\"account\", \"help\"]"), Some(json!(["account", "help"])));
    assert_eq!(toml_text_to_json("Charter"), None, "a bare word is not TOML: the CLI sends it as a string");
}

// --- Text -------------------------------------------------------------------

const HAND: &str = "# My theme, written by hand.\nversion = 1\nextends = \"clean\"\n\n[layout]\n# taller rows\nrow_height = 30   # keep it\n# row_radius = 8\nzebra = true\n\n[colors]\nfuture_color = \"#000000\"\n";

#[test]
fn a_written_key_changes_in_place() {
    let out = set_values(HAND, &[(key("layout.row_height"), Value::Int(24))]).unwrap();
    assert_eq!(out, HAND.replace("row_height = 30", "row_height = 24"));
}

#[test]
fn a_commented_key_is_uncommented_where_it_is() {
    let out = set_values(HAND, &[(key("layout.row_radius"), Value::Int(12))]).unwrap();
    assert_eq!(out, HAND.replace("# row_radius = 8", "row_radius = 12"));
}

#[test]
fn a_missing_key_goes_to_the_end_of_its_table() {
    let out = set_values(HAND, &[(key("layout.avatars"), Value::Bool(true))]).unwrap();
    assert_eq!(out, HAND.replace("zebra = true\n", "zebra = true\navatars = true\n"));
    // The unknown key of a newer version stays.
    let out =
        set_values(HAND, &[(key("colors.text"), Value::Color(Color::Pair { light: "#111111".into(), dark: "#EEEEEE".into() }))]).unwrap();
    assert!(out.ends_with("future_color = \"#000000\"\ntext = { light = \"#111111\", dark = \"#EEEEEE\" }\n"), "{out}");
}

#[test]
fn a_missing_table_is_added() {
    let out = set_values(HAND, &[(key("motion.popup_ms"), Value::Int(40))]).unwrap();
    assert!(out.starts_with(HAND));
    assert!(out.ends_with("\n[motion]\npopup_ms = 40\n"), "{out}");
    let out = set_values("version = 1\nextends = \"clean\"", &[(key("layout.zebra"), Value::Bool(true))]).unwrap();
    assert_eq!(out, "version = 1\nextends = \"clean\"\n\n[layout]\nzebra = true\n");
}

#[test]
fn several_values_at_once() {
    let out = set_values(
        HAND,
        &[(key("layout.row_height"), Value::Int(20)), (key("layout.row_radius"), Value::Int(4)), (key("motion.sidebar_ms"), Value::Int(0))],
    )
    .unwrap();
    let layer = parse("x", &out).unwrap();
    assert_eq!(layer.values["layout.row_height"], Value::Int(20));
    assert_eq!(layer.values["layout.row_radius"], Value::Int(4));
    assert_eq!(layer.values["motion.sidebar_ms"], Value::Int(0));
    assert_eq!(layer.values["layout.zebra"], Value::Bool(true));
    assert!(out.contains("# taller rows\nrow_height = 20   # keep it\n"));
}

#[test]
fn a_table_written_otherwise_goes_through_the_document() {
    // Dotted keys at the root: no section to find, the document does it.
    let text = "version = 1\nextends = \"clean\"\nlayout.zebra = true\n";
    let out = set_values(text, &[(key("layout.row_height"), Value::Int(22))]).unwrap();
    let layer = parse("x", &out).unwrap();
    assert_eq!(layer.values["layout.row_height"], Value::Int(22));
    assert_eq!(layer.values["layout.zebra"], Value::Bool(true));
}

#[test]
fn unsetting_comments_the_line_out_at_the_parent_value() {
    let parent = builtin("clean").unwrap();
    let out = unset_values(HAND, &[key("layout.row_height")], parent).unwrap();
    assert_eq!(out, HAND.replace("row_height = 30   # keep it", "# row_height = 30   # keep it"));
    let out = unset_values(HAND, &[key("layout.zebra")], parent).unwrap();
    assert_eq!(out, HAND.replace("zebra = true", "# zebra = false"));
    // A key not written: nothing changes.
    assert_eq!(unset_values(HAND, &[key("layout.avatars")], parent).unwrap(), HAND);
    // Then set again: the commented line takes the value back.
    let again = set_values(&out, &[(key("layout.zebra"), Value::Bool(true))]).unwrap();
    assert_eq!(again, HAND);
}

#[test]
fn unsetting_a_value_on_several_lines() {
    let text = "version = 1\nextends = \"clean\"\n\n[window]\nblocks = [\n  \"account\",\n  \"help\",\n]\nbar_line = false\n";
    let out = unset_values(text, &[key("window.blocks")], builtin("clean").unwrap()).unwrap();
    assert!(out.contains("# blocks = [\"account\", \"folder\""), "{out}");
    assert!(out.contains("bar_line = false\n"));
    assert!(!parse("x", &out).unwrap().values.contains_key("window.blocks"));
}

#[test]
fn the_root_keys_are_set_in_place_or_after_extends() {
    let out = set_top(HAND, "name", "Sépia \"du soir\"").unwrap();
    assert_eq!(out, HAND.replace("extends = \"clean\"\n", "extends = \"clean\"\nname = \"Sépia \\\"du soir\\\"\"\n"));
    let again = set_top(&out, "name", "Ambre").unwrap();
    assert!(again.contains("extends = \"clean\"\nname = \"Ambre\"\n[layout]") || again.contains("name = \"Ambre\"\n"));
    assert_eq!(parse("x", &again).unwrap().display_name.unwrap().0, "Ambre");
    let out = set_top(HAND, "extends", "geek").unwrap();
    assert_eq!(out, HAND.replace("extends = \"clean\"", "extends = \"geek\""));
    // No version nor extends: before the first table.
    let out = set_top("# hi\n[layout]\nzebra = true\n", "extends", "clean").unwrap();
    assert_eq!(out, "# hi\nextends = \"clean\"\n[layout]\nzebra = true\n");
    assert_eq!(set_top("", "name", "A").unwrap(), "name = \"A\"\n");
}

#[test]
fn a_new_file_lists_every_key_and_each_one_can_be_set() {
    let values = builtin("clean").unwrap();
    let text = new_theme_file("mine", "Mine", "clean", values);
    let layer = parse("mine", &text).unwrap();
    assert!(layer.values.is_empty());
    assert_eq!(layer.display_name.unwrap().0, "Mine");
    // Every key of the catalog takes the place of its commented line.
    for k in KEYS {
        let v = builtin("geek").unwrap()[&k.dotted()].clone();
        let out = set_values(&text, &[(k, v.clone())]).unwrap();
        assert_eq!(out.lines().count(), text.lines().count(), "{} added a line", k.dotted());
        assert_eq!(parse("mine", &out).unwrap().values[&k.dotted()], v);
        let back = unset_values(&out, &[k], values).unwrap();
        assert_eq!(back, text, "{} does not come back", k.dotted());
    }
}

// --- The directory: create, duplicate -----------------------------------------

#[test]
fn creating_a_theme() {
    let d = Dir::new();
    let mut set = d.set("clean");
    let (name, events) = set.create("Sépia du soir", "clean").unwrap();
    assert_eq!(name, "sepia-du-soir");
    assert_eq!(themes_changed(&events), vec!["sepia-du-soir"]);
    let layer = parse(&name, &d.read(&name)).unwrap();
    assert!(layer.values.is_empty());
    assert_eq!(layer.extends.unwrap().0, "clean");
    assert_eq!(set.display_name(&name), "Sépia du soir");
    assert_eq!(set.view_of(&name).unwrap().display_name, "Sépia du soir");
    // Not applied.
    assert_eq!(set.applied().name, "clean");
    // Same name, other case or accents: taken.
    assert_eq!(set.create("sepia DU soir", "geek").unwrap_err(), EditError::NameTaken("sepia DU soir".into()));
    assert_eq!(set.create("Clean", "geek").unwrap_err(), EditError::NameTaken("Clean".into()));
    assert!(matches!(set.create("", "geek").unwrap_err(), EditError::NameInvalid(_)));
    assert_eq!(set.create("Other", "nowhere").unwrap_err(), EditError::Unknown("nowhere".into()));
    // Another name that gives the same file name: a suffix.
    let (other, _) = set.create("Sépia: du soir", "geek").unwrap();
    assert_eq!(other, "sepia-du-soir-2");
    let (mine, _) = set.create("Regular theme", "regular").unwrap();
    assert_eq!(mine, "regular-theme");
}

#[test]
fn the_file_of_a_name_of_a_builtin_theme_gets_a_suffix() {
    let d = Dir::new();
    let mut set = d.set("clean");
    // « Geek. » is not the displayed name Geek, but its file would be geek.
    let (name, _) = set.create("Geek.", "geek").unwrap();
    assert_eq!(name, "geek-2");
}

#[test]
fn duplicating_a_builtin_theme_extends_it() {
    let d = Dir::new();
    let mut set = d.set("clean");
    let (name, _) = set.duplicate("regular", "Copy of Regular").unwrap();
    assert_eq!(set.parent(&name).unwrap(), "regular");
    assert_eq!(set.resolve(&name).unwrap().values, *builtin("regular").unwrap());
}

#[test]
fn duplicating_a_theme_of_the_user_copies_its_file() {
    let d = Dir::new();
    d.write("base", "version = 1\nextends = \"clean\"\nname = \"Base\"\n# a comment\n[layout]\nzebra = true\n[colors]\nfuture = 1\n");
    d.write("mine", "version = 1\nextends = \"base\"\nname = \"Mine\"\n[layout]\nrow_height = 22\n");
    let mut set = d.set("clean");
    let (copy, _) = set.duplicate("mine", "Mine again").unwrap();
    assert_eq!(copy, "mine-again");
    assert_eq!(d.read("mine-again"), d.read("mine").replace("name = \"Mine\"", "name = \"Mine again\""));
    // Same parent as the original, not the original.
    assert_eq!(set.parent("mine-again").unwrap(), "base");
    let (copy, _) = set.duplicate("base", "Base 2").unwrap();
    assert!(d.read(&copy).contains("# a comment\n") && d.read(&copy).contains("future = 1"));
    assert_eq!(set.duplicate("mine", "Base").unwrap_err(), EditError::NameTaken("Base".into()));
}

// --- Set, unset ---------------------------------------------------------------

#[test]
fn setting_values_writes_the_file_and_tells() {
    let d = Dir::new();
    let mut set = d.set("clean");
    let (name, _) = set.create("Mine", "clean").unwrap();
    let (child, _) = set.create("Child", &name).unwrap();
    let events = set
        .set(&name, &[("layout.row_height".into(), json!(22)), ("colors.text".into(), json!({"light": "#111111", "dark": "#EEEEEE"}))])
        .unwrap();
    // The theme and the one that extends it; not the theme in effect.
    assert_eq!(themes_changed(&events), vec![child.clone(), name.clone()]);
    assert!(!events.iter().any(|e| matches!(e, nm_api::Event::ThemeChanged {})));
    let view = set.view_of(&name).unwrap();
    assert_eq!(view.layout.row_height, 22);
    assert_eq!(view.origins["layout.row_height"], name);
    assert_eq!(view.origins["layout.zebra"], "clean");
    assert_eq!(set.view_of(&child).unwrap().layout.row_height, 22);
    // The file read back by the watch changes nothing more.
    assert!(set.reload(false).is_empty());
    // The file keeps its other lines: 2 lines changed of a whole file.
    let text = d.read(&name);
    assert!(text.contains("\nrow_height = 22\n") && text.contains("# row_radius = 8\n"));
}

#[test]
fn setting_the_theme_in_effect_says_theme_changed() {
    let d = Dir::new();
    d.write("mine", "version = 1\nextends = \"clean\"\n");
    let mut set = d.set("mine");
    let events = set.set("mine", &[("layout.zebra".into(), json!(true))]).unwrap();
    assert!(events.iter().any(|e| matches!(e, nm_api::Event::ThemeChanged {})));
    assert_eq!(set.view().layout.zebra, true);
}

#[test]
fn a_value_refused_writes_nothing() {
    let d = Dir::new();
    d.write("mine", "version = 1\nextends = \"clean\"\n");
    let mut set = d.set("clean");
    let before = d.read("mine");
    let e = set.set("mine", &[("layout.zebra".into(), json!(true)), ("layout.row_height".into(), json!(400))]).unwrap_err();
    assert_eq!(e, EditError::ValueInvalid { key: "layout.row_height".into(), detail: "must be from 14 to 48".into() });
    assert_eq!(d.read("mine"), before, "all or nothing");
    let e = set.set("mine", &[("layout.nothing".into(), json!(1))]).unwrap_err();
    assert!(matches!(e, EditError::ValueInvalid { .. }));
}

#[test]
fn a_builtin_or_refused_theme_is_not_written() {
    let d = Dir::new();
    d.write("broken", "version = 1\nextends = \"clean\"\n[layout]\nzebra = 7\n");
    let mut set = d.set("clean");
    assert_eq!(set.set("clean", &[("layout.zebra".into(), json!(true))]).unwrap_err(), EditError::BuiltinReadonly("clean".into()));
    assert_eq!(set.unset("geek", &["layout.zebra".into()]).unwrap_err(), EditError::BuiltinReadonly("geek".into()));
    assert!(matches!(set.set("broken", &[("layout.zebra".into(), json!(true))]).unwrap_err(), EditError::FileInvalid { .. }));
    assert_eq!(set.set("ghost", &[]).unwrap_err(), EditError::Unknown("ghost".into()));
    assert!(!d.exists("clean"));
}

#[test]
fn unsetting_brings_the_value_of_the_parent_back() {
    let d = Dir::new();
    d.write("base", "version = 1\nextends = \"clean\"\n[layout]\nrow_height = 26\n");
    d.write("mine", "version = 1\nextends = \"base\"\n[layout]\nrow_height = 20\n");
    let mut set = d.set("clean");
    set.unset("mine", &["layout.row_height".into()]).unwrap();
    assert_eq!(d.read("mine"), "version = 1\nextends = \"base\"\n[layout]\n# row_height = 26\n");
    let view = set.view_of("mine").unwrap();
    assert_eq!(view.layout.row_height, 26);
    assert_eq!(view.origins["layout.row_height"], "base");
}

#[test]
fn a_hand_change_made_meanwhile_is_kept() {
    let d = Dir::new();
    let mut set = d.set("clean");
    let (name, _) = set.create("Mine", "clean").unwrap();
    // The user edits the file while the editor is open; the set has not
    // read it yet.
    let by_hand = d.read(&name).replace("# zebra = false", "zebra = true");
    d.write(&name, &by_hand);
    set.set(&name, &[("layout.row_height".into(), json!(22))]).unwrap();
    let layer = parse(&name, &d.read(&name)).unwrap();
    assert_eq!(layer.values["layout.zebra"], Value::Bool(true));
    assert_eq!(layer.values["layout.row_height"], Value::Int(22));
}

// --- Rename, delete -------------------------------------------------------------

#[test]
fn renaming_moves_the_file_and_what_names_it() {
    let d = Dir::new();
    let mut set = d.set("clean");
    let (name, _) = set.create("Sépia", "clean").unwrap();
    let (child, _) = set.create("Sépia clair", &name).unwrap();
    set.set(&name, &[("layout.zebra".into(), json!(true))]).unwrap();
    set.set_selected(&name);
    let mut selected = Vec::new();
    let (new, events) = set.rename(&name, "Ambre", &mut recorder(&mut selected)).unwrap();
    assert_eq!(new, "ambre");
    assert!(!d.exists("sepia") && d.exists("ambre"));
    assert!(d.read("ambre").contains("name = \"Ambre\"") && d.read("ambre").contains("\nzebra = true\n"));
    assert_eq!(set.parent(&child).unwrap(), "ambre");
    assert_eq!(selected, vec!["ambre"]);
    assert_eq!(set.selected(), "ambre");
    assert_eq!(set.applied().name, "ambre");
    assert!(set.view().layout.zebra);
    assert!(themes_changed(&events).contains(&"sepia".to_string()) && themes_changed(&events).contains(&"ambre".to_string()));
    // A new case only: the file stays, its name line changes.
    let (same, _) = set.rename("ambre", "AMBRE", &mut recorder(&mut selected)).unwrap();
    assert_eq!(same, "ambre");
    assert_eq!(set.display_name("ambre"), "AMBRE");
    assert_eq!(selected.len(), 1, "ui.theme not written again");
    assert_eq!(set.rename("ambre", "Sépia clair", &mut recorder(&mut selected)).unwrap_err(), EditError::NameTaken("Sépia clair".into()));
    assert_eq!(set.rename("geek", "Mine", &mut recorder(&mut selected)).unwrap_err(), EditError::BuiltinReadonly("geek".into()));
}

#[test]
fn deleting_puts_the_file_in_the_trash() {
    let d = Dir::new();
    let mut set = d.set("clean");
    let (name, _) = set.create("Mine", "geek").unwrap();
    let (child, _) = set.create("Child", &name).unwrap();
    let mut selected = Vec::new();
    assert_eq!(set.delete(&name, &d.trash, &mut recorder(&mut selected)).unwrap_err(), EditError::HasChildren(vec!["Child".into()]));
    set.set_selected(&child);
    let events = set.delete(&child, &d.trash, &mut recorder(&mut selected)).unwrap();
    // The theme in effect gave way to its parent first.
    assert_eq!(selected, vec![name.clone()]);
    assert_eq!(set.applied().name, name);
    assert!(themes_changed(&events).contains(&child));
    assert!(!d.exists(&child));
    assert!(d.trash.join("child.toml").exists());
    // Another file of the same name in the Trash: the Finder's way.
    let (again, _) = set.create("Child", &name).unwrap();
    set.delete(&again, &d.trash, &mut recorder(&mut selected)).unwrap();
    assert!(d.trash.join("child 2.toml").exists());
    assert_eq!(set.delete("clean", &d.trash, &mut recorder(&mut selected)).unwrap_err(), EditError::BuiltinReadonly("clean".into()));
    // A refused file can be deleted.
    d.write("broken", "zebra =");
    set.reload(false);
    set.delete("broken", &d.trash, &mut recorder(&mut selected)).unwrap();
}

// --- Export, import -------------------------------------------------------------

#[test]
fn exporting_and_importing_give_the_same_theme() {
    let d = Dir::new();
    d.write("base", "version = 1\nextends = \"regular\"\nname = \"Base\"\n[layout]\nzebra = false\nrow_height = 30\n");
    d.write("mine", "version = 1\nextends = \"base\"\nname = \"Mine\"\n# kept\n[layout]\nrow_height = 22\n");
    let set = d.set("clean");
    let plain = set.export("mine", false).unwrap();
    assert_eq!(plain.text, d.read("mine"));
    assert_eq!(plain.file_name, "mine.toml");
    let flat = set.export("mine", true).unwrap();
    let layer = parse("x", &flat.text).unwrap();
    assert_eq!(layer.extends.unwrap().0, "regular");
    assert_eq!(layer.values.len(), 2, "only what the chain sets above regular: {:?}", layer.values);
    // A theme whose parent is built in: as it is, flattened or not.
    assert_eq!(set.export("base", true).unwrap().text, d.read("base"));
    assert_eq!(set.export("geek", false).unwrap().text, template("geek").unwrap());

    // Received elsewhere: the same values, under a free name.
    let other = Dir::new();
    let mut there = other.set("clean");
    let (name, _) = there.import(&flat.text, "mine.toml").unwrap();
    assert_eq!(name, "mine");
    assert_eq!(there.resolve("mine").unwrap().values, set.resolve("mine").unwrap().values);
    let (again, _) = there.import(&flat.text, "mine.toml").unwrap();
    assert_eq!(again, "mine-2");
    assert_eq!(there.display_name(&again), "Mine (2)");
}

#[test]
fn importing_checks_the_file() {
    let d = Dir::new();
    let mut set = d.set("clean");
    assert!(matches!(set.import("zebra =", "x.toml").unwrap_err(), EditError::ImportInvalid(m) if m.starts_with("line 1")));
    assert_eq!(set.import("extends = \"elsewhere\"\n", "x.toml").unwrap_err(), EditError::Unknown("elsewhere".into()));
    assert!(matches!(set.import(&"#".repeat(70 * 1024), "x.toml").unwrap_err(), EditError::ImportInvalid(_)));
    // A file of a built-in theme from before: it extends that theme, and is
    // named after its file.
    let (name, _) = set.import("[layout]\nzebra = true\n", "regular.toml").unwrap();
    assert_eq!(set.parent(&name).unwrap(), "regular");
    // « regular » is Regular, case aside: the next name free.
    assert_eq!(set.display_name(&name), "regular (2)");
    assert_eq!(name, "regular-2");
    // Without extends nor a known name: the default theme, with a warning.
    // Remote images loaded by themselves are the user's own choice: an
    // imported theme never brings them (even via dotted/inline TOML or by
    // extending a local theme that has `"all"`), and the file on disk does
    // not keep `"all"`; the local ones, yes.
    let (name, _) = set.import("[reader]\nimages = \"all\"\n", "nosy.toml").unwrap();
    assert_eq!(set.resolve(&name).unwrap().values["reader.images"], Value::Text("on_demand".into()));
    assert!(!d.read(&name).contains("\"all\""));
    let (dotted, _) = set.import("reader.images = \"all\"\n", "dotted.toml").unwrap();
    assert_eq!(set.resolve(&dotted).unwrap().values["reader.images"], Value::Text("on_demand".into()));
    assert!(!d.read(&dotted).contains("\"all\""));
    let (inline, _) = set.import("reader = { images = \"all\" }\n", "inline.toml").unwrap();
    assert_eq!(set.resolve(&inline).unwrap().values["reader.images"], Value::Text("on_demand".into()));
    assert!(!d.read(&inline).contains("\"all\""));
    // A local user theme with `"all"`, extended by an imported theme that
    // omits `reader.images`: the import still resolves to `"on_demand"`.
    d.write("local-all", "extends = \"clean\"\n[reader]\nimages = \"all\"\n");
    set.reload(false);
    let (child, _) = set.import("extends = \"local-all\"\n[layout]\nzebra = true\n", "child.toml").unwrap();
    assert_eq!(set.resolve(&child).unwrap().values["reader.images"], Value::Text("on_demand".into()));
    let (name, _) = set.import("[reader]\nimages = \"local\"\n", "photos.toml").unwrap();
    assert_eq!(set.resolve(&name).unwrap().values["reader.images"], Value::Text("local".into()));
    let (name, _) = set.import("[layout]\nzebra = true\n", "Ma Couleur.toml").unwrap();
    assert_eq!(set.display_name(&name), "Ma Couleur");
    assert_eq!(set.parent(&name).unwrap(), DEFAULT_THEME);
}

// --- Migration --------------------------------------------------------------------

#[test]
fn an_untouched_file_of_a_builtin_theme_goes_to_the_trash() {
    let d = Dir::new();
    d.write("clean", &template("clean").unwrap());
    let done = migrate_builtin_files(&d.themes, &d.trash);
    assert_eq!(done, vec![Ok(Migration { builtin: "clean".into(), name: None, display_name: None, refused: false })]);
    assert!(!d.exists("clean"));
    assert!(d.trash.join("clean.toml").exists());
}

#[test]
fn a_modified_file_of_a_builtin_theme_becomes_a_theme_of_the_user() {
    let d = Dir::new();
    let modified = template("clean").unwrap().replace("# zebra = false", "zebra = true");
    d.write("clean", &modified);
    d.write("child", "version = 1\nextends = \"clean\"\n[layout]\nrow_height = 22\n");
    d.write("taken", "version = 1\nextends = \"geek\"\nname = \"Clean (perso)\"\n");
    std::fs::write(d.themes.join("clean-perso.toml"), "extends = \"geek\"\n").unwrap();
    let done = migrate_builtin_files(&d.themes, &d.trash);
    let m = done[0].clone().unwrap();
    assert_eq!(m.name.as_deref(), Some("clean-perso-2"));
    assert_eq!(m.display_name.as_deref(), Some("Clean (perso) 2"));
    assert!(!m.refused);
    assert_eq!(m.notice().unwrap(), "Your changes to the theme clean are now the theme \u{201C}Clean (perso) 2\u{201D}");
    assert!(!d.exists("clean"));
    let mut set = d.set("clean-perso-2");
    let r = set.resolve("clean-perso-2").unwrap();
    assert_eq!(r.chain, vec!["clean-perso-2", "clean"]);
    assert_eq!(r.values["layout.zebra"], Value::Bool(true));
    // The theme that extended clean keeps the look it had.
    assert_eq!(set.parent("child").unwrap(), "clean-perso-2");
    assert_eq!(set.resolve("child").unwrap().values["layout.zebra"], Value::Bool(true));
    assert!(set.reload(false).is_empty());
}

#[test]
fn a_refused_file_of_a_builtin_theme_stays_refused_under_its_new_name() {
    let d = Dir::new();
    d.write("geek", "[layout]\nzebra = 7\n");
    let m = migrate_builtin_files(&d.themes, &d.trash)[0].clone().unwrap();
    assert!(m.refused);
    let set = d.set("clean");
    let entry = set.list().themes.into_iter().find(|t| t.name == "geek-perso").unwrap();
    assert!(entry.error.unwrap().message.contains("expected true or false"));
    assert!(d.read("geek-perso").starts_with("extends = \"geek\"\nname = \"Geek (perso)\"\n"));
}

#[test]
fn replace_theme_writes_ui_theme_only_when_it_names_the_old_one() {
    let tmp = tempfile::tempdir().unwrap();
    let config = tmp.path().join("config.toml");
    std::fs::write(&config, "# mine\n[ui]\ntheme = \"clean\"   # chosen\n").unwrap();
    assert!(!crate::config_write::replace_theme(&config, "geek", "x").unwrap());
    assert!(crate::config_write::replace_theme(&config, "clean", "clean-perso").unwrap());
    assert_eq!(std::fs::read_to_string(&config).unwrap(), "# mine\n[ui]\ntheme = \"clean-perso\"   # chosen\n");
    assert!(!crate::config_write::replace_theme(Path::new("/nonexistent/config.toml"), "a", "b").unwrap());
}
