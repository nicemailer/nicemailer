//! Top-level key routing, paste handling, Escape, menus, pickers,
//! attribute selector, and confirmation choices (`specifications/tui.md`,
//! sections 6 and 7.4).

use nm_api::{AddressView, FolderRole, ThreadFilter, method};
use serde_json::json;

use super::{
    ChoiceAction, Columns, Connection, Effect, Overlay, Pending, PickerKind, Scope, Screen, State,
    compose, workflow,
};
use crate::keymap;
use crate::keys::{Key, KeyCode};
use crate::strings;

/// A key press, routed through the keymap (section 6.1): the context chain of
/// what is open, most precise first. `esc` is reserved: it goes back, like in
/// the app.
pub(crate) fn on_key(state: &mut State, key: Key) -> Vec<Effect> {
    state.touch();
    // Reserved keys (section 6.2): `alt-q` quits everywhere, and `q` does too
    // when no keymap is loaded yet (the connecting screen). With a keymap, `q`
    // quits through the `normal` context, and an open menu takes the key before
    // `normal` (`menu.move` binds `q` to `move.quarantine` there).
    if key == Key::alt('q') || (key == Key::char('q') && state.keymap.is_none()) {
        state.quit = true;
        return vec![Effect::Quit];
    }
    // `ctrl-z` suspends like vim, unless `keymap.toml` binds it (section
    // 5.4). In raw mode it is a key, not the `SIGTSTP` of a shell.
    if key == Key::ctrl('z') && !keymap_binds(state, key) {
        return vec![Effect::Suspend];
    }
    if state.connection != Connection::Connected {
        // During a cut, `q` still quits where it is not text (the reply
        // screen and the pickers have their lines).
        if key == Key::char('q') && state.compose.is_none() && !matches!(state.overlay, Overlay::Picker(_)) {
            state.quit = true;
            return vec![Effect::Quit];
        }
        // A command typed during the cut is refused, never queued silently
        // (section 10).
        state.status = Some(strings::NOT_CONNECTED.to_string());
        return Vec::new();
    }
    if state.screen == Screen::Connecting {
        state.status = Some(strings::NOT_CONNECTED.to_string());
        return Vec::new();
    }
    if key == Key::esc() {
        return on_esc(state);
    }
    match &state.overlay {
        Overlay::Menu { .. } => on_menu_key(state, key),
        Overlay::Picker(_) => on_picker_key(state, key),
        Overlay::Choice { .. } => on_choice_key(state, key),
        Overlay::Help => {
            if key == Key::char('?') {
                state.overlay = Overlay::None;
            }
            Vec::new()
        }
        // The reply screen replaces the reader: its keys go to it (8.5).
        Overlay::None if state.compose.is_some() => compose::on_compose_key(state, key),
        Overlay::None => workflow::on_mail_key(state, key),
    }
}

/// Whether `key` is bound to an action in any context of the keymap.
fn keymap_binds(state: &State, key: Key) -> bool {
    state
        .keymap
        .as_ref()
        .map(|km| km.contexts.values().flatten().chain(km.menus.iter().flat_map(|m| &m.entries)).any(|b| b.key == key && b.action != "none"))
        .unwrap_or(false)
}

/// Text pasted in the terminal: into the line that has the keys — the
/// query of a picker, a line of the reply — on one line. A recipient line
/// makes addresses of it at once (`parse_addresses`), as typing `,` would.
pub(crate) fn on_paste(state: &mut State, text: &str) -> Vec<Effect> {
    if state.connection != Connection::Connected {
        state.status = Some(strings::NOT_CONNECTED.to_string());
        state.touch();
        return Vec::new();
    }
    state.touch();
    let text = crate::line::one_line(text);
    if let Overlay::Picker(_) = &state.overlay {
        edit_picker_query(state, |q, cursor| crate::line::insert(q, cursor, &text));
        return Vec::new();
    }
    if state.overlay != Overlay::None {
        return Vec::new();
    }
    let Some(c) = &mut state.compose else { return Vec::new() };
    if c.sending {
        return Vec::new();
    }
    let field = c.field;
    match field {
        crate::compose::ComposeField::Subject => {
            crate::line::insert(&mut c.subject, &mut c.cursor, &text);
            Vec::new()
        }
        f if f.is_address() => {
            let mut cursor = c.cursor;
            if let Some((_, line)) = c.line_mut(f) {
                crate::line::insert(line, &mut cursor, &text);
            }
            c.cursor = cursor;
            compose::commit_address_line(state, f, None)
        }
        _ => Vec::new(),
    }
}

