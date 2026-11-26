//! The state of the TUI and its pure update (`specifications/tui.md`,
//! section 5.3): an Elm-like architecture, so that all the logic is testable
//! without a terminal or a core.
//!
//! - [`State`] is everything that is displayed.
//! - [`Input`] is one thing that happened: a key, a resize, an event of the
//!   core, the answer to a call, a tick of the clock.
//! - [`update`] is a **pure function**: no I/O, no clock, no randomness. It
//!   returns the [`Effect`]s to run (a call to the core, saving the layout,
//!   opening the browser, quitting), and the loop runs them in tasks; their
//!   results come back as `Input`s. A test plays the real order: keys, then
//!   the answers of a `FakeCore`.

use std::collections::{BTreeSet, HashMap};

use nm_api::{
    AccountView, EverythingScope, Event, FolderList, FolderRole, FolderView, Items, ListThreadsParams, Page, RpcError,
    SubscribeResult, ThreadFilter, ThreadSort, ThreadSummary, ThreadView, method,
};
use serde_json::{Value, json};

use crate::keymap::{self, Keymap};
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
/// of the spec).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Columns {
    /// `v1`: the list alone; Enter reads the mail in the whole window.
    One,
    /// `v2`: the list on the left, the reader on the right (the default).
    Two,
    /// `v3`: the folder column on the left, then the list, then the reader.
    Three,
}

/// One or three lines per mail in the list (`v l`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ListRows {
    One,
    Three,
}

/// Where the status bar is (`v s`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StatusBar {
    Bottom,
    Top,
    Hidden,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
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

/// The list's scope (section 8.1): a folder of one account, the unified view
/// "all" of a role (every account), or a virtual folder (Everything, All
/// Mail, Work).
#[derive(Debug, Clone, PartialEq)]
pub enum Scope {
    Folder { id: i64 },
    All { role: FolderRole },
    Virtual { scope: EverythingScope },
}

impl Scope {
    /// The `list_threads` params of this scope (without cursor/limit/sort).
    fn params(&self, cursor: Option<String>, limit: u32, sort: ThreadSort, filter: &ThreadFilter) -> Value {
        let mut p = ListThreadsParams {
            folder_id: None,
            folder_ids: None,
            everything: None,
            cursor,
            limit: Some(limit),
            sort,
            filter: filter.clone(),
        };
        match self {
            Scope::Folder { id } => p.folder_id = Some(*id),
            Scope::All { .. } => {} // folder_ids filled by the caller, from the folders
            Scope::Virtual { scope } => p.everything = Some(scope.clone()),
        }
        serde_json::to_value(p).unwrap()
    }
}

/// The paginated list (section 7.2). The rows received are kept while the
/// scope does not change; the next page is asked when the selection comes
/// within a screen of the end.
#[derive(Debug, Clone, Default)]
pub struct ListState {
    pub items: Vec<ThreadSummary>,
    pub next_cursor: Option<String>,
    /// Index in `items` of the selected row.
    pub selected: usize,
    /// A page request in flight, if any.
    pub request: Option<u64>,
    pub sort: ThreadSort,
    /// The attributes of the selector (`f`, phase 4).
    pub filter: ThreadFilter,
    /// A search query (`/`, phase 4): results instead of the folder's list.
    pub query: Option<String>,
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
    /// The message under the reader's cursor (`message.next` / `previous`).
    pub cursor: usize,
    /// Messages unfolded by hand, on top of the core's `expanded`.
    pub unfolded: BTreeSet<i64>,
    /// Whether every message is unfolded (`reader.toggle_all`, `T`).
    pub all_unfolded: bool,
}

/// What a request in flight was for, so that a stale answer (the list of a
/// scope already left, the conversation of a mail already left) is ignored
/// (section 5.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pending {
    Accounts,
    Folders,
    Keymap,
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
    pub keymap: bool,
    pub list: bool,
    pub thread: bool,
    pub all: bool,
}

/// A row of an open menu: a key, an action, and its label.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuRow {
    pub key: Key,
    pub action: String,
    pub label: String,
}

/// A picker (`@`, and `/` `f` in phase 4): a line of query on top, a filtered
/// list below (section 7.4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PickerState {
    pub kind: PickerKind,
    pub query: String,
    pub entries: Vec<(String, String)>,
    pub selected: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickerKind {
    Accounts,
}

