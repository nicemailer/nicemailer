//! Tests of the themes (`themes.md`, section 11).

use super::catalog::{BUILTINS, DEFAULT_THEME, KEYS};
use super::*;

fn ok(name: &str, text: &str) -> Layer {
    parse(name, text).unwrap_or_else(|p| panic!("refused: {p}"))
}

/// The problem refusing `text` as the theme `name`, which must say `says`,
/// on `line`.
fn refused(name: &str, text: &str, line: Option<u32>, says: &str) -> Problem {
    let p = parse(name, text).expect_err("accepted");
    assert!(p.to_string().contains(says), "{p}");
    assert_eq!(p.file, file_label(name));
    assert_eq!(p.line, line, "{p}");
    p
}

fn layers(files: &[(&str, &str)]) -> BTreeMap<String, Layer> {
    files.iter().map(|(n, t)| (n.to_string(), ok(n, t))).collect()
}

fn color(values: &Values, key: &str) -> Color {
    match &values[key] {
        Value::Color(c) => c.clone(),
        other => panic!("{key}: {other:?}"),
    }
}

fn pair(light: &str, dark: &str) -> Color {
    Color::Pair { light: light.into(), dark: dark.into() }
}

// --- The built-in themes ---------------------------------------------------

#[test]
fn each_builtin_theme_gives_every_key_a_value() {
    for name in BUILTINS {
        let values = builtin(name).unwrap();
        for key in KEYS {
            assert!(values.contains_key(&key.dotted()), "{name}: {}", key.dotted());
        }
        assert_eq!(values.len(), KEYS.len(), "{name} has keys outside the catalog");
    }
}

#[test]
fn a_builtin_theme_resolves_alone() {
    for name in BUILTINS {
        let r = resolve(name, &BTreeMap::new()).unwrap();
        assert_eq!(r.chain, vec![name.to_string()]);
        assert_eq!(&r.values, builtin(name).unwrap());
        assert!(r.warnings.is_empty());
    }
}

#[test]
fn clean_regular_and_minimal_are_readable() {
    // `themes.md`, section 6.5: the shipped themes reach WCAG AA. regular
    // uses the colors of macOS for its texts, which are not checked.
    for name in ["clean", "regular", "minimal"] {
        let w = contrast_warnings(name, builtin(name).unwrap());
        assert!(w.is_empty(), "{name}: {w:?}");
    }
}

#[test]
fn geek_is_readable_too() {
    // Its secondary text (dates, counts) was below AA on its background
    // (3.3:1 light, 3.6:1 dark); darkened in November 2026, it reaches it.
    let w = contrast_warnings("geek", builtin("geek").unwrap());
    assert!(w.is_empty(), "{w:?}");
}

#[test]
fn the_values_of_the_specification() {
    // A few values of `themes.md`, section 6, one per table, read from the
    // embedded files.
    let geek = builtin("geek").unwrap();
    assert_eq!(geek["layout.row_height"], Value::Int(20));
    assert_eq!(geek["window.title_bar"], Value::Text("merged".into()));
    assert_eq!(color(geek, "colors.selection"), pair("#D3E0CE", "#33432F"));
    let clean = builtin("clean").unwrap();
    assert_eq!(clean["motion.sidebar_ms"], Value::Int(120));
    assert_eq!(clean["window.key_hints"], Value::Bool(false));
    assert_eq!(clean["fonts.interface"], Value::Text("system".into()));
    let regular = builtin("regular").unwrap();
    assert_eq!(regular["window.bar_type"], Value::Text("toolbar".into()));
    assert_eq!(color(regular, "colors.unread"), Color::System("accent".into()));
    assert_eq!(regular["layout.avatars"], Value::Bool(true));
    // Attachments: tiles in geek, a row each in clean and regular.
    assert_eq!(geek["layout.attachments"], Value::Text("tiles".into()));
    assert_eq!(clean["layout.attachments"], Value::Text("rows".into()));
    assert_eq!(regular["layout.attachments"], Value::Text("rows".into()));
    // [reader] (section 6.6): text in geek, HTML in clean and regular.
    assert_eq!(geek["reader.body_format"], Value::Text("text".into()));
    assert_eq!(clean["reader.body_format"], Value::Text("html".into()));
    assert_eq!(regular["reader.body_format"], Value::Text("html".into()));
    // The title line's controls, same list in every built-in theme.
    let actions = vec!["folder_name", "show_all", "pixels", "unsubscribed", "move_todo", "move_waiting",
                       "move_archive", "|", "reply_all", "reply_sender", "forward", "unsubscribe", "flag",
                       "text_or_html"]
        .into_iter().map(String::from).collect::<Vec<_>>();
    assert_eq!(geek["reader.title_actions"], Value::Names(actions.clone()));
    assert_eq!(clean["reader.title_actions"], Value::Names(actions));
    // The buttons at their size, always shown.
    assert_eq!(geek["reader.title_button_size"], Value::Text("medium".into()));
    assert_eq!(regular["reader.title_button_visibility"], Value::Text("always".into()));
    // The mail's subject on the big line, the private title small above.
    for t in [&geek, &regular, &clean] {
        assert_eq!(t["reader.title_text"], Value::Text("subject".into()));
        // The sheets of the newsletters let the palette show, light or dark.
        assert_eq!(t["reader.transparent_background"], Value::Text("always".into()));
    }
    match &regular["window.blocks"] {
        Value::Blocks(b) => assert_eq!(b.first().map(String::as_str), Some("account")),
        other => panic!("{other:?}"),
    }
}

#[test]
fn minimal_is_clean_but_for_its_own_keys() {
    // `themes.md`, "Thème minimal": every key of clean, except these.
    let clean = builtin("clean").unwrap();
    let minimal = builtin("minimal").unwrap();
    let own: BTreeMap<&str, Value> = [
        ("window.bar_size", Value::Text("small".into())),
        ("window.bar_height", Value::Int(30)),
        ("window.key_hints", Value::Bool(true)),
        ("fonts.interface", Value::Text("iA Writer Mono V".into())),
        ("fonts.reading", Value::Text("iA Writer Mono V".into())),
        ("layout.reader_max_width", Value::Int(760)),
        ("motion.sidebar_ms", Value::Int(0)),
        ("motion.popup_ms", Value::Int(0)),
        ("reader.body_format", Value::Text("text".into())),
    ]
    .into_iter()
    .collect();
    for key in KEYS {
        let k = key.dotted();
        match own.get(k.as_str()) {
            Some(v) => {
                assert_eq!(&minimal[&k], v, "{k}");
                assert_ne!(minimal[&k], clean[&k], "{k} is the same as in clean: not one of minimal's own");
            }
            None => assert_eq!(minimal[&k], clean[&k], "{k}"),
        }
    }
    // The red, yellow and green buttons in the bar, as in clean.
    assert_eq!(minimal["window.title_bar"], Value::Text("merged".into()));
}

