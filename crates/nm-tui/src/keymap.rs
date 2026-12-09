//! The keymap of the TUI (`specifications/tui.md`, section 6): read from the
//! core with `keymap_get`, at startup and at each `KeymapChanged`, then
//! translated for the terminal by [`to_terminal`] — a terminal receives no
//! ⌘, so `cmd-` becomes `alt-` (section 6.2).

use std::collections::BTreeMap;

use nm_api::{KeyBinding, KeymapView};

use crate::keys::{self, Key, mods};

/// A binding after translation: the key the terminal really sends, the
/// action, and whether the key needs a terminal with the kitty protocol
/// (section 6.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Binding {
    pub key: Key,
    pub action: String,
    /// The key is the control side of an ambiguous pair: without keyboard
    /// enhancements the named key wins and this binding does nothing.
    pub needs_modern_terminal: bool,
}

/// A menu of the keymap (`[menu.<name>]`): its rows, in display order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Menu {
    pub name: String,
    pub builtin: bool,
    pub entries: Vec<Binding>,
}

/// The keymap in effect, translated for the terminal.
#[derive(Debug, Clone, Default)]
pub struct Keymap {
    /// The bindings of each context, translated, collisions removed.
    pub contexts: BTreeMap<String, Vec<Binding>>,
    pub menus: Vec<Menu>,
    /// The bindings dropped by a collision, for `--keys` and the docs:
    /// `(context, key, action)`.
    pub collisions: Vec<(String, String, String)>,
    /// Why the file on disk was refused, if it was (the core keeps the
    /// previous keys; the TUI shows this once in the status bar).
    pub error: Option<String>,
}

/// Translates one key of `keymap.toml` for the terminal (section 6.2):
/// `cmd-` becomes `alt-` (`cmd-enter` → `alt-enter`, `cmd-shift-enter` →
/// `alt-shift-enter`, `cmd-alt-f` → `alt-f`); a key already written `alt-…`
/// applies as is.
pub fn to_terminal(key: &str) -> Option<Key> {
    let mut k = Key::parse(key)?;
    if k.mods & mods::CMD != 0 {
        k.mods &= !mods::CMD;
        k.mods |= mods::ALT;
    }
    Some(k)
}

impl Keymap {
    /// Builds the translated keymap from what `keymap_get` returned. The
    /// collisions are computed once here (section 6.2): when a translated key
    /// is already bound in the same context — or two translations land on the
    /// same key — the native binding wins and the translated one is dropped.
    pub fn from_view(view: &KeymapView) -> Keymap {
        let error = view.error.as_ref().map(|e| match e.line {
            Some(line) => format!("line {line}: {}", e.message),
            None => e.message.clone(),
        });
        let mut out = Keymap { error, ..Default::default() };
        for (context, bindings) in &view.contexts {
            out.contexts.insert(context.clone(), translate_bindings(bindings, context, &mut out.collisions));
        }
        for menu in &view.menus {
            out.menus.push(Menu {
                name: menu.name.clone(),
                builtin: menu.builtin,
                entries: translate_bindings(&menu.entries, &format!("menu.{}", menu.name), &mut out.collisions),
            });
        }
        out
    }

    /// The action of `key` in the context chain: the most precise context
    /// first, then its parents (`raccourcis.md`, section 5.1). A binding
    /// `none` hides the key of a parent: no action.
    pub fn action(&self, chain: &[&str], key: Key) -> Option<&str> {
        for context in chain {
            if let Some(bindings) = self.contexts.get(*context) {
                if let Some(b) = bindings.iter().find(|b| b.key == key) {
                    return if b.action == "none" { None } else { Some(b.action.as_str()) };
                }
            }
        }
        None
    }

    /// The menu of `name`, if the keymap has one.
    pub fn menu(&self, name: &str) -> Option<&Menu> {
        self.menus.iter().find(|m| m.name == name)
    }

    /// The bindings of `context`, for `--keys` and the help.
    pub fn bindings(&self, context: &str) -> &[Binding] {
        self.contexts.get(context).map(Vec::as_slice).unwrap_or(&[])
    }
}

