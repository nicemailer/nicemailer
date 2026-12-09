use super::*;
use nm_api::{error_code, method};

fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Fires the one-second timer of the current selection (the number it
    /// was armed with).
    pub fn fire_timer(st: &mut State) -> Vec<Effect> {
        let n = st.read.as_ref().map(|r| r.timer).unwrap_or(0);
        update(st, Input::Timer(n))
    }
    use crate::fake::{self, FakeCore};
    use nm_api::SubscribeResult;
    use serde_json::json;
    use std::sync::Arc;

    pub(super) fn connected() -> Input {
        Input::Connected {
            core: Arc::new(FakeCore::new()),
            position: SubscribeResult { epoch: "e".into(), seq: 0, replayed: false },
        }
    }

    pub(super) fn ok(request: u64, value: Value) -> Input {
        Input::Response { request, result: Ok(value) }
    }

    pub(super) fn err(request: u64, code: i64, message: &str, reason: &str) -> Input {
        Input::Response {
            request,
            result: Err(RpcError { code, message: message.into(), data: Some(json!({ "reason": reason })) }),
        }
    }

    pub(super) fn folders() -> Value {
        fake::folders_json(vec![
            fake::folder(10, 1, Some(FolderRole::Inbox), "Inbox"),
            fake::folder(11, 1, Some(FolderRole::Archive), "Archive"),
            fake::folder(12, 1, Some(FolderRole::Quarantine), "Quarantine"),
        ])
    }

    /// The startup chain: accounts → folders (+keymap) → list → thread.
    pub(super) fn booted() -> State {
        // Dates in UTC in the tests, whatever the machine's zone (every
        // test that forces the zone forces this same one).
        crate::text::set_utc_offset(Some(0));
        let mut st = State::new((80, 24));
        let effects = update(&mut st, connected());
        assert_eq!(effects, vec![Effect::Call { request: 1, method: method::LIST_ACCOUNTS, params: json!({}) }]);
        let effects = update(&mut st, ok(1, fake::accounts_json(vec![fake::account(1, "perso")])));
        assert_eq!(effects, vec![Effect::Call { request: 2, method: method::LIST_FOLDERS, params: json!({}) }]);
        let effects = update(&mut st, ok(2, folders()));
        let methods: Vec<_> = effects.iter().filter_map(|e| match e {
            Effect::Call { method: m, .. } => Some(*m),
            _ => None,
        }).collect();
        assert_eq!(methods, vec![method::KEYMAP_GET, method::LIST_THREADS]);
        let keymap_req = match &effects[0] { Effect::Call { request, .. } => *request, _ => panic!() };
        let list_req = match &effects[1] { Effect::Call { request, .. } => *request, _ => panic!() };
        match &effects[1] {
            Effect::Call { params, .. } => {
                assert_eq!(params["folder_id"], json!(10));
                assert_eq!(params["limit"], json!(69)); // (24 - 1) * 3
            }
            _ => panic!(),
        }
        update(&mut st, ok(keymap_req, fake::keymap_json()));
        assert!(st.keymap.is_some());
        let effects = update(
            &mut st,
            ok(list_req, fake::page(vec![fake::thread(100, "Premier", 1, 10), fake::thread(101, "Second", 0, 10)], Some("cur1"))),
        );
        // The read timer is armed (one second rule) and the thread is loaded.
        assert!(effects.iter().any(|e| matches!(e, Effect::Timer(_))));
        let thread_call = effects.iter().find(|e| matches!(e, Effect::Call { method: m, .. } if *m == method::GET_THREAD)).expect("get_thread");
        match thread_call {
            Effect::Call { params, .. } => assert_eq!(params["thread_id"], json!(100)),
            _ => panic!(),
        }
        assert_eq!(st.list.items.len(), 2);
        assert_eq!(st.list.selected, 0);
        let thread_req = effects.iter().find_map(|e| match e {
            Effect::Call { request, method: m, .. } if *m == method::GET_THREAD => Some(*request),
            _ => None,
        }).unwrap();
        update(&mut st, ok(thread_req, fake::thread_json(fake::thread_view(100, "Premier"))));
        assert!(st.reader.as_ref().unwrap().thread.is_some());
        st
    }

    #[test]
    fn startup_loads_accounts_folders_keymap_list_and_thread() {
        let st = booted();
        assert_eq!(st.screen, Screen::App);
        assert_eq!(st.connection, Connection::Connected);
        assert_eq!(st.scope, Some(Scope::Folder { id: 10 }));
    }

    #[test]
    fn keys_are_routed_through_the_keymap() {
        let mut st = booted();
        // j is list.down in mail; the keymap decides, not the code.
        let effects = update(&mut st, Input::Key(Key::char('j')));
        assert_eq!(st.list.selected, 1);
        assert!(effects.iter().any(|e| matches!(e, Effect::Call { method: m, params, .. } if *m == method::GET_THREAD && params["thread_id"] == json!(101))));
        // Within a screen of the end (2 items): the next page is asked.
        assert!(effects.iter().any(|e| matches!(e, Effect::Call { method: m, params, .. } if *m == method::LIST_THREADS && params["cursor"] == json!("cur1"))));
        update(&mut st, Input::Key(Key::char('k')));
        assert_eq!(st.list.selected, 0);
        // An unknown key says so.
        update(&mut st, Input::Key(Key::char('ç')));
        assert_eq!(st.status.as_deref(), Some("No command ç"));
    }

    #[test]
    fn half_page_moves_by_half_a_screen() {
        let mut st = booted();
        for i in 0..20 {
            st.list.items.push(fake::thread(200 + i, "x", 0, 10));
        }
        update(&mut st, Input::Key(Key::ctrl('d')));
        assert_eq!(st.list.selected, (23 / 2).min(21), "half of a 23-line screen");
    }

    #[test]
    fn the_goto_menu_lists_folders_and_virtuals_and_a_letter_chooses() {
        let mut st = booted();
        update(&mut st, Input::Key(Key::char(';')));
        let Overlay::Menu { name, rows, .. } = &st.overlay else { panic!("menu open") };
        assert_eq!(name, "goto");
        assert!(rows.iter().any(|r| r.action == "goto.archive" && r.key == Key::char('a')));
        assert!(rows.iter().any(|r| r.action == "goto.everything"));
        // `a` chooses Archive: the scope changes and the list reloads.
        let effects = update(&mut st, Input::Key(Key::char('a')));
        assert_eq!(st.overlay, Overlay::None);
        assert_eq!(st.scope, Some(Scope::Folder { id: 11 }));
        assert!(effects.iter().any(|e| matches!(e, Effect::Call { method: m, params, .. } if *m == method::LIST_THREADS && params["folder_id"] == json!(11))));
        // The virtual folder Everything.
        update(&mut st, Input::Key(Key::char(';')));
        update(&mut st, Input::Key(Key::char('e')));
        assert!(matches!(st.scope, Some(Scope::Virtual { .. })));
    }

    #[test]
    fn menu_navigation_keys_move_and_enter_chooses() {
        let mut st = booted();
        update(&mut st, Input::Key(Key::char('v')));
        let Overlay::Menu { name, rows, .. } = &st.overlay else { panic!() };
        assert_eq!(name, "view");
        assert!(rows.iter().any(|r| r.action == "view.three_columns"));
        update(&mut st, Input::Key(Key::parse("down").unwrap()));
        let Overlay::Menu { selected, .. } = &st.overlay else { panic!() };
        assert_eq!(*selected, 1);
        update(&mut st, Input::Key(Key::parse("up").unwrap()));
        // enter chooses the selected row; row 3 of menu.view is view.three_columns.
        for _ in 0..3 {
            update(&mut st, Input::Key(Key::parse("down").unwrap()));
        }
        let effects = update(&mut st, Input::Key(Key::enter()));
        assert_eq!(st.layout.columns, Columns::Three, "row 3 is view.three_columns");
        assert!(effects.contains(&Effect::SaveLayout));
    }

    #[test]
    fn the_view_menu_changes_rows_and_status_bar_and_saves() {
        let mut st = booted();
        update(&mut st, Input::Key(Key::char('v')));
        update(&mut st, Input::Key(Key::char('l')));
        assert_eq!(st.layout.list_rows, ListRows::Three);
        update(&mut st, Input::Key(Key::char('v')));
        update(&mut st, Input::Key(Key::char('s')));
        assert_eq!(st.layout.status_bar, StatusBar::Top);
        update(&mut st, Input::Key(Key::char('v')));
        update(&mut st, Input::Key(Key::char('s')));
        assert_eq!(st.layout.status_bar, StatusBar::Hidden);
    }

    #[test]
    fn the_accounts_picker_switches_view_and_keeps_the_role() {
        let mut st = booted();
        st.accounts = vec![fake::account(1, "perso"), fake::account(2, "pro")];
        st.folders.push(fake::folder(20, 2, Some(FolderRole::Inbox), "Inbox"));
        st.folders.push(fake::folder(21, 2, Some(FolderRole::Archive), "Archive"));
        // In the unified view: `@` opens the picker with "all" on top.
        st.scope = Some(Scope::All { role: FolderRole::Archive });
        update(&mut st, Input::Key(Key::char('@')));
        let Overlay::Picker(p) = &st.overlay else { panic!("picker open") };
        assert_eq!(p.entries[0].0, "all");
        assert_eq!(p.entries.len(), 3);
        // Choose "pro" (id 2): the Archive of pro, keeping the role.
        update(&mut st, Input::Key(Key::parse("down").unwrap()));
        update(&mut st, Input::Key(Key::parse("down").unwrap()));
        let effects = update(&mut st, Input::Key(Key::enter()));
        assert_eq!(st.scope, Some(Scope::Folder { id: 21 }));
        assert!(effects.iter().any(|e| matches!(e, Effect::Call { method: m, params, .. } if *m == method::LIST_THREADS && params["folder_id"] == json!(21))));
        // With one account, `@` does nothing (section 8.1).
        st.accounts.truncate(1);
        st.overlay = Overlay::None;
        update(&mut st, Input::Key(Key::char('@')));
        assert_eq!(st.overlay, Overlay::None);
    }

    #[test]
    fn with_several_accounts_the_tui_opens_on_all_inbox() {
        let mut st = State::new((80, 24));
        update(&mut st, connected());
        update(&mut st, ok(1, fake::accounts_json(vec![fake::account(1, "perso"), fake::account(2, "pro")])));
        let mut folders = vec![fake::folder(10, 1, Some(FolderRole::Inbox), "Inbox"), fake::folder(20, 2, Some(FolderRole::Inbox), "Inbox")];
        folders.push(fake::folder(11, 1, Some(FolderRole::Archive), "Archive"));
        let effects = update(&mut st, ok(2, fake::folders_json(folders)));
        let list = effects.iter().find(|e| matches!(e, Effect::Call { method: m, .. } if *m == method::LIST_THREADS)).unwrap();
        match list {
            Effect::Call { params, .. } => {
                assert_eq!(params["folder_ids"], json!([10, 20]), "the unified view lists the Inbox of every account");
                assert_eq!(params["folder_id"], Value::Null);
            }
            _ => panic!(),
        }
        assert_eq!(st.scope, Some(Scope::All { role: FolderRole::Inbox }));
    }

    #[test]
    fn help_opens_and_closes() {
        let mut st = booted();
        update(&mut st, Input::Key(Key::char('?')));
        assert_eq!(st.overlay, Overlay::Help);
        update(&mut st, Input::Key(Key::parse("esc").unwrap()));
        assert_eq!(st.overlay, Overlay::None);
    }

    #[test]
    fn esc_closes_a_menu_before_anything_else() {
        let mut st = booted();
        update(&mut st, Input::Key(Key::char(';')));
        assert!(matches!(st.overlay, Overlay::Menu { .. }));
        update(&mut st, Input::Key(Key::parse("esc").unwrap()));
        assert_eq!(st.overlay, Overlay::None);
    }

    #[test]
    fn q_quits_through_app_quit_and_alt_q_is_reserved() {
        let mut st = booted();
        let effects = update(&mut st, Input::Key(Key::char('q')));
        assert_eq!(effects, vec![Effect::Quit]);
        assert!(st.quit);
        let mut st = State::new((80, 24));
        let effects = update(&mut st, Input::Key(Key::alt('q')));
        assert_eq!(effects, vec![Effect::Quit], "alt-q quits even before the keymap arrives");
    }

    #[test]
    fn the_reader_scrolls_and_the_cursor_moves_and_enter_unfolds() {
        let mut st = booted();
        {
            let r = st.reader.as_mut().unwrap();
            let mut view = fake::thread_view(100, "Premier");
            // A long first message: one paragraph of 600 characters (a
            // single line of text), then forty short lines.
            let long = format!("{}\n{}", "word ".repeat(120), (0..40).map(|i| format!("line {i}")).collect::<Vec<_>>().join("\n"));
            view.messages = vec![
                fake::message(1, "Alice", Some("a"), vec![fake::segment("text", &long, 0, false)], true),
                fake::message(2, "Moi", Some("b"), vec![fake::segment("text", "ccc", 0, false)], false),
            ];
            r.thread = Some(view);
        }
        // The page is the reader's height, in rows as drawn: the paragraph
        // wraps on several rows and none is skipped.
        let (width, height) = crate::view::reader_size(&st);
        let rows = crate::view::reader_layout(&st, width).lines.len();
        assert!(rows > height as usize, "more rows than a screen");
        update(&mut st, Input::Key(Key::ctrl('f')));
        assert_eq!(st.reader.as_ref().unwrap().scroll, (height - 1) as usize, "page down scrolls a page of rows, one kept");
        for _ in 0..20 {
            update(&mut st, Input::Key(Key::ctrl('f')));
        }
        assert_eq!(st.reader.as_ref().unwrap().scroll as usize, rows - height as usize, "the last page ends on the last row");
        for _ in 0..20 {
            update(&mut st, Input::Key(Key::ctrl('b')));
        }
        assert_eq!(st.reader.as_ref().unwrap().scroll, 0);
        // ctrl-j to the second message scrolls to it.
        update(&mut st, Input::Key(Key::ctrl('j')));
        assert_eq!(st.reader.as_ref().unwrap().cursor, 1);
        let second = crate::view::reader_layout(&st, width).message_rows[1];
        let scroll = st.reader.as_ref().unwrap().scroll as usize;
        assert!(second >= scroll && second < scroll + height as usize, "the message under the cursor is on screen");
        assert_eq!(st.reader.as_ref().unwrap().cursor, 1);
        // Enter in the reader (v2) unfolds the message under the cursor.
        update(&mut st, Input::Key(Key::enter()));
        assert!(st.reader.as_ref().unwrap().unfolded.contains(&2));
        // T unfolds everything.
        update(&mut st, Input::Key(Key::parse("T").unwrap()));
        assert!(st.reader.as_ref().unwrap().all_unfolded);
    }

    #[test]
    fn html_opens_in_the_browser_only_when_the_mail_has_one() {
        let mut st = booted();
        {
            let r = st.reader.as_mut().unwrap();
            let mut view = fake::thread_view(100, "Premier");
            let mut m = fake::message(1, "Alice", Some("a"), vec![], true);
            m.body_html = Some("<p>hi</p>".into());
            view.messages = vec![m];
            r.thread = Some(view);
        }
        let effects = update(&mut st, Input::Key(Key::char('h')));
        assert_eq!(effects, vec![Effect::OpenHtml("<p>hi</p>".to_string())]);
    }

    #[test]
    fn excluded_actions_say_not_available_in_the_terminal() {
        let mut st = booted();
        // `t` is picker.tag: tags are read-only in the v1 (section 4).
        update(&mut st, Input::Key(Key::char('t')));
        assert_eq!(st.status.as_deref(), Some(strings::NOT_IN_TERMINAL));
    }

    #[test]
    fn a_key_during_a_cut_is_refused_never_queued() {
        let mut st = booted();
        update(&mut st, Input::Lost);
        assert_eq!(st.banner.as_deref(), Some(strings::CORE_UNREACHABLE));
        let effects = update(&mut st, Input::Key(Key::char('j')));
        assert!(effects.is_empty());
        assert_eq!(st.status.as_deref(), Some(strings::NOT_CONNECTED));
        assert_eq!(st.list.selected, 0);
    }

    #[test]
    fn events_are_merged_into_one_reload_at_the_tick() {
        let mut st = booted();
        update(&mut st, Input::Event(Event::ThreadChanged { thread_id: 100, folder_ids: vec![10] }));
        update(&mut st, Input::Event(Event::FolderChanged { folder_id: 10, threads_announced: false }));
        update(&mut st, Input::Event(Event::KeymapChanged {}));
        let effects = update(&mut st, Input::Tick);
        let methods: Vec<_> = effects.iter().filter_map(|e| match e {
            Effect::Call { method: m, .. } => Some(*m),
            _ => None,
        }).collect();
        // One reload of each part: the folders' counts, the keymap, the
        // list, the open conversation.
        assert_eq!(methods, vec![method::LIST_FOLDERS, method::KEYMAP_GET, method::LIST_THREADS, method::GET_THREAD]);
    }

    #[test]
    fn an_event_elsewhere_reloads_nothing() {
        // A synchronization of another folder (section 8.4): a
        // `ThreadChanged` of a thread neither listed nor open, in a folder not
        // listed, costs no call.
        let mut st = booted();
        for t in 0..1000 {
            update(&mut st, Input::Event(Event::ThreadChanged { thread_id: 5_000 + t, folder_ids: vec![99] }));
        }
        assert!(update(&mut st, Input::Tick).is_empty());
        // A thread of the list, moved out to a folder not listed: the list.
        update(&mut st, Input::Event(Event::ThreadChanged { thread_id: 101, folder_ids: vec![99] }));
        let effects = update(&mut st, Input::Tick);
        assert!(effects.iter().any(|e| matches!(e, Effect::Call { method: m, .. } if *m == method::LIST_THREADS)));
        assert!(effects.iter().all(|e| !matches!(e, Effect::Call { method: m, .. } if *m == method::GET_THREAD)), "the open thread did not change");
        // A folder's counts only, with its threads announced: no list.
        let mut st = booted();
        update(&mut st, Input::Event(Event::FolderChanged { folder_id: 10, threads_announced: true }));
        let methods: Vec<_> = update(&mut st, Input::Tick).iter().filter_map(|e| match e { Effect::Call { method: m, .. } => Some(*m), _ => None }).collect();
        assert_eq!(methods, vec![method::LIST_FOLDERS]);
    }

    #[test]
    fn a_resync_reloads_everything_through_the_chain() {
        let mut st = booted();
        update(&mut st, Input::Event(Event::ResyncRequired {}));
        let effects = update(&mut st, Input::Tick);
        assert!(matches!(&effects[0], Effect::Call { method: m, .. } if *m == method::LIST_ACCOUNTS));
    }

    #[test]
    fn an_rpc_error_becomes_a_status_message_with_its_reason() {
        let mut st = booted();
        let effects = update(&mut st, Input::Key(Key::alt('r')));
        let request = match &effects[0] {
            Effect::Call { request, method: m, .. } => {
                assert_eq!(*m, method::LIST_THREADS);
                *request
            }
            _ => panic!(),
        };
        let effects = update(&mut st, err(request, 1001, "no such thread", "not_found"));
        assert!(effects.is_empty());
        assert_eq!(st.status.as_deref(), Some("no such thread (not_found)"));
    }

    #[test]
    fn a_stale_list_answer_is_ignored() {
        let mut st = booted();
        let effects = update(&mut st, Input::Key(Key::alt('r')));
        let request = match &effects[0] {
            Effect::Call { request, .. } => *request,
            _ => panic!(),
        };
        // The answer of the previous list request arrives late: dropped.
        let effects = update(&mut st, ok(4, fake::page(vec![fake::thread(999, "Vieux", 0, 10)], None)));
        assert!(effects.is_empty());
        assert_eq!(st.list.items.len(), 2);
        update(&mut st, ok(request, fake::page(vec![fake::thread(100, "Premier", 1, 10), fake::thread(101, "Second", 0, 10)], Some("cur1"))));
        assert_eq!(st.list.items.len(), 2);
    }

    #[test]
    fn a_page_answer_appends_and_keeps_the_selection_by_id() {
        let mut st = booted();
        let effects = update(&mut st, Input::Key(Key::char('j')));
        let page_request = effects.iter().find_map(|e| match e {
            Effect::Call { request, method: m, params } if *m == method::LIST_THREADS && params.get("cursor").is_some() => Some(*request),
            _ => None,
        }).expect("the next page was asked");
        update(&mut st, ok(page_request, fake::page(vec![fake::thread(102, "Troisième", 0, 10)], None)));
        assert_eq!(st.list.items.len(), 3);
        assert_eq!(st.list.selected, 1, "the selection (id 101) stays at index 1");
    }

    #[test]
    fn the_keymap_is_reread_on_keymap_changed_and_its_error_shown_once() {
        let mut st = booted();
        update(&mut st, Input::Event(Event::KeymapChanged {}));
        let effects = update(&mut st, Input::Tick);
        assert!(effects.iter().any(|e| matches!(e, Effect::Call { method: m, .. } if *m == method::KEYMAP_GET)));
        // A refused keymap.toml keeps the previous keys and shows the error once.
        let mut view = fake::keymap_view();
        view.error = Some(nm_api::ConfigProblem { file: "keymap.toml".into(), line: Some(3), key: None, message: "unknown action".into() });
        let req = match &effects[0] { Effect::Call { request, .. } => *request, _ => panic!() };
        update(&mut st, ok(req, serde_json::to_value(view).unwrap()));
        assert!(st.keymap.is_some(), "the previous keys stay");
        assert!(st.status.as_deref().unwrap().contains("unknown action"));
        let before = st.status.clone();
        update(&mut st, Input::Event(Event::KeymapChanged {}));
        let effects = update(&mut st, Input::Tick);
        let req = match &effects[0] { Effect::Call { request, .. } => *request, _ => panic!() };
        let mut view = fake::keymap_view();
        view.error = Some(nm_api::ConfigProblem { file: "keymap.toml".into(), line: Some(3), key: None, message: "unknown action".into() });
        update(&mut st, ok(req, serde_json::to_value(view).unwrap()));
        assert_eq!(st.status, before, "the same error is not repeated");
    }

    #[test]
    fn state_json_exposes_the_documented_fields() {
        let st = booted();
        let json = state_json(&st);
        assert_eq!(json["screen"], "app");
        assert_eq!(json["connection"], "connected");
        assert_eq!(json["list"]["count"], 2);
        assert_eq!(json["selected"]["subject"], "Premier");
        assert_eq!(json["reader"]["loaded"], true);
        assert_eq!(json["layout"]["columns"], "two");
        assert_eq!(json["scope"]["kind"], "folder");
        assert_eq!(json["overlay"], "none");
    }

    #[test]
    fn the_layout_is_saved_and_read_back_atomically() {
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout { columns: Columns::Three, list_rows: ListRows::Three, status_bar: StatusBar::Top };
        crate::app::save_layout_to(dir.path(), &layout);
        assert_eq!(crate::app::load_layout_from(dir.path()), layout);
        assert!(!dir.path().join("tui-state.json.tmp").exists(), "the temporary file is renamed away");
        // An unreadable file gives the defaults, without an error.
        std::fs::write(dir.path().join("tui-state.json"), "not json").unwrap();
        assert_eq!(crate::app::load_layout_from(dir.path()), Layout::default());
    }
}

