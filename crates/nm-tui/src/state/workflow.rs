//! Mail-screen key dispatch, Quarantine rules, moves, undo, seen/flagged,
//! marks, folder navigation (`goto`), and layout switching
//! (`specifications/tui.md`, sections 7 and 8).

use nm_api::{
    AfterSend, DraftIdParams, DraftKind, EverythingScope, FolderRole, MoveThreadParams, MoveThreadsParams,
    SetThreadFlaggedParams, SetThreadSeenParams, ThreadInFolder, ThreadSort, ThreadSummary, UndoParams, method,
};

use super::{
    Columns, Effect, ListLoad, ListRows, MenuRow, Overlay, Pending, PickerKind, PickerState, Scope, State,
    StatusBar, UndoEntry, compose, list, overlay, reader,
};
use crate::keymap;
use crate::keys::Key;
use crate::strings;

/// A key on the mail screen: the chain `mail` (or `quarantine` when listing
/// Quarantine outside search), `normal`, `everywhere` (section 6.1).
pub(crate) fn on_mail_key(state: &mut State, key: Key) -> Vec<Effect> {
    let context = if quarantine_listed(state) { "quarantine" } else { "mail" };
    let action = state.keymap.as_ref().and_then(|km| km.action(keymap::chain(context), key)).map(str::to_string);
    let Some(action) = action else {
        state.status = Some(strings::no_command(&key.to_canonical()));
        return Vec::new();
    };
    dispatch(state, &action)
}

