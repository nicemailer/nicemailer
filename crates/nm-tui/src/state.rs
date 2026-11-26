//! The state of the TUI and its pure update (`specifications/tui.md`,
//! section 5.3): an Elm-like architecture, so that all the logic is testable
//! without a terminal or a core.
//!
//! - [`State`] is everything that is displayed.
//! - [`Input`] is one thing that happened: a key, a resize, an event of the
//!   core, the answer to a call, a tick of the clock.
//! - [`update`] is a **pure function**: no I/O, no clock, no randomness. It
//!   returns the [`Effect`]s to run (a call to the core, quitting), and the
//!   loop runs them in tasks; their results come back as `Input`s. A test
//!   plays the real order: keys, then the answers of a `FakeCore`.

use std::collections::HashMap;

use nm_api::{
    AccountView, Event, FolderList, FolderRole, FolderView, Items, ListThreadsParams, Page, RpcError, SubscribeResult, ThreadFilter,
    ThreadSort, ThreadSummary, ThreadView, method,
};
use serde_json::{Value, json};

use crate::keys::{Key, KeyCode, mods};
use crate::strings;

/// What the screen shows at the top level.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    /// Before the first `hello` answer: a message and `q` to quit.
    Connecting,
    App,
}

/// The connection to the core (section 10): a loss is not an exit, the TUI
/// says it and reconnects.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Connection {
    Connecting,
    Connected,
    Lost,
}

/// The columns of the geek skeleton (`docs/geek-ui.md`, "Layout"; section 7.1
/// of the spec). `Three` (the folder column) comes in phase 2.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Columns {
    /// `v1`: the list alone; Enter reads the mail in the whole window.
    One,
    /// `v2`: the list on the left, the reader on the right (the default).
    Two,
}

/// One or three lines per mail in the list (`v l`, phase 2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListRows {
    One,
}

/// Where the status bar is (`v s`, phase 2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusBar {
    Bottom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Layout {
    pub columns: Columns,
    pub list_rows: ListRows,
    pub status_bar: StatusBar,
}

impl Default for Layout {
    fn default() -> Self {
        Layout { columns: Columns::Two, list_rows: ListRows::One, status_bar: StatusBar::Bottom }
    }
}

/// The folder the list shows. Phase 1: one folder (the Inbox of the first
/// account); phase 2 adds the unified view "all", the accounts and the
/// virtual folders (Everything, All Mail, Work).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListScope {
    pub folder_id: i64,
}

/// The paginated list (section 7.2). The rows received are kept while the
/// folder does not change; the next page is asked when the selection comes
/// within a screen of the end.
#[derive(Debug, Clone, Default)]
pub struct ListState {
    pub items: Vec<ThreadSummary>,
    pub next_cursor: Option<String>,
    /// Index in `items` of the selected row.
    pub selected: usize,
    /// A page request in flight, if any.
    pub request: Option<u64>,
}

/// The conversation shown in the reader (section 7.3).
#[derive(Debug, Clone)]
pub struct ReaderState {
    pub thread_id: i64,
    /// `None` while `get_thread` has not answered.
    pub thread: Option<ThreadView>,
    pub request: Option<u64>,
    /// `v1`: the mail opened in the whole window by Enter.
    pub full: bool,
    /// First visible line of the reader.
    pub scroll: u16,
    /// The message under the reader's cursor (`ctrl-j` / `ctrl-k`).
    pub cursor: usize,
    /// Messages unfolded by hand, on top of the core's `expanded`.
    pub unfolded: std::collections::BTreeSet<i64>,
}

/// What a request in flight was for, so that a stale answer (the list of a
/// folder already left, the conversation of a mail already left) is ignored
/// (section 5.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pending {
    Accounts,
    Folders,
    /// `generation` is the list's: a response of an older generation is
    /// dropped. `first_page` says whether the answer replaces the rows
    /// (reload) or appends to them (next page).
    List { generation: u64, first_page: bool },
    Thread { thread_id: i64 },
    Other,
}

/// Which part of the screen the core's events dirtied; the events received in
/// a 50 ms window are merged into one reload (section 8.4).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Dirty {
    pub accounts: bool,
    pub folders: bool,
    pub list: bool,
    pub thread: bool,
    pub all: bool,
}