/// A question (`choice`): `y` / `n` answer it, esc gives up.
fn on_choice_key(state: &mut State, key: Key) -> Vec<Effect> {
    let Overlay::Choice { .. } = &state.overlay else { return Vec::new() };
    if key == Key::char('y') {
        let action = match &state.overlay {
            Overlay::Choice { action, .. } => (**action).clone(),
            _ => unreachable!(),
        };
        state.overlay = Overlay::None;
        return match action {
            ChoiceAction::Move { threads, target } => workflow::move_threads(state, &threads, target, true),
            // Restore the unsaved text of a draft file (section 8.5).
            ChoiceAction::OrphanFile { path } => vec![Effect::ReadFile { path }],
        };
    }
    if key == Key::char('n') {
        let action = match &state.overlay {
            Overlay::Choice { action, .. } => (**action).clone(),
            _ => unreachable!(),
        };
        state.overlay = Overlay::None;
        return match action {
            ChoiceAction::Move { .. } => {
                state.status = Some(strings::NOT_MOVED.to_string());
                Vec::new()
            }
            // Discard the unsaved file: it is deleted (section 8.5), and
            // the next one, if any, is proposed.
            ChoiceAction::OrphanFile { path } => {
                state.orphan_files.retain(|(_, p, _)| p != &path);
                compose::propose_next_orphan(state);
                vec![Effect::DeleteFile { path }]
            }
        };
    }
    Vec::new()
}

/// `esc`: back, like in the app — cancel attribute value editing, close the
/// overlay, else leave full-screen mail in `v1`, else unmark, else clear the
/// status message.
fn on_esc(state: &mut State) -> Vec<Effect> {
    match &mut state.overlay {
        Overlay::Picker(p) if p.kind == PickerKind::Attributes && p.editing.is_some() => {
            // Cancel value editing and return to the attribute list instead of
            // closing the entire selector.
            p.editing = None;
            p.query.clear();
            p.cursor = 0;
            p.selected = 0;
            p.entries = crate::filter::attribute_rows(&state.list.filter, "");
            return Vec::new();
        }
        Overlay::None => {
            // In the reply screen, esc closes the suggestions first, then
            // keeps the draft and goes back to the mail (section 8.5) —
            // not while a send is handed to the core: the draft is leaving.
            if let Some(c) = &mut state.compose {
                if c.sending {
                    state.status = Some(strings::SEND_IN_PROGRESS.to_string());
                    return Vec::new();
                }
                if !c.suggestions.is_empty() {
                    c.suggestions.clear();
                    c.sugg_field = None;
                    return Vec::new();
                }
                return compose::close_compose(state);
            }
            if state.list.query.is_some() {
                // esc leaves the search results, back to the folder's list
                // (section 8.3).
                state.list.query = None;
                state.status = None;
                state.reader = None;
                return state.open_list();
            }
            if state.layout.columns == Columns::One {
                if let Some(reader) = &mut state.reader {
                    if reader.full {
                        reader.full = false;
                        // Leaving full-screen in `v1` stops here and does not
                        // also wipe marks or status on the same keypress.
                        return Vec::new();
                    }
                }
            }
            if !state.marks.is_empty() {
                // Escape unmarks (section 8.2).
                let n = state.marks.len();
                state.marks.clear();
                state.status = Some(strings::marks_removed(n));
            } else {
                state.status = None;
            }
        }
        _ => state.overlay = Overlay::None,
    }
    Vec::new()
}

/// A key with a menu open: a letter of the menu chooses its row; the rest goes
/// to `menu_navigation` (next, previous, choose), then `everywhere`.
fn on_menu_key(state: &mut State, key: Key) -> Vec<Effect> {
    let Overlay::Menu { rows, .. } = &mut state.overlay else { return Vec::new() };
    if let Some(row) = rows.iter().find(|r| r.key == key) {
        let action = row.action.clone();
        state.overlay = Overlay::None;
        return workflow::dispatch(state, &action);
    }
    let count = rows.len();
    let Some(keymap) = &state.keymap else { return Vec::new() };
    match keymap.action(keymap::chain("menu_navigation"), key) {
        Some("menu.next") => {
            if let Overlay::Menu { selected, .. } = &mut state.overlay {
                *selected = (*selected + 1).min(count.saturating_sub(1));
            }
        }
        Some("menu.previous") => {
            if let Overlay::Menu { selected, .. } = &mut state.overlay {
                *selected = selected.saturating_sub(1);
            }
        }
        Some("menu.choose") => {
            if let Overlay::Menu { rows, selected, .. } = &state.overlay {
                if let Some(row) = rows.get(*selected) {
                    let action = row.action.clone();
                    state.overlay = Overlay::None;
                    return workflow::dispatch(state, &action);
                }
            }
        }
        _ => {
            state.status = Some(strings::no_command(&key.to_canonical()));
        }
    }
    Vec::new()
}