/// Runs one action of the catalogue. The actions of the v1 that the terminal
/// does not do yet say so in the status bar (section 4).
pub(crate) fn dispatch(state: &mut State, action: &str) -> Vec<Effect> {
    // In Quarantine (or whenever any targeted mail is in Quarantine, e.g.
    // inside Search or Everything), actions other than moving and flagging
    // are refused first (ui.md, "Quarantine").
    if quarantine_refused(action) && quarantine_target(state) {
        state.status = Some(strings::QUARANTINE_REFUSED.to_string());
        return Vec::new();
    }
    match action {
        "app.quit" => {
            state.quit = true;
            vec![Effect::Quit]
        }
        "app.reload" => state.load_list(ListLoad::Refresh).into_iter().collect(),
        "help.show" => {
            state.overlay = if state.overlay == Overlay::Help { Overlay::None } else { Overlay::Help };
            Vec::new()
        }
        "menu.goto" => {
            state.overlay = Overlay::Menu { name: "goto".into(), rows: goto_rows(state), selected: 0 };
            Vec::new()
        }
        "menu.view" => {
            state.overlay = Overlay::Menu { name: "view".into(), rows: view_rows(state), selected: 0 };
            Vec::new()
        }
        "picker.accounts" => {
            if state.accounts.len() <= 1 {
                return Vec::new(); // one account: `@` has no effect (section 8.1)
            }
            let entries = overlay::picker_entries(state, PickerKind::Accounts, "");
            state.overlay = Overlay::Picker(PickerState::new(PickerKind::Accounts, entries));
            Vec::new()
        }
        "picker.search" => {
            state.overlay = Overlay::Picker(PickerState::new(PickerKind::Search, Vec::new()));
            Vec::new()
        }
        "picker.attributes" => {
            let entries = crate::filter::attribute_rows(&state.list.filter, "");
            state.overlay = Overlay::Picker(PickerState::new(PickerKind::Attributes, entries));
            Vec::new()
        }
        "picker.links" => {
            let entries = overlay::attachment_entries(state);
            if entries.is_empty() {
                state.status = Some(strings::NO_ATTACHMENTS.to_string());
                return Vec::new();
            }
            state.overlay = Overlay::Picker(PickerState::new(PickerKind::Attachments, entries));
            Vec::new()
        }
        "compose.reply_all" => compose::start_reply(state, DraftKind::ReplyAll, None, None, String::new()),
        "compose.reply_sender" => compose::start_reply(state, DraftKind::ReplySender, None, None, String::new()),
        "compose.forward" => compose::start_reply(state, DraftKind::Forward, None, None, String::new()),
        "compose.new" => compose::start_reply(state, DraftKind::New, None, None, String::new()),
        "sender.copy" | "sender.card_or_copy" => {
            // Copies the sender address of the message under the reader's
            // cursor (section 9).
            let addr = state
                .reader
                .as_ref()
                .and_then(|r| r.thread.as_ref().map(|t| (r.cursor, t)))
                .and_then(|(cursor, t)| t.messages.get(cursor))
                .and_then(|m| m.from_addr.clone());
            match addr {
                Some(a) => vec![Effect::CopyText(a)],
                None => Vec::new(),
            }
        }
        "view.one_column" => change_layout(state, Columns::One, None, None),
        "view.two_columns" => change_layout(state, Columns::Two, None, None),
        "view.three_columns" => change_layout(state, Columns::Three, None, None),
        "view.toggle_list_layout" => {
            let rows = match state.layout.list_rows {
                ListRows::One => ListRows::Three,
                ListRows::Three => ListRows::One,
            };
            change_layout(state, state.layout.columns, Some(rows), None)
        }
        "view.cycle_status_bar" => {
            let bar = match state.layout.status_bar {
                StatusBar::Bottom => StatusBar::Top,
                StatusBar::Top => StatusBar::Hidden,
                StatusBar::Hidden => StatusBar::Bottom,
            };
            change_layout(state, state.layout.columns, None, Some(bar))
        }
        "view.sort_received" => {
            state.list.sort = ThreadSort::Received;
            state.open_list()
        }
        "view.sort_modified" => {
            state.list.sort = ThreadSort::Modified;
            state.open_list()
        }
        a if a.starts_with("goto.") => goto(state, a),
        "list.down" => list::move_selection(state, 1),
        "list.up" => list::move_selection(state, -1),
        "list.half_page_down" => list::move_selection(state, (state.list_height() as i32 / 2).max(1)),
        "list.half_page_up" => list::move_selection(state, -((state.list_height() as i32 / 2).max(1))),
        "mail.open" => {
            // In Drafts, Enter reopens the draft, as `r` does (reponse.md,
            // section 5): `prepare_draft` finds it by the message replied to.
            if state.list.query.is_none() && state.scope_role() == Some(FolderRole::Drafts) {
                return compose::start_reply(state, DraftKind::ReplyAll, None, None, String::new());
            }
            if state.layout.columns == Columns::One {
                if state.reader.as_ref().map(|r| r.full).unwrap_or(false) {
                    reader::toggle_unfold(state)
                } else {
                    reader::open_reader_full(state)
                }
            } else {
                reader::toggle_unfold(state)
            }
        }
        "reader.open_or_page_down" => {
            if state.layout.columns == Columns::One && !state.reader.as_ref().map(|r| r.full).unwrap_or(false) {
                reader::open_reader_full(state)
            } else {
                let page = reader::reader_page(state);
                reader::scroll_reader(state, page)
            }
        }
        "reader.page_down" => {
            let page = reader::reader_page(state);
            reader::scroll_reader(state, page)
        }
        "reader.page_up" => {
            let page = reader::reader_page(state);
            reader::scroll_reader(state, -page)
        }
        "message.next" => reader::move_cursor(state, 1),
        "message.previous" => reader::move_cursor(state, -1),
        "reader.toggle_all" => {
            // Every message unfolded and the hidden quotes shown, or back
            // (`docs/thread-display.md`).
            if let Some(reader) = &mut state.reader {
                reader.all_unfolded = !reader.all_unfolded;
                state.status = Some(if reader.all_unfolded { strings::QUOTES_SHOWN } else { strings::QUOTES_HIDDEN }.to_string());
            }
            reader::clamp_reader_scroll(state);
            Vec::new()
        }
        "reader.skip_quoted" => reader::skip_quoted(state),
        "view.toggle_html" => reader::open_html(state),
        "list.mark_down" => mark_and_move(state, 1),
        "list.mark_up" => mark_and_move(state, -1),
        "list.mark_all" => {
            state.marks = state.list.items.iter().map(|t| t.id).collect();
            let n = state.marks.len();
            state.status = Some(strings::marked(n));
            Vec::new()
        }
        "menu.move" => open_move_menu(state),
        "mail.archive" => {
            if quarantine_listed(state) {
                // In Quarantine, `d` means Deleted (ui.md, "Quarantine").
                move_selected(state, FolderRole::Deleted)
            } else {
                move_selected(state, FolderRole::Archive)
            }
        }
        "mail.delete" => move_selected(state, FolderRole::Deleted),
        "undo.last" => undo_last(state),
        "mail.toggle_seen" => set_seen(state, None),
        "mail.mark_seen" => set_seen(state, Some(true)),
        "mail.toggle_flag" => set_flagged(state),
        a if a.starts_with("after_send.") || a.starts_with("after_choose.") => {
            // The choice of the filing after sending (reponse.md, section 8):
            // then the send (`alt-shift-enter`), or only the choice (the
            // After field).
            let (prefix, name) = a.split_once('.').unwrap_or((a, ""));
            let after = match name {
                "archive" => AfterSend::Archive,
                "waiting" => AfterSend::Waiting,
                "todo" => AfterSend::Todo,
                "stay" => AfterSend::Stay,
                _ => return Vec::new(),
            };
            if prefix == "after_send" {
                compose::send_draft(state, Some(after))
            } else {
                if let Some(c) = &mut state.compose {
                    c.after_send = Some(after);
                }
                Vec::new()
            }
        }
        a if a.starts_with("move.") => match a.strip_prefix("move.").and_then(FolderRole::parse) {
            Some(role) => move_selected(state, role),
            None => Vec::new(),
        },
        _ => {
            // An action of the app the terminal does not do yet (section 4).
            state.status = Some(strings::NOT_IN_TERMINAL.to_string());
            Vec::new()
        }
    }
}