/// Everything that is displayed.
pub struct State {
    pub screen: Screen,
    pub connection: Connection,
    /// The message of the connecting screen, or of the last failed attempt.
    pub connect_message: String,
    pub accounts: Vec<AccountView>,
    pub folders: Vec<FolderView>,
    pub scope: Option<ListScope>,
    pub list: ListState,
    /// Bumped every time the list is (re)loaded from scratch; a page answer
    /// carries the generation it was asked for.
    pub list_generation: u64,
    pub reader: Option<ReaderState>,
    pub layout: Layout,
    /// The message of the status bar, right side.
    pub status: Option<String>,
    /// The banner at the top while the core is unreachable (section 10).
    pub banner: Option<String>,
    pub pending: HashMap<u64, Pending>,
    next_request: u64,
    pub size: (u16, u16),
    pub dirty: Dirty,
    /// Whether the loop must redraw after this input.
    pub needs_draw: bool,
    /// A call older than 300 ms is running: the status bar shows a discrete
    /// indicator (section 10). Set by the loop, not by `update`.
    pub slow: bool,
    pub quit: bool,
    /// The last `AccountError` shown, to show it once (section 8.4).
    last_account_error: Option<(i64, String)>,
}

/// One thing that happened.
///
/// Rust note: no `Clone`/`Debug` derive — `Connected` carries the core, which
/// is neither. `Debug` is written by hand for the logs.
pub enum Input {
    Key(Key),
    Resize(u16, u16),
    /// The answer to a call, successful or not. `request` is the number the
    /// call was given by `update`.
    Response { request: u64, result: Result<Value, RpcError> },
    /// An event pushed by the core.
    Event(Event),
    /// The clock tick: 50 ms in the real loop, sent by hand in the tests. The
    /// window that merges the events (section 8.4).
    Tick,
    /// A (re)connection succeeded and the subscription is in place;
    /// `position` is where the event stream stands, `core` the handle the
    /// loop now calls on.
    Connected { core: std::sync::Arc<dyn crate::core::Core>, position: SubscribeResult },
    /// A connection attempt failed: the message is shown on the connecting
    /// screen, or in the banner once the app runs (section 10).
    ConnectFailed(String),
    /// The connection died (section 10).
    Lost,
}

impl std::fmt::Debug for Input {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Input::Key(k) => write!(f, "Key({})", k.to_canonical()),
            Input::Resize(w, h) => write!(f, "Resize({w}x{h})"),
            Input::Response { request, .. } => write!(f, "Response({request})"),
            Input::Event(e) => write!(f, "Event({e:?})"),
            Input::Tick => write!(f, "Tick"),
            Input::Connected { position, .. } => write!(f, "Connected({position:?})"),
            Input::ConnectFailed(m) => write!(f, "ConnectFailed({m})"),
            Input::Lost => write!(f, "Lost"),
        }
    }
}

/// What the loop must do after an `update`: everything that touches the
/// outside world.
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    /// A call to the core; the answer comes back as `Input::Response` with
    /// the same `request`. The method name always comes from a constant of
    /// `nm_api::method`.
    Call { request: u64, method: &'static str, params: Value },
    Quit,
}

impl State {
    pub fn new(size: (u16, u16)) -> State {
        State {
            screen: Screen::Connecting,
            connection: Connection::Connecting,
            connect_message: strings::CONNECTING.to_string(),
            accounts: Vec::new(),
            folders: Vec::new(),
            scope: None,
            list: ListState::default(),
            list_generation: 0,
            reader: None,
            layout: Layout::default(),
            status: None,
            banner: None,
            pending: HashMap::new(),
            next_request: 1,
            size,
            dirty: Dirty::default(),
            needs_draw: true,
            slow: false,
            quit: false,
            last_account_error: None,
        }
    }

    /// The height of the list in rows: the screen minus the status bar.
    pub fn list_height(&self) -> u16 {
        let bar = match self.layout.status_bar {
            StatusBar::Bottom => 1,
        };
        self.size.1.saturating_sub(bar)
    }

    /// The page size of `list_threads`: three screens of rows, bounded by the
    /// contract's maximum (section 7.2).
    pub fn page_limit(&self) -> u32 {
        ((self.list_height() as u32) * 3).clamp(10, nm_api::MAX_LIMIT)
    }

    /// The folder shown, by id.
    pub fn folder(&self, id: i64) -> Option<&FolderView> {
        self.folders.iter().find(|f| f.id == id)
    }

    /// The selected row, if any.
    pub fn selected(&self) -> Option<&ThreadSummary> {
        self.list.items.get(self.list.selected)
    }

    /// Assigns a request number, remembers what the request was for, and
    /// returns the effect of the call.
    fn call(&mut self, method: &'static str, params: Value, pending: Pending) -> Effect {
        let request = self.next_request;
        self.next_request += 1;
        self.pending.insert(request, pending);
        Effect::Call { request, method, params }
    }

    fn touch(&mut self) {
        self.needs_draw = true;
    }

