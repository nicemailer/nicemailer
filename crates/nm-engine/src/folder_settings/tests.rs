//! Tests of the writes of Settings > Folders (`configuration.md`, "Folder
//! names" and "Folder order"; `keymap.md`, "Folder keys").

use super::*;

fn names(pairs: &[(&str, Option<&str>)]) -> FolderSettings {
    FolderSettings {
        names: pairs.iter().map(|(k, v)| (k.to_string(), v.map(str::to_string))).collect(),
        ..Default::default()
    }
}

fn keys(pairs: &[(&str, Option<&str>)]) -> FolderSettings {
    FolderSettings {
        keys: pairs.iter().map(|(k, v)| (k.to_string(), v.map(str::to_string))).collect(),
        ..Default::default()
    }
}

fn list(ids: &str) -> Vec<String> {
    ids.split(' ').map(str::to_string).collect()
}

/// The first key of `goto.<id>` in the menu `;` of `text`.
fn goto_key(text: &str, id: &str) -> Option<String> {
    let k = keymap::parse(text).unwrap().keymap;
    let action = format!("goto.{id}");
    k.menu("goto").unwrap().entries.iter().find(|(_, a)| *a == action).map(|(c, _)| c.canonical())
}

// --- Names ------------------------------------------------------------------

/// In the created file, a name takes the place of its commented-out line,
/// and going back to the English name puts that line back.
#[test]
fn a_name_replaces_its_commented_line_of_the_created_file() {
    let created = config::config_template();
    let out = apply_config(&created, &names(&[("waiting", Some("Pending"))])).unwrap();
    assert!(out.contains("\nwaiting = \"Pending\"\n"), "{out}");
    assert!(!out.contains("# waiting = \"En attente\""), "the commented line is replaced: {out}");
    // Only that line changed.
    let diff: Vec<_> = created.lines().zip(out.lines()).filter(|(a, b)| a != b).collect();
    assert_eq!(diff, [("# waiting = \"En attente\"", "waiting = \"Pending\"")]);
    assert_eq!(created.lines().count(), out.lines().count());

    let back = apply_config(&out, &names(&[("waiting", None)])).unwrap();
    assert_eq!(back, created, "the English name gives the created file back");
    // An empty name and the English name are the same as None.
    assert_eq!(apply_config(&out, &names(&[("waiting", Some("  "))])).unwrap(), created);
    assert_eq!(apply_config(&out, &names(&[("waiting", Some("Waiting"))])).unwrap(), created);
}

/// A name written by hand keeps its line and its comment; the file is not
/// touched when it already says the name.
#[test]
fn a_name_written_by_hand_keeps_its_line_and_comment() {
    let text = "version = 1\n\n[folder_names]\n# mine\ninbox = \"Réception\"   # French\n\n[audit]\nretention_days = 30\n";
    let out = apply_config(text, &names(&[("inbox", Some("Arrivée"))])).unwrap();
    assert_eq!(out, text.replace("\"Réception\"   # French", "\"Arrivée\"   # French"));
    assert_eq!(apply_config(text, &names(&[("inbox", Some("Réception"))])).unwrap(), text);
    // Back to English: no commented line to put back other than the
    // proposed one, which takes its place.
    let out = apply_config(text, &names(&[("inbox", None)])).unwrap();
    assert!(out.contains("[folder_names]\n# mine\n# inbox = \"Réception\"   # French\n"), "{out}");
}

/// A file without `[folder_names]` gets the table at its end.
#[test]
fn a_missing_table_is_added() {
    let out = apply_config("version = 1\n\n[ui]\ntext_size = 18\n", &names(&[("history", Some("Journal"))])).unwrap();
    assert_eq!(out, "version = 1\n\n[ui]\ntext_size = 18\n\n[folder_names]\nhistory = \"Journal\"\n");
    // An empty file too.
    assert_eq!(apply_config("", &names(&[("tags", Some("Étiquettes"))])).unwrap(), "[folder_names]\ntags = \"Étiquettes\"\n");
    // Nothing to remove: nothing added.
    assert_eq!(apply_config("", &names(&[("tags", None)])).unwrap(), "");
}