/// What is open on top of the mail screen (section 7.4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Overlay {
    None,
    Menu { name: String, rows: Vec<MenuRow>, selected: usize },
    Picker(PickerState),
    Help,
}

/// Everything that is displayed.
pub struct State {
    pub screen: Screen,
    pub connection: Connection,
    /// The message of the connecting screen, or of the last failed attempt.
    pub connect_message: String,
    pub accounts: Vec<AccountView>,
    pub folders: Vec<FolderView>,
    pub scope: Option<Scope>,
    pub list: ListState,
    /// Bumped every time the list is (re)loaded from scratch; a page answer
    /// carries the generation it was asked for.
    pub list_generation: u64,
    pub reader: Option<ReaderState>,
    pub layout: Layout,
    pub keymap: Option<Keymap>,
    pub overlay: Overlay,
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
    last_account_error: Option<String>,
    /// The last keymap error shown, once (section 6.1).
    last_keymap_error: Option<String>,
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
    /// Persist the layout in `tui-state.json` (section 5.5).
    SaveLayout,
    /// Open the sanitized HTML of a mail in the browser (local only,
    /// section 7.3); over SSH the status bar says it instead.
    OpenHtml(String),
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
            keymap: None,
            overlay: Overlay::None,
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
            last_keymap_error: None,
        }
    }

    /// Applies a remembered layout (section 5.5); an unreadable file gives
    /// the defaults, which is what `Layout::default()` already is.
    pub fn set_layout(&mut self, layout: Layout) {
        self.layout = layout;
    }

    /// The height of the list in rows: the screen minus the status bar and
    /// the banner.
    pub fn list_height(&self) -> u16 {
        let bar = match self.layout.status_bar {
            StatusBar::Bottom | StatusBar::Top => 1,
            StatusBar::Hidden => 0,
        };
        let banner = if self.banner.is_some() { 1 } else { 0 };
        self.size.1.saturating_sub(bar + banner)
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

    /// The role of the current scope, if it is folder-based.
    pub fn scope_role(&self) -> Option<FolderRole> {
        match &self.scope {
            Some(Scope::Folder { id }) => self.folder(*id).and_then(|f| f.role),
            Some(Scope::All { role }) => Some(*role),
            Some(Scope::Virtual { .. }) => None,
            None => None,
        }
    }

    /// The title of the folder column in `v3`: the view (`all` or the
    /// account's name), section 7.1.
    pub fn view_title(&self) -> String {
        match &self.scope {
            Some(Scope::All { .. }) => "all".to_string(),
            Some(Scope::Folder { id }) => self.folder(*id).map(|f| f.account_name.clone()).unwrap_or_default(),
            Some(Scope::Virtual { scope }) => {
                if scope.work {
                    "work".into()
                } else if scope.all_mail {
                    "all mail".into()
                } else {
                    self.accounts
                        .iter()
                        .find(|a| Some(a.id) == scope.account_id)
                        .map(|a| a.key.clone())
                        .unwrap_or_else(|| "everything".into())
                }
            }
            None => String::new(),
        }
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

    /// The scope the TUI opens on (section 8.1): with several accounts, "all"
    /// Inbox; with one, its Inbox; else the first folder.
    fn choose_scope(&mut self) -> Option<Scope> {
        if self.accounts.len() > 1 {
            return Some(Scope::All { role: FolderRole::Inbox });
        }
        let first_account = self.accounts.first().map(|a| a.id)?;
        let inbox = self
            .folders
            .iter()
            .find(|f| f.account_id == first_account && f.role == Some(FolderRole::Inbox))
            .or_else(|| self.folders.iter().find(|f| f.account_id == first_account))
            .or_else(|| self.folders.first())?;
        Some(Scope::Folder { id: inbox.id })
    }

    /// The `list_threads` params for the current scope; the unified view
    /// lists the folders of the same role in every account.
    fn list_params(&self, cursor: Option<String>) -> Option<Value> {
        let scope = self.scope.clone()?;
        let mut params = scope.params(cursor, self.page_limit(), self.list.sort, &self.list.filter);
        if let Scope::All { role } = &scope {
            let ids: Vec<i64> = self.folders.iter().filter(|f| f.role == Some(*role)).map(|f| f.id).collect();
            params["folder_ids"] = json!(ids);
            params["folder_id"] = Value::Null;
        }
        Some(params)
    }

    /// Asks the first page of the current list. Bumps the generation, so that
    /// the answers of an older list are dropped.
    fn load_list(&mut self) -> Option<Effect> {
        let params = self.list_params(None)?;
        self.list_generation += 1;
        // The rows already shown stay until the new page arrives: no blank
        // list on a reload. The selection is kept by id when the answer
        // comes.
        self.list.request = None;
        Some(self.call(method::LIST_THREADS, params, Pending::List { generation: self.list_generation, first_page: true }))
    }

    /// Asks the next page, when the selection comes within a screen of the
    /// end (section 7.2).
    fn load_next_page(&mut self) -> Option<Effect> {
        let cursor = self.list.next_cursor.clone()?;
        if self.list.request.is_some() {
            return None;
        }
        let params = self.list_params(Some(cursor))?;
        let request = self.next_request;
        self.next_request += 1;
        self.list.request = Some(request);
        self.pending.insert(request, Pending::List { generation: self.list_generation, first_page: false });
        Some(Effect::Call { request, method: method::LIST_THREADS, params })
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
                all_unfolded: false,
            });
        }
        self.pending.insert(request, Pending::Thread { thread_id });
        Some(Effect::Call { request, method: method::GET_THREAD, params: json!({ "thread_id": thread_id }) })
    }

    /// The folders of the current view, for the `;` menu and the `v3`
    /// column: every folder of the account, or, in "all", one row per role.
    pub fn menu_folders(&self) -> Vec<FolderView> {
        match &self.scope {
            Some(Scope::All { .. }) => {
                // One row per role present in every account.
                let mut seen: Vec<FolderRole> = Vec::new();
                for f in &self.folders {
                    if let Some(role) = f.role {
                        if !seen.contains(&role) {
                            seen.push(role);
                        }
                    }
                }
                seen.into_iter()
                    .filter_map(|role| self.folders.iter().find(|f| f.role == Some(role)).cloned())
                    .collect()
            }
            _ => {
                let account = match &self.scope {
                    Some(Scope::Folder { id }) => self.folder(*id).map(|f| f.account_id),
                    _ => self.accounts.first().map(|a| a.id),
                };
                self.folders.iter().filter(|f| Some(f.account_id) == account).cloned().collect()
            }
        }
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

/// A key press, routed through the keymap (section 6.1): the context chain of
/// what is open, most precise first. `esc` is reserved: it goes back, like in
/// the app.
fn on_key(state: &mut State, key: Key) -> Vec<Effect> {
    state.touch();
    // Quitting works everywhere, connected or not, keymap or not (section
    // 6.2: reserved keys).
    if key == Key::char('q') || key == Key::alt('q') {
        if state.keymap.is_none() || state.keymap.as_ref().unwrap().action(keymap::chain("normal"), key) == Some("app.quit") || state.overlay == Overlay::None && state.screen == Screen::Connecting {
            state.quit = true;
            return vec![Effect::Quit];
        }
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
    if key == Key::parse("esc").unwrap() {
        return on_esc(state);
    }
    match &state.overlay {
        Overlay::Menu { .. } => on_menu_key(state, key),
        Overlay::Picker(_) => on_picker_key(state, key),
        Overlay::Help => {
            if key == Key::char('?') {
                state.overlay = Overlay::None;
            }
            Vec::new()
        }
        Overlay::None => on_mail_key(state, key),
    }
}

/// `esc`: back, like in the app — close the overlay, else the full-screen
/// mail in `v1`, else clear the status message.
fn on_esc(state: &mut State) -> Vec<Effect> {
    match &state.overlay {
        Overlay::None => {
            if state.layout.columns == Columns::One {
                if let Some(reader) = &mut state.reader {
                    reader.full = false;
                }
            }
            state.status = None;
        }
        _ => state.overlay = Overlay::None,
    }
    Vec::new()
}

/// A key with a menu open: a letter of the menu chooses its row; the rest goes
/// to `menu_navigation` (next, previous, choose), then `everywhere`.
fn on_menu_key(state: &mut State, key: Key) -> Vec<Effect> {
    let Overlay::Menu { name, rows, selected } = &mut state.overlay else { return Vec::new() };
    if let Some(row) = rows.iter().find(|r| r.key == key) {
        let action = row.action.clone();
        let name = name.clone();
        state.overlay = Overlay::None;
        return dispatch(state, &action, &format!("menu.{name}"));
    }
    let selected = *selected;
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
                    return dispatch(state, &action, "menu");
                }
            }
        }
        _ => {
            let _ = selected;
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
        Some("picker.choose") => {
            let chosen = match &state.overlay {
                Overlay::Picker(p) => p.entries.get(p.selected).cloned(),
                _ => None,
            };
            state.overlay = Overlay::None;
            if let Some((value, action)) = chosen {
                return dispatch_picker(state, p_kind(state), &value, &action);
            }
        }
        _ => {
            // The query line: plain characters edit it.
            if let KeyCode::Char(c) = key.code {
                if key.mods == 0 || key.mods == mods::SHIFT {
                    edit_picker_query(state, |q| q.push(c));
                    return Vec::new();
                }
            }
            if key == (Key { code: KeyCode::Backspace, mods: 0 }) {
                edit_picker_query(state, |q| {
                    q.pop();
                });
                return Vec::new();
            }
            state.status = Some(strings::no_command(&key.to_canonical()));
        }
    }
    Vec::new()
}