// --- Reading a file --------------------------------------------------------

#[test]
fn an_empty_file_says_nothing() {
    let l = ok("mine", "");
    assert!(l.values.is_empty() && l.extends.is_none() && l.warnings.is_empty());
    assert!(ok("mine", "version = 1\n").values.is_empty());
}

#[test]
fn the_forms_of_a_color() {
    let l = ok(
        "mine",
        "[colors]\ntext = \"#abcdef\"\nmuted = \"#AbCdEf80\"\nbackground = { light = \"#ffffff\", dark = \"#000000\" }\naccent = \"system.accent\"\n\
         [colors.flag]\nlight = \"#111111\"\ndark = \"#222222\"\n",
    );
    assert_eq!(color(&l.values, "colors.text"), pair("#ABCDEF", "#ABCDEF"));
    assert_eq!(color(&l.values, "colors.muted"), pair("#ABCDEF80", "#ABCDEF80"));
    assert_eq!(color(&l.values, "colors.background"), pair("#FFFFFF", "#000000"));
    assert_eq!(color(&l.values, "colors.accent"), Color::System("accent".into()));
    assert_eq!(color(&l.values, "colors.flag"), pair("#111111", "#222222"));
}

#[test]
fn a_wrong_color_is_refused_with_its_line() {
    refused("mine", "[colors]\ntext = \"red\"\n", Some(2), "expected \"#RRGGBB\"");
    refused("mine", "[colors]\ntext = \"#abc\"\n", Some(2), "expected \"#RRGGBB\"");
    refused("mine", "\n[colors]\ntext = \"system.pink\"\n", Some(3), "unknown color of the system");
    refused("mine", "[colors]\ntext = { light = \"#ffffff\" }\n", Some(2), "dark is missing");
    refused("mine", "[colors]\ntext = { light = \"#ffffff\", dark = \"system.label\" }\n", Some(2), "dark: expected");
    refused("mine", "[colors]\ntext = { light = \"#ffffff\", dark = \"#000000\", hover = \"#111111\" }\n", Some(2), "unknown key hover");
    refused("mine", "[colors]\ntext = 3\n", Some(2), "expected");
}

#[test]
fn numbers_choices_and_switches_are_checked() {
    let l = ok("mine", "[fonts]\nreading_scale = 1\n[layout]\nreader_max_width = 0\n");
    assert_eq!(l.values["fonts.reading_scale"], Value::Float(1.0));
    assert_eq!(l.values["layout.reader_max_width"], Value::Int(0));
    refused("mine", "[fonts]\nreading_scale = 3.0\n", Some(2), "must be from 0.75 to 1.5");
    refused("mine", "[layout]\nrow_height = 100\n", Some(2), "must be from 14 to 48");
    refused("mine", "[layout]\nrow_height = 20.5\n", Some(2), "expected an integer");
    refused("mine", "[layout]\nreader_max_width = 100\n", Some(2), "must be 0, or from 320 to 1200");
    // The size of the bar: three sizes, as in a Mac app.
    let l = ok("mine", "[window]\nbar_size = \"large\"\n");
    assert_eq!(l.values["window.bar_size"], Value::Text("large".into()));
    refused("mine", "[window]\nbar_size = \"huge\"\n", Some(2), "must be one of: small, medium, large");
    // The room around the subject of the reader: 0 (geek) to 32.
    let l = ok("mine", "[layout]\nreader_title_padding = 32\n");
    assert_eq!(l.values["layout.reader_title_padding"], Value::Int(32));
    refused("mine", "[layout]\nreader_title_padding = 40\n", Some(2), "must be from 0 to 32");
    refused("mine", "[layout]\nzebra = \"yes\"\n", Some(2), "expected true or false");
    refused("mine", "[window]\nbar_type = \"ribbon\"\n", Some(2), "must be one of: status_bar, toolbar");
    refused("mine", "[window]\ndefault_columns = 4\n", Some(2), "must be from 1 to 3");
    // The smallest text of a mail in HTML: 0 (none), or 6 to 24.
    let l = ok("mine", "[reader]\nhtml_min_font_size = 0\n");
    assert_eq!(l.values["reader.html_min_font_size"], Value::Int(0));
    let l = ok("mine", "[reader]\nhtml_min_font_size = 14\n");
    assert_eq!(l.values["reader.html_min_font_size"], Value::Int(14));
    refused("mine", "[reader]\nhtml_min_font_size = 4\n", Some(2), "must be 0, or from 6 to 24");
    // The list of mails on one line or three (v l).
    let l = ok("mine", "[window]\nlist_layout = \"stacked\"\n");
    assert_eq!(l.values["window.list_layout"], Value::Text("stacked".into()));
    refused("mine", "[window]\nlist_layout = \"cards\"\n", Some(2), "must be one of: columns, stacked");
}

#[test]
fn a_font_is_a_name() {
    let l = ok("mine", "[fonts]\nreading = \"  Charter \"\ninterface = \"system-rounded\"\n");
    assert_eq!(l.values["fonts.reading"], Value::Text("Charter".into()));
    refused("mine", "[fonts]\nreading = \"\"\n", Some(2), "expected the name of a font");
    refused("mine", "[fonts]\nreading = 12\n", Some(2), "expected the name of a font");
}

#[test]
fn the_blocks_are_known_and_listed_once() {
    let l = ok("mine", "[window]\nblocks = [\"account\", \"|\", \"folder\", \"|\", \"->\", \"help\"]\n");
    assert_eq!(l.values["window.blocks"], Value::Blocks(vec!["account".into(), "|".into(), "folder".into(), "|".into(), "->".into(), "help".into()]));
    // An empty list hides every block: the keys still work.
    assert_eq!(ok("mine", "[window]\nblocks = []\n").values["window.blocks"], Value::Blocks(vec![]));
    refused("mine", "[window]\nblocks = [\"account\", \"weather\"]\n", Some(2), "unknown block \"weather\"");
    refused("mine", "[window]\nblocks = [\"account\", \"account\"]\n", Some(2), "listed twice");
    refused("mine", "[window]\nblocks = [\"->\", \"help\", \"->\"]\n", Some(2), "listed twice");
    refused("mine", "[window]\nblocks = \"account\"\n", Some(2), "expected a list of blocks");
}