#[cfg(test)]
mod tests_phase3 {
    use super::tests::*;
    use super::*;
    use crate::fake;
    use nm_api::FolderRole;
    use serde_json::json;

    #[test]
    fn successor_picks_the_next_still_listed_never_the_head() {
        // The same cases as AppModel.successor (apps/NiceMailer).
        let listed = [1, 2, 3, 4];
        // The selected one is still there: itself.
        assert_eq!(successor(Some(2), &[1, 2, 3, 4], &listed), Some(2));
        // It left: the next still listed.
        assert_eq!(successor(Some(2), &[1, 2, 3, 4], &[1, 3, 4]), Some(3));
        // Nothing after it is listed: the last before.
        assert_eq!(successor(Some(4), &[1, 2, 3, 4], &[1, 2]), Some(2));
        // None of the previous around it: the head of the listed.
        assert_eq!(successor(Some(9), &[1, 2, 3, 4], &[1, 2]), Some(1));
        // No selection: the head.
        assert_eq!(successor(None, &[1, 2], &[3, 4]), Some(3));
    }

    #[test]
    fn the_selected_mail_leaving_the_list_goes_to_its_successor() {
        let mut st = booted();
        update(&mut st, Input::Key(Key::char('j'))); // select 101
        assert_eq!(st.list.selected, 1);
        // A refresh where 101 is gone: the next one still listed, 102 —
        // neither the head (100) nor the one before.
        st.list.items.push(fake::thread(102, "Troisième", 0, 10));
        let effects = update(&mut st, Input::Key(Key::alt('r')));
        let req = match &effects[0] { Effect::Call { request, .. } => *request, _ => panic!() };
        update(&mut st, ok(req, fake::page(vec![fake::thread(100, "Premier", 1, 10), fake::thread(102, "Troisième", 0, 10)], None)));
        assert_eq!(st.selected().unwrap().id, 102, "101 left: its successor, not the head");
        assert_eq!(st.list.selected, 1);
    }