/// Edits the query of the open picker and recomputes its filtered entries.
fn edit_picker_query(state: &mut State, edit: impl FnOnce(&mut String)) {
    let (kind, query) = match &mut state.overlay {
        Overlay::Picker(p) => {
            edit(&mut p.query);
            p.selected = 0;
            (p.kind, p.query.clone())
        }
        _ => return,
    };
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
fn picker_entries(state: &State, kind: PickerKind, query: &str) -> Vec<(String, String)> {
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
    }
}

/// Choosing a picker entry.
fn dispatch_picker(state: &mut State, kind: PickerKind, value: &str, action: &str) -> Vec<Effect> {
    match kind {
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
            state.load_list().into_iter().collect()
        }
    }
}

/// A key on the mail screen: the chain `mail` (or `quarantine`), `normal`,
/// `everywhere` (section 6.1).
fn on_mail_key(state: &mut State, key: Key) -> Vec<Effect> {
    let context = if state.scope_role() == Some(FolderRole::Quarantine) { "quarantine" } else { "mail" };
    let action = state.keymap.as_ref().and_then(|km| km.action(keymap::chain(context), key)).map(str::to_string);
    let Some(action) = action else {
        state.status = Some(strings::no_command(&key.to_canonical()));
        return Vec::new();
    };
    dispatch(state, &action, context)
}

