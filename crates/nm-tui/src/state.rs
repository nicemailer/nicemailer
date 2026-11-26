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
    AccountView, EverythingScope, Event, FolderList, FolderRole, FolderView, Items, ListThreadsParams, MoveThreadParams,
    MoveThreadsParams, Page, RpcError, SetThreadFlaggedParams, SetThreadSeenParams, SubscribeResult, ThreadFilter,
    ThreadInFolder, ThreadSort, ThreadSummary, ThreadView, UndoParams, WorkflowResult, error_code, method,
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
    Move { threads: Vec<(i64, Option<i64>)>, target: FolderRole },
    Seen { threads: Vec<i64>, seen: bool },
    Flagged { threads: Vec<i64>, flagged: bool },
    Undo { token: String },
    /// `search` (`/`, section 8.3): the query, to drop a stale answer.
    Search { query: String },
    /// `get_attachment` (section 7.3): `open` asks to open the file with the
    /// default app (local); otherwise it is saved to ~/Downloads.
    Attachment { id: i64, filename: String, open: bool },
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

/// A picker (`@`, `/`, `f`, `l`): a line of query on top, a filtered list
/// below (section 7.4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PickerState {
    pub kind: PickerKind,
    pub query: String,
    pub entries: Vec<(String, String)>,
    pub selected: usize,
    /// While editing the value of an attribute row (`f`): the attribute's
    /// key — the query line then holds the value, not a filter on the rows.
    pub editing: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickerKind {
    Accounts,
    /// `/`: the full-text search line (section 8.3); no rows, enter searches.
    Search,
    /// `f`: the attribute selector (ui.md, « Sélecteur d'attributs »).
    Attributes,
    /// `l`: the attachments of the open mail (section 7.3).
    Attachments,
}

/// What is open on top of the mail screen (section 7.4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Overlay {
    None,
    Menu { name: String, rows: Vec<MenuRow>, selected: usize },
    Picker(PickerState),
    Help,
    /// A question in the status bar with its answers and their letters
    /// (`y` / `n`): the confirmation of a suspect sender.
    Choice { question: String, action: Box<ChoiceAction> },
}

/// What a `y` answers: resend the move with `confirm_suspect`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChoiceAction {
    /// `(thread_id, from_folder_id)`.
    pub threads: Vec<(i64, Option<i64>)>,
    pub target: FolderRole,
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
    /// The marked threads (section 8.2); the grouped actions apply to them,
    /// or to the selected one when none is marked.
    pub marks: BTreeSet<i64>,
    /// The undo tokens of the session, last on top (`z`, section 8.2).
    pub undo_tokens: Vec<(String, String)>,
    /// The "read after one second" rule (ui.md, "Lecture"): armed when a
    /// mail is selected and shown, disarmed when it is left before.
    pub read: Option<ReadState>,
    /// The last `AccountError` shown, to show it once (section 8.4).
    last_account_error: Option<String>,
    /// The last keymap error shown, once (section 6.1).
    last_keymap_error: Option<String>,
    /// Whether the TUI runs on the Mac itself (not over SSH): the actions
    /// that touch the Mac's screen are local only (section 9). Set by the
    /// loop from `SSH_CONNECTION` / `SSH_TTY`.
    pub local: bool,
}

/// The state of the "read after one second" rule. `ticks` counts the
/// `Input::Tick`s (50 ms each in the loop, sent by hand in the tests): 20
/// ticks are one second.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadState {
    pub thread_id: i64,
    /// Whether the user selected this mail herself (j/k): an app-selected
    /// mail is only marked when the user leaves it after one second.
    pub by_user: bool,
    pub ticks: u32,
    /// One second elapsed: the mail is marked when left (app-selected) or
    /// was marked at once (user-selected).
    pub due: bool,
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
    /// window that merges the events (section 8.4), and the clock of the
    /// "read after one second" rule.
    Tick,
    /// A timer armed by an `Effect::Timer` fired (the one-second read rule).
    Timer,
    /// A (re)connection succeeded and the subscription is in place;
    /// `position` is where the event stream stands, `core` the handle the
    /// loop now calls on.
    Connected { core: std::sync::Arc<dyn crate::core::Core>, position: SubscribeResult },
    /// A connection attempt failed: the message is shown on the connecting
    /// screen, or in the banner once the app runs (section 10).
    ConnectFailed(String),
    /// The connection died (section 10).
    Lost,
    /// A message from an effect (a file saved, text copied, a file opened).
    Note(String),
}