    /// The folder the list opens on: the Inbox of the first account, else the
    /// first folder (section 8.1: one account, the Inbox).
    fn choose_scope(&mut self) -> Option<ListScope> {
        let first_account = self.accounts.first().map(|a| a.id)?;
        let inbox = self
            .folders
            .iter()
            .find(|f| f.account_id == first_account && f.role == Some(FolderRole::Inbox))
            .or_else(|| self.folders.iter().find(|f| f.account_id == first_account))
            .or_else(|| self.folders.first())?;
        Some(ListScope { folder_id: inbox.id })
    }

    /// Asks the first page of the current list. Bumps the generation, so that
    /// the answers of an older list are dropped.
    fn load_list(&mut self) -> Option<Effect> {
        let scope = self.scope.clone()?;
        self.list_generation += 1;
        // The rows already shown stay until the new page arrives: no blank
        // list on a reload. The selection is kept by id when the answer
        // comes.
        self.list.request = None;
        Some(self.call(
            method::LIST_THREADS,
            serde_json::to_value(ListThreadsParams {
                folder_id: Some(scope.folder_id),
                folder_ids: None,
                everything: None,
                cursor: None,
                limit: Some(self.page_limit()),
                sort: ThreadSort::Received,
                filter: ThreadFilter::default(),
            })
            .unwrap(),
            Pending::List { generation: self.list_generation, first_page: true },
        ))
    }

    /// Asks the next page, when the selection comes within a screen of the
    /// end (section 7.2).
    fn load_next_page(&mut self) -> Option<Effect> {
        let cursor = self.list.next_cursor.clone()?;
        if self.list.request.is_some() {
            return None;
        }
        let scope = self.scope.clone()?;
        let request = self.next_request;
        self.next_request += 1;
        self.list.request = Some(request);
        self.pending.insert(request, Pending::List { generation: self.list_generation, first_page: false });
        Some(Effect::Call {
            request,
            method: method::LIST_THREADS,
            params: json!({
                "folder_id": scope.folder_id,
                "cursor": cursor,
                "limit": self.page_limit(),
                "sort": "received",
            }),
        })
    }

    /// Loads the selected thread in the reader, when it is not the one shown.
    fn load_selected_thread(&mut self) -> Option<Effect> {
        let thread_id = self.selected()?.id;
        let shown = self.reader.as_ref().map(|r| r.thread_id);
        if shown == Some(thread_id) {
            return None;
        }
        let request = self.next_request;
        self.next_request += 1;
        if let Some(reader) = &mut self.reader {
            reader.thread_id = thread_id;
            reader.thread = None;
            reader.request = Some(request);
            reader.scroll = 0;
            reader.cursor = 0;
        } else {
            self.reader = Some(ReaderState {
                thread_id,
                thread: None,
                request: Some(request),
                full: false,
                scroll: 0,
                cursor: 0,
                unfolded: Default::default(),
            });
        }
        self.pending.insert(request, Pending::Thread { thread_id });
        Some(Effect::Call { request, method: method::GET_THREAD, params: json!({ "thread_id": thread_id }) })
    }
}

/// The pure update (section 5.3).
pub fn update(state: &mut State, input: Input) -> Vec<Effect> {
    match input {
        Input::Resize(w, h) => {
            state.size = (w, h);
            state.touch();
            Vec::new()
        }
        Input::Connected { position, .. } => {
            state.screen = Screen::App;
            state.connection = Connection::Connected;
            state.banner = None;
            state.connect_message = String::new();
            state.dirty = Dirty { all: true, ..Default::default() };
            state.touch();
            let _ = position;
            on_tick(state)
        }
        Input::ConnectFailed(message) => {
            state.connect_message = message.clone();
            // Once the app runs, a failed attempt is the banner (section 10).
            if state.screen == Screen::App {
                state.banner = Some(strings::CORE_UNREACHABLE.to_string());
            }
            state.touch();
            Vec::new()
        }
        Input::Lost => {
            state.connection = Connection::Lost;
            state.banner = Some(strings::CORE_UNREACHABLE.to_string());
            state.pending.clear();
            state.list.request = None;
            if let Some(reader) = &mut state.reader {
                reader.request = None;
            }
            // Everything is reloaded at the reconnection (`evenements.md`).
            state.dirty = Dirty { all: true, ..Default::default() };
            state.touch();
            Vec::new()
        }
        Input::Event(event) => {
            on_event(state, event);
            Vec::new()
        }
        Input::Tick => on_tick(state),
        Input::Response { request, result } => on_response(state, request, result),
        Input::Key(key) => on_key(state, key),
    }
}