    #[test]
    fn the_one_second_rule_marks_a_user_selected_mail() {
        let mut st = booted();
        st.list.items[1].unread_count = 1;
        // j selects unread 101 by the user: the timer is armed.
        let effects = update(&mut st, Input::Key(Key::char('j')));
        assert!(effects.iter().any(|e| matches!(e, Effect::Timer(_))));
        assert_eq!(st.read.as_ref().unwrap().thread_id, 101);
        assert!(st.read.as_ref().unwrap().by_user);
        let effects = fire_timer(&mut st);
        let call = effects.iter().find(|e| matches!(e, Effect::Call { method: m, .. } if *m == method::SET_THREAD_SEEN)).expect("marked read");
        match call {
            Effect::Call { params, .. } => {
                assert_eq!(params["thread_id"], json!(101));
                assert_eq!(params["seen"], json!(true));
            }
            _ => panic!(),
        }
    }

    #[test]
    fn leaving_before_one_second_marks_nothing() {
        let mut st = booted();
        update(&mut st, Input::Key(Key::char('j')));
        for _ in 0..5 {
            update(&mut st, Input::Tick);
        }
        // Leave before the second: no set_thread_seen.
        let effects = update(&mut st, Input::Key(Key::char('k')));
        assert!(effects.iter().all(|e| !matches!(e, Effect::Call { method: m, .. } if *m == method::SET_THREAD_SEEN)));
    }

    #[test]
    fn an_app_selected_mail_is_marked_only_when_left_after_one_second() {
        let mut st = booted();
        // The first mail of the list is selected by the app: timer armed with
        // by_user = false (armed at the list answer).
        assert_eq!(st.read.as_ref().unwrap().by_user, false);
        for _ in 0..20 {
            update(&mut st, Input::Tick);
        }
        // The timer fires: not marked (app-selected).
        let effects = fire_timer(&mut st);
        assert!(effects.is_empty());
        // The user leaves it after one second: marked.
        let effects = update(&mut st, Input::Key(Key::char('j')));
        assert!(effects.iter().any(|e| matches!(e, Effect::Call { method: m, params, .. } if *m == method::SET_THREAD_SEEN && params["thread_id"] == json!(100))));
    }

    #[test]
    fn a_quarantine_mail_is_never_marked_read_by_the_rule() {
        let mut st = booted();
        // List Quarantine.
        st.scope = Some(Scope::Folder { id: 12 });
        st.list.items = vec![fake::thread(200, "Spam?", 1, 12)];
        st.list.selected = 0;
        update(&mut st, Input::Key(Key::alt('r')));
        // Reload answer arms the timer for the quarantine mail…
        // (the arm function refuses it: read stays None).
        // Simulate: select it by the user.
        let _ = update(&mut st, Input::Key(Key::char('j')));
        let _ = update(&mut st, Input::Key(Key::char('k')));
        for _ in 0..25 {
            update(&mut st, Input::Tick);
        }
        let effects = fire_timer(&mut st);
        assert!(effects.iter().all(|e| !matches!(e, Effect::Call { method: m, .. } if *m == method::SET_THREAD_SEEN)), "quarantine is never marked by viewing");
    }

    #[test]
    fn marks_move_and_grouped_actions_use_them() {
        let mut st = booted();
        // J marks the current and moves down.
        update(&mut st, Input::Key(Key::parse("J").unwrap()));
        assert!(st.marks.contains(&100));
        assert_eq!(st.list.selected, 1);
        assert_eq!(st.status.as_deref(), Some("1 marked"));
        // U on the marks: one call with thread_ids.
        let effects = update(&mut st, Input::Key(Key::parse("U").unwrap()));
        let call = effects.iter().find(|e| matches!(e, Effect::Call { method: m, .. } if *m == method::SET_THREAD_SEEN)).unwrap();
        match call {
            Effect::Call { params, .. } => {
                // One marked mail: the single-thread form of the params.
                assert_eq!(params["thread_id"], json!(100));
                assert_eq!(params["seen"], json!(true));
            }
            _ => panic!(),
        }
        // esc unmarks.
        update(&mut st, Input::Key(Key::parse("esc").unwrap()));
        assert!(st.marks.is_empty());
        // alt-a marks all loaded.
        update(&mut st, Input::Key(Key::alt('a')));
        assert_eq!(st.marks.len(), 2);
    }

    #[test]
    fn d_archives_and_the_answer_pushes_an_undo_token_and_a_message() {
        let mut st = booted();
        let effects = update(&mut st, Input::Key(Key::char('d')));
        let req = match &effects[0] { Effect::Call { request, method: m, params } => {
            assert_eq!(*m, method::MOVE_THREAD);
            assert_eq!(params["thread_id"], json!(100));
            assert_eq!(params["target"], json!("archive"));
            assert_eq!(params["from_folder_id"], json!(10));
            *request
        }, _ => panic!() };
        let effects = update(&mut st, ok(req, json!({"changed": 2, "moved": 2, "filed": 0, "decision": null, "undo": "tok1"})));
        assert!(effects.is_empty());
        assert_eq!(st.undo_tokens.len(), 1);
        assert_eq!(st.status.as_deref(), Some("“Premier” moved to Archive"));
        // z undoes with the token.
        let effects = update(&mut st, Input::Key(Key::char('z')));
        match &effects[0] {
            Effect::Call { method: m, params, .. } => {
                assert_eq!(*m, method::UNDO);
                assert_eq!(params["token"], json!("tok1"));
            }
            _ => panic!(),
        }
        assert_eq!(st.undo_tokens.len(), 0);
    }

    #[test]
    fn the_move_menu_shows_only_the_targets_of_the_folder() {
        let mut st = booted();
        // Give the Inbox move targets.
        st.folders.iter_mut().find(|f| f.id == 10).unwrap().move_targets = vec![FolderRole::Todo, FolderRole::Archive, FolderRole::Deleted];
        update(&mut st, Input::Key(Key::char('m')));
        let Overlay::Menu { name, rows, .. } = &st.overlay else { panic!("move menu") };
        assert_eq!(name, "move");
        let actions: Vec<&str> = rows.iter().map(|r| r.action.as_str()).collect();
        assert_eq!(actions, vec!["move.todo", "move.archive", "move.deleted"]);
        // `a` chooses Archive.
        let effects = update(&mut st, Input::Key(Key::char('a')));
        assert!(effects.iter().any(|e| matches!(e, Effect::Call { method: m, params, .. } if *m == method::MOVE_THREAD && params["target"] == json!("archive"))));
    }

    #[test]
    fn a_suspect_sender_opens_the_question_and_y_resends_with_confirm() {
        let mut st = booted();
        let effects = update(&mut st, Input::Key(Key::char('d')));
        let req = match &effects[0] { Effect::Call { request, .. } => *request, _ => panic!() };
        let mut data = serde_json::Map::new();
        data.insert("reason".into(), json!("confirmation_required"));
        data.insert("addr".into(), json!("alice@example.org"));
        data.insert("verdict".into(), json!("fail"));
        update(&mut st, Input::Response { request: req, result: Err(RpcError { code: 1005, message: "confirmation required".into(), data: Some(Value::Object(data)) }) });
        let Overlay::Choice { question, .. } = &st.overlay else { panic!("question open") };
        assert!(question.contains("alice@example.org"));
        // y resends with confirm_suspect.
        let effects = update(&mut st, Input::Key(Key::char('y')));
        match &effects[0] {
            Effect::Call { method: m, params, .. } => {
                assert_eq!(*m, method::MOVE_THREAD);
                assert_eq!(params["confirm_suspect"], json!(true));
            }
            _ => panic!(),
        }
    }

    #[test]
    fn in_quarantine_the_targets_are_direct_keys_and_the_rest_is_refused() {
        let mut st = booted();
        st.scope = Some(Scope::Folder { id: 12 }); // Quarantine
        // `m` opens nothing, it says the target keys.
        let effects = update(&mut st, Input::Key(Key::char('m')));
        assert!(effects.is_empty());
        assert!(st.status.as_deref().unwrap().contains("In Quarantine"));
        // `i` moves to Inbox directly.
        let effects = update(&mut st, Input::Key(Key::char('i')));
        assert!(effects.iter().any(|e| matches!(e, Effect::Call { method: m, params, .. } if *m == method::MOVE_THREAD && params["target"] == json!("inbox"))));
        // `u` is refused with the app's message.
        update(&mut st, Input::Key(Key::char('u')));
        assert_eq!(st.status.as_deref(), Some(strings::QUARANTINE_REFUSED));
        // `d` means Deleted in Quarantine.
        let effects = update(&mut st, Input::Key(Key::char('d')));
        assert!(effects.iter().any(|e| matches!(e, Effect::Call { method: m, params, .. } if *m == method::MOVE_THREAD && params["target"] == json!("deleted"))));
        // `I` (flag) is allowed in Quarantine.
        let effects = update(&mut st, Input::Key(Key::parse("I").unwrap()));
        assert!(effects.iter().any(|e| matches!(e, Effect::Call { method: m, .. } if *m == method::SET_THREAD_FLAGGED)));
    }

    #[test]
    fn a_grouped_move_uses_move_threads() {
        let mut st = booted();
        update(&mut st, Input::Key(Key::alt('a'))); // mark all (2)
        let effects = update(&mut st, Input::Key(Key::char('d')));
        match &effects[0] {
            Effect::Call { method: m, params, .. } => {
                assert_eq!(*m, method::MOVE_THREADS);
                assert_eq!(params["threads"].as_array().unwrap().len(), 2);
                assert_eq!(params["target"], json!("archive"));
            }
            _ => panic!(),
        }
        // The batch answer with suspects left aside opens the question.
        let req = match &effects[0] { Effect::Call { request, .. } => *request, _ => panic!() };
        update(&mut st, ok(req, json!({
            "changed": 4, "moved": 2, "filed": 0, "decisions": [], "undo": "tok9",
            "moved_threads": [100], "refused": [], "suspects": [{"thread_id": 101, "addr": "b@example.org", "verdict": "fail"}]
        })));
        assert!(matches!(&st.overlay, Overlay::Choice { .. }));
        assert_eq!(st.status.as_deref(), Some("1 thread moved to Archive"));
        assert_eq!(st.undo_tokens.len(), 1);
    }
}

#[cfg(test)]
mod tests_phase3_quit {
    use super::tests::*;
    use super::*;

    #[test]
    fn q_in_an_open_menu_chooses_the_row_it_does_not_quit() {
        let mut st = booted();
        // The goto menu binds `q` to goto.quarantine: a menu open takes the
        // key before `normal` (spec 6.2).
        update(&mut st, Input::Key(Key::char(';')));
        let effects = update(&mut st, Input::Key(Key::char('q')));
        assert!(!st.quit, "q in the menu must not quit");
        assert!(effects.iter().any(|e| matches!(e, Effect::Call { method: m, .. } if *m == method::LIST_THREADS)));
        assert_eq!(st.scope_role(), Some(nm_api::FolderRole::Quarantine));
        // Without a menu, `q` in the normal context quits.
        let effects = update(&mut st, Input::Key(Key::char('q')));
        assert!(st.quit);
        assert!(effects.contains(&Effect::Quit));
        // `alt-q` quits everywhere, even with a menu open.
        let mut st = booted();
        update(&mut st, Input::Key(Key::char(';')));
        update(&mut st, Input::Key(Key::alt('q')));
        assert!(st.quit);
    }
}

#[cfg(test)]
mod tests_phase4 {
    use super::tests::*;
    use super::*;
    use crate::fake;
    use nm_api::MessageView;
    use serde_json::json;

    fn type_str(st: &mut State, s: &str) {
        for c in s.chars() {
            update(st, Input::Key(Key::char(c)));
        }
    }