/// Runs one action of the catalogue. The actions of the v1 that the terminal
/// does not do yet say so in the status bar (section 4).
fn dispatch(state: &mut State, action: &str, _context: &str) -> Vec<Effect> {
    match action {
        "app.quit" => {
            state.quit = true;
            vec![Effect::Quit]
        }
        "app.reload" => state.load_list().into_iter().collect(),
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
            state.overlay = Overlay::Picker(PickerState { kind: PickerKind::Accounts, query: String::new(), entries: picker_entries(state, PickerKind::Accounts, ""), selected: 0 });
            Vec::new()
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
            state.load_list().into_iter().collect()
        }
        "view.sort_modified" => {
            state.list.sort = ThreadSort::Modified;
            state.load_list().into_iter().collect()
        }
        a if a.starts_with("goto.") => goto(state, a),
        "list.down" => move_selection(state, 1),
        "list.up" => move_selection(state, -1),
        "list.half_page_down" => move_selection(state, state.list_height() as i32 / 2),
        "list.half_page_up" => move_selection(state, -(state.list_height() as i32 / 2)),
        "mail.open" => {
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
                toggle_unfold(state)
            }
        }
        "reader.open_or_page_down" => {
            if state.layout.columns == Columns::One && state.reader.as_ref().map(|r| !r.full).unwrap_or(true) {
                if let Some(reader) = &mut state.reader {
                    reader.full = true;
                }
                let mut effects = Vec::new();
                if let Some(e) = state.load_selected_thread() {
                    effects.push(e);
                }
                effects
            } else {
                scroll_reader(state, state.list_height() as i32 - 1)
            }
        }
        "reader.page_down" => scroll_reader(state, state.list_height() as i32 - 1),
        "reader.page_up" => scroll_reader(state, -(state.list_height() as i32 - 1)),
        "message.next" => move_cursor(state, 1),
        "message.previous" => move_cursor(state, -1),
        "reader.toggle_all" => {
            if let Some(reader) = &mut state.reader {
                reader.all_unfolded = !reader.all_unfolded;
            }
            Vec::new()
        }
        "view.toggle_html" => open_html(state),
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
    let role = |name: &str| FolderRole::parse(name);
    let target = match action {
        "goto.work" => Some(Scope::Virtual { scope: EverythingScope { account_id: None, all_mail: false, work: true } }),
        "goto.all_mail" => Some(Scope::Virtual { scope: EverythingScope { account_id: None, all_mail: true, work: false } }),
        "goto.everything" => Some(Scope::Virtual { scope: EverythingScope { account_id: None, all_mail: false, work: false } }),
        "goto.contacts" | "goto.tags" | "goto.groups" | "goto.history" => {
            state.status = Some(strings::NOT_IN_TERMINAL.to_string());
            return Vec::new();
        }
        other => role(other.strip_prefix("goto.").unwrap_or(other)).map(|r| {
            if state.accounts.len() > 1 && matches!(state.scope, Some(Scope::All { .. }) | Some(Scope::Virtual { .. })) {
                Scope::All { role: r }
            } else {
                // The folder of that role in the current account.
                let account = match &state.scope {
                    Some(Scope::Folder { id }) => state.folder(*id).map(|f| f.account_id),
                    _ => state.accounts.first().map(|a| a.id),
                };
                state
                    .folders
                    .iter()
                    .find(|f| Some(f.account_id) == account && f.role == Some(r))
                    .map(|f| Scope::Folder { id: f.id })
                    .unwrap_or(Scope::All { role: r })
            }
        }),
    };
    if let Some(scope) = target {
        state.scope = Some(scope);
        state.reader = None;
        state.load_list().into_iter().collect()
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
    for (action, label) in [("goto.work", "Work"), ("goto.all_mail", "All Mail"), ("goto.everything", "Everything")] {
        if let Some(key) = key_of(action) {
            rows.push(MenuRow { key: key, action: action.into(), label: label.into() });
        }
    }
    rows
}