/// A key press. Phase 1: the keys of the geek theme that the skeleton needs;
/// phase 2 routes them through `keymap_get` like the app.
fn on_key(state: &mut State, key: Key) -> Vec<Effect> {
    state.touch();
    let canonical = key.to_canonical();
    // Quitting works everywhere, connected or not (section 6.2: `q` in
    // `normal`, `alt-q` everywhere).
    if canonical == "q" || canonical == "alt-q" {
        state.quit = true;
        return vec![Effect::Quit];
    }
    if state.connection != Connection::Connected {
        // A command typed during the cut is refused, never queued silently
        // (section 10).
        state.status = Some(strings::NOT_CONNECTED.to_string());
        return Vec::new();
    }
    if state.screen == Screen::Connecting {
        state.status = Some(strings::NOT_CONNECTED.to_string());
        return Vec::new();
    }
    match (key.code, key.mods) {
        (KeyCode::Char('j'), 0) | (KeyCode::Down, 0) => move_selection(state, 1),
        (KeyCode::Char('k'), 0) | (KeyCode::Up, 0) => move_selection(state, -1),
        (KeyCode::Char('1'), 0) => {
            state.layout.columns = Columns::One;
            Vec::new()
        }
        (KeyCode::Char('2'), 0) => {
            state.layout.columns = Columns::Two;
            let mut effects = Vec::new();
            if let Some(e) = state.load_selected_thread() {
                effects.push(e);
            }
            effects
        }
        (KeyCode::Enter, 0) => {
            // `v1`: the mail opens in the whole window (section 7.1).
            if state.layout.columns == Columns::One {
                if let Some(reader) = &mut state.reader {
                    reader.full = true;
                }
                let mut effects = Vec::new();
                if let Some(e) = state.load_selected_thread() {
                    effects.push(e);
                }
                effects
            } else {
                Vec::new()
            }
        }
        (KeyCode::Esc, 0) => {
            if state.layout.columns == Columns::One {
                if let Some(reader) = &mut state.reader {
                    reader.full = false;
                }
            }
            state.status = None;
            Vec::new()
        }
        (KeyCode::Char('r'), m) if m == mods::ALT => {
            // `app.reload`: the list again.
            state.load_list().into_iter().collect()
        }
        _ => {
            state.status = Some(strings::no_command(&canonical));
            Vec::new()
        }
    }
}

/// Moves the selection, asking the next page when it comes within a screen of
/// the end of the loaded rows (section 7.2), and loading the selected thread
/// in the reader (`v2`).
fn move_selection(state: &mut State, delta: i32) -> Vec<Effect> {
    let len = state.list.items.len();
    if len == 0 {
        return Vec::new();
    }
    let current = state.list.selected as i32;
    let new = (current + delta).clamp(0, len as i32 - 1) as usize;
    if new == state.list.selected {
        return Vec::new();
    }
    state.list.selected = new;
    let mut effects = Vec::new();
    // Within a screen of the end: ask the next page.
    if new + state.list_height() as usize >= len {
        if let Some(e) = state.load_next_page() {
            effects.push(e);
        }
    }
    if let Some(e) = state.load_selected_thread() {
        effects.push(e);
    }
    effects
}

/// The answer to a call.
fn on_response(state: &mut State, request: u64, result: Result<Value, RpcError>) -> Vec<Effect> {
    let Some(pending) = state.pending.remove(&request) else {
        // A response to a request already forgotten (a timeout, a
        // reconnection): ignored.
        return Vec::new();
    };
    let Err(error) = result else {
        let value = result.unwrap();
        return on_result(state, pending, value);
    };
    // Any RPC error becomes a message of the status bar, with its reason
    // (section 10), never an exit.
    let reason = error.reason().unwrap_or("");
    state.status = Some(if reason.is_empty() { error.message.clone() } else { format!("{} ({reason})", error.message) });
    state.touch();
    Vec::new()
}