/// A key with a picker open: `picker` then `line_edit` then `everywhere`.
fn on_picker_key(state: &mut State, key: Key) -> Vec<Effect> {
    let Some(keymap) = &state.keymap else { return Vec::new() };
    let action = keymap.action(keymap::chain("picker"), key);
    match action {
        Some("picker.next") => {
            if let Overlay::Picker(p) = &mut state.overlay {
                p.selected = (p.selected + 1).min(p.entries.len().saturating_sub(1));
            }
        }
        Some("picker.previous") => {
            if let Overlay::Picker(p) = &mut state.overlay {
                p.selected = p.selected.saturating_sub(1);
            }
        }
        Some("picker.choose") | Some("picker.choose_alt") => {
            let alt = action == Some("picker.choose_alt");
            // The search line (`/`) has no rows: enter runs the query
            // (section 8.3).
            let search_query = match &state.overlay {
                Overlay::Picker(p) if p.kind == PickerKind::Search => Some(p.query.trim().to_string()),
                _ => None,
            };
            if let Some(query) = search_query {
                state.overlay = Overlay::None;
                if query.is_empty() {
                    return Vec::new();
                }
                state.list.query = Some(query.clone());
                state.status = Some(strings::search_query(&query));
                state.reader = None;
                return state.open_list();
            }
            // The attribute selector stays open while choosing: the chips of
            // the status bar follow each choice (ui.md, « Sélecteur
            // d'attributs »).
            if matches!(&state.overlay, Overlay::Picker(p) if p.kind == PickerKind::Attributes) {
                return choose_attribute(state);
            }
            let chosen = match &state.overlay {
                Overlay::Picker(p) => p.entries.get(p.selected).cloned(),
                _ => None,
            };
            let kind = p_kind(state);
            state.overlay = Overlay::None;
            if let Some((value, action)) = chosen {
                return dispatch_picker(state, kind, &value, &action, alt);
            }
        }
        other => {
            // The query line: the `line_edit` actions, the arrows, and the
            // characters typed (with their case).
            let line_action = other.filter(|a| a.starts_with("line.")).or_else(|| crate::line::native_action(key));
            if let Some(action) = line_action {
                let action = action.to_string();
                let mut known = true;
                edit_picker_query(state, |q, cursor| known = crate::line::apply(&action, q, cursor));
                if !known {
                    state.status = Some(strings::NOT_IN_TERMINAL.to_string());
                }
                return Vec::new();
            }
            if let Some(text) = key.typed_text() {
                edit_picker_query(state, |q, cursor| crate::line::insert(q, cursor, &text));
                return Vec::new();
            }
            if key == (Key { code: KeyCode::Backspace, mods: 0 }) {
                edit_picker_query(state, |q, cursor| {
                    crate::line::backspace(q, cursor);
                });
                return Vec::new();
            }
            state.status = Some(strings::no_command(&key.to_canonical()));
        }
    }
    Vec::new()
}

/// Edits the query of the open picker and recomputes its filtered entries.
fn edit_picker_query(state: &mut State, edit: impl FnOnce(&mut String, &mut usize)) {
    let (kind, editing, query) = match &mut state.overlay {
        Overlay::Picker(p) => {
            edit(&mut p.query, &mut p.cursor);
            p.selected = 0;
            (p.kind, p.editing.clone(), p.query.clone())
        }
        _ => return,
    };
    // While editing an attribute's value, the query line holds the value:
    // the rows stay as they are.
    if editing.is_some() {
        return;
    }
    let entries = picker_entries(state, kind, &query);
    if let Overlay::Picker(p) = &mut state.overlay {
        p.entries = entries;
    }
}

fn p_kind(state: &State) -> PickerKind {
    match &state.overlay {
        Overlay::Picker(p) => p.kind,
        _ => PickerKind::Accounts,
    }
}