#[test]
fn names_are_checked() {
    let e = apply_config("", &names(&[("waiting", Some("Todo"))])).unwrap_err();
    assert!(e.contains("would make config.toml invalid") && e.contains("same name"), "{e}");
    assert!(apply_config("", &names(&[("wating", Some("x"))])).unwrap_err().contains("names no folder"));
    let long = "x".repeat(config::FOLDER_NAME_MAX_CHARS + 1);
    assert!(apply_config("", &names(&[("work", Some(&long))])).is_err());
    // A file the core refuses is not touched.
    let e = apply_config("[ui]\ntext_size = 99\n", &names(&[("work", Some("Boulot"))])).unwrap_err();
    assert!(e.contains("fix it first"), "{e}");
    // An inline table is not changed wrongly.
    let e = apply_config("folder_names = { inbox = \"A\" }\n", &names(&[("inbox", Some("B"))])).unwrap_err();
    assert!(e.contains("cannot") || e.contains("invalid"), "{e}");
}

/// Two names swapped in one change: valid together, though not one by one.
#[test]
fn two_names_swapped_at_once() {
    let text = "[folder_names]\ninbox = \"A\"\ntodo = \"B\"\n";
    let out = apply_config(text, &names(&[("inbox", Some("B")), ("todo", Some("A"))])).unwrap();
    assert_eq!(out, "[folder_names]\ninbox = \"B\"\ntodo = \"A\"\n");
}

// --- Order ------------------------------------------------------------------

#[test]
fn the_order_is_written_on_one_line_and_removed_at_its_default() {
    let created = config::config_template();
    let mut s = FolderSettings {
        folders: Some(list("todo inbox waiting work | archive newsletter paperwork quarantine | sent drafts all_mail | deleted junk banned everything")),
        ..Default::default()
    };
    let out = apply_config(&created, &s).unwrap();
    assert!(out.contains("\nfolders = [\"todo\", \"inbox\", \"waiting\""), "{out}");
    assert_eq!(created.lines().count(), out.lines().count(), "in place of the commented line");
    assert_eq!(config::parse(&out, "").unwrap().config.folder_order.folders, s.folders.clone().unwrap());

    s.folders = Some(FolderOrder::default().folders);
    assert_eq!(apply_config(&out, &s).unwrap(), created, "the default gives the created file back");

    // Screens, and a list completed.
    let mut s = FolderSettings { screens: Some(list("history | files")), ..Default::default() };
    let out = apply_config("", &s).unwrap();
    assert_eq!(config::parse(&out, "").unwrap().config.folder_order.screens, list("history | files contacts tags groups"));

    s.screens = Some(list("history | | files"));
    assert!(apply_config("", &s).unwrap_err().contains("follow each other"));
}

// --- Keys -------------------------------------------------------------------

/// In the created keymap, a key takes the place of the folder's
/// commented-out line, with its comment; the default key puts it back.
#[test]
fn a_key_replaces_the_commented_line_of_its_folder() {
    let created = keymap::template();
    let out = apply_keymap(&created, &keys(&[("todo", Some("f"))])).unwrap();
    let line = out.lines().find(|l| l.starts_with("f = ")).unwrap();
    assert!(line.starts_with("f = \"goto.todo\"") && line.ends_with("# Todo"), "{line}");
    assert!(!out.contains("# t = \"goto.todo\""));
    assert_eq!(created.lines().count(), out.lines().count());
    assert_eq!(goto_key(&out, "todo").as_deref(), Some("f"));
    // `m` and Quarantine follow (batch 1).
    let k = keymap::parse(&out).unwrap().keymap;
    assert!(k.menu("move").unwrap().entries.iter().any(|(c, a)| c.canonical() == "f" && a == "move.todo"));

    let back = apply_keymap(&out, &keys(&[("todo", None)])).unwrap();
    assert_eq!(goto_key(&back, "todo").as_deref(), Some("t"));
    assert!(back.contains("# t = \"goto.todo\""), "{back}");
    // The default key itself is the same as None.
    assert_eq!(apply_keymap(&out, &keys(&[("todo", Some("t"))])).unwrap(), back);
}

