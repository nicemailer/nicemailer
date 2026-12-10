//! Tests of `edit.rs`: each change on three files (empty, the created one
//! with every key commented out, one written by hand with comments), the
//! refusals, the keys taken from another action, and undo
//! (`raccourcis.md`, section 12.10).

use super::*;
use crate::keymap::template;

fn add(table: &str, action: &str, key: &str) -> Change {
    Change::Add { table: table.into(), action: action.into(), key: key.into() }
}

fn remove(table: &str, action: &str, key: &str) -> Change {
    Change::Remove { table: table.into(), action: action.into(), key: key.into() }
}

fn set_menu_key(menu: &str, action: &str, key: &str) -> Change {
    Change::SetMenuKey { menu: menu.into(), action: action.into(), key: key.into() }
}

fn reset(table: &str, action: &str) -> Change {
    Change::Reset { table: table.into(), action: action.into() }
}

fn ok(text: &str, changes: &[Change]) -> Applied {
    apply(text, changes).unwrap_or_else(|e| panic!("{changes:?} refused: {e}"))
}

fn err(text: &str, changes: &[Change]) -> EditError {
    match apply(text, changes) {
        Ok(a) => panic!("{changes:?} accepted:\n{}", a.text),
        Err(e) => e,
    }
}

fn displaced(table: &str, key: &str, action: &str) -> Displaced {
    Displaced { table: table.into(), key: key.into(), action: action.into() }
}

/// The lines of `text` from `from` to the next blank line: one table, or
/// the part of the created file a change touched.
fn block<'a>(text: &'a str, from: &str) -> Vec<&'a str> {
    let start = text.find(from).unwrap_or_else(|| panic!("{from:?} not in:\n{text}"));
    text[start..].lines().take_while(|l| !l.is_empty()).collect()
}

/// A file written by hand: comments of the user, a table out of the
/// default order, a key quoted.
const HAND: &str = "\
# My keys, kept in my dotfiles.
version = 1

[compose]
\"cmd-shift-s\" = \"compose.file_and_send\"   # as in my editor

[mail]
e = \"mail.archive\"        # archive with e, as in Gmail
d = \"none\"                # d no longer archives
\"#\" = \"mail.delete\"
";

// ---------------------------------------------------------------------------
// Add
// ---------------------------------------------------------------------------

#[test]
fn a_key_added_to_an_empty_file_gets_its_table() {
    let a = ok("", &[add("mail", "mail.archive", "e")]);
    assert_eq!(a.text, "[mail]\ne = \"mail.archive\"\n");
    assert_eq!(a.keymap.get(Context::Mail, &Chord::parse("e").unwrap()), Some(Some("mail.archive")));
    // `d` still archives: in a context, a key is added to the default one.
    assert_eq!(a.keymap.get(Context::Mail, &Chord::parse("d").unwrap()), Some(Some("mail.archive")));
    assert!(a.displaced.is_empty());
}

#[test]
fn a_table_added_goes_at_its_place_among_the_others() {
    let a = ok(HAND, &[add("everywhere", "app.reload", "f5")]);
    assert!(a.text.contains("version = 1\n\n[everywhere]\nf5 = \"app.reload\"\n\n[compose]\n"), "{}", a.text);
}

#[test]
fn a_key_added_to_the_created_file_goes_at_the_end_of_its_table() {
    let a = ok(&template(), &[add("compose", "compose.file_and_send", "cmd-shift-s")]);
    let compose = block(&a.text, "[compose]\n");
    assert_eq!(compose.last(), Some(&"\"cmd-shift-s\" = \"compose.file_and_send\""), "{compose:?}");
}

#[test]
fn a_key_taken_from_another_action_goes_under_its_commented_line() {
    let a = ok(&template(), &[add("mail", "mail.delete", "d")]);
    let at = a.text.find("# d = \"mail.archive\"").unwrap();
    let next: Vec<&str> = a.text[at..].lines().take(2).collect();
    // The commented line keeps its comment, which names the default
    // action; the new line has none, rather than a wrong one.
    assert!(next[0].ends_with("# done (archive)"), "{next:?}");
    assert_eq!(next[1], "d = \"mail.delete\"");
    assert_eq!(a.displaced, vec![displaced("mail", "d", "mail.archive")]);
}