fn on_result(state: &mut State, pending: Pending, value: Value) -> Vec<Effect> {
    match pending {
        Pending::Accounts => match serde_json::from_value::<Items<AccountView>>(value) {
            Ok(list) => {
                state.accounts = list.items;
                state.touch();
                vec![state.call(method::LIST_FOLDERS, json!({}), Pending::Folders)]
            }
            Err(e) => {
                state.status = Some(e.to_string());
                Vec::new()
            }
        },
        Pending::Folders => match serde_json::from_value::<FolderList>(value) {
            Ok(list) => {
                state.folders = list.items;
                state.touch();
                let mut effects = Vec::new();
                // The folder of the scope may be gone: choose again.
                let keep = state.scope.as_ref().and_then(|s| state.folder(s.folder_id).map(|_| s.clone()));
                state.scope = keep.or_else(|| state.choose_scope());
                if let Some(e) = state.load_list() {
                    effects.push(e);
                }
                effects
            }
            Err(e) => {
                state.status = Some(e.to_string());
                Vec::new()
            }
        },
        Pending::List { generation, first_page } => {
            if generation != state.list_generation {
                // A stale answer: the list of a folder already left.
                return Vec::new();
            }
            state.list.request = None;
            match serde_json::from_value::<Page<ThreadSummary>>(value) {
                Ok(page) => {
                    // Keep the selected mail at its place when it is still
                    // there (section 8.4); the successor rule is phase 3.
                    let selected_id = state.selected().map(|t| t.id);
                    let cursor = page.next_cursor.clone();
                    if first_page {
                        state.list.items = page.items;
                    } else {
                        // A next page: append the rows not already there.
                        for item in page.items {
                            if !state.list.items.iter().any(|t| t.id == item.id) {
                                state.list.items.push(item);
                            }
                        }
                    }
                    state.list.next_cursor = cursor;
                    if let Some(id) = selected_id {
                        if let Some(pos) = state.list.items.iter().position(|t| t.id == id) {
                            state.list.selected = pos;
                        } else {
                            state.list.selected = state.list.selected.min(state.list.items.len().saturating_sub(1));
                        }
                    } else {
                        state.list.selected = 0;
                    }
                    state.touch();
                    let mut effects = Vec::new();
                    if let Some(e) = state.load_selected_thread() {
                        effects.push(e);
                    }
                    effects
                }
                Err(e) => {
                    state.status = Some(e.to_string());
                    Vec::new()
                }
            }
        }
        Pending::Thread { thread_id } => {
            let is_current = state.reader.as_ref().map(|r| r.thread_id) == Some(thread_id);
            match serde_json::from_value::<ThreadView>(value) {
                Ok(thread) => {
                    if is_current {
                        if let Some(reader) = &mut state.reader {
                            reader.thread = Some(thread);
                            reader.request = None;
                        }
                        state.touch();
                    }
                    Vec::new()
                }
                Err(e) => {
                    if is_current {
                        if let Some(reader) = &mut state.reader {
                            reader.request = None;
                        }
                        state.status = Some(e.to_string());
                    }
                    Vec::new()
                }
            }
        }
        Pending::Other => Vec::new(),
    }
}

/// An event of the core: it only dirties what it concerns; the reloads happen
/// at the next tick, merged (section 8.4).
fn on_event(state: &mut State, event: Event) {
    match event {
        Event::FolderChanged { .. } | Event::ThreadChanged { .. } => {
            state.dirty.list = true;
            // A changed thread may be the one open.
            state.dirty.thread = true;
        }
        Event::MessageChanged { thread_id, .. } => {
            if let Some(reader) = &state.reader {
                if thread_id == Some(reader.thread_id) {
                    state.dirty.thread = true;
                }
            }
        }
        Event::AccountChanged { .. } => state.dirty.accounts = true,
        Event::ResyncRequired {} => state.dirty.all = true,
        Event::ImportProgress(status) => {
            state.status = Some(format!("Importing: {} messages", status.imported));
            state.touch();
        }
        Event::AccountError { error, .. } => {
            // Shown once per error (section 8.4).
            let once = state.last_account_error.as_ref().map(|(_, e)| e) != Some(&error);
            if once {
                state.last_account_error = Some((0, error.clone()));
                state.status = Some(error);
                state.touch();
            }
        }
        _ => {}
    }
}

/// The tick: the events of the 50 ms window are merged into one reload per
/// part of the screen (section 8.4).
fn on_tick(state: &mut State) -> Vec<Effect> {
    let dirty = std::mem::take(&mut state.dirty);
    if dirty == Dirty::default() {
        return Vec::new();
    }
    state.touch();
    let mut effects = Vec::new();
    if dirty.all || dirty.accounts {
        // The chain answers the rest: accounts → folders → list (a full
        // reload goes through it, one call at a time).
        effects.push(state.call(method::LIST_ACCOUNTS, json!({}), Pending::Accounts));
    } else if dirty.folders {
        effects.push(state.call(method::LIST_FOLDERS, json!({}), Pending::Folders));
    }
    if !dirty.all && !dirty.accounts && (dirty.list) {
        if let Some(e) = state.load_list() {
            effects.push(e);
        }
    }
    if (dirty.all || dirty.thread) && !dirty.accounts && !dirty.all {
        if let Some(reader) = &state.reader {
            let thread_id = reader.thread_id;
            let request = state.next_request;
            state.next_request += 1;
            if let Some(r) = &mut state.reader {
                r.request = Some(request);
            }
            state.pending.insert(request, Pending::Thread { thread_id });
            effects.push(Effect::Call { request, method: method::GET_THREAD, params: json!({ "thread_id": thread_id }) });
        }
    }
    effects
}