#[test]
fn the_title_actions_are_known_and_listed_once() {
    let l = ok("mine", "[reader]\ntitle_actions = [\"flag\", \"text_or_html\"]\n");
    assert_eq!(l.values["reader.title_actions"], Value::Names(vec!["flag".into(), "text_or_html".into()]));
    // An empty list hides every control of the title line: the keys still work.
    assert_eq!(ok("mine", "[reader]\ntitle_actions = []\n").values["reader.title_actions"], Value::Names(vec![]));
    refused("mine", "[reader]\ntitle_actions = [\"flag\", \"reply\"]\n", Some(2), "unknown name \"reply\"");
    refused("mine", "[reader]\ntitle_actions = [\"flag\", \"flag\"]\n", Some(2), "listed twice");
    refused("mine", "[reader]\ntitle_actions = \"flag\"\n", Some(2), "expected a list of names");
}

#[test]
fn the_title_actions_take_moves_and_gaps() {
    // A gap may come back, a move to each folder of the workflow is a name.
    let l = ok("mine", "[reader]\ntitle_actions = [\"move_todo\", \"|\", \"move_banned\", \"|\", \"flag\"]\n");
    let names = ["move_todo", "|", "move_banned", "|", "flag"].map(String::from).to_vec();
    assert_eq!(l.values["reader.title_actions"], Value::Names(names));
    // A move to a folder that is no target is refused.
    refused("mine", "[reader]\ntitle_actions = [\"move_sent\"]\n", Some(2), "unknown name \"move_sent\"");
}

#[test]
fn the_title_actions_take_one_spring() {
    // The folder's name kept after the subject, the buttons at the right end.
    let l = ok("mine", "[reader]\ntitle_actions = [\"folder_name\", \"->\", \"move_todo\", \"|\", \"flag\"]\n");
    let names = ["folder_name", "->", "move_todo", "|", "flag"].map(String::from).to_vec();
    assert_eq!(l.values["reader.title_actions"], Value::Names(names));
    refused("mine", "[reader]\ntitle_actions = [\"->\", \"flag\", \"->\"]\n", Some(2), "spring \"->\" is listed twice");
    refused("mine", "[reader]\ntitle_actions = [\"=>\"]\n", Some(2), "the spring \"->\"");
}

#[test]
fn the_title_buttons_have_three_sizes() {
    for size in ["small", "medium", "large"] {
        let l = ok("mine", &format!("[reader]\ntitle_button_size = \"{size}\"\n"));
        assert_eq!(l.values["reader.title_button_size"], Value::Text(size.into()));
    }
    refused("mine", "[reader]\ntitle_button_size = \"huge\"\n", Some(2), "small");
}

#[test]
fn the_title_buttons_show_always_dimmed_or_on_hover() {
    for visibility in ["always", "dimmed", "on_hover"] {
        let l = ok("mine", &format!("[reader]\ntitle_button_visibility = \"{visibility}\"\n"));
        assert_eq!(l.values["reader.title_button_visibility"], Value::Text(visibility.into()));
    }
    // The boolean of the first draft is no value of the choice.
    refused("mine", "[reader]\ntitle_button_visibility = true\n", Some(2), "dimmed");
}

#[test]
fn the_sheet_of_a_mail_is_transparent_always_in_the_dark_or_never() {
    for when in ["always", "dark_only", "never"] {
        let l = ok("mine", &format!("[reader]\ntransparent_background = \"{when}\"\n"));
        assert_eq!(l.values["reader.transparent_background"], Value::Text(when.into()));
    }
    // A boolean is no value of the choice: the error names the choices.
    refused("mine", "[reader]\ntransparent_background = true\n", Some(2), "dark_only");
}

#[test]
fn the_big_title_is_the_subject_or_the_private_title() {
    for text in ["subject", "private_title"] {
        let l = ok("mine", &format!("[reader]\ntitle_text = \"{text}\"\n"));
        assert_eq!(l.values["reader.title_text"], Value::Text(text.into()));
    }
    // The error names the choices, so that a typo is found at once.
    refused("mine", "[reader]\ntitle_text = \"custom_subject\"\n", Some(2), "private_title");
}

#[test]
fn unknown_keys_are_warnings_unknown_tables_errors() {
    let l = ok("mine", "turbo = true\n[layout]\nwobble = 3\nzebra = true\n");
    let keys: Vec<_> = l.warnings.iter().map(|w| (w.key.clone().unwrap(), w.line)).collect();
    assert_eq!(keys, vec![("turbo".to_string(), Some(1)), ("layout.wobble".to_string(), Some(3))]);
    assert_eq!(l.values["layout.zebra"], Value::Bool(true));
    refused("mine", "[sounds]\nbeep = true\n", Some(1), "unknown table");
    refused("mine", "layout = 3\n", Some(1), "expected a table");
}

#[test]
fn version_and_syntax() {
    refused("mine", "version = 2\n", Some(1), "expected 1");
    refused("mine", "[colors\n", Some(1), "");
}

#[test]
fn extends_names_another_theme() {
    assert_eq!(ok("mine", "extends = \"clean\"\n").extends, Some(("clean".into(), Some(1))));
    refused("mine", "extends = \"mine\"\n", Some(1), "cannot extend itself");
    refused("mine", "extends = \"Clean\"\n", Some(1), "lowercase letters");
    refused("mine", "extends = 3\n", Some(1), "expected the name of a theme");
}

#[test]
fn the_displayed_name_is_checked() {
    let layer = ok("sepia", "version = 1\nextends = \"clean\"\nname = \"  Sépia du soir \"\n");
    assert_eq!(layer.display_name, Some(("Sépia du soir".into(), Some(3))));
    refused("sepia", "name = \"\"\n", Some(1), "1 to 40 characters");
    refused("sepia", &format!("name = \"{}\"\n", "x".repeat(41)), Some(1), "1 to 40 characters");
    refused("sepia", "name = \"two\\nlines\"\n", Some(1), "on one line");
    refused("sepia", "name = 3\n", Some(1), "expected the displayed name");
}

// --- Inheritance -----------------------------------------------------------

#[test]
fn a_theme_of_the_user_is_laid_over_its_parent() {
    let ls = layers(&[("sepia", "extends = \"clean\"\n[layout]\nzebra = true\n[colors]\ntext = \"#3B3025\"\n")]);
    let r = resolve("sepia", &ls).unwrap();
    assert_eq!(r.chain, vec!["sepia", "clean"]);
    assert_eq!(r.values["layout.zebra"], Value::Bool(true));
    assert_eq!(color(&r.values, "colors.text"), pair("#3B3025", "#3B3025"));
    // What it does not say comes from clean.
    assert_eq!(r.values["motion.sidebar_ms"], Value::Int(120));
    assert_eq!(r.values.len(), KEYS.len());
}