#[test]
fn a_key_is_written_in_its_one_spelling_and_quoted_when_needed() {
    let a = ok("", &[add("compose", "compose.send", "shift-cmd-s")]);
    assert_eq!(a.text, "[compose]\n\"cmd-shift-s\" = \"compose.send\"\n");
    let a = ok("", &[add("mail", "mail.delete", "shift-x")]);
    assert_eq!(a.text, "[mail]\nX = \"mail.delete\"\n");
}

#[test]
fn a_key_written_by_hand_is_replaced_on_its_line() {
    // `#` deleted; it now flags. The user's line goes, with its place.
    let a = ok(HAND, &[add("mail", "mail.toggle_flag", "#")]);
    assert!(a.text.ends_with("d = \"none\"                # d no longer archives\n\"#\" = \"mail.toggle_flag\"\n"), "{}", a.text);
    assert_eq!(a.displaced, vec![displaced("mail", "#", "mail.delete")]);
}

#[test]
fn adding_a_default_key_back_removes_its_none() {
    let a = ok(HAND, &[add("mail", "mail.archive", "d")]);
    // No commented line in this file: the default goes back commented, so
    // the file still shows the key. The comment of the user's `"none"`
    // goes with it: it says the opposite.
    assert!(a.text.contains("e = \"mail.archive\"        # archive with e, as in Gmail\n# d = \"mail.archive\"\n\"#\""), "{}", a.text);
    assert_eq!(a.keymap.get(Context::Mail, &Chord::parse("d").unwrap()), Some(Some("mail.archive")));
}

#[test]
fn the_comments_and_the_other_tables_are_kept() {
    let a = ok(HAND, &[add("mail", "picker.links", "L")]);
    assert_eq!(a.text, format!("{HAND}L = \"picker.links\"\n"));
}

// ---------------------------------------------------------------------------
// Remove
// ---------------------------------------------------------------------------

#[test]
fn removing_a_default_key_writes_none_under_its_commented_line() {
    let a = ok(&template(), &[remove("mail", "list.down", "j")]);
    let at = a.text.find("# j = \"list.down\"").unwrap();
    assert_eq!(a.text[at..].lines().nth(1), Some("j = \"none\""));
    assert_eq!(a.keymap.get(Context::Mail, &Chord::parse("j").unwrap()), Some(None));
}

#[test]
fn removing_a_key_of_the_user_removes_its_line() {
    let a = ok(HAND, &[remove("compose", "compose.file_and_send", "cmd-shift-s")]);
    assert_eq!(a.text, HAND.replace("\"cmd-shift-s\" = \"compose.file_and_send\"   # as in my editor\n", ""));
}

#[test]
fn removing_a_key_given_by_hand_in_a_child_table_does_not_give_it_back() {
    // `I` flags by default; the user gave it to `goto.inbox` (section 12.6).
    // Removed, it does nothing: flagging does not get it back unasked.
    let text = "[mail]\nI = \"goto.inbox\"\n";
    let a = ok(text, &[remove("mail", "goto.inbox", "I")]);
    assert_eq!(a.text, "[mail]\nI = \"none\"\n");
}

#[test]
fn removing_the_key_of_a_menu_row_removes_the_row() {
    let a = ok(&template(), &[remove("menu.save", "save.eml", "e")]);
    assert!(a.keymap.menu("save").unwrap().entries.iter().all(|(_, a)| a != "save.eml"));
    let a = ok(&a.text, &[set_menu_key("save", "save.eml", "x")]);
    let a = ok(&a.text, &[remove("menu.save", "save.eml", "x")]);
    assert!(a.keymap.menu("save").unwrap().entries.iter().all(|(_, a)| a != "save.eml"), "{}", a.text);
}

// ---------------------------------------------------------------------------
// Menus
// ---------------------------------------------------------------------------