/// `goto.<role>` / `goto.work` / `goto.all_mail` / `goto.everything`, from the
/// `;` menu or a direct key (section 8.1: changing the view keeps the role of
/// the folder, else the Inbox).
fn goto(state: &mut State, action: &str) -> Vec<Effect> {
    let target = match action {
        "goto.work" => Some(Scope::Virtual { scope: EverythingScope { account_id: None, all_mail: false, work: true } }),
        "goto.all_mail" => Some(Scope::Virtual { scope: EverythingScope { account_id: None, all_mail: true, work: false } }),
        "goto.everything" => Some(Scope::Virtual { scope: EverythingScope { account_id: None, all_mail: false, work: false } }),
        "goto.contacts" | "goto.tags" | "goto.groups" | "goto.files" | "goto.history" => {
            state.status = Some(strings::NOT_IN_TERMINAL.to_string());
            return Vec::new();
        }
        other => match other.strip_prefix("goto.").and_then(FolderRole::parse) {
            Some(r) => {
                if state.accounts.len() > 1 && matches!(state.scope, Some(Scope::All { .. }) | Some(Scope::Virtual { .. })) {
                    Some(Scope::All { role: r })
                } else {
                    // The folder of that role in the current account: never
                    // silently jump out of single-account mode into Scope::All.
                    let account = match &state.scope {
                        Some(Scope::Folder { id }) => state.folder(*id).map(|f| f.account_id),
                        _ => state.accounts.first().map(|a| a.id),
                    };
                    match state.folders.iter().find(|f| Some(f.account_id) == account && f.role == Some(r)) {
                        Some(f) => Some(Scope::Folder { id: f.id }),
                        None => {
                            let label = keymap::action_label(action);
                            state.status = Some(format!("No {label} folder in this account"));
                            return Vec::new();
                        }
                    }
                }
            }
            None => None,
        },
    };
    if let Some(scope) = target {
        state.scope = Some(scope);
        state.list.query = None;
        state.reader = None;
        state.open_list()
    } else {
        Vec::new()
    }
}

/// The rows of the `;` menu: the folders of the current view, then the
/// virtual folders (Work, All Mail, Everything); the screens are excluded
/// from the v1 (section 4).
fn goto_rows(state: &State) -> Vec<MenuRow> {
    let mut rows = Vec::new();
    let key_of = |action: &str| -> Option<Key> {
        state.keymap.as_ref()?.menu("goto")?.entries.iter().find(|e| e.action == action).map(|e| e.key)
    };
    for folder in state.menu_folders() {
        if let Some(role) = folder.role {
            let action = format!("goto.{}", role.as_str());
            if let Some(key) = key_of(&action) {
                rows.push(MenuRow { key, action, label: folder.name.clone() });
            }
        }
    }
    for (action, label) in [
        ("goto.work", strings::SCOPE_WORK),
        ("goto.all_mail", strings::SCOPE_ALL_MAIL),
        ("goto.everything", strings::SCOPE_EVERYTHING),
    ] {
        if let Some(key) = key_of(action) {
            rows.push(MenuRow { key, action: action.into(), label: label.into() });
        }
    }
    rows
}