#[test]
fn a_chain_of_files_rests_on_a_builtin_theme_as_it_is() {
    let ls = layers(&[
        // A layer under the name of a built-in theme changes nothing: the
        // built-in themes are models (section 4).
        ("clean", "[motion]\nsidebar_ms = 0\n"),
        ("soft", "extends = \"clean\"\n[layout]\nrow_height = 26\n"),
        ("softer", "extends = \"soft\"\n[layout]\nrow_radius = 12\n"),
    ]);
    let r = resolve("softer", &ls).unwrap();
    assert_eq!(r.chain, vec!["softer", "soft", "clean"]);
    assert_eq!(r.values["layout.row_radius"], Value::Int(12));
    assert_eq!(r.values["layout.row_height"], Value::Int(26));
    assert_eq!(r.values["motion.sidebar_ms"], Value::Int(120));
    assert_eq!(&resolve("clean", &ls).unwrap().values, builtin("clean").unwrap());
    // Where each value comes from: the editor marks the theme's own.
    assert_eq!(r.origins["layout.row_radius"], "softer");
    assert_eq!(r.origins["layout.row_height"], "soft");
    assert_eq!(r.origins["motion.sidebar_ms"], "clean");
    assert_eq!(r.origins.len(), KEYS.len());
}

#[test]
fn the_blocks_are_replaced_whole() {
    let ls = layers(&[("bare", "extends = \"geek\"\n[window]\nblocks = [\"help\"]\n")]);
    assert_eq!(resolve("bare", &ls).unwrap().values["window.blocks"], Value::Blocks(vec!["help".into()]));
}

#[test]
fn without_extends_the_parent_is_the_default_with_a_warning() {
    let r = resolve("plain", &layers(&[("plain", "[layout]\nzebra = true\n")])).unwrap();
    assert_eq!(r.chain, vec!["plain", DEFAULT_THEME]);
    assert_eq!(r.warnings.len(), 1);
    assert_eq!(r.warnings[0].key.as_deref(), Some("extends"));
}

#[test]
fn broken_chains_are_refused_where_they_break() {
    let p = resolve("a", &layers(&[("a", "\nextends = \"nowhere\"\n")])).unwrap_err();
    assert_eq!((p.file.as_str(), p.line), ("themes/a.toml", Some(2)));
    assert!(p.message.contains("no theme named nowhere"), "{p}");

    let p = resolve("a", &layers(&[("a", "extends = \"b\"\n"), ("b", "extends = \"a\"\n")])).unwrap_err();
    assert!(p.message.contains("circular inheritance: a -> b -> a"), "{p}");

    let mut files: Vec<(String, String)> = (0..9).map(|i| (format!("t{i}"), format!("extends = \"t{}\"\n", i + 1))).collect();
    files.push(("t9".into(), "extends = \"geek\"\n".into()));
    let ls: BTreeMap<String, Layer> = files.iter().map(|(n, t)| (n.clone(), ok(n, t))).collect();
    let p = resolve("t0", &ls).unwrap_err();
    assert!(p.message.contains("more than 8 levels"), "{p}");
    // Seven files and the built-in theme: allowed.
    assert!(resolve("t3", &ls).is_ok());

    assert!(resolve("ghost", &BTreeMap::new()).unwrap_err().message.contains("no theme named ghost"));
}

// --- Contrast --------------------------------------------------------------

#[test]
fn contrast_follows_wcag() {
    assert!((contrast("#000000", "#FFFFFF") - 21.0).abs() < 1e-9);
    assert!((contrast("#777777", "#777777") - 1.0).abs() < 1e-9);
    // The grey of the mock-ups for clean: 5.4:1 on white.
    assert!((contrast("#676C65", "#FFFFFF") - 5.4).abs() < 0.1);
}

#[test]
fn a_pale_text_gives_a_warning_per_appearance() {
    let ls = layers(&[("pale", "extends = \"clean\"\n[colors]\ntext = { light = \"#BBBBBB\", dark = \"#E6E7E3\" }\n")]);
    let r = resolve("pale", &ls).unwrap();
    let w = contrast_warnings("pale", &r.values);
    assert!(w.iter().all(|p| p.key.as_deref() == Some("colors.text")), "{w:?}");
    assert!(w.iter().all(|p| p.message.contains("light appearance")), "{w:?}");
    assert_eq!(w.len(), 2, "on background and on list: {w:?}");
}

#[test]
fn the_reader_shows_text_or_html_only() {
    // A theme sets the reading, never what is sent; and loading the
    // remote images is a trust in a sender, not a presentation.
    let l = ok("mine", "[reader]\nbody_format = \"text\"\n");
    assert_eq!(l.values["reader.body_format"], Value::Text("text".into()));
    refused("mine", "[reader]\nbody_format = \"images\"\n", Some(2), "text, html");
    // Which images show by themselves; none in the built-in themes.
    for images in ["on_demand", "local", "all"] {
        let l = ok("mine", &format!("[reader]\nimages = \"{images}\"\n"));
        assert_eq!(l.values["reader.images"], Value::Text(images.into()));
    }
    refused("mine", "[reader]\nimages = \"remote\"\n", Some(2), "on_demand, local, all");
    for name in BUILTINS {
        assert_eq!(builtin(name).unwrap()["reader.images"], Value::Text("on_demand".into()), "{name}");
    }
    // `compose.format` is not a key of a theme.
    let l = ok("mine", "[reader]\ncompose_format = \"html\"\n");
    assert!(l.values.is_empty() && l.warnings.len() == 1, "{l:?}");
}

// --- The view --------------------------------------------------------------

#[test]
fn the_view_carries_every_key_of_the_catalog() {
    let r = resolve("regular", &BTreeMap::new()).unwrap();
    let v = serde_json::to_value(view(&r, Path::new("/t"), None, &[], ViewExtras::default())).unwrap();
    for key in KEYS {
        let found = if key.table == "colors" { &v["colors"][key.name] } else { &v[key.table][key.name] };
        assert!(!found.is_null(), "{} missing from the view", key.dotted());
    }
    assert_eq!(v["colors"]["unread"], serde_json::json!({"system": "accent"}));
    assert_eq!(v["colors"]["marked"], serde_json::json!({"light": "#F3E3EE", "dark": "#3A2E45"}));
    // No other key in the tables.
    for table in catalog::TABLES {
        let n = v[*table].as_object().unwrap().len();
        assert_eq!(n, KEYS.iter().filter(|k| k.table == *table).count(), "{table}");
    }
}