impl std::fmt::Debug for Input {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Input::Key(k) => write!(f, "Key({})", k.to_canonical()),
            Input::Resize(w, h) => write!(f, "Resize({w}x{h})"),
            Input::Response { request, .. } => write!(f, "Response({request})"),
            Input::Event(e) => write!(f, "Event({e:?})"),
            Input::Tick => write!(f, "Tick"),
            Input::Timer => write!(f, "Timer"),
            Input::Connected { position, .. } => write!(f, "Connected({position:?})"),
            Input::ConnectFailed(m) => write!(f, "ConnectFailed({m})"),
            Input::Lost => write!(f, "Lost"),
            Input::Note(m) => write!(f, "Note({m})"),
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
    /// Open a file with the default application (local only, section 9);
    /// over SSH the state sends `SaveFile` instead.
    OpenPath(String),
    /// Copy a file into ~/Downloads, never overwriting (section 7.3).
    SaveFile { from: String, name: String },
    /// Copy text to the clipboard: `pbcopy` locally, OSC 52 over SSH
    /// (section 9).
    CopyText(String),
    /// Arm a one-second timer; it comes back as `Input::Timer`.
    Timer,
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
            marks: BTreeSet::new(),
            undo_tokens: Vec::new(),
            read: None,
            last_account_error: None,
            last_keymap_error: None,
            local: true,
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

/// The mail selected after one leaves the list: the next one still listed,
/// never the head (`docs/geek-ui.md`, `AppModel.successor`). Same function,
/// same cases as the app's.
pub fn successor(selected: Option<i64>, previous: &[i64], listed: &[i64]) -> Option<i64> {
    let ids: std::collections::BTreeSet<i64> = listed.iter().copied().collect();
    if let Some(sel) = selected {
        // Still listed: it stays selected (docs/geek-ui.md, AppModel.successor).
        if ids.contains(&sel) {
            return Some(sel);
        }
        if let Some(index) = previous.iter().position(|&p| p == sel) {
            if let Some(after) = previous[index + 1..].iter().find(|p| ids.contains(p)) {
                return Some(*after);
            }
            if let Some(before) = previous[..index].iter().rev().find(|p| ids.contains(p)) {
                return Some(*before);
            }
        }
    }
    listed.first().copied()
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
        Input::Timer => on_timer(state),
        Input::Response { request, result } => on_response(state, request, result),
        Input::Key(key) => on_key(state, key),
        Input::Note(message) => {
            // A message from an effect (a file saved, text copied…).
            state.status = Some(message);
            state.touch();
            Vec::new()
        }
    }
}