/// The entries of a picker, filtered by the query.
pub(crate) fn picker_entries(state: &State, kind: PickerKind, query: &str) -> Vec<(String, String)> {
    match kind {
        PickerKind::Accounts => {
            let mut entries: Vec<(String, String)> = Vec::new();
            if state.accounts.len() > 1 {
                entries.push(("all".to_string(), "picker.accounts.all".to_string()));
            }
            for a in &state.accounts {
                entries.push((a.key.clone(), format!("picker.accounts.{}", a.id)));
            }
            entries.retain(|(name, _)| query.is_empty() || name.to_lowercase().contains(&query.to_lowercase()));
            entries
        }
        // `/` is a pure line: no rows, enter searches.
        PickerKind::Search => Vec::new(),
        // `f`: the rows of the attribute selector, ranked by the query.
        PickerKind::Attributes => crate::filter::attribute_rows(&state.list.filter, query),
        // `l`: the attachments of the open mail, filtered on the name.
        PickerKind::Attachments => attachment_entries(state)
            .into_iter()
            .filter(|(name, _)| query.is_empty() || crate::filter::fold(name).contains(&crate::filter::fold(query)))
            .collect(),
        // `alt-f`: the sending addresses of the reply screen.
        PickerKind::Senders => {
            let senders = state.compose.as_ref().map(|c| c.senders.clone()).unwrap_or_default();
            senders
                .into_iter()
                .map(|s| {
                    let label = match &s.name {
                        Some(n) => format!("{n} <{}> · {}", s.addr, s.account),
                        None => format!("{} · {}", s.addr, s.account),
                    };
                    (label, format!("sender.{}:{}", s.account_id, s.addr))
                })
                .filter(|(label, _)| query.is_empty() || crate::filter::fold(label).contains(&crate::filter::fold(query)))
                .collect()
        }
    }
}

/// The rows of the attachments picker (`l`): one per file of the open
/// conversation, with its size (section 7.3).
pub(crate) fn attachment_entries(state: &State) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if let Some(reader) = &state.reader {
        if let Some(thread) = &reader.thread {
            for message in &thread.messages {
                for att in &message.attachments {
                    let name = att.filename.clone().unwrap_or_else(|| format!("attachment-{}", att.id));
                    out.push((format!("📎 {} ({})", name, crate::text::human_size(att.size)), format!("attach.{}", att.id)));
                }
            }
        }
    }
    out
}

/// The file name of an attachment of the open mail, for the save.
fn attachment_filename(state: &State, id: i64) -> Option<String> {
    state
        .reader
        .as_ref()?
        .thread
        .as_ref()?
        .messages
        .iter()
        .flat_map(|m| &m.attachments)
        .find(|a| a.id == id)
        .map(|a| a.filename.clone().unwrap_or_else(|| format!("attachment-{id}")))
}

/// Enter on the attribute selector (`f`): a flag row toggles the attribute,
/// a value row opens its line, "clear" empties the filter; the selector stays
/// open and the list is reloaded with the new `filter` (section 8.3).
fn choose_attribute(state: &mut State) -> Vec<Effect> {
    let (editing, query, action) = match &state.overlay {
        Overlay::Picker(p) => (p.editing.clone(), p.query.clone(), p.entries.get(p.selected).map(|(_, a)| a.clone())),
        _ => return Vec::new(),
    };
    // Committing a typed value.
    if let Some(field) = editing {
        match crate::filter::commit_value(&mut state.list.filter, &field, &query) {
            Ok(()) => {
                if let Overlay::Picker(p) = &mut state.overlay {
                    p.editing = None;
                    p.query.clear();
                    p.cursor = 0;
                    p.selected = 0;
                    p.entries = crate::filter::attribute_rows(&state.list.filter, "");
                }
                return filter_changed(state);
            }
            Err(e) => {
                state.status = Some(e);
                return Vec::new();
            }
        }
    }
    let Some(action) = action else { return Vec::new() };
    if action == "attr.clear" {
        state.list.filter = ThreadFilter::default();
    } else if let Some(rest) = action.strip_prefix("attr.toggle.") {
        let mut parts = rest.split('.');
        let key = parts.next().unwrap_or("");
        let value = parts.next() == Some("true");
        let flags = [
            crate::filter::Flag::Seen,
            crate::filter::Flag::Flagged,
            crate::filter::Flag::Attachments,
            crate::filter::Flag::Answered,
            crate::filter::Flag::Conversation,
            crate::filter::Flag::Human,
        ];
        if let Some(flag) = flags.iter().find(|f| f.key() == key) {
            crate::filter::toggle_flag(&mut state.list.filter, *flag, value);
        }
    } else if let Some(key) = action.strip_prefix("attr.edit.") {
        // The value line opens on the current value of the attribute.
        let current = current_attr_value(&state.list.filter, key);
        if let Overlay::Picker(p) = &mut state.overlay {
            p.editing = Some(key.to_string());
            p.cursor = crate::line::len(&current);
            p.query = current;
        }
        return Vec::new();
    } else {
        return Vec::new();
    }
    // A flag changed or the filter was cleared: refresh the rows (the • / −
    // marks) and reload the list with the new filter.
    let query = match &state.overlay {
        Overlay::Picker(p) => p.query.clone(),
        _ => String::new(),
    };
    if let Overlay::Picker(p) = &mut state.overlay {
        p.entries = crate::filter::attribute_rows(&state.list.filter, &query);
    }
    filter_changed(state)
}