#[test]
fn the_builtins_json_reads_back() {
    let json = builtins_json();
    let themes: BTreeMap<String, nm_api::ThemeView> = serde_json::from_str(&json).unwrap();
    assert_eq!(themes.keys().cloned().collect::<Vec<_>>(), vec!["clean", "geek", "minimal", "regular"]);
    assert_eq!(themes["clean"].motion.sidebar_ms, 120);
}

// --- Writing a file --------------------------------------------------------

#[test]
fn a_template_changes_nothing() {
    for name in BUILTINS {
        let text = template(name).unwrap();
        let l = ok(name, &text);
        assert!(l.values.is_empty() && l.warnings.is_empty(), "{name}: {l:?}");
    }
}

#[test]
fn uncommenting_any_line_of_a_template_gives_its_value() {
    for name in BUILTINS {
        let text = template(name).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        let mut tried = 0;
        for (i, line) in lines.iter().enumerate() {
            let Some(rest) = line.strip_prefix("# ") else { continue };
            // Only the lines of values: `key = value`.
            let Some((k, _)) = rest.split_once(" = ") else { continue };
            if k.contains(' ') {
                continue;
            }
            let mut copy = lines.clone();
            copy[i] = rest;
            let l = parse(name, &copy.join("\n")).unwrap_or_else(|p| panic!("{name}, line {}: {p}", i + 1));
            assert_eq!(l.values.len(), 1, "{name}: {rest}");
            let (dotted, value) = l.values.iter().next().unwrap();
            assert_eq!(&builtin(name).unwrap()[dotted], value, "{name}: {rest}");
            tried += 1;
        }
        assert_eq!(tried, KEYS.len(), "{name}");
    }
}

#[test]
fn a_new_theme_extends_its_parent_and_changes_nothing() {
    let values = resolve("clean", &BTreeMap::new()).unwrap().values;
    let text = new_theme_file("mine", "Mine", "clean", &values);
    let l = ok("mine", &text);
    assert_eq!(l.extends.as_ref().map(|(p, _)| p.as_str()), Some("clean"));
    assert!(l.values.is_empty());
    assert_eq!(resolve("mine", &BTreeMap::from([("mine".to_string(), l)])).unwrap().values, values);
}

// --- The directory ---------------------------------------------------------

fn write(dir: &Path, name: &str, text: &str) {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join(format!("{name}.toml")), text).unwrap();
}

fn changed(events: &[nm_api::Event]) -> bool {
    events.iter().any(|e| matches!(e, nm_api::Event::ThemeChanged {}))
}

fn errors(events: &[nm_api::Event]) -> Vec<String> {
    events
        .iter()
        .filter_map(|e| match e {
            nm_api::Event::ConfigError { file, .. } => Some(file.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn a_set_follows_the_directory() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("themes");
    write(&dir, "sepia", "extends = \"clean\"\n[layout]\nzebra = true\n");
    let mut set = ThemeSet::new(dir.clone(), "sepia");
    // The first reading is no change.
    let events = set.reload(true);
    assert!(events.is_empty(), "{events:?}");
    assert_eq!(set.applied().chain, vec!["sepia", "clean"]);

    // Saved with the same text: nothing.
    write(&dir, "sepia", "extends = \"clean\"\n[layout]\nzebra = true\n");
    assert!(set.reload(false).is_empty());

    // A change: ThemeChanged.
    write(&dir, "sepia", "extends = \"clean\"\n[layout]\nzebra = false\n");
    assert!(changed(&set.reload(false)));
    assert_eq!(set.applied().values["layout.zebra"], Value::Bool(false));

    // Refused: the previous version stays, the app is told why.
    write(&dir, "sepia", "extends = \"clean\"\n[layout]\nzebra = 7\n");
    let events = set.reload(false);
    assert_eq!(errors(&events), vec!["themes/sepia.toml"]);
    assert!(changed(&events), "the error is part of the view");
    assert_eq!(set.applied().values["layout.zebra"], Value::Bool(false));
    assert_eq!(set.view().error.unwrap().line, Some(3));
    // The same refusal again (another event of the same save): silent.
    std::fs::write(dir.join("sepia.toml"), "extends = \"clean\"\n[layout]\nzebra = 7\n\n").unwrap();
    assert!(errors(&set.reload(false)).is_empty());

    // Valid again.
    write(&dir, "sepia", "extends = \"clean\"\n[layout]\nzebra = true\n");
    assert!(changed(&set.reload(false)));
    assert!(set.view().error.is_none());
    assert_eq!(set.applied().values["layout.zebra"], Value::Bool(true));
}

#[test]
fn changing_the_theme_chosen() {
    let tmp = tempfile::tempdir().unwrap();
    let mut set = ThemeSet::new(tmp.path().join("themes"), "geek");
    set.reload(true);
    assert!(set.set_selected("geek").is_empty());
    assert!(changed(&set.set_selected("regular")));
    assert_eq!(set.applied().name, "regular");
    assert_eq!(set.view().window.bar_type, "toolbar");
}

#[test]
fn a_theme_that_does_not_exist_gives_the_default_with_a_warning() {
    let tmp = tempfile::tempdir().unwrap();
    let mut set = ThemeSet::new(tmp.path().join("themes"), "nowhere");
    set.reload(true);
    assert_eq!(set.applied().name, DEFAULT_THEME);
    let w = set.warnings().iter().find(|w| w.key.as_deref() == Some("ui.theme")).expect("a warning");
    assert_eq!(w.file, "config.toml");
    assert!(w.message.contains("no theme named nowhere"), "{w}");
}

#[test]
fn a_theme_refused_at_start_gives_the_default_and_says_why() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("themes");
    write(&dir, "sepia", "extends = \"clean\"\n[layout]\nzebra = 7\n");
    let mut set = ThemeSet::new(dir, "sepia");
    let events = set.reload(true);
    assert_eq!(errors(&events), vec!["themes/sepia.toml"]);
    assert_eq!(set.applied().name, DEFAULT_THEME);
    assert_eq!(set.error().unwrap().file, "themes/sepia.toml");
    let entry = set.list().themes.into_iter().find(|t| t.name == "sepia").unwrap();
    assert!(entry.error.is_some());
}

#[test]
fn a_file_named_like_a_builtin_theme_is_refused() {
    // Section 3: such a file no longer modifies the built-in theme; it is
    // migrated at start (section 12.11), and refused if it comes later.
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("themes");
    let mut set = ThemeSet::new(dir.clone(), "clean");
    set.reload(true);
    write(&dir, "clean", "[layout]\nzebra = true\n");
    let events = set.reload(false);
    assert_eq!(errors(&events), vec!["themes/clean.toml"]);
    assert_eq!(&set.applied().values, builtin("clean").unwrap());
    assert!(set.warnings().iter().any(|w| w.file == "themes/clean.toml" && w.message.contains("rename the file")));
    assert_eq!(set.list().themes.len(), BUILTINS.len());
    // Said once.
    assert!(errors(&set.reload(false)).is_empty());
}

#[test]
fn a_parent_refused_is_used_in_its_last_valid_version() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("themes");
    write(&dir, "base", "extends = \"clean\"\n[layout]\nrow_height = 40\n");
    write(&dir, "child", "extends = \"base\"\n");
    let mut set = ThemeSet::new(dir.clone(), "child");
    set.reload(true);
    write(&dir, "base", "extends = \"clean\"\n[layout]\nrow_height = \"tall\"\n");
    let events = set.reload(false);
    assert_eq!(errors(&events), vec!["themes/base.toml"]);
    assert_eq!(set.applied().values["layout.row_height"], Value::Int(40));
    assert_eq!(set.error().unwrap().file, "themes/base.toml");
}

#[test]
fn a_parent_deleted_breaks_the_chain() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("themes");
    write(&dir, "base", "extends = \"clean\"\n");
    write(&dir, "child", "extends = \"base\"\n[layout]\nzebra = true\n");
    let mut set = ThemeSet::new(dir.clone(), "child");
    set.reload(true);
    std::fs::remove_file(dir.join("base.toml")).unwrap();
    let events = set.reload(false);
    assert_eq!(errors(&events), vec!["themes/child.toml"]);
    // The theme in effect stays as it was.
    assert_eq!(set.applied().name, "child");
    assert_eq!(set.applied().values["layout.zebra"], Value::Bool(true));
    let entry = set.list().themes.into_iter().find(|t| t.name == "child").unwrap();
    assert!(entry.error.unwrap().message.contains("no theme named base"));
}