/// A key press, routed through the keymap (section 6.1): the context chain of
/// what is open, most precise first. `esc` is reserved: it goes back, like in
/// the app.
fn on_key(state: &mut State, key: Key) -> Vec<Effect> {
    state.touch();
    // Reserved keys (section 6.2): `alt-q` quits everywhere, and `q` does too
    // when no keymap is loaded yet (the connecting screen). With a keymap, `q`
    // quits through the `normal` context, and an open menu takes the key before
    // `normal` (`menu.move` binds `q` to `move.quarantine` there).
    if key == Key::alt('q') || (key == Key::char('q') && state.keymap.is_none()) {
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
    if key == Key::parse("esc").unwrap() {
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
        Overlay::None => on_mail_key(state, key),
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
        return move_threads(state, &action.threads, action.target, true);
    }
    if key == Key::char('n') {
        state.overlay = Overlay::None;
        state.status = Some("Not moved".to_string());
    }
    Vec::new()
}

/// `esc`: back, like in the app — close the overlay, else the full-screen
/// mail in `v1`, else clear the status message.
fn on_esc(state: &mut State) -> Vec<Effect> {
    match &state.overlay {
        Overlay::None => {
            if state.list.query.is_some() {
                // esc leaves the search results, back to the folder's list
                // (section 8.3).
                state.list.query = None;
                state.status = None;
                return state.load_list().into_iter().collect();
            }
            if state.layout.columns == Columns::One {
                if let Some(reader) = &mut state.reader {
                    reader.full = false;
                }
            }
            if !state.marks.is_empty() {
                // Escape unmarks (section 8.2).
                let n = state.marks.len();
                state.marks.clear();
                state.status = Some(format!("{n} marks removed"));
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
                return vec![state.call(method::SEARCH, json!({ "query": query, "limit": 100 }), Pending::Search { query })];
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
    let (kind, editing, query) = match &mut state.overlay {
        Overlay::Picker(p) => {
            edit(&mut p.query);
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
        // `/` is a pure line: no rows, enter searches.
        PickerKind::Search => Vec::new(),
        // `f`: the rows of the attribute selector, ranked by the query.
        PickerKind::Attributes => crate::filter::attribute_rows(&state.list.filter, query),
        // `l`: the attachments of the open mail, filtered on the name.
        PickerKind::Attachments => attachment_entries(state)
            .into_iter()
            .filter(|(name, _)| query.is_empty() || crate::filter::fold(name).contains(&crate::filter::fold(query)))
            .collect(),
    }
}

/// The rows of the attachments picker (`l`): one per file of the open
/// conversation, with its size (section 7.3).
fn attachment_entries(state: &State) -> Vec<(String, String)> {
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
    state.reader.as_ref()?.thread.as_ref()?.messages.iter().flat_map(|m| &m.attachments).find(|a| a.id == id).map(|a| a.filename.clone().unwrap_or_else(|| format!("attachment-{id}")))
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
                    p.selected = 0;
                    p.entries = crate::filter::attribute_rows(&state.list.filter, "");
                }
                return state.load_list().into_iter().collect();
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
    state.load_list().into_iter().collect()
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
            state.load_list().into_iter().collect()
        }
        // Search and attributes are handled in `on_picker_key` (the search
        // line has no row to choose; the selector stays open).
        PickerKind::Search | PickerKind::Attributes => Vec::new(),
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
            state.overlay = Overlay::Picker(PickerState { kind: PickerKind::Accounts, query: String::new(), entries: picker_entries(state, PickerKind::Accounts, ""), selected: 0, editing: None });
            Vec::new()
        }
        "picker.search" => {
            state.overlay = Overlay::Picker(PickerState { kind: PickerKind::Search, query: String::new(), entries: Vec::new(), selected: 0, editing: None });
            Vec::new()
        }
        "picker.attributes" => {
            let entries = crate::filter::attribute_rows(&state.list.filter, "");
            state.overlay = Overlay::Picker(PickerState { kind: PickerKind::Attributes, query: String::new(), entries, selected: 0, editing: None });
            Vec::new()
        }
        "picker.links" => {
            let entries = attachment_entries(state);
            if entries.is_empty() {
                state.status = Some(strings::NO_ATTACHMENTS.to_string());
                return Vec::new();
            }
            state.overlay = Overlay::Picker(PickerState { kind: PickerKind::Attachments, query: String::new(), entries, selected: 0, editing: None });
            Vec::new()
        }
        "sender.card_or_copy" => {
            // No Contacts screen in the v1: the copy half of the action
            // copies the address of the message under the reader's cursor
            // (section 9).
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
                // Opened in the whole window: marked read at once
                // (geek-ui.md, "When a mail becomes read").
                if let Some(t) = state.selected() {
                    let id = t.id;
                    let quarantine = is_quarantine_thread(state, t);
                    if !quarantine {
                        effects.push(state.call(
                            method::SET_THREAD_SEEN,
                            json!({ "thread_id": id, "seen": true }),
                            Pending::Seen { threads: vec![id], seen: true },
                        ));
                    }
                }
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
                if let Some(t) = state.selected() {
                    let id = t.id;
                    if !is_quarantine_thread(state, t) {
                        effects.push(state.call(
                            method::SET_THREAD_SEEN,
                            json!({ "thread_id": id, "seen": true }),
                            Pending::Seen { threads: vec![id], seen: true },
                        ));
                    }
                }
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
        "list.mark_down" => {
            mark_and_move(state, 1)
        }
        "list.mark_up" => {
            mark_and_move(state, -1)
        }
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
        a if a.starts_with("move.") => {
            let role = FolderRole::parse(&a[5..]);
            match role {
                Some(role) if quarantine_listed(state) => move_selected(state, role),
                Some(role) => move_selected(state, role),
                None => Vec::new(),
            }
        }
        a if quarantine_refused(a) && quarantine_listed(state) => {
            state.status = Some(strings::QUARANTINE_REFUSED.to_string());
            Vec::new()
        }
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
    let mut effects = arm_read_timer(state, true);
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

/// Whether the listed folder is Quarantine.
fn quarantine_listed(state: &State) -> bool {
    state.scope_role() == Some(FolderRole::Quarantine)
}

/// The actions refused in Quarantine (ui.md, "Quarantine"): a mail there is
/// only moved or flagged.
fn quarantine_refused(action: &str) -> bool {
    matches!(
        action,
        "mail.toggle_seen" | "mail.mark_seen" | "picker.tag" | "picker.group" | "compose.reply_all" | "compose.reply_sender" | "compose.forward" | "menu.save"
    )
}

/// The threads a grouped action applies to: the marks, or the selected one.
fn action_threads(state: &State) -> Vec<(i64, Option<i64>)> {
    let rows: Vec<&ThreadSummary> = if state.marks.is_empty() {
        state.selected().into_iter().collect()
    } else {
        state.list.items.iter().filter(|t| state.marks.contains(&t.id)).collect()
    };
    rows.iter().map(|t| (t.id, Some(t.folder_id))).collect()
}

/// `m`: the move menu shows only the targets the core allows from the
/// current folder (`move_targets`, dossiers.md, "Cibles proposées"). In
/// Quarantine it opens nothing: the targets are direct keys there.
fn open_move_menu(state: &mut State) -> Vec<Effect> {
    if quarantine_listed(state) {
        let keys: Vec<String> = state
            .keymap
            .as_ref()
            .and_then(|k| k.menu("move"))
            .map(|m| m.entries.iter().map(|e| e.key.to_canonical()).collect())
            .unwrap_or_default();
        state.status = Some(format!("In Quarantine, move with the target keys: {}", keys.join(" ")));
        return Vec::new();
    }
    let targets: Vec<FolderRole> = match &state.scope {
        Some(Scope::Folder { id }) => state.folder(*id).map(|f| f.move_targets.clone()).unwrap_or_default(),
        _ => state.menu_folders().iter().flat_map(|f| f.move_targets.clone()).collect(),
    };
    let key_of = |action: &str| state.keymap.as_ref()?.menu("move")?.entries.iter().find(|e| e.action == action).map(|e| e.key);
    let rows: Vec<MenuRow> = targets
        .iter()
        .filter_map(|role| {
            let action = format!("move.{}", role.as_str());
            key_of(&action).map(|key| MenuRow { key, action, label: crate::keymap::action_label(&format!("goto.{}", role.as_str())) })
        })
        .collect();
    if rows.is_empty() {
        state.status = Some("Nothing to move to from here".to_string());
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
fn move_threads(state: &mut State, threads: &[(i64, Option<i64>)], target: FolderRole, confirm: bool) -> Vec<Effect> {
    let as_params: Vec<ThreadInFolder> = threads.iter().map(|(id, from)| ThreadInFolder { thread_id: *id, from_folder_id: *from }).collect();
    if threads.len() == 1 {
        let t = &as_params[0];
        Some(state.call(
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
        ))
        .into_iter()
        .collect()
    } else {
        Some(state.call(
            method::MOVE_THREADS,
            serde_json::to_value(MoveThreadsParams { threads: as_params, target, confirm_suspect: confirm, auth_policy: None }).unwrap(),
            Pending::Move { threads: threads.to_vec(), target },
        ))
        .into_iter()
        .collect()
    }
}

/// `z`: undo the last move, with the token the core returned.
fn undo_last(state: &mut State) -> Vec<Effect> {
    let Some((token, _)) = state.undo_tokens.pop() else {
        state.status = Some("Nothing to undo".to_string());
        return Vec::new();
    };
    let effect = state.call(method::UNDO, serde_json::to_value(UndoParams { token: token.clone() }).unwrap(), Pending::Undo { token });
    vec![effect]
}

/// `u` (toggle) / `U` (mark read), on the marks or the selected thread.
fn set_seen(state: &mut State, seen: Option<bool>) -> Vec<Effect> {
    if quarantine_listed(state) {
        state.status = Some(strings::QUARANTINE_REFUSED.to_string());
        return Vec::new();
    }
    let threads = action_threads(state);
    if threads.is_empty() {
        return Vec::new();
    }
    let ids: Vec<i64> = threads.iter().map(|t| t.0).collect();
    let seen = seen.unwrap_or_else(|| {
        // toggle: the selected thread's current state
        !state.selected().map(|t| t.unread_count > 0).unwrap_or(false)
    });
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
    let threads = action_threads(state);
    if threads.is_empty() {
        return Vec::new();
    }
    let ids: Vec<i64> = threads.iter().map(|t| t.0).collect();
    let flagged = !state.selected().map(|t| t.is_flagged).unwrap_or(false);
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

/// `J` / `K`: mark the mail under the cursor and move.
fn mark_and_move(state: &mut State, delta: i32) -> Vec<Effect> {
    if let Some(t) = state.selected() {
        let id = t.id;
        state.marks.insert(id);
        let n = state.marks.len();
        state.status = Some(strings::marked(n));
    }
    move_selection(state, delta)
}

/// Whether the reader shows the selected mail's content: `v2`/`v3` always,
/// `v1` only when opened full-screen (geek-ui.md, "When a mail becomes
/// read").
fn reader_visible(state: &State) -> bool {
    state.layout.columns != Columns::One || state.reader.as_ref().map(|r| r.full).unwrap_or(false)
}

/// Whether a thread is in Quarantine (never marked read by viewing it,
/// wherever it is listed — ui.md, "Quarantine").
fn is_quarantine_thread(state: &State, row: &ThreadSummary) -> bool {
    state.folder(row.folder_id).and_then(|f| f.role) == Some(FolderRole::Quarantine)
}

/// Arms the "read after one second" timer for the selected mail, after
/// settling the previous one (an app-selected mail is marked when left
/// after one second, a user-selected one at once).
fn arm_read_timer(state: &mut State, by_user: bool) -> Vec<Effect> {
    let mut effects = Vec::new();
    // Leaving the previous selection.
    if let Some(prev) = state.read.take() {
        if prev.due && !prev.by_user && state.selected().map(|t| t.id) != Some(prev.thread_id) {
            if let Some(row) = state.list.items.iter().find(|t| t.id == prev.thread_id) {
                if !is_quarantine_thread(state, row) {
                    effects.push(state.call(
                        method::SET_THREAD_SEEN,
                        json!({ "thread_id": prev.thread_id, "seen": true }),
                        Pending::Seen { threads: vec![prev.thread_id], seen: true },
                    ));
                }
            }
        }
    }
    if let Some(row) = state.selected().cloned() {
        if !is_quarantine_thread(state, &row) && reader_visible(state) {
            state.read = Some(ReadState { thread_id: row.id, by_user, ticks: 0, due: false });
            effects.push(Effect::Timer);
        } else {
            state.read = None;
        }
    }
    effects
}

/// The one-second timer fired.
fn on_timer(state: &mut State) -> Vec<Effect> {
    let current = state.selected().map(|t| t.id);
    let Some(read) = &mut state.read else { return Vec::new() };
    // Still on the same mail?
    if current != Some(read.thread_id) {
        return Vec::new();
    }
    // The one-second timer fired while still on the mail: one second elapsed.
    read.due = true;
    if read.by_user {
        // A mail the user selected and kept one second is marked read
        // (ui.md, "Lecture").
        let id = read.thread_id;
        state.read = None;
        return vec![state.call(
            method::SET_THREAD_SEEN,
            json!({ "thread_id": id, "seen": true }),
            Pending::Seen { threads: vec![id], seen: true },
        )];
    }
    // An app-selected mail is only marked when left after one second
    // (arm_read_timer); the flag is enough here.
    Vec::new()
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
    // A suspect sender: the question asks before moving
    // (CONFIRMATION_REQUIRED, section 8.2).
    if error.code == error_code::CONFIRMATION_REQUIRED {
        if let Pending::Move { threads, target } = &pending {
            let addr = error.data.as_ref().and_then(|d| d.get("addr")).and_then(|a| a.as_str()).unwrap_or("");
            let verdict = error.data.as_ref().and_then(|d| d.get("verdict")).and_then(|a| a.as_str()).unwrap_or("");
            state.overlay = Overlay::Choice {
                question: format!("Probable spoofing of {addr} (verdict {verdict}): move anyway? y/n"),
                action: Box::new(ChoiceAction { threads: threads.clone(), target: *target }),
            };
            state.touch();
            return Vec::new();
        }
    }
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
                    let previous: Vec<i64> = state.list.items.iter().map(|t| t.id).collect();
                    let listed: Vec<i64> = state.list.items.iter().map(|t| t.id).collect();
                    if first_page {
                        // The selected mail left the list: the next one still
                        // present, never the head (successor, section 7.2).
                        let next = successor(selected_id, &previous, &listed);
                        state.list.selected = next.and_then(|id| state.list.items.iter().position(|t| t.id == id)).unwrap_or(0);
                    } else if let Some(id) = selected_id {
                        if let Some(pos) = state.list.items.iter().position(|t| t.id == id) {
                            state.list.selected = pos;
                        }
                    }
                    state.touch();
                    let mut effects = arm_read_timer(state, false);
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
        Pending::Move { threads, target } => {
            // `move_threads` answers a `MoveThreadsResult` (a `WorkflowResult`
            // with the batch details); parse the original value for both, the
            // suspects are not part of `WorkflowResult`.
            let batch: Option<nm_api::MoveThreadsResult> = serde_json::from_value(value.clone()).ok();
            match serde_json::from_value::<WorkflowResult>(value) {
            Ok(result) => {
                // The undo token, for `z` (section 8.2).
                if let Some(token) = &result.undo {
                    let folder = crate::keymap::action_label(&format!("goto.{}", target.as_str()));
                    let desc = if threads.len() == 1 {
                        let subject = state.list.items.iter().find(|t| t.id == threads[0].0).map(|t| t.subject.clone()).unwrap_or_default();
                        strings::moved_one(&subject, &folder)
                    } else {
                        strings::moved_many(threads.len(), &folder)
                    };
                    state.undo_tokens.push((token.clone(), desc.clone()));
                    state.status = Some(desc);
                }
                // A batch: the threads left aside (suspects) are said in a
                // question; the moved ones leave the list at the next event.
                if let Some(batch) = batch {
                    if !batch.suspects.is_empty() && threads.len() > 1 {
                        let n = batch.suspects.len();
                        let left: Vec<(i64, Option<i64>)> = threads.iter().filter(|t| batch.suspects.iter().any(|s| s.thread_id == t.0)).copied().collect();
                        state.overlay = Overlay::Choice {
                            question: format!("{n} sender(s) suspected of spoofing, left in place: move them anyway? y/n"),
                            action: Box::new(ChoiceAction { threads: left, target }),
                        };
                    }
                }
                state.dirty.list = true;
                state.touch();
                Vec::new()
            }
            Err(e) => {
                state.status = Some(e.to_string());
                Vec::new()
            }
            }
        }
        Pending::Seen { threads, seen } => {
            // Optimistic: the rows show the new state at once (ui.md,
            // "Actions groupées"); the events confirm.
            for t in &mut state.list.items {
                if threads.contains(&t.id) {
                    t.unread_count = if seen { 0 } else { t.message_count };
                }
            }
            if let Some(reader) = &mut state.reader {
                if threads.contains(&reader.thread_id) {
                    if let Some(thread) = &mut reader.thread {
                        for m in &mut thread.messages {
                            m.is_seen = seen;
                        }
                    }
                }
            }
            state.touch();
            Vec::new()
        }
        Pending::Flagged { threads, flagged } => {
            for t in &mut state.list.items {
                if threads.contains(&t.id) {
                    t.is_flagged = flagged;
                }
            }
            if let Some(reader) = &mut state.reader {
                if threads.contains(&reader.thread_id) {
                    if let Some(thread) = &mut reader.thread {
                        for m in &mut thread.messages {
                            m.is_flagged = flagged;
                        }
                    }
                }
            }
            state.touch();
            Vec::new()
        }
        Pending::Search { query } => {
            if state.list.query.as_deref() != Some(query.as_str()) {
                return Vec::new(); // a stale search: the query changed since
            }
            match serde_json::from_value::<nm_api::SearchResult>(value) {
                Ok(result) => {
                    // The hits become the rows of the list, so selecting,
                    // opening and moving work as in a folder list.
                    state.list.items = result.items.iter().filter_map(hit_summary).collect();
                    state.list.next_cursor = None;
                    state.list.request = None;
                    state.list.selected = 0;
                    state.status = Some(strings::search_query(&query));
                    state.touch();
                    let mut effects = arm_read_timer(state, false);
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
        Pending::Attachment { filename, open, .. } => match serde_json::from_value::<nm_api::AttachmentFileView>(value) {
            Ok(file) => {
                if open {
                    vec![Effect::OpenPath(file.path)]
                } else {
                    // The core's safe name when it gives one, else the name
                    // the sender gave.
                    let name = if file.filename.is_empty() { filename } else { file.filename };
                    vec![Effect::SaveFile { from: file.path, name }]
                }
            }
            Err(e) => {
                state.status = Some(e.to_string());
                Vec::new()
            }
        },
        Pending::Undo { .. } => {
            state.status = Some(strings::UNDONE.to_string());
            state.dirty.list = true;
            state.touch();
            Vec::new()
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
    // The clock of the read rule: 20 ticks of 50 ms are one second.
    let current = state.selected().map(|t| t.id);
    if let Some(read) = &mut state.read {
        if current == Some(read.thread_id) {
            read.ticks += 1;
            if read.ticks >= 20 {
                read.due = true;
            }
        }
    }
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
            "has_attachments": t.has_attachments,
            "folder_id": t.folder_id,
        })
    });
    let overlay = match &state.overlay {
        Overlay::None => json!("none"),
        Overlay::Menu { name, selected, .. } => json!({"kind": "menu", "menu": name, "menu_selected": selected}),
        Overlay::Picker(p) => json!({"kind": "picker", "picker": p.kind.kind_name(), "query": p.query, "entries": p.entries.len(), "selected_value": p.entries.get(p.selected).map(|(v, _)| v.clone())}),
        Overlay::Help => json!({"kind": "help"}),
        Overlay::Choice { question, .. } => json!({"kind": "choice", "question": question}),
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
        "marks": state.marks.len(),
        "undo": state.undo_tokens.len(),
        "search": state.list.query,
        "filter": serde_json::to_value(&state.list.filter).unwrap_or(Value::Null),
    })
}

/// A search hit as a list row: the thread it belongs to, so selecting,
/// opening and moving a result work as in a folder list (section 8.3).
fn hit_summary(hit: &nm_api::SearchHit) -> Option<ThreadSummary> {
    let id = hit.thread_id?;
    let who = hit.from_name.clone().or(hit.from_addr.clone()).unwrap_or_default();
    Some(ThreadSummary {
        id,
        subject: hit.subject.clone(),
        participants: vec![who.clone()],
        correspondent: Some(who),
        correspondent_kind: None,
        last_is_mine: false,
        // The highlight's `[` `]` markers are stripped: the row shows plain
        // text.
        snippet: Some(hit.highlight.replace(['[', ']'], "")),
        date_last_received: hit.date_received,
        message_count: 1,
        unread_count: 0,
        is_flagged: false,
        has_attachments: false,
        returned_from: None,
        reply_target: None,
        folder_id: hit.folder_id,
        date_last_modified: hit.date_received,
        tags: Vec::new(),
    })
}

impl PickerKind {
    fn kind_name(&self) -> &'static str {
        match self {
            PickerKind::Accounts => "accounts",
            PickerKind::Search => "search",
            PickerKind::Attributes => "attributes",
            PickerKind::Attachments => "attachments",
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
        "attachments": r.thread.as_ref().map(|t| t.messages.iter().map(|m| m.attachments.len()).sum::<usize>()).unwrap_or(0),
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
        assert!(effects.contains(&Effect::Timer));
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
        // A reload where 101 is gone: the successor of 101 in [100, 101] still
        // listed is… 100 is before it, so the last before: 100.
        let effects = update(&mut st, Input::Key(Key::alt('r')));
        let req = match &effects[0] { Effect::Call { request, .. } => *request, _ => panic!() };
        update(&mut st, ok(req, fake::page(vec![fake::thread(100, "Premier", 1, 10), fake::thread(102, "Troisième", 0, 10)], None)));
        assert_eq!(st.list.selected, 0, "101 left: back to the one before it, not the head 102");
        assert_eq!(st.selected().unwrap().id, 100);
    }

    #[test]
    fn the_one_second_rule_marks_a_user_selected_mail() {
        let mut st = booted();
        // j selects 101 by the user: the timer is armed.
        let effects = update(&mut st, Input::Key(Key::char('j')));
        assert!(effects.contains(&Effect::Timer));
        assert_eq!(st.read.as_ref().unwrap().thread_id, 101);
        assert!(st.read.as_ref().unwrap().by_user);
        // 20 ticks of 50 ms = one second.
        for _ in 0..20 {
            update(&mut st, Input::Tick);
        }
        let effects = update(&mut st, Input::Timer);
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
        let effects = update(&mut st, Input::Timer);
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
        let effects = update(&mut st, Input::Timer);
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
        data.insert("addr".into(), json!("alice@example.fr"));
        data.insert("verdict".into(), json!("fail"));
        update(&mut st, Input::Response { request: req, result: Err(RpcError { code: 1005, message: "confirmation required".into(), data: Some(Value::Object(data)) }) });
        let Overlay::Choice { question, .. } = &st.overlay else { panic!("question open") };
        assert!(question.contains("alice@example.fr"));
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
            "moved_threads": [100], "refused": [], "suspects": [{"thread_id": 101, "addr": "b@x.fr", "verdict": "fail"}]
        })));
        assert!(matches!(&st.overlay, Overlay::Choice { .. }));
        assert_eq!(st.status.as_deref(), Some("2 threads moved to Archive"));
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
                  "subject": "La facture", "from_name": "Alice", "from_addr": "alice@example.fr",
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
        type_str(&mut st, "-@acme.fr");
        update(&mut st, Input::Key(Key::parse("enter").unwrap()));
        assert_eq!(st.list.filter.not_from, vec!["@acme.fr".to_string()]);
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
        let effects = update(&mut st, Input::Key(Key::parse("ctrl-c").unwrap()));
        assert!(matches!(&effects[0], Effect::CopyText(a) if a == "alice@example.fr"));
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