/// A JSON view of the state, for the scripted scenarios (`wait` / `expect`,
/// `docs/testing.md`) and the tests.
pub fn state_json(state: &State) -> Value {
    let selected = state.selected().map(|t| {
        json!({
            "id": t.id,
            "subject": t.subject,
            "correspondent": t.correspondent,
            "unread": t.unread_count > 0,
            "flagged": t.is_flagged,
            "folder_id": t.folder_id,
        })
    });
    json!({
        "screen": match state.screen { Screen::Connecting => "connecting", Screen::App => "app" },
        "connection": match state.connection {
            Connection::Connecting => "connecting",
            Connection::Connected => "connected",
            Connection::Lost => "lost",
        },
        "status": state.status,
        "banner": state.banner,
        "list": {
            "count": state.list.items.len(),
            "selected_index": state.list.selected,
            "has_next_page": state.list.next_cursor.is_some(),
        },
        "selected": selected,
        "reader": state.reader.as_ref().map(|r| json!({
            "open": true,
            "full": r.full,
            "thread_id": r.thread_id,
            "loaded": r.thread.is_some(),
            "subject": r.thread.as_ref().map(|t| t.subject.clone()),
            "messages": r.thread.as_ref().map(|t| t.messages.len()),
        })),
        "layout": {
            "columns": match state.layout.columns { Columns::One => "one", Columns::Two => "two" },
        },
        "accounts": state.accounts.len(),
        "folders": state.folders.len(),
        "scope_folder": state.scope.as_ref().map(|s| s.folder_id),
        "pending": state.pending.len(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::{self, FakeCore};
    use nm_api::SubscribeResult;
    use serde_json::json;
    use std::sync::Arc;

    fn connected() -> Input {
        Input::Connected {
            core: Arc::new(FakeCore::new()),
            position: SubscribeResult { epoch: "e".into(), seq: 0, replayed: false },
        }
    }

    fn ok(request: u64, value: Value) -> Input {
        Input::Response { request, result: Ok(value) }
    }

    fn err(request: u64, code: i64, message: &str, reason: &str) -> Input {
        Input::Response {
            request,
            result: Err(RpcError { code, message: message.into(), data: Some(json!({ "reason": reason })) }),
        }
    }

    /// The startup chain: accounts → folders → list → thread.
    fn booted() -> State {
        let mut st = State::new((80, 24));
        let effects = update(&mut st, connected());
        assert_eq!(effects, vec![Effect::Call { request: 1, method: method::LIST_ACCOUNTS, params: json!({}) }]);
        let effects = update(&mut st, ok(1, fake::accounts_json(vec![fake::account(1, "perso")])));
        assert_eq!(effects, vec![Effect::Call { request: 2, method: method::LIST_FOLDERS, params: json!({}) }]);
        let effects = update(
            &mut st,
            ok(2, fake::folders_json(vec![fake::folder(10, 1, Some(FolderRole::Inbox), "Inbox"), fake::folder(11, 1, Some(FolderRole::Archive), "Archive")])),
        );
        assert_eq!(effects.len(), 1);
        match &effects[0] {
            Effect::Call { request, method: m, params } => {
                assert_eq!(*m, method::LIST_THREADS);
                assert_eq!(params["folder_id"], json!(10));
                assert_eq!(params["limit"], json!(69)); // (24 - 1) * 3
                assert_eq!(*request, 3);
            }
            _ => panic!(),
        }
        let effects = update(
            &mut st,
            ok(3, fake::page(vec![fake::thread(100, "Premier", 1, 10), fake::thread(101, "Second", 0, 10)], Some("cur1"))),
        );
        // The selected mail is loaded in the reader.
        assert_eq!(effects.len(), 1);
        match &effects[0] {
            Effect::Call { method: m, params, .. } => {
                assert_eq!(*m, method::GET_THREAD);
                assert_eq!(params["thread_id"], json!(100));
            }
            _ => panic!(),
        }
        assert_eq!(st.list.items.len(), 2);
        assert_eq!(st.list.selected, 0);
        assert_eq!(st.scope.as_ref().unwrap().folder_id, 10);
        update(&mut st, ok(4, fake::thread_json(fake::thread_view(100, "Premier"))));
        assert!(st.reader.as_ref().unwrap().thread.is_some());
        st
    }

    #[test]
    fn startup_loads_accounts_folders_list_and_thread() {
        let st = booted();
        assert_eq!(st.screen, Screen::App);
        assert_eq!(st.connection, Connection::Connected);
        assert_eq!(st.accounts.len(), 1);
        assert_eq!(st.folders.len(), 2);
    }

    #[test]
    fn j_and_k_move_the_selection_and_ask_the_next_page_near_the_end() {
        let mut st = booted();
        // 69 rows fit a 24-line screen; the page holds 2 with a cursor.
        let effects = update(&mut st, Input::Key(Key::char('j')));
        assert_eq!(st.list.selected, 1);
        // The thread of the new selection is loaded.
        assert!(effects.iter().any(|e| matches!(e, Effect::Call { method: m, params, .. } if *m == method::GET_THREAD && params["thread_id"] == json!(101))));
        // Within a screen of the end (2 items): the next page is asked.
        assert!(effects.iter().any(|e| matches!(e, Effect::Call { method: m, params, .. } if *m == method::LIST_THREADS && params["cursor"] == json!("cur1"))));
        let effects = update(&mut st, Input::Key(Key::char('k')));
        assert_eq!(st.list.selected, 0);
        assert!(effects.iter().any(|e| matches!(e, Effect::Call { method: m, params, .. } if *m == method::GET_THREAD && params["thread_id"] == json!(100))));
        // k at the top stays.
        update(&mut st, Input::Key(Key::char('k')));
        assert_eq!(st.list.selected, 0);
    }

    #[test]
    fn a_page_answer_appends_and_keeps_the_selection_by_id() {
        let mut st = booted();
        let effects = update(&mut st, Input::Key(Key::char('j')));
        let page_request = effects.iter().find_map(|e| match e {
            Effect::Call { request, method: m, params } if *m == method::LIST_THREADS && params.get("cursor").is_some() => Some(*request),
            _ => None,
        }).expect("the next page was asked");
        let effects = update(&mut st, ok(page_request, fake::page(vec![fake::thread(102, "Troisième", 0, 10)], None)));
        assert_eq!(st.list.items.len(), 3);
        assert_eq!(st.list.next_cursor, None);
        // The selection (id 101) is still at index 1.
        assert_eq!(st.list.selected, 1);
        assert!(effects.is_empty() || effects.iter().all(|e| !matches!(e, Effect::Call { method: m, .. } if *m == method::LIST_THREADS)));
    }

    #[test]
    fn a_stale_list_answer_is_ignored() {
        let mut st = booted();
        // A reload bumps the generation; the answer of the old generation is dropped.
        let effects = update(&mut st, Input::Key(Key::alt('r')));
        let request = match &effects[0] {
            Effect::Call { request, method: m, .. } => {
                assert_eq!(*m, method::LIST_THREADS);
                *request
            }
            _ => panic!(),
        };
        // The answer of the *previous* list request (3) arrives late.
        let effects = update(&mut st, ok(3, fake::page(vec![fake::thread(999, "Vieux", 0, 10)], None)));
        assert!(effects.is_empty());
        assert_eq!(st.list.items.len(), 2, "the stale page must not replace the list");
        // The answer of the current request is taken.
        update(&mut st, ok(request, fake::page(vec![fake::thread(100, "Premier", 1, 10), fake::thread(101, "Second", 0, 10)], Some("cur1"))));
        assert_eq!(st.list.items.len(), 2);
    }

    #[test]
    fn one_and_two_columns_and_full_screen_in_v1() {
        let mut st = booted();
        update(&mut st, Input::Key(Key::char('1')));
        assert_eq!(st.layout.columns, Columns::One);
        update(&mut st, Input::Key(Key::enter()));
        assert!(st.reader.as_ref().unwrap().full);
        update(&mut st, Input::Key(Key::parse("esc").unwrap()));
        assert!(!st.reader.as_ref().unwrap().full);
        update(&mut st, Input::Key(Key::char('2')));
        assert_eq!(st.layout.columns, Columns::Two);
    }

    #[test]
    fn q_and_alt_q_quit_even_when_disconnected() {
        let mut st = State::new((80, 24));
        let effects = update(&mut st, Input::Key(Key::char('q')));
        assert_eq!(effects, vec![Effect::Quit]);
        assert!(st.quit);
        let mut st = State::new((80, 24));
        update(&mut st, Input::Lost);
        let effects = update(&mut st, Input::Key(Key::alt('q')));
        assert_eq!(effects, vec![Effect::Quit]);
    }

    #[test]
    fn a_key_during_a_cut_is_refused_never_queued() {
        let mut st = booted();
        update(&mut st, Input::Lost);
        assert_eq!(st.banner.as_deref(), Some(strings::CORE_UNREACHABLE));
        let effects = update(&mut st, Input::Key(Key::char('j')));
        assert!(effects.is_empty());
        assert_eq!(st.status.as_deref(), Some(strings::NOT_CONNECTED));
        assert_eq!(st.list.selected, 0, "the selection did not move");
    }

    #[test]
    fn events_are_merged_into_one_reload_at_the_tick() {
        let mut st = booted();
        update(&mut st, Input::Event(Event::ThreadChanged { thread_id: 100, folder_ids: vec![10] }));
        update(&mut st, Input::Event(Event::FolderChanged { folder_id: 10, threads_announced: false }));
        update(&mut st, Input::Event(Event::MessageChanged { message_id: 5, thread_id: Some(100) }));
        // Nothing before the tick.
        assert!(st.pending.values().all(|p| !matches!(p, Pending::List { .. } | Pending::Thread { .. })));
        let effects = update(&mut st, Input::Tick);
        let methods: Vec<_> = effects.iter().filter_map(|e| match e {
            Effect::Call { method: m, .. } => Some(*m),
            _ => None,
        }).collect();
        assert_eq!(methods, vec![method::LIST_THREADS, method::GET_THREAD], "one reload of the list, one of the open thread");
    }

    #[test]
    fn a_resync_reloads_everything_through_the_chain() {
        let mut st = booted();
        update(&mut st, Input::Event(Event::ResyncRequired {}));
        let effects = update(&mut st, Input::Tick);
        let methods: Vec<_> = effects.iter().filter_map(|e| match e {
            Effect::Call { method: m, .. } => Some(*m),
            _ => None,
        }).collect();
        assert_eq!(methods, vec![method::LIST_ACCOUNTS]);
        // accounts → folders → list → thread, one answer at a time.
        let request = match &effects[0] { Effect::Call { request, .. } => *request, _ => panic!() };
        let effects = update(&mut st, ok(request, fake::accounts_json(vec![fake::account(1, "perso")])));
        assert!(matches!(&effects[0], Effect::Call { method: m, .. } if *m == method::LIST_FOLDERS));
        let request = match &effects[0] { Effect::Call { request, .. } => *request, _ => panic!() };
        let effects = update(&mut st, ok(request, fake::folders_json(vec![fake::folder(10, 1, Some(FolderRole::Inbox), "Inbox")])));
        assert!(matches!(&effects[0], Effect::Call { method: m, .. } if *m == method::LIST_THREADS));
    }

    #[test]
    fn import_progress_and_account_error_go_to_the_status_bar() {
        let mut st = booted();
        let mut status = nm_api::ImportStatus::default();
        status.imported = 12_300;
        update(&mut st, Input::Event(Event::ImportProgress(status)));
        assert!(st.status.as_deref().unwrap().contains("12300") || st.status.as_deref().unwrap().contains("12,300"));
        update(&mut st, Input::Event(Event::AccountError { account_id: 1, error: "cannot connect".into(), why: json!({}) }));
        assert_eq!(st.status.as_deref(), Some("cannot connect"));
        // Once: the same error again changes nothing.
        update(&mut st, Input::Event(Event::AccountError { account_id: 1, error: "cannot connect".into(), why: json!({}) }));
        let status_before = st.status.clone();
        update(&mut st, Input::Event(Event::AccountError { account_id: 1, error: "cannot connect".into(), why: json!({}) }));
        assert_eq!(st.status, status_before);
    }

    #[test]
    fn an_rpc_error_becomes_a_status_message_with_its_reason() {
        let mut st = booted();
        let effects = update(&mut st, Input::Key(Key::alt('r')));
        let request = match &effects[0] {
            Effect::Call { request, .. } => *request,
            _ => panic!(),
        };
        let effects = update(&mut st, err(request, 1001, "no such thread", "not_found"));
        assert!(effects.is_empty());
        assert_eq!(st.status.as_deref(), Some("no such thread (not_found)"));
    }

    #[test]
    fn an_unknown_key_says_so() {
        let mut st = booted();
        update(&mut st, Input::Key(Key::char('ç')));
        assert_eq!(st.status.as_deref(), Some("No command ç"));
    }

    #[test]
    fn a_resize_changes_the_page_size() {
        let mut st = booted();
        update(&mut st, Input::Resize(200, 50));
        assert_eq!(st.page_limit(), 200.min(49 * 3));
        update(&mut st, Input::Resize(60, 15));
        assert_eq!(st.page_limit(), 42);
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
    }
}