/// Two folders swap their keys in one change: each takes the other's.
#[test]
fn two_keys_swapped_at_once() {
    let out = apply_keymap("", &keys(&[("todo", Some("x")), ("junk", Some("t"))])).unwrap();
    assert_eq!((goto_key(&out, "todo").as_deref(), goto_key(&out, "junk").as_deref()), (Some("x"), Some("t")));
    // Back.
    let back = apply_keymap(&out, &keys(&[("todo", None), ("junk", None)])).unwrap();
    assert_eq!((goto_key(&back, "todo").as_deref(), goto_key(&back, "junk").as_deref()), (Some("t"), Some("x")));
}

/// A line of the user giving the new key to another action goes; the other
/// lines and comments of the file stay.
#[test]
fn the_rest_of_the_keymap_is_kept() {
    let text = "# my keys\nversion = 1\n\n[mail]\ne = \"mail.archive\"   # e for done\n\n[menu.goto]\nk = \"goto.inbox\"\nS = \"save.pdf\"\n";
    let out = apply_keymap(text, &keys(&[("sent", Some("S"))])).unwrap();
    assert_eq!(out, "# my keys\nversion = 1\n\n[mail]\ne = \"mail.archive\"   # e for done\n\n[menu.goto]\nk = \"goto.inbox\"\nS = \"goto.sent\"\n");
    // Inbox keeps `k`, written by hand.
    assert_eq!(apply_keymap(text, &keys(&[("inbox", Some("k"))])).unwrap(), text);
    // Screens and characters to quote.
    let out = apply_keymap("", &keys(&[("history", Some("?")), ("files", Some("1"))])).unwrap();
    // Written in the order of the ids.
    assert_eq!(out, "[menu.goto]\n1 = \"goto.files\"\n\"?\" = \"goto.history\"\n");
    assert_eq!(goto_key(&out, "history").as_deref(), Some("?"));
}

#[test]
fn keys_are_checked() {
    for bad in ["ctrl-x", "ab", " ", "\t"] {
        assert!(apply_keymap("", &keys(&[("todo", Some(bad))])).is_err(), "{bad:?}");
    }
    assert!(apply_keymap("", &keys(&[("nothing", Some("x"))])).unwrap_err().contains("names no folder"));
    let e = apply_keymap("[mail]\nj = \"compose.send\"\n", &keys(&[("todo", Some("f"))])).unwrap_err();
    assert!(e.contains("fix it first"), "{e}");
    assert!(valid_folder_key("T") && valid_folder_key(";") && valid_folder_key("é") && !valid_folder_key(""));
    assert_eq!(default_key("history").as_deref(), Some("h"));
    assert_eq!(default_key("tags").as_deref(), Some("T"));
}

#[test]
fn multiline_folder_order_single_quoted_header_conflicts_and_crlf() {
    // Multi-line `[folder_order]` array is replaced whole without leaving
    // trailing lines behind.
    let multiline = "[folder_order]\nfolders = [\n  \"todo\",\n  \"inbox\",\n]\n\n[[other]]\nx = 1\n";
    let mut s = FolderSettings::default();
    s.folders = Some(vec!["inbox".into(), "todo".into()]);
    let out = apply_config(multiline, &s).unwrap();
    assert!(out.contains("folders = [\"inbox\", \"todo\""), "{out}");
    assert!(out.contains("[[other]]\nx = 1\n"), "[[...]] table preserved: {out}");

    // Single-quoted table header works too.
    let sq = "['folder_names']\ninbox = \"Old\"\n";
    let out = apply_config(sq, &names(&[("inbox", Some("New"))])).unwrap();
    assert!(out.contains("inbox = \"New\""), "{out}");

    // CRLF line endings are preserved.
    let crlf = "[folder_names]\r\ninbox = \"Old\"   # keep\r\n";
    let out = apply_config(crlf, &names(&[("inbox", None)])).unwrap();
    assert!(out.contains("\r\n") && out.contains("# keep"), "{out:?}");

    // Conflicting keys in one batch are rejected cleanly.
    let err = apply_keymap("", &keys(&[("todo", Some("x")), ("junk", Some("x"))])).unwrap_err();
    assert!(err.contains("cannot be assigned to both"), "{err}");
}