#[test]
fn a_displayed_name_taken_refuses_the_second_file() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("themes");
    write(&dir, "amber", "extends = \"clean\"\nname = \"Ambre\"\n");
    write(&dir, "zinc", "extends = \"clean\"\nname = \"ambre\"\n");
    write(&dir, "fake", "extends = \"clean\"\nname = \"Clean\"\n");
    let mut set = ThemeSet::new(dir.clone(), "clean");
    let events = set.reload(true);
    let mut refused = errors(&events);
    refused.sort();
    assert_eq!(refused, vec!["themes/fake.toml", "themes/zinc.toml"]);
    let list = set.list();
    let error = |n: &str| list.themes.iter().find(|t| t.name == n).unwrap().error.clone();
    assert!(error("amber").is_none());
    assert!(error("zinc").unwrap().message.contains("amber is already named"));
    assert!(error("fake").unwrap().message.contains("clean is already named"));
    // Renamed by hand: valid again, and the editor is told.
    write(&dir, "zinc", "extends = \"clean\"\nname = \"Zinc\"\n");
    let events = set.reload(false);
    assert!(events.iter().any(|e| matches!(e, nm_api::Event::ThemesChanged { names } if names.contains(&"zinc".to_string()))));
    assert!(set.list().themes.iter().find(|t| t.name == "zinc").unwrap().error.is_none());
    assert_eq!(set.display_name("zinc"), "Zinc");
    assert_eq!(set.display_name("clean"), "Clean");
}

#[test]
fn themes_changed_names_the_themes_that_extend_one_changed() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("themes");
    write(&dir, "base", "extends = \"clean\"\n");
    write(&dir, "child", "extends = \"base\"\n");
    write(&dir, "other", "extends = \"geek\"\n");
    let mut set = ThemeSet::new(dir.clone(), "clean");
    assert!(!set.reload(true).iter().any(|e| matches!(e, nm_api::Event::ThemesChanged { .. })));
    write(&dir, "base", "extends = \"clean\"\n[layout]\nzebra = true\n");
    let events = set.reload(false);
    let names = events
        .iter()
        .find_map(|e| match e {
            nm_api::Event::ThemesChanged { names } => Some(names.clone()),
            _ => None,
        })
        .unwrap();
    assert_eq!(names, vec!["base", "child"]);
    // Not the theme in effect: no ThemeChanged.
    assert!(!changed(&events));
    // Nothing new: nothing said.
    assert!(set.reload(false).is_empty());
}

#[test]
fn the_list_gives_the_builtin_themes_first() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("themes");
    write(&dir, "zen", "extends = \"clean\"\n");
    write(&dir, "amber", "[layout]\nzebra = true\n");
    write(&dir, "Bad Name", "");
    std::fs::write(dir.join("notes.txt"), "not a theme").unwrap();
    let mut set = ThemeSet::new(dir, "geek");
    set.reload(true);
    let list = set.list();
    let names: Vec<_> = list.themes.iter().map(|t| (t.name.as_str(), t.origin.as_str(), t.parent.as_deref())).collect();
    assert_eq!(
        names,
        vec![
            ("geek", "builtin", None),
            ("clean", "builtin", None),
            ("regular", "builtin", None),
            ("minimal", "builtin", None),
            ("amber", "user", Some(DEFAULT_THEME)),
            ("zen", "user", Some("clean")),
        ]
    );
    // The file whose name cannot name a theme is a warning.
    assert!(set.warnings().iter().any(|w| w.file == "themes/Bad Name.toml"), "{:?}", set.warnings());
}

#[test]
fn a_file_too_big_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("themes");
    write(&dir, "huge", &format!("extends = \"clean\"\n# {}\n", "x".repeat(70 * 1024)));
    let mut set = ThemeSet::new(dir, "huge");
    let events = set.reload(true);
    assert_eq!(errors(&events), vec!["themes/huge.toml"]);
    assert!(set.error().unwrap().message.contains("bigger than 64 KB"));
}

#[test]
fn a_missing_directory_has_the_builtin_themes() {
    let tmp = tempfile::tempdir().unwrap();
    let mut set = ThemeSet::new(tmp.path().join("nothing-here"), "clean");
    assert!(set.reload(true).is_empty());
    assert_eq!(set.applied().name, "clean");
    assert_eq!(set.list().themes.len(), BUILTINS.len());
}

/// `apps/NiceMailer/Sources/NiceMailer/Resources/themes-builtin.json` must
/// be [`builtins_json`]: the app reads it until the core answers and in its
/// tests (`themes.md`, section 7). Regenerate it with
/// `nicemailer theme show --builtins --json > apps/NiceMailer/Sources/NiceMailer/Resources/themes-builtin.json`.
#[test]
fn the_json_of_the_app_is_up_to_date() {
    let app = include_str!("../../../../apps/NiceMailer/Sources/NiceMailer/Resources/themes-builtin.json");
    assert!(
        app == builtins_json(),
        "themes-builtin.json is stale: run `nicemailer theme show --builtins --json > \
         apps/NiceMailer/Sources/NiceMailer/Resources/themes-builtin.json`"
    );
}