/// The rows of the `v` menu, from the keymap's `menu.view`, in its order.
/// Adds the TUI-only `s` (`view.cycle_status_bar`, bottom / top / hidden) when
/// the core's keymap does not already list it and `s` is free (`tui.md`, §7.1).
fn view_rows(state: &State) -> Vec<MenuRow> {
    let Some(menu) = state.keymap.as_ref().and_then(|k| k.menu("view")) else { return Vec::new() };
    let mut rows: Vec<MenuRow> = menu
        .entries
        .iter()
        .filter(|e| keymap::in_terminal(&e.action))
        .map(|e| MenuRow { key: e.key, action: e.action.clone(), label: keymap::action_label(&e.action) })
        .collect();
    let has_status_bar = rows.iter().any(|r| r.action == "view.cycle_status_bar");
    let s_key = Key::char('s');
    if !has_status_bar && !rows.iter().any(|r| r.key == s_key) {
        let row = MenuRow {
            key: s_key,
            action: "view.cycle_status_bar".into(),
            label: keymap::action_label("view.cycle_status_bar"),
        };
        if let Some(pos) = rows.iter().position(|r| r.action == "view.toggle_list_layout") {
            rows.insert(pos + 1, row);
        } else {
            rows.push(row);
        }
    }
    rows
}

/// Changes the layout and asks to persist it (section 5.5). When switching
/// from one-column mode (with the reader hidden) to a multi-column layout,
/// loads the selected thread and arms the 1-second read rule.
fn change_layout(state: &mut State, columns: Columns, rows: Option<ListRows>, bar: Option<StatusBar>) -> Vec<Effect> {
    let was_visible = reader::reader_visible(state);
    state.layout.columns = columns;
    if let Some(rows) = rows {
        state.layout.list_rows = rows;
    }
    if let Some(bar) = bar {
        state.layout.status_bar = bar;
    }
    state.touch();
    let mut effects = vec![Effect::SaveLayout];
    if !was_visible && reader::reader_visible(state) {
        if let Some(e) = state.load_selected_thread() {
            effects.push(e);
        }
        effects.extend(reader::arm_read_timer(state, true));
    }
    effects
}

/// Whether the listed folder (outside search results) is Quarantine.
pub(crate) fn quarantine_listed(state: &State) -> bool {
    state.list.query.is_none() && state.scope_role() == Some(FolderRole::Quarantine)
}

/// Whether the current action targets Quarantine (either Quarantine is listed,
/// or the selected / any marked thread belongs to a Quarantine folder — e.g.
/// inside `/` search or `Everything`).
pub(crate) fn quarantine_target(state: &State) -> bool {
    if quarantine_listed(state) {
        return true;
    }
    action_rows(state).iter().any(|row| reader::is_quarantine_thread(state, row))
}

/// The actions refused in Quarantine (ui.md, "Quarantine"): a mail there is
/// only moved or flagged.
fn quarantine_refused(action: &str) -> bool {
    matches!(
        action,
        "mail.toggle_seen"
            | "mail.mark_seen"
            | "picker.tag"
            | "picker.group"
            | "compose.reply_all"
            | "compose.reply_sender"
            | "compose.forward"
            | "menu.save"
    )
}

/// The rows a grouped action applies to: the marks, or the selected one.
fn action_rows(state: &State) -> Vec<&ThreadSummary> {
    if state.marks.is_empty() {
        state.selected().into_iter().collect()
    } else {
        state.list.items.iter().filter(|t| state.marks.contains(&t.id)).collect()
    }
}

/// The threads a grouped action applies to: `(thread_id, from_folder_id)`.
fn action_threads(state: &State) -> Vec<(i64, Option<i64>)> {
    action_rows(state).iter().map(|t| (t.id, Some(t.folder_id))).collect()
}