/// The rows of the `v` menu, from the keymap's `menu.view`, in its order.
fn view_rows(state: &State) -> Vec<MenuRow> {
    let Some(menu) = state.keymap.as_ref().and_then(|k| k.menu("view")) else { return Vec::new() };
    menu.entries
        .iter()
        .map(|e| MenuRow { key: e.key, action: e.action.clone(), label: crate::keymap::action_label(&e.action) })
        .collect()
}

/// Changes the layout and asks to persist it (section 5.5).
fn change_layout(state: &mut State, columns: Columns, rows: Option<ListRows>, bar: Option<StatusBar>) -> Vec<Effect> {
    state.layout.columns = columns;
    if let Some(rows) = rows {
        state.layout.list_rows = rows;
    }
    if let Some(bar) = bar {
        state.layout.status_bar = bar;
    }
    state.touch();
    vec![Effect::SaveLayout]
}

/// Moves the selection, asking the next page when it comes within a screen of
/// the end of the loaded rows (section 7.2), and loading the selected thread
/// in the reader.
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

/// Scrolls the reader (section 7.3).
fn scroll_reader(state: &mut State, delta: i32) -> Vec<Effect> {
    if let Some(reader) = &mut state.reader {
        let max = reader_lines_count(reader).saturating_sub(1) as i32;
        reader.scroll = (reader.scroll as i32 + delta).clamp(0, max) as u16;
        state.touch();
    }
    Vec::new()
}

/// The number of lines the reader currently holds (for the scroll bounds).
fn reader_lines_count(reader: &ReaderState) -> usize {
    let Some(thread) = &reader.thread else { return 1 };
    let mut n = 3; // header + folder + blank
    if thread.messages.iter().any(|m| m.auth_result == "fail") {
        n += 1;
    }
    for m in &thread.messages {
        let expanded = reader.all_unfolded || m.expanded || reader.unfolded.contains(&m.id);
        if expanded {
            n += 1 + m.segments.iter().map(|s| if s.hidden { 1 } else { s.text.lines().count().max(1) }).sum::<usize>() + m.attachments.len() + 1;
        } else {
            n += 1;
        }
    }
    n
}