#[test]
fn contrast_handles_malformed_inputs_without_panicking() {
    for bad in ["", "#", "#fff", "#12345", "#1234567", "ééééééé", "#GGGGGG", "system.accent"] {
        assert_eq!(contrast(bad, "#FFFFFF"), 1.0, "{bad:?}");
        assert_eq!(contrast("#000000", bad), 1.0, "{bad:?}");
    }
    assert!((contrast("#000000FF", "#FFFFFFFF") - 21.0).abs() < 1e-9);
}

#[test]
fn contrast_warnings_checks_opaque_appearance_and_ff_alpha() {
    // Pale text in `light` (opaque #RRGGBBFF) with translucent `dark` (#RRGGBB80):
    // light must still be warned on even though dark has transparency.
    let ls = layers(&[(
        "mixed",
        "extends = \"clean\"\n[colors]\ntext = { light = \"#BBBBBBFF\", dark = \"#22222280\" }\n",
    )]);
    let r = resolve("mixed", &ls).unwrap();
    let w = contrast_warnings("mixed", &r.values);
    assert_eq!(w.len(), 2, "light appearance checked on background and list: {w:?}");
    assert!(w.iter().all(|p| p.message.contains("light appearance")), "{w:?}");
}

#[test]
fn deleting_the_active_user_theme_falls_back_to_default() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("themes");
    write(&dir, "sepia", "extends = \"clean\"\n[layout]\nzebra = true\n");
    let mut set = ThemeSet::new(dir.clone(), "sepia");
    set.reload(true);
    assert_eq!(set.applied().name, "sepia");

    std::fs::remove_file(dir.join("sepia.toml")).unwrap();
    let events = set.reload(false);
    assert!(changed(&events), "falling back to default emits ThemeChanged: {events:?}");
    assert_eq!(set.applied().name, DEFAULT_THEME);
    assert!(
        set.warnings().iter().any(|w| w.message.contains("no theme named sepia")),
        "warns about missing theme: {:?}",
        set.warnings()
    );
}

#[test]
fn broken_chain_edit_keeps_previous_valid_layer_for_dependents() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("themes");
    write(&dir, "base", "extends = \"clean\"\n[layout]\nrow_height = 40\n");
    write(&dir, "child", "extends = \"base\"\n");
    let mut set = ThemeSet::new(dir.clone(), "child");
    set.reload(true);
    assert_eq!(set.applied().values["layout.row_height"], Value::Int(40));

    // Break `base`'s chain with a missing parent: `base`'s last valid layer
    // stays intact so `child` keeps working while surfacing `base`'s error.
    write(&dir, "base", "extends = \"nowhere\"\n[layout]\nrow_height = 20\n");
    let events = set.reload(false);
    assert_eq!(errors(&events), vec!["themes/base.toml"]);
    assert_eq!(set.applied().values["layout.row_height"], Value::Int(40));
    assert_eq!(set.error().unwrap().file, "themes/base.toml");
    // Another theme resolving `base` still succeeds using its last valid layer.
    assert_eq!(set.resolve("child").unwrap().values["layout.row_height"], Value::Int(40));

    // Fixing `base` restores normal resolution and clears the error.
    write(&dir, "base", "extends = \"clean\"\n[layout]\nrow_height = 24\n");
    let events = set.reload(false);
    assert!(changed(&events));
    assert!(set.error().is_none());
    assert_eq!(set.applied().values["layout.row_height"], Value::Int(24));
}

#[test]
fn non_regular_theme_entries_are_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("themes");
    std::fs::create_dir_all(dir.join("folder.toml")).unwrap();
    let mut set = ThemeSet::new(dir, "clean");
    let events = set.reload(true);
    assert_eq!(errors(&events), vec!["themes/folder.toml"]);
    let entry = set.list().themes.into_iter().find(|t| t.name == "folder").unwrap();
    assert!(entry.error.unwrap().message.contains("not a regular file"));
}

#[test]
fn all_builtin_palettes_load_and_meet_wcag_aa() {
    let builtins = palette::builtins();
    assert_eq!(builtins.len(), palette::BUILTIN_PALETTES.len());
    for id in palette::BUILTIN_PALETTES {
        let p = builtins.get(*id).unwrap_or_else(|| panic!("missing builtin palette {id}"));
        assert!(!p.display_name.is_empty(), "empty display_name for {id}");
        for k in catalog::KEYS.iter().filter(|k| k.table == "colors") {
            assert!(p.colors.contains_key(k.name), "palette {id} missing colors.{}", k.name);
        }
        let values: Values = p.colors.iter().map(|(k, c)| (format!("colors.{k}"), Value::Color(c.clone()))).collect();
        let warnings = contrast_warnings(id, &values);
        assert!(warnings.is_empty(), "palette {id} failed WCAG AA contrast: {warnings:?}");
    }
    let tmp = tempfile::tempdir().unwrap();
    let set = palette::PaletteSet::new(tmp.path().join("palettes"));
    let list = set.list();
    assert_eq!(list.palettes.len(), palette::BUILTIN_PALETTES.len());
    for entry in &list.palettes {
        assert_eq!(entry.origin, "builtin");
        assert_eq!(entry.preview_light.len(), 6, "light preview for {}", entry.name);
        assert_eq!(entry.preview_dark.len(), 6, "dark preview for {}", entry.name);
        assert!(entry.error.is_none());
    }
}

#[test]
fn theme_palette_resolution_mixed_and_overrides() {
    let tmp = tempfile::tempdir().unwrap();
    let themes_dir = tmp.path().join("themes");
    write(
        &themes_dir,
        "mixed",
        "extends = \"clean\"\npalette = { light = \"macos\", dark = \"dracula\" }\n[colors]\naccent = \"#112233\"\n",
    );
    let mut set = ThemeSet::new(themes_dir, "mixed");
    set.reload(true);
    let r = set.applied();
    assert_eq!(
        r.palette,
        Some(palette::PaletteRef { light: "macos".into(), dark: "dracula".into() })
    );
    assert_eq!(r.palette_origin.as_deref(), Some("mixed"));
    assert_eq!(
        r.values["colors.background"],
        Value::Color(Color::Pair { light: "system.text_background".into(), dark: "#282A36".into() })
    );
    assert_eq!(r.origins["colors.background"], "palette:macos/dracula");
    // Explicit per-theme color override wins over the palette and keeps theme origin.
    assert_eq!(
        r.values["colors.accent"],
        Value::Color(Color::Pair { light: "#112233".into(), dark: "#112233".into() })
    );
    assert_eq!(r.origins["colors.accent"], "mixed");
    assert!(contrast_warnings("mixed", &r.values).iter().all(|w| w.message.contains("dark appearance")));
}

