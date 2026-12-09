//! `FakeCore` (`specifications/tui.md`, section 5.3): the second
//! implementation of the [`Core`](crate::core::Core) trait, for the tests. It
//! records every call and answers from a queue, so a test plays the real
//! order: keys, then the answers, then the state and the effects are checked.

use std::collections::VecDeque;
use std::sync::Mutex;

use nm_api::{Event, Position, RpcError};
use serde_json::{Value, json};
use tokio::sync::mpsc;

use crate::core::Core;
use crate::state::Input;

/// A canned answer: the method it answers, and its result.
pub type Answer = (String, Result<Value, RpcError>);

pub struct FakeCore {
    /// Every call received: `(request, method, params)`.
    pub calls: Mutex<Vec<(u64, &'static str, Value)>>,
    /// The answers to give, in order; the first whose method matches.
    pub answers: Mutex<VecDeque<Answer>>,
    pub events: Mutex<Option<mpsc::Receiver<Event>>>,
    pub position: Mutex<Option<Position>>,
    pub dead: Mutex<bool>,
}

impl FakeCore {
    pub fn new() -> FakeCore {
        FakeCore { calls: Mutex::new(Vec::new()), answers: Mutex::new(VecDeque::new()), events: Mutex::new(None), position: Mutex::new(None), dead: Mutex::new(false) }
    }

    /// Queues an answer for `method`.
    pub fn answer(&self, method: &str, result: Value) {
        self.answers.lock().unwrap().push_back((method.to_string(), Ok(result)));
    }

    pub fn answer_err(&self, method: &str, code: i64, message: &str) {
        self.answers.lock().unwrap().push_back((
            method.to_string(),
            Err(RpcError { code, message: message.to_string(), data: Some(json!({"reason": "test"})) }),
        ));
    }

    /// Gives the core a stream of events.
    pub fn set_events(&self, rx: mpsc::Receiver<Event>) {
        *self.events.lock().unwrap() = Some(rx);
    }

    /// The calls made so far.
    pub fn calls(&self) -> Vec<(u64, &'static str, Value)> {
        self.calls.lock().unwrap().clone()
    }
}

impl Default for FakeCore {
    fn default() -> Self {
        Self::new()
    }
}

impl Core for FakeCore {
    fn call(&self, request: u64, method: &'static str, params: Value, respond: mpsc::Sender<Input>) {
        self.calls.lock().unwrap().push((request, method, params.clone()));
        let mut answers = self.answers.lock().unwrap();
        let result = match answers.iter().position(|(m, _)| m == method) {
            Some(idx) => answers.remove(idx).unwrap().1,
            None => Ok(Value::Null),
        };
        drop(answers);
        // The tests' runtime delivers the answer at once; the real loop never
        // answers synchronously, and neither does the TUI's logic rely on it.
        let _ = respond.try_send(Input::Response { request, result });
    }

    fn take_events(&mut self) -> Option<mpsc::Receiver<Event>> {
        self.events.lock().unwrap().take()
    }

    fn last_position(&self) -> Option<Position> {
        self.position.lock().unwrap().clone()
    }