/// Translates the bindings of one context or menu, removing the collisions.
fn translate_bindings(bindings: &[KeyBinding], context: &str, collisions: &mut Vec<(String, String, String)>) -> Vec<Binding> {
    let mut native: Vec<(Key, &KeyBinding)> = Vec::new();
    let mut translated: Vec<(Key, &KeyBinding)> = Vec::new();
    for b in bindings {
        let Some(key) = Key::parse(&b.key) else { continue };
        if key.mods & mods::CMD != 0 {
            translated.push((to_terminal(&b.key).expect("a cmd- key translates"), b));
        } else {
            native.push((key, b));
        }
    }
    let mut out: Vec<Binding> = Vec::with_capacity(native.len() + translated.len());
    let mut taken: Vec<Key> = Vec::with_capacity(native.len() + translated.len());
    for (key, b) in native {
        taken.push(key);
        out.push(Binding { key, action: b.action.clone(), needs_modern_terminal: keys::is_ambiguous_without_enhancements(key) });
    }
    for (key, b) in translated {
        // The native binding wins; so does the first translation on a key.
        if taken.contains(&key) {
            collisions.push((context.to_string(), b.key.clone(), b.action.clone()));
            continue;
        }
        taken.push(key);
        out.push(Binding { key, action: b.action.clone(), needs_modern_terminal: keys::is_ambiguous_without_enhancements(key) });
    }
    out
}

/// The parent chain of a context, most precise first (`raccourcis.md`, 5.1).
/// A line of the reply screen (the subject, a recipient line) is the one
/// place where `line_edit` goes on to `compose` (so that `alt-enter` sends
/// from a line): `compose_line`. A picker's line does not see the keys of
/// the reply.
pub fn chain(context: &str) -> &'static [&'static str] {
    match context {
        "mail" => &["mail", "normal", "everywhere"],
        "quarantine" => &["quarantine", "mail", "normal", "everywhere"],
        "menu_navigation" => &["menu_navigation", "everywhere"],
        "picker" => &["picker", "line_edit", "everywhere"],
        "line_edit" => &["line_edit", "everywhere"],
        "compose_line" => &["line_edit", "compose", "everywhere"],
        "choice" => &["choice", "everywhere"],
        "compose" => &["compose", "everywhere"],
        "normal" => &["normal", "everywhere"],
        _ => &["everywhere"],
    }
}

/// Whether the terminal implements `action` (section 4, "Exclu de la v1"): an
/// action it does not do says "Not available in the terminal yet" and is left
/// out of the help.
pub fn in_terminal(action: &str) -> bool {
    const EXCLUDED: &[&str] = &[
        "picker.tag",
        "picker.group",
        "menu.save",
        "mail.unsubscribe",
        "mail.rename",
        "sender.card",
        "sender.mails",
        "compose.toggle_plain",
        "compose.attach",
        "compose.paste",
        "compose.paste_plain",
        "goto.contacts",
        "goto.tags",
        "goto.groups",
        "goto.files",
        "goto.history",
        "window.full_screen",
        "text.bigger",
        "text.smaller",
        "text.reset",
        "view.reset_columns_width",
        "view.toggle_remote_images",
        "view.choose_theme",
        "view.toggle_key_hints",
        "line.select_all",
        "line.copy",
        "line.cut",
        "line.paste",
    ];
    !(action.starts_with("ai.") || action.starts_with("files.") || action.starts_with("save.") || EXCLUDED.contains(&action))
}

/// The English label of an action, for the menus and the help (`?`). Actions
/// excluded from v1 are filtered out of the help via [`in_terminal`]; labels
/// still exist for menus they may appear in.
pub fn action_label(action: &str) -> String {
    (match action {
        "app.quit" => "Quit",
        "app.reload" => "Reload",
        "help.show" => "Help",
        "menu.goto" => "Go to folder…",
        "menu.view" => "View…",
        "menu.move" => "Move to…",
        "picker.accounts" => "Accounts…",
        "list.down" => "Next mail",
        "list.up" => "Previous mail",
        "list.mark_down" => "Mark and go down",
        "list.mark_up" => "Mark and go up",
        "list.mark_all" => "Mark all",
        "list.half_page_down" => "Half page down",
        "list.half_page_up" => "Half page up",
        "mail.open" => "Open",
        "reader.open_or_page_down" => "Open / page down",
        "reader.page_down" => "Page down",
        "reader.page_up" => "Page up",
        "reader.toggle_all" => "Unfold / fold all",
        "message.next" => "Next message",
        "message.previous" => "Previous message",
        "view.toggle_html" => "Text / HTML",
        "view.one_column" => "One column",
        "view.two_columns" => "Two columns",
        "view.three_columns" => "Three columns",
        "view.toggle_list_layout" => "List: one / three lines",
        "view.cycle_status_bar" => "Status bar: bottom / top / hidden",
        "view.sort_received" => "Sort by date",
        "view.sort_modified" => "Sort by change",
        "undo.last" => "Undo",
        "mail.archive" => "Done (archive)",
        "mail.delete" => "Delete",
        "mail.toggle_seen" => "Read / unread",
        "mail.mark_seen" => "Mark read",
        "mail.toggle_flag" => "Flag",
        "compose.reply_all" => "Reply to all",
        "compose.reply_sender" => "Reply to sender",
        "compose.forward" => "Forward",
        "compose.new" => "New mail",
        "picker.search" => "Search…",
        "picker.attributes" => "Filter…",
        "picker.links" => "Attachments…",
        "reader.skip_quoted" => "Skip the quoted text",
        "sender.copy" | "sender.card_or_copy" => "Copy the sender's address",
        "compose.send" => "Send",
        "compose.file_and_send" => "Choose the filing, then send",
        "compose.filing" => "Filing after sending",
        "compose.abandon" => "Abandon the draft",
        "compose.from" => "Sending address…",
        "compose.bcc" => "Bcc line",
        "compose.next_field" => "Next field",
        "compose.previous_field" => "Previous field",
        other if other.starts_with("goto.") => return goto_label(other),
        other if other.starts_with("move.") => return goto_label(&format!("goto.{}", other.strip_prefix("move.").unwrap_or(other))),
        _ => return action.replace('.', " "),
    })
    .to_string()
}