#[test]
fn a_menu_key_replaces_the_rows_key_and_back() {
    let template = template();
    let a = ok(&template, &[set_menu_key("save", "save.text", "x")]);
    let rows = &a.keymap.menu("save").unwrap().entries;
    assert!(rows.contains(&(Chord::parse("x").unwrap(), "save.text".into())));
    assert!(!rows.iter().any(|(c, _)| *c == Chord::parse("t").unwrap()), "t no longer saves as text");
    let back = ok(&a.text, &[set_menu_key("save", "save.text", "t")]);
    assert_eq!(back.text, template);
}

#[test]
fn a_menu_key_taken_from_another_row_is_said() {
    let a = ok(&template(), &[set_menu_key("save", "save.text", "c")]);
    assert_eq!(a.displaced, vec![displaced("menu.save", "c", "save.clipboard")]);
}

#[test]
fn the_menus_of_folders_and_of_the_user_are_not_changed_here() {
    assert!(matches!(err("", &[set_menu_key("goto", "goto.todo", "f")]), EditError::NotEditable { .. }));
    assert!(matches!(err("", &[set_menu_key("move", "move.todo", "f")]), EditError::NotEditable { .. }));
    let mine = "[mail]\nx = \"menu.mine\"\n\n[menu.mine]\nc = \"save.clipboard\"\n";
    assert!(matches!(err(mine, &[set_menu_key("mine", "save.clipboard", "v")]), EditError::NotEditable { .. }));
    // A row of a menu has one key: set, not added.
    assert!(matches!(err("", &[add("menu.save", "save.text", "x")]), EditError::NotEditable { .. }));
}

// ---------------------------------------------------------------------------
// Reset
// ---------------------------------------------------------------------------

#[test]
fn reset_gives_back_the_default_keys_even_one_taken() {
    let a = ok(HAND, &[add("mail", "mail.delete", "d")]);
    let a = ok(&a.text, &[reset("mail", "mail.archive")]);
    assert_eq!(a.displaced, vec![displaced("mail", "d", "mail.delete")]);
    let keys: Vec<String> = a.keymap.contexts[&Context::Mail]
        .iter()
        .filter(|b| b.action.as_deref() == Some("mail.archive"))
        .map(|b| b.chord.canonical())
        .collect();
    assert_eq!(keys, ["d"]);
    assert!(!a.text.contains("e = \"mail.archive\""), "{}", a.text);
}

#[test]
fn reset_of_a_menu_row() {
    let a = ok(&template(), &[set_menu_key("view", "view.one_column", "o")]);
    let a = ok(&a.text, &[reset("menu.view", "view.one_column")]);
    assert_eq!(a.text, template());
}

#[test]
fn reset_changes_nothing_on_the_created_file_for_every_row() {
    let template = template();
    for action in catalog::ACTIONS {
        for table in tables_of(action.id) {
            let a = ok(&template, &[reset(&table.name(), action.id)]);
            assert_eq!(a.text, template, "{} in {table}", action.id);
        }
    }
}

#[test]
fn removing_then_adding_back_every_default_key_gives_the_created_file() {
    let template = template();
    for (context, list) in &defaults().contexts {
        for b in list {
            let (Some(action), key) = (b.action.as_deref(), b.chord.canonical()) else { continue };
            let removed = ok(&template, &[remove(context.name(), action, &key)]);
            // A built-in menu no key opens is a warning, not a refusal:
            // removing `m` or `s` is allowed.
            let back = ok(&removed.text, &[add(context.name(), action, &key)]);
            assert_eq!(back.text, template, "{key} {action} in [{}]", context.name());
        }
    }
}

#[test]
fn the_tables_of_an_action_are_those_of_its_default_keys() {
    let names = |a: &str| tables_of(a).iter().map(Table::name).collect::<Vec<_>>();
    assert_eq!(names("menu.save"), ["mail", "files"]);
    assert_eq!(names("picker.attributes"), ["mail", "files"]);
    assert_eq!(names("save.text"), ["menu.save"]);
    assert_eq!(names("files.sort_name"), ["menu.view"]);
    assert!(names("move.todo").is_empty());
    assert!(names("goto.todo").is_empty(), "the keys of ; are Settings > Folders'");
    assert_eq!(names("help.show"), ["normal"]);
}

// ---------------------------------------------------------------------------
// Refusals: nothing is written
// ---------------------------------------------------------------------------