    #[test]
    fn search_runs_on_enter_and_the_hits_become_the_list() {
        let mut st = booted();
        update(&mut st, Input::Key(Key::char('/')));
        let Overlay::Picker(p) = &st.overlay else { panic!("search picker") };
        assert_eq!(p.kind, PickerKind::Search);
        type_str(&mut st, "facture");
        let effects = update(&mut st, Input::Key(Key::parse("enter").unwrap()));
        let req = match &effects[0] {
            Effect::Call { request, method: m, params } => {
                assert_eq!(*m, method::SEARCH);
                assert_eq!(params["query"], json!("facture"));
                assert_eq!(params["limit"], json!(100));
                *request
            }
            _ => panic!(),
        };
        update(
            &mut st,
            ok(req, json!({ "items": [
                { "message_id": 5, "thread_id": 100, "folder_id": 10, "folder_role": "inbox",
                  "subject": "La facture", "from_name": "Alice", "from_addr": "alice@example.org",
                  "date_received": 1795678245, "highlight": "la [facture] de mars" }
            ], "as_of": { "epoch": "e", "seq": 1 } })),
        );
        assert_eq!(st.list.query.as_deref(), Some("facture"));
        assert_eq!(st.list.items.len(), 1);
        assert_eq!(st.list.items[0].id, 100);
        assert_eq!(st.list.items[0].subject, "La facture");
        // The `[` `]` markers of the highlight are stripped in the row.
        assert_eq!(st.list.items[0].snippet.as_deref(), Some("la facture de mars"));
        assert_eq!(st.status.as_deref(), Some("search: facture"));
        // esc leaves the results, back to the folder's list.
        let effects = update(&mut st, Input::Key(Key::parse("esc").unwrap()));
        assert_eq!(st.list.query, None);
        assert!(effects.iter().any(|e| matches!(e, Effect::Call { method: m, .. } if *m == method::LIST_THREADS)));
    }

    #[test]
    fn the_attribute_selector_filters_the_list_and_stays_open() {
        let mut st = booted();
        update(&mut st, Input::Key(Key::char('f')));
        let Overlay::Picker(p) = &st.overlay else { panic!("attributes picker") };
        assert_eq!(p.kind, PickerKind::Attributes);
        assert!(p.entries.iter().any(|(_, a)| a == "attr.toggle.seen.true"));
        // "un" ranks "Unread" first (seen = false).
        type_str(&mut st, "un");
        let Overlay::Picker(p) = &st.overlay else { panic!() };
        assert_eq!(p.entries[0].1, "attr.toggle.seen.false");
        let effects = update(&mut st, Input::Key(Key::parse("enter").unwrap()));
        assert_eq!(st.list.filter.seen, Some(false));
        // The selector stays open; the list reloads with the filter.
        assert!(matches!(&st.overlay, Overlay::Picker(_)));
        assert!(effects.iter().any(|e| matches!(e, Effect::Call { method: m, params, .. } if *m == method::LIST_THREADS && params["filter"]["seen"] == json!(false))));
        // "clear" empties the filter (the query line still held "un").
        update(&mut st, Input::Key(Key::parse("backspace").unwrap()));
        update(&mut st, Input::Key(Key::parse("backspace").unwrap()));
        type_str(&mut st, "clear");
        let effects = update(&mut st, Input::Key(Key::parse("enter").unwrap()));
        assert!(st.list.filter.is_empty());
        assert!(effects.iter().any(|e| matches!(e, Effect::Call { method: m, .. } if *m == method::LIST_THREADS)));
    }

    #[test]
    fn editing_a_value_attribute_commits_it_into_the_filter() {
        let mut st = booted();
        update(&mut st, Input::Key(Key::char('f')));
        type_str(&mut st, "from");
        let Overlay::Picker(p) = &st.overlay else { panic!() };
        assert_eq!(p.entries[0].1, "attr.edit.from");
        update(&mut st, Input::Key(Key::parse("enter").unwrap()));
        let Overlay::Picker(p) = &st.overlay else { panic!() };
        assert_eq!(p.editing.as_deref(), Some("from"));
        type_str(&mut st, "alice");
        let effects = update(&mut st, Input::Key(Key::parse("enter").unwrap()));
        assert_eq!(st.list.filter.from, vec!["alice".to_string()]);
        assert!(effects.iter().any(|e| matches!(e, Effect::Call { method: m, params, .. } if *m == method::LIST_THREADS && params["filter"]["from"] == json!(["alice"]))));
        // Again, excluded with `-` this time: into not_from.
        type_str(&mut st, "from");
        update(&mut st, Input::Key(Key::parse("enter").unwrap()));
        type_str(&mut st, "-@acme.example");
        update(&mut st, Input::Key(Key::parse("enter").unwrap()));
        assert_eq!(st.list.filter.not_from, vec!["@acme.example".to_string()]);
        // A date bound: "after 2026-10-01".
        type_str(&mut st, "date");
        update(&mut st, Input::Key(Key::parse("enter").unwrap())); // Conversation date after…
        type_str(&mut st, "2026-10-01");
        let effects = update(&mut st, Input::Key(Key::parse("enter").unwrap()));
        let expected = crate::text::days_from_civil(2026, 10, 1) * 86_400;
        assert_eq!(st.list.filter.after, Some(expected));
        assert!(effects.iter().any(|e| matches!(e, Effect::Call { method: m, params, .. } if *m == method::LIST_THREADS && params["filter"]["after"] == json!(expected))));
    }

    #[test]
    fn attachments_open_locally_and_save_with_alt_enter_or_over_ssh() {
        let mut st = booted();
        // The open thread has one attachment.
        let reader = st.reader.as_mut().unwrap();
        let msg = MessageView {
            attachments: vec![fake::attachment(42, "devis.pdf", 12_000)],
            has_attachments: true,
            ..fake::message(1, "Alice", Some("voir ci-joint"), vec![fake::segment("text", "voir ci-joint", 0, false)], true)
        };
        reader.thread.as_mut().unwrap().messages = vec![msg];
        // `l` opens the picker with the file.
        update(&mut st, Input::Key(Key::char('l')));
        let Overlay::Picker(p) = &st.overlay else { panic!("attachments picker") };
        assert_eq!(p.kind, PickerKind::Attachments);
        assert_eq!(p.entries.len(), 1);
        assert_eq!(p.entries[0].1, "attach.42");
        assert!(p.entries[0].0.contains("devis.pdf"));
        // Enter: get_attachment, then open (local by default).
        let effects = update(&mut st, Input::Key(Key::parse("enter").unwrap()));
        let req = match &effects[0] {
            Effect::Call { request, method: m, params } => {
                assert_eq!(*m, method::GET_ATTACHMENT);
                assert_eq!(params["attachment_id"], json!(42));
                *request
            }
            _ => panic!(),
        };
        let effects = update(&mut st, ok(req, json!({ "path": "/data/attachments.noindex/a42.pdf", "filename": "devis.pdf", "mime_type": "application/pdf", "size": 12000 })));
        assert!(matches!(&effects[0], Effect::OpenPath(p) if p == "/data/attachments.noindex/a42.pdf"));
        // alt-enter: save to Downloads instead.
        update(&mut st, Input::Key(Key::char('l')));
        let effects = update(&mut st, Input::Key(Key::parse("alt-enter").unwrap()));
        let req = match &effects[0] { Effect::Call { request, .. } => *request, _ => panic!() };
        let effects = update(&mut st, ok(req, json!({ "path": "/data/attachments.noindex/a42.pdf", "filename": "devis.pdf", "mime_type": "application/pdf", "size": 12000 })));
        assert!(matches!(&effects[0], Effect::SaveFile { name, .. } if name == "devis.pdf"));
        // Over SSH, enter saves instead of opening (section 9).
        st.local = false;
        update(&mut st, Input::Key(Key::char('l')));
        let effects = update(&mut st, Input::Key(Key::parse("enter").unwrap()));
        let req = match &effects[0] { Effect::Call { request, .. } => *request, _ => panic!() };
        let effects = update(&mut st, ok(req, json!({ "path": "/data/attachments.noindex/a42.pdf", "filename": "devis.pdf", "mime_type": "application/pdf", "size": 12000 })));
        assert!(matches!(&effects[0], Effect::SaveFile { name, .. } if name == "devis.pdf"));
    }

    #[test]
    fn ctrl_c_copies_the_address_of_the_message_under_the_cursor() {
        let mut st = booted();
        let reader = st.reader.as_mut().unwrap();
        reader.thread.as_mut().unwrap().messages =
            vec![fake::message(1, "Alice", Some("hi"), vec![fake::segment("text", "hi", 0, false)], true)];
        let effects = update(&mut st, Input::Key(Key::parse("ctrl-y").unwrap()));
        assert!(matches!(&effects[0], Effect::CopyText(a) if a == "alice@example.org"));
    }

    #[test]
    fn state_json_exposes_search_and_filter_for_the_scenarios() {
        let mut st = booted();
        update(&mut st, Input::Key(Key::char('f')));
        type_str(&mut st, "un");
        update(&mut st, Input::Key(Key::parse("enter").unwrap()));
        let j = state_json(&st);
        assert_eq!(j["filter"]["seen"], json!(false));
        assert_eq!(j["search"], Value::Null);
    }
}

#[cfg(test)]
mod tests_phase5 {
    use super::tests::*;
    use super::*;
    use crate::compose::ComposeField;
    use crate::fake;
    use serde_json::json;

    /// A booted state whose reader holds one message (id 1) to reply to.
    fn booted_with_message() -> State {
        let mut st = booted();
        let reader = st.reader.as_mut().unwrap();
        reader.thread.as_mut().unwrap().messages =
            vec![fake::message(1, "Alice", Some("hello"), vec![fake::segment("text", "hello", 0, false)], true)];
        st
    }

    /// Plays the `r` until the compose screen is open, and answers senders.
    fn open_reply(st: &mut State) -> Vec<Effect> {
        let effects = update(st, Input::Key(Key::char('r')));
        let req = match &effects[0] {
            Effect::Call { request, method: m, params } => {
                assert_eq!(*m, method::PREPARE_DRAFT);
                assert_eq!(params["kind"], json!("reply_all"));
                assert_eq!(params["reply_to"], json!(1));
                assert!(params["quote_header"].as_str().unwrap().contains("wrote:"));
                *request
            }
            _ => panic!("prepare_draft"),
        };
        let effects = update(st, ok(req, fake::create_draft_json(fake::draft_view(0))));
        // LIST_SENDERS is asked, and the editor opens at once on the body.
        assert!(effects.iter().any(|e| matches!(e, Effect::Call { method: m, .. } if *m == method::LIST_SENDERS)));
        let edit = effects.iter().find(|e| matches!(e, Effect::EditFile { .. })).expect("the editor opens at once on a reply");
        match edit {
            Effect::EditFile { path, content } => {
                // A proposal's file is named by what it answers.
                assert!(path.ends_with("reply_all-1.txt"), "{path}");
                assert!(content.contains("wrote:"));
            }
            _ => unreachable!(),
        }
        // The senders answer fills the alt-f picker.
        let senders_req = effects.iter().find_map(|e| match e {
            Effect::Call { request, method: m, .. } if *m == method::LIST_SENDERS => Some(*request),
            _ => None,
        }).unwrap();
        update(st, ok(senders_req, json!({ "items": [
            { "account_id": 1, "account": "perso", "addr": "me@example.com", "name": "Me" }
        ] })));
        assert!(st.compose.is_some());
        assert_eq!(st.compose.as_ref().unwrap().field, ComposeField::Body);
        effects
    }

    #[test]
    fn r_opens_the_reply_screen_and_the_editor_at_once() {
        let mut st = booted_with_message();
        open_reply(&mut st);
        assert!(st.compose.is_some());
        assert_eq!(st.compose.as_ref().unwrap().to[0].addr, "alice@example.org");
    }

    #[test]
    fn the_editor_saves_the_body_create_then_update() {
        let mut st = booted_with_message();
        open_reply(&mut st);
        // The editor returns a changed text: the proposal (id 0) is created.
        let path = st.compose.as_ref().unwrap().body_file.clone().unwrap();
        let effects = update(&mut st, Input::EditorDone { path, content: Some("my reply\n".into()) });
        let req = match &effects[0] {
            Effect::Call { request, method: m, params } => {
                assert_eq!(*m, method::CREATE_DRAFT);
                assert_eq!(params["body"], json!("my reply\n"));
                *request
            }
            _ => panic!(),
        };
        update(&mut st, ok(req, fake::create_draft_json(fake::draft_view(7))));
        assert_eq!(st.compose.as_ref().unwrap().draft.id, 7);
        // The old file (new.txt) is deleted once the core acknowledged.
        // Editing again on the real draft: update_draft with the revision.
        let effects = update(&mut st, Input::Key(Key::char('e')));
        let path = match &effects[0] { Effect::EditFile { path, .. } => path.clone(), _ => panic!() };
        assert!(path.ends_with("7.txt"));
        let effects = update(&mut st, Input::EditorDone { path, content: Some("my reply, more\n".into()) });
        let req = match &effects[0] {
            Effect::Call { request, method: m, params } => {
                assert_eq!(*m, method::UPDATE_DRAFT);
                assert_eq!(params["id"], json!(7));
                assert_eq!(params["revision"], json!(3));
                assert_eq!(params["body"], json!("my reply, more\n"));
                *request
            }
            _ => panic!(),
        };
        let effects = update(&mut st, ok(req, json!({ "revision": 4 })));
        assert_eq!(st.compose.as_ref().unwrap().draft.revision, 4);
        assert!(effects.iter().any(|e| matches!(e, Effect::DeleteFile { .. })));
    }