fn goto_label(action: &str) -> String {
    let role = action.strip_prefix("goto.").unwrap_or(action);
    match role {
        "work" => "Work".into(),
        "all_mail" => "All Mail".into(),
        "everything" => "Everything".into(),
        other => {
            let name = nm_api::FolderRole::parse(other).map(|r| r.as_str().to_string()).unwrap_or_else(|| other.to_string());
            let mut c = name.chars();
            match c.next() {
                Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
                None => name,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nm_api::{ConfigProblem, KeymapMenu};

    fn view(contexts: &[(&str, &[(&str, &str)])], menus: &[(&str, bool, &[(&str, &str)])]) -> KeymapView {
        KeymapView {
            path: "/tmp/keymap.toml".into(),
            exists: true,
            contexts: contexts
                .iter()
                .map(|(c, bs)| (c.to_string(), bs.iter().map(|(k, a)| KeyBinding { key: k.to_string(), action: a.to_string() }).collect()))
                .collect(),
            menus: menus
                .iter()
                .map(|(n, b, es)| KeymapMenu {
                    name: n.to_string(),
                    builtin: *b,
                    entries: es.iter().map(|(k, a)| KeyBinding { key: k.to_string(), action: a.to_string() }).collect(),
                })
                .collect(),
            error: None,
            warnings: vec![ConfigProblem { file: "keymap.toml".into(), line: None, key: None, message: String::new() }],
        }
    }

    #[test]
    fn cmd_becomes_alt() {
        assert_eq!(to_terminal("cmd-enter").unwrap().to_canonical(), "alt-enter");
        assert_eq!(to_terminal("cmd-esc").unwrap().to_canonical(), "alt-esc");
        assert_eq!(to_terminal("cmd-a").unwrap().to_canonical(), "alt-a");
        assert_eq!(to_terminal("cmd-shift-enter").unwrap().to_canonical(), "alt-shift-enter");
        assert_eq!(to_terminal("cmd-alt-f").unwrap().to_canonical(), "alt-f");
        assert_eq!(to_terminal("ctrl-cmd-f").unwrap().to_canonical(), "ctrl-alt-f");
        assert_eq!(to_terminal("alt-q").unwrap().to_canonical(), "alt-q");
        assert_eq!(to_terminal("q").unwrap().to_canonical(), "q");
        assert_eq!(to_terminal("cmd-q").unwrap().to_canonical(), "alt-q");
    }

    #[test]
    fn a_collision_keeps_the_native_binding() {
        // `cmd-left` (line.start) would become alt-left, already line.word_left.
        let v = view(&[("line_edit", &[("ctrl-a", "line.start"), ("home", "line.start"), ("cmd-left", "line.start"), ("alt-left", "line.word_left")])], &[]);
        let km = Keymap::from_view(&v);
        let keys: Vec<String> = km.bindings("line_edit").iter().map(|b| b.key.to_canonical()).collect();
        assert!(keys.contains(&"alt-left".to_string()), "{keys:?}");
        let alt_left = km.bindings("line_edit").iter().find(|b| b.key == Key::parse("alt-left").unwrap()).unwrap();
        assert_eq!(alt_left.action, "line.word_left", "the native binding wins");
        assert!(km.collisions.iter().any(|(c, k, a)| c == "line_edit" && k == "cmd-left" && a == "line.start"), "{:?}", km.collisions);
        // line.start keeps ctrl-a and home.
        assert!(km.bindings("line_edit").iter().any(|b| b.key == Key::parse("ctrl-a").unwrap() && b.action == "line.start"));
    }

    #[test]
    fn two_translations_on_one_key_keep_the_first() {
        let v = view(&[("mail", &[("cmd-x", "a.first"), ("cmd-alt-x", "a.second")])], &[]);
        let km = Keymap::from_view(&v);
        // cmd-alt-x -> alt-x, cmd-x -> alt-x: the first (in file order) wins.
        let altx = km.bindings("mail").iter().filter(|b| b.key == Key::parse("alt-x").unwrap()).collect::<Vec<_>>();
        assert_eq!(altx.len(), 1);
        assert_eq!(altx[0].action, "a.first");
        assert_eq!(km.collisions.len(), 1);
    }

    #[test]
    fn the_context_chain_goes_to_the_parents_and_none_hides() {
        let v = view(
            &[
                ("everywhere", &[("alt-r", "app.reload")]),
                ("normal", &[(";", "menu.goto"), ("q", "app.quit")]),
                ("mail", &[("j", "list.down"), (";", "none")]),
            ],
            &[],
        );
        let km = Keymap::from_view(&v);
        assert_eq!(km.action(chain("mail"), Key::char('j')), Some("list.down"));
        // `;` in mail is none: the menu.goto of normal is hidden.
        assert_eq!(km.action(chain("mail"), Key::char(';')), None);
        assert_eq!(km.action(chain("normal"), Key::char(';')), Some("menu.goto"));
        assert_eq!(km.action(chain("mail"), Key::parse("alt-r").unwrap()), Some("app.reload"));
        assert_eq!(km.action(chain("mail"), Key::char('q')), Some("app.quit"));
        assert_eq!(km.action(chain("menu_navigation"), Key::char('j')), None);
    }

    #[test]
    fn a_picker_line_does_not_see_the_keys_of_the_reply() {
        let v = view(
            &[
                ("line_edit", &[("ctrl-a", "line.start")]),
                ("compose", &[("cmd-enter", "compose.send"), ("tab", "compose.next_field")]),
                ("picker", &[("enter", "picker.choose")]),
            ],
            &[],
        );
        let km = Keymap::from_view(&v);
        let alt_enter = Key::parse("alt-enter").unwrap();
        assert_eq!(km.action(chain("picker"), alt_enter), None, "no send from the search line");
        assert_eq!(km.action(chain("picker"), Key::parse("ctrl-a").unwrap()), Some("line.start"));
        assert_eq!(km.action(chain("compose_line"), alt_enter), Some("compose.send"), "a line of the reply sends");
        assert_eq!(km.action(chain("compose_line"), Key::parse("ctrl-a").unwrap()), Some("line.start"));
    }

    #[test]
    fn ambiguous_keys_are_marked() {
        let v = view(&[("mail", &[("ctrl-i", "ai.compose_menu"), ("ctrl-j", "message.next"), ("tab", "compose.next_field")])], &[]);
        let km = Keymap::from_view(&v);
        let ctrli = km.bindings("mail").iter().find(|b| b.key == Key::parse("ctrl-i").unwrap()).unwrap();
        assert!(ctrli.needs_modern_terminal);
        // ctrl-j is distinct from Enter in raw mode (phase 0): not marked.
        let ctrlj = km.bindings("mail").iter().find(|b| b.key == Key::parse("ctrl-j").unwrap()).unwrap();
        assert!(!ctrlj.needs_modern_terminal);
    }

    #[test]
    fn menus_are_translated_too() {
        let v = view(&[], &[("move", true, &[("i", "move.inbox"), ("cmd-enter", "menu.choose_alt")])]);
        let km = Keymap::from_view(&v);
        let m = km.menu("move").unwrap();
        assert_eq!(m.entries[1].key.to_canonical(), "alt-enter");
    }

    #[test]
    fn error_without_line_omits_line_zero() {
        let mut v = view(&[], &[]);
        v.error = Some(ConfigProblem { file: "keymap.toml".into(), line: None, key: None, message: "bad syntax".into() });
        assert_eq!(Keymap::from_view(&v).error.as_deref(), Some("bad syntax"));
        v.error.as_mut().unwrap().line = Some(7);
        assert_eq!(Keymap::from_view(&v).error.as_deref(), Some("line 7: bad syntax"));
    }
}