    fn is_dead(&self) -> bool {
        *self.dead.lock().unwrap()
    }
}

// ---------------------------------------------------------------------------
// Builders of the canned answers the tests play
// ---------------------------------------------------------------------------

use nm_api::{AccountView, FolderView, Page, ThreadSummary, ThreadView};

pub fn account(id: i64, key: &str) -> AccountView {
    AccountView {
        id,
        key: key.into(),
        kind: "imap".into(),
        email: Some(format!("{key}@example.com")),
        display_name: None,
        enabled: true,
        error: None,
        why: None,
        position: id,
        read_only: false,
        auth: Some("password".into()),
        in_config: true,
        correspondents_accepted: true,
    }
}

pub fn folder(id: i64, account_id: i64, role: Option<nm_api::FolderRole>, name: &str) -> FolderView {
    FolderView {
        id,
        role,
        name: name.into(),
        letter: None,
        category: None,
        total_count: 10,
        unread_count: 2,
        move_targets: vec![],
        account_id,
        account_name: match account_id {
            1 => "perso".into(),
            2 => "pro".into(),
            other => format!("account-{other}"),
        },
        account_kind: "imap".into(),
        first_sync_pending: false,
    }
}

pub fn thread(id: i64, subject: &str, unread: i64, folder_id: i64) -> ThreadSummary {
    ThreadSummary {
        id,
        subject: subject.into(),
        custom_subject: None,
        participants: vec!["Alice".into()],
        correspondent: Some("Alice".into()),
        correspondent_kind: None,
        last_is_mine: false,
        snippet: Some("Bonjour,".into()),
        date_last_received: 1_795_678_245,
        message_count: 2,
        unread_count: unread,
        is_flagged: false,
        has_attachments: false,
        returned_from: None,
        reply_target: None,
        folder_id,
        date_last_modified: 1_795_678_245,
        tags: vec![],
    }
}

pub fn page(items: Vec<ThreadSummary>, next: Option<&str>) -> Value {
    serde_json::to_value(Page { items, next_cursor: next.map(str::to_string), as_of: pos() }).unwrap()
}

pub fn accounts_json(items: Vec<AccountView>) -> Value {
    serde_json::to_value(nm_api::Items { items, as_of: pos() }).unwrap()
}

pub fn folders_json(items: Vec<FolderView>) -> Value {
    serde_json::to_value(nm_api::FolderList { items, as_of: pos() }).unwrap()
}

pub fn thread_view(id: i64, subject: &str) -> ThreadView {
    ThreadView {
        id,
        subject: subject.into(),
        custom_subject: None,
        messages: vec![],
        tags: vec![],
        correspondent: Some("Alice".into()),
        correspondent_groups: vec![],
        related: vec![],
        as_of: pos(),
    }
}

pub fn thread_json(view: ThreadView) -> Value {
    serde_json::to_value(view).unwrap()
}

pub fn pos() -> Position {
    Position { epoch: "e1".into(), seq: 1 }
}

/// A draft as the core gives it (a proposal has `id` 0).
pub fn draft_view(id: i64) -> nm_api::DraftView {
    nm_api::DraftView {
        id,
        account_id: 1,
        send_account_id: 1,
        from: nm_api::AddressView { addr: "me@example.com".into(), name: Some("Me".into()) },
        to: vec![nm_api::AddressView { addr: "alice@example.org".into(), name: Some("Alice".into()) }],
        cc: vec![],
        bcc: vec![],
        subject: "Re: Premier".into(),
        body: "> On … wrote:\n> hello\n".into(),
        body_format: "text".into(),
        attachments: vec![],
        revision: if id == 0 { 0 } else { 3 },
        state: "editing".into(),
        kind: "reply".into(),
        reply_to: Some(1),
        forward_of: None,
        thread_id: Some(100),
        after_send_target: Some(nm_api::FolderRole::Archive),
        after_send: None,
        send_at: None,
    }
}

/// `prepare_draft` / `create_draft` answer.
pub fn create_draft_json(draft: nm_api::DraftView) -> Value {
    serde_json::to_value(nm_api::CreateDraftResult { draft, reused: false, warning: None }).unwrap()
}

/// A bare `DraftView` as JSON (the answer of `cancel_send`, `open_draft`).
pub fn draft_json(draft: nm_api::DraftView) -> Value {
    serde_json::to_value(draft).unwrap()
}

/// An attachment of a fake message.
pub fn attachment(id: i64, filename: &str, size: i64) -> nm_api::AttachmentView {
    nm_api::AttachmentView {
        id,
        filename: Some(filename.into()),
        mime_type: "application/pdf".into(),
        size,
        kind: nm_api::AttachmentKind::default(),
        readable: true,
        small: false,
    }
}

use nm_api::{AddressView, MessageView, SegmentView};

pub fn segment(kind: &str, text: &str, depth: u8, hidden: bool) -> SegmentView {
    SegmentView { kind: kind.into(), text: text.into(), depth, hidden, in_thread: true }
}

pub fn message(id: i64, from: &str, body: Option<&str>, segments: Vec<SegmentView>, expanded: bool) -> MessageView {
    MessageView {
        id,
        folder_id: 10,
        folder_role: Some(nm_api::FolderRole::Inbox),
        subject: "Premier".into(),
        from_name: Some(from.into()),
        from_addr: Some(if from.eq_ignore_ascii_case("moi") || from.eq_ignore_ascii_case("me") {
            "me@example.com".into()
        } else {
            format!("{}@example.org", from.to_lowercase())
        }),
        to: vec![AddressView { addr: "me@example.com".into(), name: None }],
        cc: vec![],
        reply_to: vec![],
        date_sent: Some(1_795_678_245),
        date_received: 1_795_678_245,
        body_text: body.map(str::to_string),
        is_seen: false,
        is_flagged: false,
        is_answered: false,
        has_attachments: false,
        auth_result: "pass".into(),
        body_html: None,
        has_remote_content: false,
        from_body_format: None,
        from_kind: None,
        segments,
        only_quotes: false,
        no_text: false,
        expanded,
        show_recipients: true,
        attachments: vec![],
        unsubscribe: None,
        tracking_pixels: 0,
        links: vec![],
        verification_code: None,
        link: String::new(),
    }
}

use nm_api::{KeyBinding, KeymapMenu, KeymapView};

fn bindings(list: &[(&str, &str)]) -> Vec<KeyBinding> {
    list.iter().map(|(k, a)| KeyBinding { key: k.to_string(), action: a.to_string() }).collect()
}

/// A keymap close to the defaults, for the tests of the routing.
pub fn keymap_view() -> KeymapView {
    KeymapView {
        path: "/tmp/keymap.toml".into(),
        exists: true,
        contexts: [
            ("everywhere", bindings(&[("ctrl-cmd-f", "window.full_screen"), ("cmd-r", "app.reload")])),
            ("normal", bindings(&[(";", "menu.goto"), ("?", "help.show"), ("z", "undo.last"), ("q", "app.quit")])),
            (
                "mail",
                bindings(&[
                    ("j", "list.down"), ("down", "list.down"),
                    ("k", "list.up"), ("up", "list.up"),
                    ("ctrl-d", "list.half_page_down"), ("ctrl-u", "list.half_page_up"),
                    ("ctrl-j", "message.next"), ("ctrl-k", "message.previous"),
                    ("enter", "mail.open"), ("space", "reader.open_or_page_down"),
                    ("ctrl-f", "reader.page_down"), ("ctrl-b", "reader.page_up"),
                    ("T", "reader.toggle_all"),
                    ("h", "view.toggle_html"),
                    ("m", "menu.move"), ("d", "mail.archive"), ("u", "mail.toggle_seen"),
                    ("U", "mail.mark_seen"), ("I", "mail.toggle_flag"),
                    ("J", "list.mark_down"), ("K", "list.mark_up"), ("cmd-a", "list.mark_all"),
                    ("r", "compose.reply_all"), ("R", "compose.reply_sender"), ("F", "compose.forward"), ("c", "compose.new"),
                    ("S", "reader.skip_quoted"),
                    ("/", "picker.search"), ("f", "picker.attributes"), ("@", "picker.accounts"),
                    ("l", "picker.links"), ("ctrl-c", "sender.card"), ("ctrl-y", "sender.copy"), ("t", "picker.tag"),
                    ("v", "menu.view"),
                ]),
            ),
            (
                "quarantine",
                bindings(&[
                    ("i", "move.inbox"), ("n", "move.newsletter"), ("p", "move.paperwork"),
                    ("x", "move.junk"), ("b", "move.banned"), ("d", "move.deleted"),
                ]),
            ),
            ("menu_navigation", bindings(&[("down", "menu.next"), ("up", "menu.previous"), ("enter", "menu.choose"), ("cmd-enter", "menu.choose_alt")])),
            ("picker", bindings(&[("down", "picker.next"), ("up", "picker.previous"), ("enter", "picker.choose"), ("cmd-enter", "picker.choose_alt")])),
            ("line_edit", bindings(&[("ctrl-a", "line.start"), ("cmd-left", "line.start"), ("home", "line.start"), ("alt-left", "line.word_left")])),
            ("choice", bindings(&[("down", "choice.next"), ("up", "choice.previous"), ("enter", "choice.choose")])),
            ("compose", bindings(&[("cmd-enter", "compose.send"), ("cmd-shift-enter", "compose.file_and_send"), ("cmd-alt-r", "compose.filing"), ("cmd-esc", "compose.abandon"), ("cmd-alt-f", "compose.from"), ("tab", "compose.next_field"), ("shift-tab", "compose.previous_field")])),
        ]
        .into_iter()
        .map(|(c, b)| (c.to_string(), b))
        .collect(),
        menus: vec![
            KeymapMenu { name: "goto".into(), builtin: true, entries: bindings(&[
                ("i", "goto.inbox"), ("t", "goto.todo"), ("w", "goto.waiting"), ("o", "goto.work"),
                ("a", "goto.archive"), ("s", "goto.sent"), ("r", "goto.drafts"), ("m", "goto.all_mail"),
                ("q", "goto.quarantine"), ("d", "goto.deleted"), ("x", "goto.junk"), ("b", "goto.banned"),
                ("e", "goto.everything"),
            ]) },
            KeymapMenu { name: "view".into(), builtin: true, entries: bindings(&[
                ("h", "view.toggle_html"), ("1", "view.one_column"), ("2", "view.two_columns"), ("3", "view.three_columns"),
                ("l", "view.toggle_list_layout"), ("s", "view.cycle_status_bar"), ("c", "view.sort_received"), ("m", "view.sort_modified"),
            ]) },
            KeymapMenu { name: "move".into(), builtin: true, entries: bindings(&[
                ("i", "move.inbox"), ("t", "move.todo"), ("w", "move.waiting"), ("a", "move.archive"),
                ("n", "move.newsletter"), ("p", "move.paperwork"), ("q", "move.quarantine"),
                ("d", "move.deleted"), ("x", "move.junk"), ("b", "move.banned"),
            ]) },
        ],
        error: None,
        warnings: vec![],
    }
}

pub fn keymap_json() -> Value {
    serde_json::to_value(keymap_view()).unwrap()
}