    #[test]
    fn address_lines_suggest_parse_and_dedup() {
        let mut st = booted_with_message();
        open_reply(&mut st);
        // tab from the body: From, then To
        update(&mut st, Input::Key(Key::parse("tab").unwrap()));
        update(&mut st, Input::Key(Key::parse("tab").unwrap()));
        assert_eq!(st.compose.as_ref().unwrap().field, ComposeField::To);
        // typing suggests from the first letter
        let effects = update(&mut st, Input::Key(Key::char('c')));
        let req = match &effects[0] {
            Effect::Call { request, method: m, params } => {
                assert_eq!(*m, method::SUGGEST_RECIPIENTS);
                assert_eq!(params["query"], json!("c"));
                assert_eq!(params["limit"], json!(8));
                *request
            }
            _ => panic!(),
        };
        update(&mut st, ok(req, json!({ "items": [ { "addr": "carol@example.org", "name": "Carol" } ] })));
        assert_eq!(st.compose.as_ref().unwrap().suggestions.len(), 1);
        // enter takes the suggestion
        update(&mut st, Input::Key(Key::parse("enter").unwrap()));
        let c = st.compose.as_ref().unwrap();
        assert!(c.to.iter().any(|a| a.addr == "carol@example.org"));
        assert!(c.to_text.is_empty());
        // typing an invalid piece, then enter: parse_addresses keeps it in the line
        update(&mut st, Input::Key(Key::char('z')));
        let effects = update(&mut st, Input::Key(Key::parse("enter").unwrap()));
        let req = match &effects[0] { Effect::Call { request, method: m, .. } => { assert_eq!(*m, method::PARSE_ADDRESSES); *request }, _ => panic!() };
        update(&mut st, ok(req, json!({ "addresses": [], "invalid": ["zzz"] })));
        assert_eq!(st.compose.as_ref().unwrap().to_text, "zzz");
        assert_eq!(st.status.as_deref(), Some(strings::not_an_address("zzz").as_str()));
    }

    #[test]
    fn send_needs_a_recipient_then_parks_for_the_cancel_delay() {
        let mut st = booted_with_message();
        // A new mail (`c`) starts on To, empty: alt-enter is refused.
        let effects = update(&mut st, Input::Key(Key::char('c')));
        let req = match &effects[0] { Effect::Call { request, method: m, params } => { assert_eq!(*m, method::PREPARE_DRAFT); assert_eq!(params["kind"], json!("new")); *request }, _ => panic!() };
        let mut proposal = fake::draft_view(0);
        proposal.to = vec![];
        proposal.kind = "new".into();
        let effects = update(&mut st, ok(req, fake::create_draft_json(proposal)));
        let senders_req = effects.iter().find_map(|e| match e { Effect::Call { request, method: m, .. } if *m == method::LIST_SENDERS => Some(*request), _ => None }).unwrap();
        update(&mut st, ok(senders_req, json!({ "items": [] })));
        assert_eq!(st.compose.as_ref().unwrap().field, ComposeField::To);
        let effects = update(&mut st, Input::Key(Key::parse("alt-enter").unwrap()));
        // alt-enter with no recipient: refused, the screen stays open
        assert_eq!(st.status.as_deref(), Some(strings::NO_RECIPIENT));
        assert!(effects.is_empty());
        assert!(st.compose.is_some());
        // type a recipient and commit it with enter
        update(&mut st, Input::Key(Key::char('a')));
        let effects = update(&mut st, Input::Key(Key::parse("enter").unwrap()));
        let req = match &effects[0] { Effect::Call { request, method: m, .. } => { assert_eq!(*m, method::PARSE_ADDRESSES); *request }, _ => panic!() };
        update(&mut st, ok(req, json!({ "addresses": [ { "addr": "alice@example.org", "name": "Alice" } ], "invalid": [] })));
        assert!(st.compose.as_ref().unwrap().to.iter().any(|a| a.addr == "alice@example.org"));
        // now send: create (proposal) then send
        let effects = update(&mut st, Input::Key(Key::parse("alt-enter").unwrap()));
        let req = match &effects[0] { Effect::Call { request, method: m, .. } => { assert_eq!(*m, method::CREATE_DRAFT); *request }, _ => panic!() };
        let effects = update(&mut st, ok(req, fake::create_draft_json(fake::draft_view(9))));
        let req = match &effects[0] { Effect::Call { request, method: m, params } => { assert_eq!(*m, method::SEND_DRAFT); assert_eq!(params["id"], json!(9)); *request }, _ => panic!() };
        update(&mut st, ok(req, json!({ "send_at": now_unix() + 5 })));
        // parked: back on the mail, the bar says z cancels
        assert!(st.compose.is_none());
        assert!(st.sending.is_some());
        assert!(st.status.as_deref().unwrap().contains("z to cancel"));
        // z cancels and reopens the reply
        let effects = update(&mut st, Input::Key(Key::char('z')));
        let req = match &effects[0] { Effect::Call { request, method: m, params } => { assert_eq!(*m, method::CANCEL_SEND); assert_eq!(params["id"], json!(9)); *request }, _ => panic!() };
        update(&mut st, ok(req, fake::draft_json(fake::draft_view(9))));
        assert!(st.sending.is_none());
        assert!(st.compose.is_some());
        assert_eq!(st.status.as_deref(), Some(strings::SEND_CANCELLED));
    }

    #[test]
    fn alt_shift_enter_chooses_the_filing_then_sends() {
        let mut st = booted_with_message();
        open_reply(&mut st);
        update(&mut st, Input::Key(Key::parse("alt-shift-enter").unwrap()));
        let Overlay::Menu { name, rows, .. } = &st.overlay else { panic!("after_send menu") };
        assert_eq!(name, "after_send");
        assert!(rows.iter().any(|r| r.action == "after_send.stay"));
        // `s` = stay
        let effects = update(&mut st, Input::Key(Key::char('s')));
        // create then send with after_send = stay
        let req = match &effects[0] { Effect::Call { request, method: m, .. } => { assert_eq!(*m, method::CREATE_DRAFT); *request }, _ => panic!() };
        let effects = update(&mut st, ok(req, fake::create_draft_json(fake::draft_view(11))));
        let send = effects.iter().find(|e| matches!(e, Effect::Call { method: m, .. } if *m == method::SEND_DRAFT)).expect("send after create");
        match send {
            Effect::Call { params, .. } => assert_eq!(params["after_send"], json!("stay")),
            _ => unreachable!(),
        }
    }

    #[test]
    fn esc_keeps_the_draft_and_abandon_restores_with_z() {
        let mut st = booted_with_message();
        open_reply(&mut st);
        // esc on a proposal with nothing written: nothing is kept in the core
        let effects = update(&mut st, Input::Key(Key::parse("esc").unwrap()));
        assert!(st.compose.is_none());
        assert_eq!(st.status.as_deref(), Some(strings::NOTHING_WRITTEN));
        assert!(effects.iter().all(|e| !matches!(e, Effect::Call { .. })), "no RPC for untouched proposal: {effects:?}");
        // again, but write something first: the editor save creates the
        // draft, esc then closes it into Drafts
        open_reply(&mut st);
        let path = st.compose.as_ref().unwrap().body_file.clone().unwrap();
        let effects = update(&mut st, Input::EditorDone { path, content: Some("draft text\n".into()) });
        let create_req = match &effects[0] { Effect::Call { request, method: m, .. } => { assert_eq!(*m, method::CREATE_DRAFT); *request }, _ => panic!() };
        let mut saved21 = fake::draft_view(21);
        saved21.body = "draft text\n".into();
        update(&mut st, ok(create_req, fake::create_draft_json(saved21)));
        let effects = update(&mut st, Input::Key(Key::parse("esc").unwrap()));
        assert!(st.compose.is_none());
        assert!(effects.iter().any(|e| matches!(e, Effect::Call { method: m, params, .. } if *m == method::CLOSE_DRAFT && params["id"] == json!(21))));
        // alt-esc abandons; z restores with the text
        open_reply(&mut st);
        let path = st.compose.as_ref().unwrap().body_file.clone().unwrap();
        let effects = update(&mut st, Input::EditorDone { path, content: Some("abandoned text\n".into()) });
        let create_req = match &effects[0] { Effect::Call { request, method: m, .. } => { assert_eq!(*m, method::CREATE_DRAFT); *request }, _ => panic!() };
        let mut saved22 = fake::draft_view(22);
        saved22.body = "abandoned text\n".into();
        update(&mut st, ok(create_req, fake::create_draft_json(saved22)));
        let effects = update(&mut st, Input::Key(Key::parse("alt-esc").unwrap()));
        assert!(st.compose.is_none());
        assert!(effects.iter().any(|e| matches!(e, Effect::Call { method: m, params, .. } if *m == method::DISCARD_DRAFT && params["id"] == json!(22))));
        let effects = update(&mut st, Input::Key(Key::char('z')));
        match &effects[0] {
            Effect::Call { method: m, params, .. } => {
                assert_eq!(*m, method::PREPARE_DRAFT);
                assert_eq!(params["body"], json!("abandoned text\n"));
            }
            _ => panic!(),
        }
    }

    #[test]
    fn an_orphan_draft_file_is_proposed_and_restored() {
        let mut st = booted_with_message();
        // At startup, tui-drafts/ holds 5.txt (draft 5, modified at t).
        let effects = update(&mut st, Input::DraftFiles { files: vec![("/data/tui-drafts/5.txt".to_string(), 1_795_678_245)] });
        assert!(effects.is_empty());
        let Overlay::Choice { question, .. } = &st.overlay else { panic!("orphan question") };
        assert!(question.contains("Unsaved text from"));
        // y reads the file
        let effects = update(&mut st, Input::Key(Key::char('y')));
        assert!(matches!(&effects[0], Effect::ReadFile { path } if path == "/data/tui-drafts/5.txt"));
        update(&mut st, Input::FileContent { path: "/data/tui-drafts/5.txt".into(), content: Some("recovered text\n".into()) });
        assert_eq!(st.orphan_bodies.get("5").map(String::as_str), Some("recovered text\n"));
        // opening draft 5 restores the text into its body
        let effects = update(&mut st, Input::Key(Key::char('r')));
        let req = match &effects[0] { Effect::Call { request, .. } => *request, _ => panic!() };
        update(&mut st, ok(req, fake::create_draft_json({
            let mut d = fake::draft_view(5);
            d.body = "old body\n".into();
            d
        })));
        assert_eq!(st.compose.as_ref().unwrap().body, "recovered text\n");
        assert_eq!(st.status.as_deref(), Some(strings::UNSAVED_RESTORED));
    }
}

/// The tests of the fixes of the review of the TUI (`revue-tui.md` at the
/// root of the repository): one per point, named after what it guarantees.
#[cfg(test)]
mod tests_review {
    use super::tests::*;
    use super::*;
    use crate::compose::ComposeField;
    use crate::fake;
    use serde_json::json;