/// `m`: the move menu shows only the targets the core allows from the
/// current folder (`move_targets`, dossiers.md, "Cibles proposées"). In
/// Quarantine it opens nothing: the targets are direct keys there.
fn open_move_menu(state: &mut State) -> Vec<Effect> {
    if quarantine_listed(state) {
        let keys: Vec<String> = state
            .keymap
            .as_ref()
            .map(|k| {
                let q = k.bindings("quarantine");
                if !q.is_empty() {
                    q.iter().filter(|b| b.action.starts_with("move.")).map(|b| b.key.to_canonical()).collect()
                } else {
                    k.menu("move").map(|m| m.entries.iter().map(|e| e.key.to_canonical()).collect()).unwrap_or_default()
                }
            })
            .unwrap_or_default();
        state.status = Some(format!("In Quarantine, move with the target keys: {}", keys.join(" ")));
        return Vec::new();
    }
    // The targets the core allows from the folder listed: in "all", from
    // the folders of that role (the same in every account); in search or a
    // virtual folder, which mix folders, from the selected mail's own folder.
    let mut targets: Vec<FolderRole> = if state.list.query.is_some() {
        state.selected().and_then(|t| state.folder(t.folder_id)).map(|f| f.move_targets.clone()).unwrap_or_default()
    } else {
        match &state.scope {
            Some(Scope::Folder { id }) => state.folder(*id).map(|f| f.move_targets.clone()).unwrap_or_default(),
            Some(Scope::All { role }) => state.folders.iter().find(|f| f.role == Some(*role)).map(|f| f.move_targets.clone()).unwrap_or_default(),
            Some(Scope::Virtual { .. }) | None => {
                state.selected().and_then(|t| state.folder(t.folder_id)).map(|f| f.move_targets.clone()).unwrap_or_default()
            }
        }
    };
    let mut seen = Vec::new();
    targets.retain(|t| {
        if seen.contains(t) {
            false
        } else {
            seen.push(*t);
            true
        }
    });
    let key_of = |action: &str| state.keymap.as_ref()?.menu("move")?.entries.iter().find(|e| e.action == action).map(|e| e.key);
    let rows: Vec<MenuRow> = targets
        .iter()
        .filter_map(|role| {
            let action = format!("move.{}", role.as_str());
            key_of(&action).map(|key| MenuRow { key, action, label: keymap::action_label(&format!("goto.{}", role.as_str())) })
        })
        .collect();
    if rows.is_empty() {
        state.status = Some(strings::NO_MOVE_TARGET.to_string());
        return Vec::new();
    }
    state.overlay = Overlay::Menu { name: "move".into(), rows, selected: 0 };
    Vec::new()
}

/// Moves the marked threads (or the selected one) to `target`.
fn move_selected(state: &mut State, target: FolderRole) -> Vec<Effect> {
    let threads: Vec<(i64, Option<i64>)> = action_threads(state);
    if threads.is_empty() {
        return Vec::new();
    }
    move_threads(state, &threads, target, false)
}

/// `move_thread` (one) or `move_threads` (several), with the folder each is
/// shown in (`from_folder_id`). A suspect sender opens the confirmation
/// question instead (`CONFIRMATION_REQUIRED`).
pub(crate) fn move_threads(state: &mut State, threads: &[(i64, Option<i64>)], target: FolderRole, confirm: bool) -> Vec<Effect> {
    let as_params: Vec<ThreadInFolder> = threads.iter().map(|(id, from)| ThreadInFolder { thread_id: *id, from_folder_id: *from }).collect();
    if threads.len() == 1 {
        let t = &as_params[0];
        vec![state.call(
            method::MOVE_THREAD,
            serde_json::to_value(MoveThreadParams {
                thread_id: t.thread_id,
                target,
                from_folder_id: t.from_folder_id,
                confirm_suspect: confirm,
                auth_policy: None,
            })
            .unwrap(),
            Pending::Move { threads: threads.to_vec(), target },
        )]
    } else {
        vec![state.call(
            method::MOVE_THREADS,
            serde_json::to_value(MoveThreadsParams { threads: as_params, target, confirm_suspect: confirm, auth_policy: None }).unwrap(),
            Pending::Move { threads: threads.to_vec(), target },
        )]
    }
}