#[test]
fn refused_changes() {
    let refused = |e: EditError, r: Refusal| matches!(e, EditError::Refused { refusal, .. } if refusal == r);
    assert!(refused(err("", &[add("mail", "mail.archive", "esc")]), Refusal::Reserved));
    assert!(refused(err("", &[add("mail", "mail.archive", "cmd-q")]), Refusal::Reserved));
    assert!(refused(err("", &[set_menu_key("save", "save.text", "esc")]), Refusal::Reserved));
    assert!(refused(err("", &[add("compose", "compose.send", "j")]), Refusal::TypesCharacter));
    assert!(refused(err("", &[add("line_edit", "line.start", "alt-a")]), Refusal::TypesCharacter));
    assert!(refused(err("", &[add("compose", "compose.send", "enter")]), Refusal::EditsText));
    assert!(refused(err("", &[add("picker", "picker.choose", "left")]), Refusal::EditsText));

    assert!(matches!(err("", &[add("contacts", "mail.archive", "x")]), EditError::NotEditable { .. }));
    assert!(matches!(err("", &[add("normal", "goto.inbox", "I")]), EditError::NotEditable { .. }));
    assert!(matches!(err("", &[add("mail", "mail.archive", "d")]), EditError::AlreadyBound { .. }));
    assert!(matches!(err("", &[remove("mail", "mail.archive", "e")]), EditError::NotBound { .. }));
    assert!(matches!(err("", &[add("nowhere", "mail.archive", "e")]), EditError::UnknownTable(_)));
    assert!(matches!(err("", &[add("mail", "mail.burn", "e")]), EditError::UnknownAction(_)));
    assert!(matches!(err("", &[add("mail", "mail.archive", "shift-/")]), EditError::BadKey { .. }));
    assert!(matches!(err("[mail\n", &[add("mail", "mail.archive", "e")]), EditError::FileRefused(_)));
}

#[test]
fn a_change_that_would_make_the_file_invalid_is_refused() {
    // `x` opens the user's menu: taken, no key would open it.
    let mine = "[mail]\nx = \"menu.mine\"\n\n[menu.mine]\nc = \"save.clipboard\"\n";
    assert!(matches!(err(mine, &[add("mail", "mail.archive", "x")]), EditError::Invalid(_)));
}

#[test]
fn a_table_in_a_form_these_lines_do_not_handle_is_refused() {
    let inline = "mail = { e = \"mail.archive\" }\n";
    assert!(apply(inline, &[add("mail", "mail.delete", "x")]).is_err());
}

#[test]
fn changes_are_applied_together_or_not_at_all() {
    // A replacement: the second change is refused, the first is not kept.
    let e = err("", &[remove("mail", "mail.archive", "d"), add("mail", "mail.archive", "esc")]);
    assert!(matches!(e, EditError::Refused { .. }));
    let a = ok("", &[remove("mail", "mail.archive", "d"), add("mail", "mail.archive", "e")]);
    assert_eq!(a.text, "[mail]\nd = \"none\"\ne = \"mail.archive\"\n");
    // The action edited loses `d` on purpose: not said as taken.
    assert!(a.displaced.is_empty());
}

// ---------------------------------------------------------------------------
// Undo
// ---------------------------------------------------------------------------

#[test]
fn undo_gives_back_the_text_as_it_was() {
    let a = ok(HAND, &[add("mail", "mail.delete", "d"), reset("mail", "mail.archive")]);
    let undone = ok(&a.text, &[Change::Restore { text: a.undo.text.clone(), expected: a.undo.expected.clone() }]);
    assert_eq!(undone.text, HAND);
}

#[test]
fn undo_is_refused_once_the_file_changed() {
    let a = ok(HAND, &[add("mail", "mail.delete", "x")]);
    let edited_by_hand = format!("{}# a comment\n", a.text);
    let restore = Change::Restore { text: a.undo.text, expected: a.undo.expected };
    assert_eq!(err(&edited_by_hand, std::slice::from_ref(&restore)), EditError::Changed);
    assert_eq!(err(&a.text, &[restore, add("mail", "mail.delete", "y")]), EditError::RestoreNotAlone);
}