/// `message.next` / `message.previous`: the reader's cursor.
fn move_cursor(state: &mut State, delta: i32) -> Vec<Effect> {
    let Some(reader) = &mut state.reader else { return Vec::new() };
    let Some(thread) = &reader.thread else { return Vec::new() };
    let len = thread.messages.len();
    if len == 0 {
        return Vec::new();
    }
    let new = (reader.cursor as i32 + delta).clamp(0, len as i32 - 1) as usize;
    reader.cursor = new;
    Vec::new()
}

/// Enter in the reader: unfold / fold the message under the cursor
/// (section 7.3).
fn toggle_unfold(state: &mut State) -> Vec<Effect> {
    let Some(reader) = &mut state.reader else { return Vec::new() };
    let Some(thread) = &reader.thread else { return Vec::new() };
    let Some(message) = thread.messages.get(reader.cursor) else { return Vec::new() };
    if reader.unfolded.contains(&message.id) {
        reader.unfolded.remove(&message.id);
    } else {
        reader.unfolded.insert(message.id);
    }
    Vec::new()
}

/// `h`: the sanitized HTML of the open mail, in the browser (local; section
/// 7.3).
fn open_html(state: &mut State) -> Vec<Effect> {
    let Some(reader) = &state.reader else { return Vec::new() };
    let Some(thread) = &reader.thread else { return Vec::new() };
    let Some(message) = thread.messages.get(reader.cursor) else { return Vec::new() };
    match &message.body_html {
        Some(html) => vec![Effect::OpenHtml(html.clone())],
        None => {
            state.status = Some("No HTML part".to_string());
            Vec::new()
        }
    }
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
                let mut effects = vec![state.call(method::KEYMAP_GET, json!({}), Pending::Keymap)];
                // The scope's folder may be gone: choose again.
                let keep = match &state.scope {
                    Some(Scope::Folder { id }) => state.folder(*id).map(|_| state.scope.clone().unwrap()),
                    other => other.clone(),
                };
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
        Pending::Keymap => match serde_json::from_value::<nm_api::KeymapView>(value) {
            Ok(view) => {
                let error = view.error.as_ref().map(|e| format!("keymap.toml line {}: {}", e.line.unwrap_or(0), e.message));
                state.keymap = Some(Keymap::from_view(&view));
                if let Some(error) = error {
                    if state.last_keymap_error.as_deref() != Some(&error) {
                        state.last_keymap_error = Some(error.clone());
                        state.status = Some(error);
                    }
                }
                state.touch();
                Vec::new()
            }
            Err(e) => {
                state.status = Some(e.to_string());
                Vec::new()
            }
        },
        Pending::List { generation, first_page } => {
            if generation != state.list_generation {
                // A stale answer: the list of a scope already left.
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
        Event::AccountChanged { .. } => {
            state.dirty.accounts = true;
            state.dirty.folders = true;
        }
        Event::KeymapChanged {} => state.dirty.keymap = true,
        Event::ResyncRequired {} => state.dirty.all = true,
        Event::ImportProgress(status) => {
            state.status = Some(format!("Importing: {} messages", status.imported));
            state.touch();
        }
        Event::AccountError { error, .. } => {
            // Shown once per error (section 8.4).
            if state.last_account_error.as_ref() != Some(&error) {
                state.last_account_error = Some(error.clone());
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
        // The chain answers the rest: accounts → folders → keymap → list.
        effects.push(state.call(method::LIST_ACCOUNTS, json!({}), Pending::Accounts));
    } else if dirty.folders {
        effects.push(state.call(method::LIST_FOLDERS, json!({}), Pending::Folders));
    }
    if dirty.keymap {
        effects.push(state.call(method::KEYMAP_GET, json!({}), Pending::Keymap));
    }
    if dirty.list && !dirty.all && !dirty.accounts && !dirty.folders {
        if let Some(e) = state.load_list() {
            effects.push(e);
        }
    }
    if dirty.thread && !dirty.all && !dirty.accounts && !dirty.folders {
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
    let overlay = match &state.overlay {
        Overlay::None => json!("none"),
        Overlay::Menu { name, selected, .. } => json!({"kind": "menu", "menu": name, "menu_selected": selected}),
        Overlay::Picker(p) => json!({"kind": "picker", "picker": p.kind.kind_name(), "query": p.query, "entries": p.entries.len(), "selected_value": p.entries.get(p.selected).map(|(v, _)| v.clone())}),
        Overlay::Help => json!({"kind": "help"}),
    };
    json!({
        "screen": screen_json(state),
        "connection": conn_json(state),
        "status": state.status,
        "banner": state.banner,
        "overlay": overlay,
        "list": list_json(state),
        "selected": selected,
        "reader": reader_json(state),
        "layout": layout_json(state),
        "accounts": state.accounts.len(),
        "folders": state.folders.len(),
        "scope": scope_json(state),
        "pending": state.pending.len(),
    })
}

impl PickerKind {
    fn kind_name(&self) -> &'static str {
        match self {
            PickerKind::Accounts => "accounts",
        }
    }
}

fn screen_json(state: &State) -> Value {
    json!(match state.screen { Screen::Connecting => "connecting", Screen::App => "app" })
}

fn conn_json(state: &State) -> Value {
    json!(match state.connection { Connection::Connecting => "connecting", Connection::Connected => "connected", Connection::Lost => "lost" })
}

fn list_json(state: &State) -> Value {
    json!({"count": state.list.items.len(), "selected_index": state.list.selected, "has_next_page": state.list.next_cursor.is_some()})
}

fn reader_json(state: &State) -> Value {
    state.reader.as_ref().map(|r| json!({
        "open": true, "full": r.full, "thread_id": r.thread_id, "loaded": r.thread.is_some(),
        "subject": r.thread.as_ref().map(|t| t.subject.clone()), "messages": r.thread.as_ref().map(|t| t.messages.len()),
        "cursor": r.cursor, "scroll": r.scroll,
    })).unwrap_or(Value::Null)
}

fn layout_json(state: &State) -> Value {
    json!({
        "columns": match state.layout.columns { Columns::One => "one", Columns::Two => "two", Columns::Three => "three" },
        "list_rows": match state.layout.list_rows { ListRows::One => "one", ListRows::Three => "three" },
        "status_bar": match state.layout.status_bar { StatusBar::Bottom => "bottom", StatusBar::Top => "top", StatusBar::Hidden => "hidden" },
    })
}

fn scope_json(state: &State) -> Value {
    match &state.scope {
        None => Value::Null,
        Some(Scope::Folder { id }) => json!({"kind": "folder", "folder_id": id, "role": state.folder(*id).and_then(|f| f.role).map(|r| r.as_str().to_string())}),
        Some(Scope::All { role }) => json!({"kind": "all", "role": role.as_str()}),
        Some(Scope::Virtual { scope }) => json!({"kind": "virtual", "work": scope.work, "all_mail": scope.all_mail, "account_id": scope.account_id}),
    }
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

    fn folders() -> Value {
        fake::folders_json(vec![
            fake::folder(10, 1, Some(FolderRole::Inbox), "Inbox"),
            fake::folder(11, 1, Some(FolderRole::Archive), "Archive"),
            fake::folder(12, 1, Some(FolderRole::Quarantine), "Quarantine"),
        ])
    }

    /// The startup chain: accounts → folders (+keymap) → list → thread.
    fn booted() -> State {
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
        update(&mut st, ok(5, fake::thread_json(fake::thread_view(100, "Premier"))));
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
            view.messages = vec![
                fake::message(1, "Alice", Some("a"), vec![fake::segment("text", "aaa\nbbb", 0, false)], false),
                fake::message(2, "Moi", Some("b"), vec![fake::segment("text", "ccc", 0, false)], false),
            ];
            r.thread = Some(view);
        }
        update(&mut st, Input::Key(Key::ctrl('f')));
        assert!(st.reader.as_ref().unwrap().scroll > 0, "page down scrolls");
        update(&mut st, Input::Key(Key::ctrl('b')));
        assert_eq!(st.reader.as_ref().unwrap().scroll, 0);
        update(&mut st, Input::Key(Key::ctrl('j')));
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
        update(&mut st, Input::Key(Key::char('r'))); // compose.reply_all: phase 5
        assert_eq!(st.status.as_deref(), Some(strings::NOT_IN_TERMINAL));
        update(&mut st, Input::Key(Key::char('d'))); // mail.archive: phase 3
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
        assert_eq!(methods, vec![method::KEYMAP_GET, method::LIST_THREADS, method::GET_THREAD]);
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