    fn calls(effects: &[Effect]) -> Vec<&'static str> {
        effects.iter().filter_map(|e| match e { Effect::Call { method: m, .. } => Some(*m), _ => None }).collect()
    }

    fn request_of(effects: &[Effect], m: &str) -> u64 {
        effects.iter().find_map(|e| match e { Effect::Call { request, method, .. } if *method == m => Some(*request), _ => None }).unwrap_or_else(|| panic!("no {m} in {effects:?}"))
    }

    /// A key as the terminal gives it: through crossterm's conversion, so
    /// that the normalization (`J` = `shift-j`) is the real one.
    fn typed(c: char) -> Input {
        use crossterm::event::{KeyCode as C, KeyEvent, KeyModifiers as M};
        let mods = if c.is_uppercase() { M::SHIFT } else { M::NONE };
        Input::Key(crate::keys::from_crossterm(KeyEvent::new(C::Char(c), mods)).unwrap())
    }

    fn type_text(st: &mut State, text: &str) -> Vec<Effect> {
        let mut all = Vec::new();
        for c in text.chars() {
            all.extend(update(st, typed(c)));
        }
        all
    }

    fn with_message() -> State {
        let mut st = booted();
        let reader = st.reader.as_mut().unwrap();
        reader.thread.as_mut().unwrap().messages =
            vec![fake::message(1, "Alice", Some("hello"), vec![fake::segment("text", "hello", 0, false)], true)];
        st
    }

    /// `r` answered with `draft`: the reply screen is open (the editor asked).
    fn reply_with(st: &mut State, draft: nm_api::DraftView) -> Vec<Effect> {
        let effects = update(st, Input::Key(Key::char('r')));
        let req = request_of(&effects, method::PREPARE_DRAFT);
        update(st, ok(req, fake::create_draft_json(draft)))
    }

    // 1. Bugs graves

    #[test]
    fn esc_right_after_alt_enter_waits_for_the_send_and_never_panics() {
        let mut st = with_message();
        reply_with(&mut st, fake::draft_view(7));
        let effects = update(&mut st, Input::Key(Key::parse("alt-enter").unwrap()));
        let send = request_of(&effects, method::SEND_DRAFT);
        // Esc before the answer: refused, the draft is not closed under the send.
        let effects = update(&mut st, Input::Key(Key::parse("esc").unwrap()));
        assert!(calls(&effects).is_empty(), "{effects:?}");
        assert_eq!(st.status.as_deref(), Some(strings::SEND_IN_PROGRESS));
        assert!(st.compose.is_some());
        update(&mut st, ok(send, json!({ "send_at": now_unix() + 5 })));
        assert!(st.compose.is_none());
        assert_eq!(st.sending.as_ref().unwrap().draft_id, 7);
        // And an answer arriving with no reply screen (a cut, a race) is no
        // panic either.
        let mut st = with_message();
        st.pending.insert(999, Pending::SendDraft { draft_id: 42, after_send: None });
        update(&mut st, ok(999, json!({ "send_at": now_unix() + 5 })));
        assert!(st.sending.is_some());
    }

    #[test]
    fn a_refused_send_gives_the_keys_back() {
        let mut st = with_message();
        reply_with(&mut st, fake::draft_view(7));
        let effects = update(&mut st, Input::Key(Key::parse("alt-enter").unwrap()));
        let send = request_of(&effects, method::SEND_DRAFT);
        update(&mut st, err(send, error_code::CANNOT_SEND, "no recipient", "no_recipient"));
        assert!(!st.compose.as_ref().unwrap().sending);
        let effects = update(&mut st, Input::Key(Key::parse("esc").unwrap()));
        assert!(calls(&effects).contains(&method::CLOSE_DRAFT));
    }

    #[test]
    fn a_late_timer_of_a_mail_left_marks_nothing() {
        let mut st = booted();
        st.list.items[1].unread_count = 1;
        st.list.items.push(fake::thread(102, "Troisième", 1, 10));
        // j at 0 s: timer 1 for 101; j at 0.6 s: timer 2 for 102.
        let first = update(&mut st, Input::Key(Key::char('j')));
        let t1 = first.iter().find_map(|e| match e { Effect::Timer(n) => Some(*n), _ => None }).unwrap();
        update(&mut st, Input::Key(Key::char('j')));
        assert_eq!(st.selected().unwrap().id, 102);
        // Timer 1 fires at 1 s: 102 has been seen 0.4 s only.
        let effects = update(&mut st, Input::Timer(t1));
        assert!(!calls(&effects).contains(&method::SET_THREAD_SEEN), "{effects:?}");
        // Its own timer marks it.
        let effects = fire_timer(&mut st);
        assert!(effects.iter().any(|e| matches!(e, Effect::Call { method: m, params, .. } if *m == method::SET_THREAD_SEEN && params["thread_id"] == json!(102))));
    }

    #[test]
    fn a_refresh_keeps_a_mail_the_user_chose() {
        let mut st = booted();
        st.list.items[1].unread_count = 1;
        update(&mut st, Input::Key(Key::char('j')));
        assert!(st.read.as_ref().unwrap().by_user);
        // An event refreshes the list under the selection.
        update(&mut st, Input::Event(Event::ThreadChanged { thread_id: 100, folder_ids: vec![10] }));
        let effects = update(&mut st, Input::Tick);
        let req = request_of(&effects, method::LIST_THREADS);
        update(&mut st, ok(req, fake::page(vec![fake::thread(100, "Premier", 0, 10), fake::thread(101, "Second", 1, 10)], None)));
        assert!(st.read.as_ref().unwrap().by_user, "still the user's choice");
        let effects = fire_timer(&mut st);
        assert!(calls(&effects).contains(&method::SET_THREAD_SEEN));
    }

    #[test]
    fn in_quarantine_r_r_and_f_are_refused() {
        let mut st = with_message();
        st.scope = Some(Scope::Folder { id: 12 });
        for key in ["r", "R", "F"] {
            let effects = update(&mut st, Input::Key(Key::parse(key).unwrap()));
            assert!(calls(&effects).is_empty(), "{key}: {effects:?}");
            assert_eq!(st.status.as_deref(), Some(strings::QUARANTINE_REFUSED), "{key}");
        }
        // A new mail is not an action on the mail: allowed.
        let effects = update(&mut st, Input::Key(Key::char('c')));
        assert!(calls(&effects).contains(&method::PREPARE_DRAFT));
    }

    #[test]
    fn capitals_are_typed_as_capitals() {
        let mut st = with_message();
        reply_with(&mut st, fake::draft_view(7));
        // To the subject: tab from the body (Body → From → To → Cc → Subject).
        st.compose.as_mut().unwrap().focus(ComposeField::Subject);
        st.compose.as_mut().unwrap().subject.clear();
        st.compose.as_mut().unwrap().cursor = 0;
        type_text(&mut st, "Devis Toiture É?");
        assert_eq!(st.compose.as_ref().unwrap().subject, "Devis Toiture É?");
        // In the search line too.
        update(&mut st, Input::Key(Key::parse("esc").unwrap()));
        let mut st = booted();
        update(&mut st, typed('/'));
        type_text(&mut st, "Facture ACME");
        match &st.overlay {
            Overlay::Picker(p) => assert_eq!(p.query, "Facture ACME"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn the_cursor_edits_inside_the_subject() {
        let mut st = with_message();
        reply_with(&mut st, fake::draft_view(7));
        let c = st.compose.as_mut().unwrap();
        c.subject = "Re: devis".into();
        c.focus(ComposeField::Subject);
        update(&mut st, Input::Key(Key::parse("ctrl-a").unwrap()));
        assert_eq!(st.compose.as_ref().unwrap().cursor, 0);
        for _ in 0..4 {
            update(&mut st, Input::Key(Key::parse("right").unwrap()));
        }
        type_text(&mut st, "Le ");
        assert_eq!(st.compose.as_ref().unwrap().subject, "Re: Le devis");
        update(&mut st, Input::Key(Key::parse("backspace").unwrap()));
        assert_eq!(st.compose.as_ref().unwrap().subject, "Re: Ledevis");
    }

    #[test]
    fn esc_after_a_refused_revision_keeps_the_file() {
        let mut st = with_message();
        reply_with(&mut st, fake::draft_view(7));
        let path = st.compose.as_ref().unwrap().body_file.clone().unwrap();
        let effects = update(&mut st, Input::EditorDone { path, content: Some("my text\n".into()) });
        let req = request_of(&effects, method::UPDATE_DRAFT);
        update(&mut st, err(req, error_code::REVISION_CONFLICT, "changed", "revision_conflict"));
        let effects = update(&mut st, Input::Key(Key::parse("esc").unwrap()));
        assert!(effects.iter().all(|e| !matches!(e, Effect::DeleteFile { .. })), "the file holds the only copy: {effects:?}");
        assert_eq!(st.status.as_deref(), Some(strings::UNSAVED_FILE_KEPT));
    }

    #[test]
    fn esc_saves_a_restored_text_before_closing() {
        let mut st = with_message();
        reply_with(&mut st, fake::draft_view(7));
        st.compose.as_mut().unwrap().body = "restored text\n".into();
        let effects = update(&mut st, Input::Key(Key::parse("esc").unwrap()));
        // update_draft runs first, and close_draft chains once acknowledged.
        assert_eq!(calls(&effects), vec![method::UPDATE_DRAFT]);
        let req = request_of(&effects, method::UPDATE_DRAFT);
        let follow = update(&mut st, ok(req, json!({ "revision": 4 })));
        assert_eq!(calls(&follow), vec![method::CLOSE_DRAFT]);
    }

    #[test]
    fn ctrl_z_suspends_unless_the_keymap_binds_it() {
        let mut st = booted();
        assert_eq!(update(&mut st, Input::Key(Key::ctrl('z'))), vec![Effect::Suspend]);
        // Bound in keymap.toml: the binding wins.
        let mut view = fake::keymap_view();
        view.contexts.get_mut("mail").unwrap().push(nm_api::KeyBinding { key: "ctrl-z".into(), action: "undo.last".into() });
        st.keymap = Some(Keymap::from_view(&view));
        let effects = update(&mut st, Input::Key(Key::ctrl('z')));
        assert!(!effects.contains(&Effect::Suspend));
    }

    #[test]
    fn a_search_survives_the_events() {
        let mut st = booted();
        update(&mut st, typed('/'));
        type_text(&mut st, "devis");
        let effects = update(&mut st, Input::Key(Key::enter()));
        let req = request_of(&effects, method::SEARCH);
        let hit = |t: i64| json!({ "message_id": t * 10, "thread_id": t, "folder_id": 10, "subject": "Devis", "from_addr": "a@example.org", "date_received": 1, "highlight": "[devis]" });
        // Two hits of the same conversation: one row.
        update(&mut st, ok(req, json!({ "items": [hit(100), hit(100), hit(101)] })));
        assert_eq!(st.list.items.len(), 2);
        update(&mut st, Input::Key(Key::char('j')));
        // An event: the search runs again, the folder's list does not come back.
        update(&mut st, Input::Event(Event::ThreadChanged { thread_id: 100, folder_ids: vec![10] }));
        let effects = update(&mut st, Input::Tick);
        assert!(calls(&effects).contains(&method::SEARCH), "{effects:?}");
        assert!(!calls(&effects).contains(&method::LIST_THREADS));
        let req = request_of(&effects, method::SEARCH);
        update(&mut st, ok(req, json!({ "items": [hit(100), hit(101)] })));
        assert_eq!(st.list.query.as_deref(), Some("devis"));
        assert_eq!(st.selected().unwrap().id, 101, "the selection keeps its mail");
    }

    #[test]
    fn a_refresh_asks_every_row_loaded_and_keeps_the_place() {
        let mut st = booted();
        // 450 rows loaded: the refresh asks them all again, 200 at a time.
        st.list.items = (0..450).map(|i| fake::thread(1000 + i, "x", 0, 10)).collect();
        st.list.selected = 400;
        let selected = st.selected().unwrap().id;
        let effects = update(&mut st, Input::Key(Key::alt('r')));
        let mut req = request_of(&effects, method::LIST_THREADS);
        match &effects[0] {
            Effect::Call { params, .. } => assert_eq!(params["limit"], json!(200)),
            _ => panic!(),
        }
        let mut pages = 0;
        let mut next = 0;
        loop {
            pages += 1;
            let items: Vec<_> = (next..(next + 200).min(450)).map(|i| fake::thread(1000 + i, "x", 0, 10)).collect();
            next += 200;
            let cursor = if next < 450 { Some("more") } else { None };
            let effects = update(&mut st, ok(req, fake::page(items, cursor)));
            // The rows shown do not change until the refresh is complete.
            assert_eq!(st.list.items.len(), 450);
            match effects.iter().find_map(|e| match e { Effect::Call { request, method, .. } if *method == method::LIST_THREADS => Some(*request), _ => None }) {
                Some(r) => req = r,
                None => break,
            }
        }
        assert_eq!(pages, 3);
        assert_eq!(st.selected().unwrap().id, selected, "same mail, same place");
        assert_eq!(st.list.selected, 400);
    }

    #[test]
    fn the_list_keeps_at_most_max_rows() {
        let mut st = booted();
        st.list.items = (0..MAX_ROWS as i64).map(|i| fake::thread(10_000 + i, "x", 0, 10)).collect();
        st.list.selected = MAX_ROWS - 1;
        st.list.next_cursor = Some("more".into());
        // Near the end: the next page is asked.
        let effects = update(&mut st, Input::Key(Key::char('k')));
        let req = request_of(&effects, method::LIST_THREADS);
        update(&mut st, Input::Key(Key::char('j')));
        let page: Vec<_> = (0..69).map(|i| fake::thread(50_000 + i, "y", 0, 10)).collect();
        update(&mut st, ok(req, fake::page(page, None)));
        assert!(st.list.items.len() <= MAX_ROWS, "{}", st.list.items.len());
        assert_eq!(st.list.dropped, 69, "the head was forgotten");
        assert_eq!(st.selected().unwrap().id, 10_000 + MAX_ROWS as i64 - 1, "the selection keeps its mail");
        // Back up to the first row kept: the rows above are asked again,
        // from the head down to a few screens below.
        st.list.selected = 1;
        let effects = update(&mut st, Input::Key(Key::char('k')));
        let mut req = request_of(&effects, method::LIST_THREADS);
        let target = 69 + 3 * st.list_height() as usize;
        let mut next = 0;
        loop {
            let items: Vec<_> = (next..(next + 200).min(target)).map(|i| fake::thread(10_000 + i as i64, "x", 0, 10)).collect();
            next += 200;
            let effects = update(&mut st, ok(req, fake::page(items, Some("more"))));
            match effects.iter().find_map(|e| match e { Effect::Call { request, method, .. } if *method == method::LIST_THREADS => Some(*request), _ => None }) {
                Some(r) => req = r,
                None => break,
            }
        }
        assert_eq!(st.list.dropped, 0);
        assert_eq!(st.list.items[0].id, 10_000, "the head is back");
        assert_eq!(st.selected().unwrap().id, 10_069, "the selection keeps its mail");
    }

    #[test]
    fn the_move_menu_in_all_has_each_target_once() {
        let mut st = booted();
        st.accounts.push(fake::account(2, "pro"));
        let mut inbox1 = fake::folder(10, 1, Some(FolderRole::Inbox), "Inbox");
        inbox1.move_targets = vec![FolderRole::Archive, FolderRole::Todo];
        let mut inbox2 = fake::folder(20, 2, Some(FolderRole::Inbox), "Inbox");
        inbox2.move_targets = vec![FolderRole::Archive, FolderRole::Todo];
        let mut archive = fake::folder(11, 1, Some(FolderRole::Archive), "Archive");
        archive.move_targets = vec![FolderRole::Inbox, FolderRole::Deleted];
        st.folders = vec![inbox1, inbox2, archive];
        st.scope = Some(Scope::All { role: FolderRole::Inbox });
        update(&mut st, Input::Key(Key::char('m')));
        match &st.overlay {
            Overlay::Menu { rows, .. } => {
                let actions: Vec<&str> = rows.iter().map(|r| r.action.as_str()).collect();
                assert_eq!(actions, vec!["move.archive", "move.todo"], "the targets of Inbox, once each");
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn an_editor_quit_without_change_leaves_no_file() {
        let mut st = with_message();
        reply_with(&mut st, fake::draft_view(0));
        let c = st.compose.as_ref().unwrap();
        let (path, body) = (c.body_file.clone().unwrap(), c.body.clone());
        let effects = update(&mut st, Input::EditorDone { path: path.clone(), content: Some(body) });
        assert_eq!(effects, vec![Effect::DeleteFile { path }]);
        // Esc: nothing written, nothing left.
        update(&mut st, Input::Key(Key::parse("esc").unwrap()));
        assert_eq!(st.status.as_deref(), Some(strings::NOTHING_WRITTEN));
    }

    #[test]
    fn an_orphan_text_goes_back_only_to_its_own_proposal() {
        let mut st = with_message();
        // `reply_all-1.txt` read back: the text of a reply to message 1.
        st.orphan_bodies.insert("reply_all-1".into(), "my lost reply\n".into());
        // A new mail is another draft: it does not take the text.
        let effects = update(&mut st, Input::Key(Key::char('c')));
        let req = request_of(&effects, method::PREPARE_DRAFT);
        let mut new_mail = fake::draft_view(0);
        new_mail.body = String::new();
        update(&mut st, ok(req, fake::create_draft_json(new_mail)));
        assert_eq!(st.compose.as_ref().unwrap().body, "");
        st.compose = None;
        // The reply to message 1 does.
        reply_with(&mut st, fake::draft_view(0));
        assert_eq!(st.compose.as_ref().unwrap().body, "my lost reply\n");
    }

    #[test]
    fn an_abandoned_draft_takes_its_file_once_the_core_agrees() {
        let mut st = with_message();
        reply_with(&mut st, fake::draft_view(7));
        let file = st.compose.as_ref().unwrap().body_file.clone().unwrap();
        let effects = update(&mut st, Input::Key(Key::parse("alt-esc").unwrap()));
        assert!(effects.iter().all(|e| !matches!(e, Effect::DeleteFile { .. })), "not before the answer");
        let req = request_of(&effects, method::DISCARD_DRAFT);
        let effects = update(&mut st, ok(req, fake::draft_json(fake::draft_view(7))));
        assert_eq!(effects, vec![Effect::DeleteFile { path: file }]);
    }

    #[test]
    fn the_after_field_chooses_the_filing_without_sending() {
        let mut st = with_message();
        reply_with(&mut st, fake::draft_view(7));
        st.compose.as_mut().unwrap().focus(ComposeField::After);
        update(&mut st, Input::Key(Key::enter()));
        assert!(matches!(&st.overlay, Overlay::Menu { name, .. } if name == AFTER_CHOOSE_MENU));
        let effects = update(&mut st, Input::Key(Key::char('w')));
        assert!(calls(&effects).is_empty(), "no send: {effects:?}");
        assert_eq!(st.compose.as_ref().unwrap().after_send, Some(AfterSend::Waiting));
        // The send then takes it.
        let effects = update(&mut st, Input::Key(Key::parse("alt-enter").unwrap()));
        let send = effects.iter().find_map(|e| match e { Effect::Call { method: m, params, .. } if *m == method::SEND_DRAFT => Some(params.clone()), _ => None }).unwrap();
        assert_eq!(send["after_send"], json!("waiting"));
    }

    #[test]
    fn a_late_suggestion_for_an_older_prefix_is_dropped() {
        let mut st = with_message();
        reply_with(&mut st, fake::draft_view(7));
        st.compose.as_mut().unwrap().focus(ComposeField::Cc);
        let first = update(&mut st, typed('b'));
        let r1 = request_of(&first, method::SUGGEST_RECIPIENTS);
        let second = update(&mut st, typed('o'));
        let r2 = request_of(&second, method::SUGGEST_RECIPIENTS);
        let suggestion = |a: &str| json!({ "items": [{ "addr": a, "name": null }] });
        update(&mut st, ok(r2, suggestion("bob@example.org")));
        update(&mut st, ok(r1, suggestion("barbara@example.org")));
        assert_eq!(st.compose.as_ref().unwrap().suggestions[0].addr, "bob@example.org");
    }

    #[test]
    fn a_paste_in_a_recipient_line_makes_addresses_at_once() {
        let mut st = with_message();
        reply_with(&mut st, fake::draft_view(7));
        st.compose.as_mut().unwrap().focus(ComposeField::Cc);
        let effects = update(&mut st, Input::Paste("bob@example.org,\ncarol@example.com".into()));
        // One parse, no suggestion per character.
        assert_eq!(calls(&effects), vec![method::PARSE_ADDRESSES]);
        match &effects[0] {
            Effect::Call { params, .. } => assert_eq!(params["text"], json!("bob@example.org, carol@example.com")),
            _ => unreachable!(),
        }
    }

    #[test]
    fn q_quits_during_a_cut() {
        let mut st = booted();
        update(&mut st, Input::Lost);
        assert_eq!(update(&mut st, Input::Key(Key::char('q'))), vec![Effect::Quit]);
    }

    #[test]
    fn another_folder_drops_the_marks() {
        let mut st = booted();
        update(&mut st, Input::Key(Key::parse("J").unwrap()));
        assert_eq!(st.marks.len(), 1);
        update(&mut st, Input::Key(Key::char(';')));
        update(&mut st, Input::Key(Key::char('a'))); // Archive
        assert!(st.marks.is_empty());
        assert_eq!(st.status.as_deref(), Some(strings::MARKS_CLEARED));
    }

    #[test]
    fn a_reply_being_sent_is_not_reopened_and_z_cancels_it() {
        let mut st = with_message();
        let mut leaving = fake::draft_view(7);
        leaving.state = "sending".into();
        leaving.send_at = Some(now_unix() + 4);
        reply_with(&mut st, leaving);
        assert!(st.compose.is_none());
        assert_eq!(st.status.as_deref(), Some(strings::REPLY_BEING_SENT));
        let effects = update(&mut st, Input::Key(Key::char('z')));
        let req = request_of(&effects, method::CANCEL_SEND);
        update(&mut st, ok(req, fake::draft_json(fake::draft_view(7))));
        assert_eq!(st.compose.as_ref().unwrap().draft.id, 7, "the reply is open again");
    }

    #[test]
    fn a_reconnection_with_a_replay_does_not_reload_everything() {
        let mut st = booted();
        update(&mut st, Input::Lost);
        let effects = update(&mut st, Input::Connected { core: std::sync::Arc::new(crate::fake::FakeCore::new()), position: SubscribeResult { epoch: "e".into(), seq: 9, replayed: true } });
        let methods = calls(&effects);
        assert!(!methods.contains(&method::LIST_ACCOUNTS), "{methods:?}");
        assert!(methods.contains(&method::LIST_THREADS));
        // Without a replay (the core restarted): everything.
        update(&mut st, Input::Lost);
        let effects = update(&mut st, Input::Connected { core: std::sync::Arc::new(crate::fake::FakeCore::new()), position: SubscribeResult { epoch: "f".into(), seq: 0, replayed: false } });
        assert!(calls(&effects).contains(&method::LIST_ACCOUNTS));
    }

    #[test]
    fn t_shows_the_hidden_quotes_and_s_skips_them() {
        let mut st = booted();
        {
            let r = st.reader.as_mut().unwrap();
            let mut view = fake::thread_view(100, "Premier");
            let quote = (0..30).map(|i| format!("quoted {i}")).collect::<Vec<_>>().join("\n");
            view.messages = vec![fake::message(1, "Alice", Some("a"), vec![
                fake::segment("text", "before", 0, false),
                fake::segment("quote", &quote, 1, true),
                fake::segment("text", "after the quote", 0, false),
            ], true)];
            r.thread = Some(view);
        }
        let text = |st: &State| crate::view::reader_lines(st).iter().map(|l| l.spans.iter().map(|s| s.content.to_string()).collect::<String>()).collect::<Vec<_>>().join("\n");
        assert!(text(&st).contains("quoted text (30 lines)"));
        assert!(!text(&st).contains("quoted 12"));
        update(&mut st, Input::Key(Key::parse("T").unwrap()));
        assert!(text(&st).contains("quoted 12"), "T shows the quote");
        // S: to the text after the quote.
        update(&mut st, Input::Key(Key::parse("S").unwrap()));
        let (width, _) = crate::view::reader_size(&st);
        let layout = crate::view::reader_layout(&st, width);
        let (_, height) = crate::view::reader_size(&st);
        let top = st.reader.as_ref().unwrap().scroll as usize;
        assert!(top > 0, "S scrolled");
        let shown: Vec<String> = layout.lines[top..(top + height as usize).min(layout.lines.len())]
            .iter()
            .map(|l| l.spans.iter().map(|s| s.content.to_string()).collect())
            .collect();
        assert!(shown.iter().any(|r| r == "after the quote"), "{shown:?}");
    }

    #[test]
    fn the_status_bar_follows_the_synchronization_like_the_app() {
        let mut st = booted();
        update(&mut st, Input::Event(Event::SyncProgress { account_id: 1, folder_id: Some(10), stage: "headers".into(), done: 12_300, total: 44_829 }));
        assert_eq!(crate::view::sync_line(&st).as_deref(), Some("Importing Inbox: 12,300 of 44,829"));
        update(&mut st, Input::Event(Event::SyncProgress { account_id: 1, folder_id: Some(10), stage: "headers".into(), done: 44_829, total: 44_829 }));
        assert_eq!(crate::view::sync_line(&st), None, "its end removes it");
        update(&mut st, Input::Event(Event::SyncProgress { account_id: 1, folder_id: None, stage: "bodies".into(), done: 100, total: 41_529 }));
        assert_eq!(crate::view::sync_line(&st).as_deref(), Some("Downloading mails: 41,429 left"));
        // 30 s without news: gone.
        for _ in 0..SYNC_STALE_TICKS {
            update(&mut st, Input::Tick);
        }
        assert_eq!(crate::view::sync_line(&st), None);
    }
}

#[cfg(test)]
mod tests_hardening {
    use super::tests::*;
    use super::*;
    use crate::compose::ComposeField;
    use crate::fake;

    fn calls(effects: &[Effect]) -> Vec<&'static str> {
        effects
            .iter()
            .filter_map(|e| match e {
                Effect::Call { method, .. } => Some(*method),
                _ => None,
            })
            .collect()
    }

    fn request_of(effects: &[Effect], m: &str) -> u64 {
        effects
            .iter()
            .find_map(|e| match e {
                Effect::Call { request, method, .. } if *method == m => Some(*request),
                _ => None,
            })
            .unwrap_or_else(|| panic!("no call {m} in {effects:?}"))
    }

    fn with_message() -> State {
        let mut st = booted();
        let mut tv = fake::thread_view(100, "Premier");
        tv.messages.push(fake::message(1, "Alice", Some("hello"), vec![], true));
        st.reader = Some(ReaderState {
            thread_id: 100,
            thread: Some(tv),
            request: None,
            full: false,
            scroll: 0,
            cursor: 0,
            unfolded: Default::default(),
            all_unfolded: false,
        });
        st
    }

    #[test]
    fn u_toggles_unread_and_read_and_uses_marked_polarity() {
        let mut st = booted();
        // Selected thread 100 is unread (unread_count = 1): `u` must mark it read (`seen = true`).
        assert_eq!(st.selected().unwrap().unread_count, 1);
        let effects = update(&mut st, Input::Key(Key::char('u')));
        let req = request_of(&effects, method::SET_THREAD_SEEN);
        match &effects[0] {
            Effect::Call { params, .. } => assert_eq!(params["seen"], json!(true)),
            _ => panic!(),
        }
        update(&mut st, ok(req, json!({})));
        assert_eq!(st.selected().unwrap().unread_count, 0);

        // Now thread 100 is read: `u` must mark it unread (`seen = false`).
        let effects = update(&mut st, Input::Key(Key::char('u')));
        match &effects[0] {
            Effect::Call { params, .. } => assert_eq!(params["seen"], json!(false)),
            _ => panic!(),
        }
        let req = request_of(&effects, method::SET_THREAD_SEEN);
        update(&mut st, ok(req, json!({})));
        assert!(st.selected().unwrap().unread_count > 0);

        // Bulk polarity: mark unread 100 (`J` moves cursor to read 101).
        // `u` must read polarity from marked 100 (unread -> seen = true), not cursor 101 (read)!
        update(&mut st, Input::Key(Key::parse("J").unwrap()));
        assert_eq!(st.selected().unwrap().id, 101);
        assert_eq!(st.selected().unwrap().unread_count, 0);
        let effects = update(&mut st, Input::Key(Key::char('u')));
        match &effects[0] {
            Effect::Call { params, .. } => {
                assert_eq!(params["thread_id"], json!(100));
                assert_eq!(params["seen"], json!(true));
            }
            _ => panic!(),
        }
    }

    #[test]
    fn create_draft_on_send_and_esc_preserves_edited_headers() {
        let mut st = with_message();
        // New mail proposal (`id == 0`, `to == []`).
        let effects = update(&mut st, Input::Key(Key::char('c')));
        let req = request_of(&effects, method::PREPARE_DRAFT);
        let mut prop = fake::draft_view(0);
        prop.to.clear();
        prop.subject.clear();
        update(&mut st, ok(req, fake::create_draft_json(prop)));

        // Add recipient and subject without editing body (still `id == 0`).
        let c = st.compose.as_mut().unwrap();
        c.to.push(nm_api::AddressView { addr: "carol@example.org".into(), name: None });
        c.subject = "Quarterly report".into();

        // Send: CREATE_DRAFT -> UPDATE_DRAFT (with to + subject!) -> SEND_DRAFT.
        let effects = update(&mut st, Input::Key(Key::parse("alt-enter").unwrap()));
        assert_eq!(calls(&effects), vec![method::CREATE_DRAFT]);
        let create_req = request_of(&effects, method::CREATE_DRAFT);
        let mut created = fake::draft_view(55);
        created.to.clear();
        created.subject.clear();
        let after_create = update(&mut st, ok(create_req, fake::create_draft_json(created)));
        assert_eq!(calls(&after_create), vec![method::UPDATE_DRAFT]);
        let upd_req = request_of(&after_create, method::UPDATE_DRAFT);
        match &after_create[0] {
            Effect::Call { params, .. } => {
                assert_eq!(params["subject"], json!("Quarterly report"));
                assert_eq!(params["to"][0]["addr"], json!("carol@example.org"));
            }
            _ => panic!(),
        }
        let after_upd = update(&mut st, ok(upd_req, json!({ "revision": 4 })));
        assert_eq!(calls(&after_upd), vec![method::SEND_DRAFT]);
    }

    #[test]
    fn invalid_address_does_not_loop_on_esc_or_send_past_error() {
        let mut st = with_message();
        let effects = update(&mut st, Input::Key(Key::char('r')));
        let req = request_of(&effects, method::PREPARE_DRAFT);
        update(&mut st, ok(req, fake::create_draft_json(fake::draft_view(12))));

        let c = st.compose.as_mut().unwrap();
        c.focus(ComposeField::To);
        c.to_text = "not-an-email".into();

        // Esc parses pending text; invalid answer must NOT re-call PARSE_ADDRESSES!
        let effects = update(&mut st, Input::Key(Key::esc()));
        assert_eq!(calls(&effects), vec![method::PARSE_ADDRESSES]);
        let req = request_of(&effects, method::PARSE_ADDRESSES);
        let follow = update(&mut st, ok(req, json!({ "addresses": [], "invalid": ["not-an-email"] })));
        assert!(!calls(&follow).contains(&method::PARSE_ADDRESSES), "infinite loop: {follow:?}");
        assert!(st.compose.is_some());
        assert!(st.status.as_deref().unwrap_or("").contains("not-an-email"));

        // Send with invalid address must NOT send the mail despite existing valid recipients.
        let effects = update(&mut st, Input::Key(Key::parse("alt-enter").unwrap()));
        let req = request_of(&effects, method::PARSE_ADDRESSES);
        let follow = update(&mut st, ok(req, json!({ "addresses": [], "invalid": ["not-an-email"] })));
        assert!(!calls(&follow).contains(&method::SEND_DRAFT), "must not send with invalid address: {follow:?}");
        assert!(!st.compose.as_ref().unwrap().sending);
    }

    #[test]
    fn rpc_errors_on_list_search_and_thread_do_not_wedge_state() {
        let mut st = booted();
        // Refresh list fails -> refill and request must be cleared so ticks and pagination still work.
        let effects = update(&mut st, Input::Key(Key::alt('r')));
        let req = request_of(&effects, method::LIST_THREADS);
        assert!(st.list.refill.is_some());
        update(&mut st, err(req, -1, "timeout", "timeout"));
        assert!(st.list.request.is_none());
        assert!(st.list.refill.is_none());

        // Subsequent live event tick must proceed normally.
        st.dirty.list = true;
        let effects = update(&mut st, Input::Tick);
        assert_eq!(calls(&effects), vec![method::LIST_THREADS]);
    }

    #[test]
    fn tab_commits_pending_address_and_send_checks_all_lines() {
        let mut st = with_message();
        let effects = update(&mut st, Input::Key(Key::char('r')));
        let req = request_of(&effects, method::PREPARE_DRAFT);
        update(&mut st, ok(req, fake::create_draft_json(fake::draft_view(14))));

        let c = st.compose.as_mut().unwrap();
        c.focus(ComposeField::To);
        c.to_text = "carol@example.org".into();
        // Tab out of To commits the pending address line.
        let effects = update(&mut st, Input::Key(Key::parse("tab").unwrap()));
        assert_eq!(calls(&effects), vec![method::PARSE_ADDRESSES]);

        // Even if pending text sits in Cc while focus is on Body, alt-enter finds and parses it.
        st.compose.as_mut().unwrap().cc_text = "dave@example.org".into();
        st.compose.as_mut().unwrap().focus(ComposeField::Body);
        let effects = update(&mut st, Input::Key(Key::parse("alt-enter").unwrap()));
        assert_eq!(calls(&effects), vec![method::PARSE_ADDRESSES]);
    }

    #[test]
    fn search_drops_in_flight_folder_list_and_does_not_inherit_quarantine() {
        let mut st = booted();
        // Switch into Quarantine (folder 12), start a folder refresh, then start `/` search.
        st.scope = Some(Scope::Folder { id: 12 });
        let folder_eff = st.load_list(ListLoad::Refresh).unwrap();
        let folder_req = match folder_eff { Effect::Call { request, .. } => request, _ => panic!() };

        update(&mut st, Input::Key(Key::char('/')));
        if let Overlay::Picker(p) = &mut st.overlay {
            p.query = "invoice".into();
        }
        let search_eff = update(&mut st, Input::Key(Key::enter()));
        let search_req = request_of(&search_eff, method::SEARCH);

        // Stale folder answer must be ignored!
        update(&mut st, ok(folder_req, fake::page(vec![fake::thread(999, "Quarantine item", 1, 12)], None)));
        assert!(st.list.items.iter().all(|t| t.id != 999));

        // Search returns an Inbox mail (folder 10): `d` must archive it, NOT delete it!
        update(
            &mut st,
            ok(
                search_req,
                json!({
                    "items": [{
                        "message_id": 1, "thread_id": 500, "folder_id": 10,
                        "subject": "Invoice", "from_name": "Alice", "from_addr": "alice@example.org",
                        "date_received": 1795678245, "highlight": "invoice"
                    }],
                    "total": 1
                }),
            ),
        );
        let effects = update(&mut st, Input::Key(Key::char('d')));
        match &effects[0] {
            Effect::Call { method: m, params, .. } => {
                assert_eq!(*m, method::MOVE_THREAD);
                assert_eq!(params["target"], json!("archive"));
            }
            _ => panic!("expected archive move, got {effects:?}"),
        }
    }

    #[test]
    fn one_column_open_unfold_esc_and_unfolded_reset() {
        let mut st = with_message();
        st.layout.columns = Columns::One;
        st.reader = None;
        // Mark 100 first, then Enter opens full screen even when reader was None.
        st.marks.insert(100);
        let effects = update(&mut st, Input::Key(Key::enter()));
        assert!(st.reader.as_ref().unwrap().full);
        assert!(calls(&effects).contains(&method::GET_THREAD));

        // Esc leaves full screen WITHOUT clearing marks.
        update(&mut st, Input::Key(Key::esc()));
        assert!(!st.reader.as_ref().unwrap().full);
        assert!(st.marks.contains(&100));

        // Moving to another thread resets `all_unfolded` and `unfolded`.
        st.reader.as_mut().unwrap().all_unfolded = true;
        st.reader.as_mut().unwrap().unfolded.insert(1);
        update(&mut st, Input::Key(Key::char('j')));
        let r = st.reader.as_ref().unwrap();
        assert!(!r.all_unfolded);
        assert!(r.unfolded.is_empty());
    }

    #[test]
    fn manual_u_disarms_read_timer_and_undo_shows_detail() {
        let mut st = booted();
        st.list.items[1].unread_count = 1;
        // j arms timer for 101.
        let eff = update(&mut st, Input::Key(Key::char('j')));
        let timer = eff.iter().find_map(|e| match e { Effect::Timer(n) => Some(*n), _ => None }).unwrap();
        // User manually toggles `u` on 101 -> timer must be disarmed.
        update(&mut st, Input::Key(Key::char('u')));
        assert!(st.read.is_none());
        let late = update(&mut st, Input::Timer(timer));
        assert!(late.is_empty());

        // Undo displays what was undone and caps history at MAX_UNDO.
        for i in 0..(MAX_UNDO + 10) {
            st.push_undo(UndoEntry::Move { token: format!("t{i}"), desc: format!("Move #{i}") });
        }
        assert_eq!(st.undo_tokens.len(), MAX_UNDO);
        let effects = update(&mut st, Input::Key(Key::char('z')));
        let req = request_of(&effects, method::UNDO);
        update(&mut st, ok(req, json!({})));
        assert!(st.status.as_deref().unwrap_or("").contains("Move #"), "{:?}", st.status);
    }
}