/// `z`: cancel a send in its delay, else undo the last move or restore the
/// last abandoned draft.
fn undo_last(state: &mut State) -> Vec<Effect> {
    // A send in its cancellation delay comes first: `z` cancels it and
    // reopens the reply screen (section 8.5).
    if let Some(sending) = state.sending.take() {
        return vec![state.call(
            method::CANCEL_SEND,
            serde_json::to_value(DraftIdParams { id: sending.draft_id }).unwrap(),
            Pending::CancelSend { parked: sending.parked },
        )];
    }
    let Some(entry) = state.undo_tokens.pop() else {
        state.status = Some(strings::NOTHING_TO_UNDO.to_string());
        return Vec::new();
    };
    match entry {
        UndoEntry::Move { token, desc } => {
            let effect = state.call(method::UNDO, serde_json::to_value(UndoParams { token: token.clone() }).unwrap(), Pending::Undo { token, desc });
            vec![effect]
        }
        UndoEntry::DiscardedDraft { kind, reply_to, quote_header, body } => compose::start_reply(state, kind, reply_to, Some(body), quote_header),
    }
}

/// `u` (toggle) / `U` (mark read), on the marks or the selected thread.
fn set_seen(state: &mut State, seen: Option<bool>) -> Vec<Effect> {
    if quarantine_target(state) {
        state.status = Some(strings::QUARANTINE_REFUSED.to_string());
        return Vec::new();
    }
    let rows = action_rows(state);
    if rows.is_empty() {
        return Vec::new();
    }
    // Toggle polarity from the targeted rows (never inverted!): if any
    // targeted thread is unread, mark all read (`seen = true`); if all are
    // already read, mark all unread (`seen = false`).
    let seen = seen.unwrap_or_else(|| rows.iter().any(|t| t.unread_count > 0));
    let ids: Vec<i64> = rows.iter().map(|t| t.id).collect();
    // Disarm the 1-second read timer if it targets one of these threads so an
    // explicit `u` (mark unread) is not silently reverted a moment later.
    if let Some(r) = &state.read {
        if ids.contains(&r.thread_id) {
            state.read = None;
        }
    }
    let effect = state.call(
        method::SET_THREAD_SEEN,
        serde_json::to_value(if ids.len() == 1 {
            SetThreadSeenParams { thread_id: Some(ids[0]), thread_ids: None, seen }
        } else {
            SetThreadSeenParams { thread_id: None, thread_ids: Some(ids.clone()), seen }
        })
        .unwrap(),
        Pending::Seen { threads: ids, seen },
    );
    vec![effect]
}

/// `I`: flag toggle, on the marks or the selected thread (allowed in
/// Quarantine).
fn set_flagged(state: &mut State) -> Vec<Effect> {
    let rows = action_rows(state);
    if rows.is_empty() {
        return Vec::new();
    }
    // Toggle from the targeted rows: if any targeted thread is unflagged,
    // flag all; if all are flagged, unflag all.
    let flagged = rows.iter().any(|t| !t.is_flagged);
    let ids: Vec<i64> = rows.iter().map(|t| t.id).collect();
    let effect = state.call(
        method::SET_THREAD_FLAGGED,
        serde_json::to_value(if ids.len() == 1 {
            SetThreadFlaggedParams { thread_id: Some(ids[0]), thread_ids: None, flagged }
        } else {
            SetThreadFlaggedParams { thread_id: None, thread_ids: Some(ids.clone()), flagged }
        })
        .unwrap(),
        Pending::Flagged { threads: ids, flagged },
    );
    vec![effect]
}

/// `J` / `K`: toggle the mark on the mail under the cursor and move.
fn mark_and_move(state: &mut State, delta: i32) -> Vec<Effect> {
    if let Some(t) = state.selected() {
        let id = t.id;
        if !state.marks.remove(&id) {
            state.marks.insert(id);
        }
        let n = state.marks.len();
        state.status = if n == 0 { None } else { Some(strings::marked(n)) };
    }
    list::move_selection(state, delta)
}