/// The attributes changed: the folder's list with the new `filter` (a search
/// in progress is left: the attributes filter a folder's list, ui.md,
/// « Sélecteur d'attributs »).
fn filter_changed(state: &mut State) -> Vec<Effect> {
    state.list.query = None;
    state.open_list()
}

/// The current value of an attribute, to prefill its line. The multi-value
/// fields (from, to) start empty: each commit adds one value (`-v` excludes),
/// prefilling would glue the new value to the old ones.
fn current_attr_value(filter: &ThreadFilter, key: &str) -> String {
    match key {
        "from" | "to" => String::new(),
        "text" => filter.text.clone().unwrap_or_default(),
        "subject" => filter.subject.clone().unwrap_or_default(),
        "after" => filter.after.map(crate::filter::iso_date).unwrap_or_default(),
        "before" => filter.before.map(crate::filter::iso_date).unwrap_or_default(),
        "mail_after" => filter.mail_after.map(crate::filter::iso_date).unwrap_or_default(),
        "mail_before" => filter.mail_before.map(crate::filter::iso_date).unwrap_or_default(),
        _ => String::new(),
    }
}

/// Choosing a picker entry.
fn dispatch_picker(state: &mut State, kind: PickerKind, value: &str, action: &str, alt: bool) -> Vec<Effect> {
    match kind {
        PickerKind::Attachments => {
            // Enter opens the file (locally); the second action (alt-enter)
            // saves it to ~/Downloads. Over SSH, opening is replaced by
            // saving (section 9).
            if let Some(id) = action.strip_prefix("attach.").and_then(|s| s.parse::<i64>().ok()) {
                let filename = attachment_filename(state, id).unwrap_or_else(|| format!("attachment-{id}"));
                let open = !alt && state.local;
                return vec![state.call(method::GET_ATTACHMENT, json!({ "attachment_id": id }), Pending::Attachment { id, filename, open })];
            }
            Vec::new()
        }
        PickerKind::Accounts => {
            if value == "all" {
                let role = state.scope_role().unwrap_or(FolderRole::Inbox);
                state.scope = Some(Scope::All { role });
            } else if let Some(id) = action.strip_prefix("picker.accounts.").and_then(|s| s.parse::<i64>().ok()) {
                // The account's folder of the current role, else its Inbox.
                let role = state.scope_role().unwrap_or(FolderRole::Inbox);
                let folder = state
                    .folders
                    .iter()
                    .find(|f| f.account_id == id && f.role == Some(role))
                    .or_else(|| state.folders.iter().find(|f| f.account_id == id && f.role == Some(FolderRole::Inbox)))
                    .or_else(|| state.folders.iter().find(|f| f.account_id == id));
                if let Some(f) = folder {
                    state.scope = Some(Scope::Folder { id: f.id });
                }
            }
            state.list.query = None;
            state.reader = None;
            state.open_list()
        }
        PickerKind::Senders => {
            // Choose the address and account the mail is sent from (section 4 ter).
            if let Some((account_id, addr)) = action
                .strip_prefix("sender.")
                .and_then(|s| s.split_once(':'))
                .and_then(|(a, addr)| a.parse::<i64>().ok().map(|a| (a, addr.to_string())))
            {
                if let Some(c) = &mut state.compose {
                    let name = c
                        .senders
                        .iter()
                        .find(|s| s.account_id == account_id && s.addr == addr)
                        .or_else(|| c.senders.iter().find(|s| s.addr == addr))
                        .and_then(|s| s.name.clone());
                    c.from = AddressView { addr, name };
                    c.from_account_id = account_id;
                }
                return compose::save_compose_field(state);
            }
            Vec::new()
        }
        PickerKind::Search | PickerKind::Attributes => Vec::new(),
    }
}