#[test]
fn set_palette_resets_manual_colors_and_keeps_other_settings() {
    let tmp = tempfile::tempdir().unwrap();
    let themes_dir = tmp.path().join("themes");
    let mut set = ThemeSet::new(themes_dir, "clean");
    set.reload(true);
    let (name, _) = set.create("Studio", "clean").unwrap();
    set.set(
        &name,
        &[
            ("layout.row_height".into(), serde_json::json!(24)),
            ("colors.accent".into(), serde_json::json!("#112233")),
        ],
    )
    .unwrap();
    assert_eq!(set.resolve(&name).unwrap().origins["colors.accent"], name);

    // Changing the palette resets manual [colors] overrides while preserving layout.row_height.
    set.set_palette(&name, Some(palette::PaletteRef { light: "github".into(), dark: "dracula".into() })).unwrap();
    let r = set.resolve(&name).unwrap();
    assert_eq!(r.values["layout.row_height"], Value::Int(24));
    assert_eq!(r.origins["colors.accent"], "palette:github/dracula");
    assert_eq!(r.palette, Some(palette::PaletteRef { light: "github".into(), dark: "dracula".into() }));

    // Unknown palette and built-in theme are refused.
    assert!(matches!(
        set.set_palette(&name, Some(palette::PaletteRef { light: "nope".into(), dark: "nope".into() })),
        Err(edit::EditError::PaletteUnknown(ref p)) if p == "nope"
    ));
    assert!(matches!(
        set.set_palette("clean", Some(palette::PaletteRef { light: "nord".into(), dark: "nord".into() })),
        Err(edit::EditError::BuiltinReadonly(_))
    ));
}

#[test]
fn user_palette_file_derives_secondary_colors_and_flattens_on_export() {
    let tmp = tempfile::tempdir().unwrap();
    let themes_dir = tmp.path().join("themes");
    let palettes_dir = tmp.path().join("palettes");
    std::fs::create_dir_all(&palettes_dir).unwrap();
    // Minimal user palette with only the 6 core keys.
    std::fs::write(
        palettes_dir.join("ocean.toml"),
        "version = 1\nname = \"Ocean Breeze\"\n[colors]\n\
         background = { light = \"#F4F8FB\", dark = \"#101923\" }\n\
         text = { light = \"#14202E\", dark = \"#E6F0FA\" }\n\
         muted = { light = \"#4B6175\", dark = \"#8CA3B8\" }\n\
         accent = { light = \"#005A9C\", dark = \"#58A6FF\" }\n\
         accent_text = { light = \"#FFFFFF\", dark = \"#0A121A\" }\n\
         selection = { light = \"#D4E7F7\", dark = \"#1E3A54\" }\n",
    )
    .unwrap();
    let mut set = ThemeSet::new(themes_dir, "clean");
    set.reload(true);
    let p = set.palettes().get("ocean").expect("user palette loaded");
    assert_eq!(p.display_name, "Ocean Breeze");
    assert_eq!(p.colors["unread"], p.colors["accent"]);

    let (name, _) = set.create("My Ocean", "clean").unwrap();
    set.set_palette(&name, Some(palette::PaletteRef { light: "ocean".into(), dark: "ocean".into() })).unwrap();
    let exported = set.export(&name, true).unwrap();
    assert!(!exported.text.contains("palette ="), "flattened export must inline user palette colors: {}", exported.text);
    assert!(exported.text.contains("#F4F8FB"), "flattened export must include resolved palette background");
}

/// The text of the mails (`colors.reading_text`) follows `text`: a theme
/// written before the key, or that changes `text` alone, keeps one color
/// for both.
#[test]
fn the_text_of_the_mails_follows_the_text() {
    let color = |hex: &str| Value::Color(Color::Pair { light: hex.into(), dark: hex.into() });
    let ls = layers(&[
        ("text", "extends = \"clean\"\n[colors]\ntext = \"#111111\"\n"),
        ("soft", "extends = \"text\"\n[colors]\nreading_text = \"#222222\"\n"),
        ("child", "extends = \"soft\"\n[layout]\nrow_height = 26\n"),
        ("again", "extends = \"soft\"\n[colors]\ntext = \"#333333\"\n"),
    ]);
    for name in BUILTINS {
        let v = builtin(name).unwrap();
        assert_eq!(v["colors.reading_text"], v["colors.text"], "{name}");
    }
    let get = |name: &str| {
        let r = resolve(name, &ls).unwrap();
        (r.values["colors.text"].clone(), r.values["colors.reading_text"].clone(), r.origins["colors.reading_text"].clone())
    };
    // The file writes `text` only: the origin is the key followed, so the
    // editor does not offer to reset a key the file has not.
    assert_eq!(get("text"), (color("#111111"), color("#111111"), "colors.text".into()));
    assert_eq!(get("soft"), (color("#111111"), color("#222222"), "soft".into()));
    assert_eq!(get("child"), (color("#111111"), color("#222222"), "soft".into()));
    // A child that changes the text changes both again.
    assert_eq!(get("again"), (color("#333333"), color("#333333"), "colors.text".into()));
    // A palette without the key: its text.
    for p in palette::builtins().values() {
        assert_eq!(p.colors["reading_text"], p.colors["text"], "{}", p.name);
    }
}

/// Its contrast is checked on the background of the reader, once when it is
/// the same color as `text`.
#[test]
fn the_contrast_of_the_text_of_the_mails_is_checked() {
    let warned = |file: &str| -> Vec<(String, String)> {
        let ls = layers(&[("t", file)]);
        contrast_pairs(&resolve("t", &ls).unwrap().values).into_iter().map(|c| (c.key, c.other_key)).collect()
    };
    let both = warned("extends = \"clean\"\n[colors]\ntext = { light = \"#1C1E1B\", dark = \"#444444\" }\n");
    assert!(both.iter().any(|(k, _)| k == "colors.text"));
    assert!(both.iter().all(|(k, _)| k != "colors.reading_text"));
    let mails = warned("extends = \"clean\"\n[colors]\nreading_text = { light = \"#1C1E1B\", dark = \"#444444\" }\n");
    assert_eq!(mails, [("colors.reading_text".to_string(), "colors.background".to_string())]);
}
