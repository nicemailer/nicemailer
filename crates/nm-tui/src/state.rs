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
    AccountView, AddressView, AfterSend, CreateDraftParams, DraftIdParams, DraftKind, EverythingScope, Event, FolderList,
    FolderRole, FolderView, Items, ListThreadsParams, MoveThreadParams, MoveThreadsParams, Page, RpcError,
    SendDraftParams, SetThreadFlaggedParams, SetThreadSeenParams, SubscribeResult, ThreadFilter, ThreadInFolder,
    ThreadSort, ThreadSummary, ThreadView, UndoParams, UpdateDraftParams, WorkflowResult, error_code, method,
};
use serde_json::{Value, json};

use crate::keymap::{self, Keymap};
use crate::keys::{Key, KeyCode};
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
    /// A refresh in progress (section 8.4): the rows asked again, page after
    /// page, up to `refill_target`; they replace `items` at once when all are
    /// in, so that the list never jumps back to its first page and the
    /// successor of a mail that left is computed against the rows shown.
    pub refill: Option<Vec<ThreadSummary>>,
    pub refill_target: usize,
    /// How many rows were dropped at the head of the list to keep it under
    /// [`MAX_ROWS`] (section 7.2): going back above them reloads them.
    pub dropped: usize,
}

/// The most rows the list keeps (section 7.2): beyond, the farthest from the
/// selection (the head, since rows are added at the end) are forgotten, and
/// asked again when the selection goes back up to them.
pub const MAX_ROWS: usize = 5_000;

/// How a list is (re)loaded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListLoad {
    /// Another list (a folder, an account, a search left): its first page,
    /// the first mail selected (section 7.2).
    Open,
    /// The same list again, after events or a move (section 8.4): every row
    /// loaded so far is asked again, the selected mail keeps its place or
    /// goes to its successor.
    Refresh,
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
    /// Whether every message is unfolded, quotes included
    /// (`reader.toggle_all`, `T`: "show / hide quotes, signatures, folded
    /// mails").
    pub all_unfolded: bool,
}

/// What a request in flight was for, so that a stale answer (the list of a
/// scope already left, the conversation of a mail already left) is ignored
/// (section 5.3).
#[derive(Debug, Clone, PartialEq)]
pub enum Pending {
    Accounts,
    /// `list_folders`; `chain` goes on with the keymap and the list (the
    /// startup and a resync), else only the folders are refreshed (their
    /// counts after a `FolderChanged`).
    Folders { chain: bool },
    Keymap,
    /// `generation` is the list's: a response of an older generation is
    /// dropped. `first_page` says whether the answer replaces the rows
    /// (open) or appends to them (next page); `load` whether it opens a list
    /// or refreshes it (a refresh collects its pages in `ListState::refill`).
    List { generation: u64, first_page: bool, load: ListLoad },
    Thread { thread_id: i64 },
    Move { threads: Vec<(i64, Option<i64>)>, target: FolderRole },
    Seen { threads: Vec<i64>, seen: bool },
    Flagged { threads: Vec<i64>, flagged: bool },
    Undo { token: String },
    /// `search` (`/`, section 8.3): the query, to drop a stale answer;
    /// `refresh` when the same search runs again after events (the
    /// selection keeps its mail).
    Search { query: String, refresh: bool },
    /// `get_attachment` (section 7.3): `open` asks to open the file with the
    /// default app (local); otherwise it is saved to ~/Downloads.
    Attachment { id: i64, filename: String, open: bool },
    /// `prepare_draft` (section 8.5): writes nothing; the answer is a
    /// proposal (`id` 0) or the existing draft.
    PrepareDraft { kind: DraftKind, reply_to: Option<i64>, quote_header: String },
    /// `create_draft`; `send` / `close`: the send (or the close, into
    /// Drafts) follows as soon as the row exists.
    CreateDraft { kind: DraftKind, reply_to: Option<i64>, quote_header: String, send: bool, close: bool, after_send: Option<AfterSend> },
    /// `update_draft`: `then_send` chains the send after the save; the file
    /// is deleted once the core has acknowledged its content; `body` is the
    /// body saved, which becomes the draft's known body.
    UpdateDraft { then_send: Option<Option<AfterSend>>, delete_file: Option<String>, body: Option<String> },
    /// `discard_draft`: the file of the draft, if any, goes once the core
    /// has abandoned it (the text stays in memory for `z`).
    Discard { delete_file: Option<String> },
    SendDraft { after_send: Option<AfterSend> },
    /// `cancel_send`; `parked` is the reply screen to reopen (`None` for a
    /// reply found already in its delay by `r`).
    CancelSend { id: i64, parked: Option<Box<crate::compose::ComposeState>> },
    /// `parse_addresses` on the pending text of an address line (8.5);
    /// `then` continues (send, or close) once the line is committed.
    Parse { field: crate::compose::ComposeField, then: Option<Box<ParseThen>> },
    /// `suggest_recipients` from the typed text (8.5): `query` is the text
    /// it was asked for, so that the answer for an older prefix, arriving
    /// late, is dropped.
    Suggest { field: crate::compose::ComposeField, query: String },
    /// `list_senders`, for the `alt-f` picker of the reply screen.
    Senders,
    Other,
}

/// A send in its cancellation delay: the reply screen is parked, and `z`
/// cancels it (section 8.5).
#[derive(Debug, Clone, PartialEq)]
pub struct SendingState {
    pub draft_id: i64,
    pub send_at: i64,
    /// The reply screen to reopen on `z`; `None` when the send was found
    /// already in its delay (`r` on a mail whose reply is leaving).
    pub parked: Option<Box<crate::compose::ComposeState>>,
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
    /// The cursor in the query line, in characters (`line.rs`).
    pub cursor: usize,
}

impl PickerState {
    /// A picker on its rows, with an empty query.
    pub fn new(kind: PickerKind, entries: Vec<(String, String)>) -> PickerState {
        PickerState { kind, query: String::new(), entries, selected: 0, editing: None, cursor: 0 }
    }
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
    /// `alt-f` on the reply screen: the addresses the mail can be sent
    /// from (`list_senders`, reponse.md, section 4 ter).
    Senders,
}

/// What is open on top of the mail screen (section 7.4).
#[derive(Debug, Clone, PartialEq)]
pub enum Overlay {
    None,
    Menu { name: String, rows: Vec<MenuRow>, selected: usize },
    Picker(PickerState),
    Help,
    /// A question in the status bar with its answers and their letters
    /// (`y` / `n`): the confirmation of a suspect sender.
    Choice { question: String, action: Box<ChoiceAction> },
}

/// What `z` undoes (section 8.2, 8.5).
#[derive(Debug, Clone, PartialEq)]
pub enum UndoEntry {
    Move { token: String, desc: String },
    /// A draft abandoned with alt-esc: `z` restores it, text included, with
    /// `prepare_draft` and its `body` (section 8.5).
    DiscardedDraft { kind: DraftKind, reply_to: Option<i64>, quote_header: String, body: String },
}

/// What a `y` answers on a question (`choice` overlay).
#[derive(Debug, Clone, PartialEq)]
pub enum ChoiceAction {
    /// Resend the move with `confirm_suspect` (section 8.2).
    Move {
        /// `(thread_id, from_folder_id)`.
        threads: Vec<(i64, Option<i64>)>,
        target: FolderRole,
    },
    /// Restore an unsaved draft file found in `tui-drafts/` (section 8.5).
    OrphanFile { path: String },
}

/// A menu of the filing after sending (reponse.md, section 8): from
/// `alt-shift-enter`, the choice sends; from the After field (reachable in
/// any terminal, where `alt-shift-enter` may arrive as `alt-enter`), it only
/// sets the filing.
pub const AFTER_SEND_MENU: &str = "after_send";
pub const AFTER_CHOOSE_MENU: &str = "after_choose";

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
    /// What `z` can undo, a stack for the session: a move's token, or a
    /// draft abandoned (its text is kept in memory, section 8.5).
    pub undo_tokens: Vec<UndoEntry>,
    /// The reply screen, when open: it replaces the reader (section 8.5).
    pub compose: Option<crate::compose::ComposeState>,
    /// A send in its cancellation delay (section 8.5): `z` cancels it.
    pub sending: Option<SendingState>,
    /// The draft files found in `tui-drafts/` at startup: (file stem, path,
    /// mtime), to propose a recovery (section 8.5). The stem names the draft
    /// (`ComposeState::file_stem`): its id, or for a proposal its kind and
    /// the message answered (`reply_all-1234`), `new` for a new mail.
    pub orphan_files: Vec<(String, String, i64)>,
    /// Unsaved texts read back from orphan files, by file stem, applied when
    /// that draft (or that same proposal) opens (section 8.5).
    pub orphan_bodies: HashMap<String, String>,
    /// The private directory of the draft files (`tui-drafts/`, 0700, files
    /// 0600), next to `tui-state.json` (section 8.5); the loop sets it from
    /// the data directory.
    pub drafts_dir: std::path::PathBuf,
    /// The "read after one second" rule (ui.md, "Lecture"): armed when a
    /// mail is selected and shown, disarmed when it is left before.
    pub read: Option<ReadState>,
    /// The number of the last one-second timer armed: a timer that fires
    /// carries its number, and only the last one counts.
    timer_seq: u64,
    /// Whether the terminal accepted the kitty keyboard protocol (set by the
    /// loop): without it, some keys are ambiguous (section 6.3).
    pub enhancements: bool,
    /// The synchronizations in progress (`SyncProgress`), by account and
    /// stage, for the status bar as in the app; `ticks` is the clock of the
    /// last event, to forget a stage the core no longer speaks of.
    pub sync: Vec<SyncActivity>,
    /// The clock of the TUI in ticks of 50 ms (`Input::Tick`), for what
    /// expires (the sync activities).
    pub ticks: u64,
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
    /// Whether the user selected this mail themselves (j/k): an app-selected
    /// mail is only marked when the user leaves it after one second.
    pub by_user: bool,
    /// The number of the timer armed for this mail: a timer of an earlier
    /// selection, firing late, is ignored.
    pub timer: u64,
    /// One second elapsed: the mail is marked when left (app-selected) or
    /// was marked at once (user-selected).
    pub due: bool,
}

/// One synchronization in progress (`SyncProgress`, the app's
/// `SyncActivity`): one per account and stage.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncActivity {
    pub account_id: i64,
    pub folder_id: Option<i64>,
    /// `headers` or `bodies`.
    pub stage: String,
    pub done: u64,
    pub total: u64,
    /// `State::ticks` when it came.
    pub at: u64,
}

/// Without an event for this long (in ticks of 50 ms: 30 s), a sync activity
/// is taken as ended, as in the app (the core sends one every 250–500 ms
/// while it works).
pub const SYNC_STALE_TICKS: u64 = 600;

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
    /// The clock tick: 50 ms in the real loop, sent by hand in the tests: the
    /// window that merges the events (section 8.4).
    Tick,
    /// A timer armed by an `Effect::Timer` fired (the one-second read rule),
    /// with the number it was armed with.
    Timer(u64),
    /// Text pasted in the terminal (bracketed paste): typed into the line
    /// that has the keys, at once, rather than key by key.
    Paste(String),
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
    /// The editor exited; `content` is the file read by the loop (`None`:
    /// unreadable) — `update` stays pure, the file is read outside.
    EditorDone { path: String, content: Option<String> },
    /// Answer to `Effect::ReadFile`.
    FileContent { path: String, content: Option<String> },
    /// Answer to `Effect::ScanDraftFiles`: `(path, mtime in Unix seconds)`.
    DraftFiles { files: Vec<(String, i64)> },
}

impl std::fmt::Debug for Input {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Input::Key(k) => write!(f, "Key({})", k.to_canonical()),
            Input::Resize(w, h) => write!(f, "Resize({w}x{h})"),
            Input::Response { request, .. } => write!(f, "Response({request})"),
            Input::Event(e) => write!(f, "Event({e:?})"),
            Input::Tick => write!(f, "Tick"),
            Input::Timer(n) => write!(f, "Timer({n})"),
            Input::Paste(t) => write!(f, "Paste({} chars)", t.chars().count()),
            Input::Connected { position, .. } => write!(f, "Connected({position:?})"),
            Input::ConnectFailed(m) => write!(f, "ConnectFailed({m})"),
            Input::Lost => write!(f, "Lost"),
            Input::Note(m) => write!(f, "Note({m})"),
            Input::EditorDone { path, .. } => write!(f, "EditorDone({path})"),
            Input::FileContent { path, .. } => write!(f, "FileContent({path})"),
            Input::DraftFiles { files } => write!(f, "DraftFiles({} files)", files.len()),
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
    /// Open the body file in `$VISUAL` / `$EDITOR`: the loop renders the
    /// terminal, runs the editor on the file (written with `content`), takes
    /// the terminal back, and answers with `Input::EditorDone` (section 8.5).
    EditFile { path: String, content: String },
    /// Read a draft file (orphan recovery), answered by `Input::FileContent`.
    ReadFile { path: String },
    /// Delete a draft file, once the core has acknowledged its content.
    DeleteFile { path: String },
    /// List `tui-drafts/` (orphan files), answered by `Input::DraftFiles`.
    ScanDraftFiles,
    /// Arm a one-second timer; it comes back as `Input::Timer` with this
    /// number.
    Timer(u64),
    /// Suspend like vim (`ctrl-z`, section 5.4): the loop renders the
    /// terminal and stops the process until `fg`.
    Suspend,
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
            compose: None,
            sending: None,
            orphan_files: Vec::new(),
            orphan_bodies: HashMap::new(),
            drafts_dir: nm_api::paths::default_data_dir().join("tui-drafts"),
            read: None,
            timer_seq: 0,
            enhancements: true,
            sync: Vec::new(),
            ticks: 0,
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
    fn list_params(&self, cursor: Option<String>, limit: u32) -> Option<Value> {
        let scope = self.scope.clone()?;
        let mut params = scope.params(cursor, limit, self.list.sort, &self.list.filter);
        if let Scope::All { role } = &scope {
            params["folder_ids"] = json!(self.listed_folder_ids_of(*role));
            params["folder_id"] = Value::Null;
        }
        Some(params)
    }

    /// The folders of a role in every account (the unified view "all").
    fn listed_folder_ids_of(&self, role: FolderRole) -> Vec<i64> {
        self.folders.iter().filter(|f| f.role == Some(role)).map(|f| f.id).collect()
    }

    /// Whether a change in `folder_ids` concerns the list shown (section
    /// 8.4: a `ThreadChanged` "dont un folder_id est listé"). A virtual
    /// folder and a search mix folders: every change may concern them.
    pub fn lists_any_of(&self, folder_ids: &[i64]) -> bool {
        if self.list.query.is_some() {
            return true;
        }
        match &self.scope {
            Some(Scope::Folder { id }) => folder_ids.contains(id),
            Some(Scope::All { role }) => {
                let listed = self.listed_folder_ids_of(*role);
                folder_ids.iter().any(|f| listed.contains(f))
            }
            Some(Scope::Virtual { .. }) => true,
            None => false,
        }
    }

    /// Loads the current list: its first page (`Open`), or every row loaded
    /// so far again (`Refresh`, section 8.4). Bumps the generation, so that
    /// the answers of an older load are dropped. A search is run again
    /// rather than replaced by the folder's list.
    pub fn load_list(&mut self, load: ListLoad) -> Option<Effect> {
        let target = (self.list.dropped + self.list.items.len()).min(self.list.dropped + MAX_ROWS);
        self.load_list_to(load, target)
    }

    /// The selection went back up to the first row kept, with rows
    /// forgotten above it (section 7.2: "redemandées au besoin"): the list
    /// is asked again from its head down to a few screens below the
    /// selection — the rows far below are the ones forgotten now.
    fn reload_above(&mut self) -> Option<Effect> {
        let target = self.list.dropped + 3 * self.list_height() as usize;
        self.load_list_to(ListLoad::Refresh, target)
    }

    fn load_list_to(&mut self, load: ListLoad, target: usize) -> Option<Effect> {
        if let Some(query) = self.list.query.clone() {
            let refresh = load == ListLoad::Refresh;
            let effect = self.call(method::SEARCH, json!({ "query": query, "limit": SEARCH_LIMIT }), Pending::Search { query, refresh });
            if let Effect::Call { request, .. } = &effect {
                self.list.request = Some(*request);
            }
            return Some(effect);
        }
        let (limit, target) = match load {
            ListLoad::Open => (self.page_limit(), 0),
            // The rows above the selection that were dropped count too: the
            // refresh starts at the head of the list.
            ListLoad::Refresh => (self.page_limit().max(target.min(nm_api::MAX_LIMIT as usize) as u32), target),
        };
        let params = self.list_params(None, limit)?;
        self.list_generation += 1;
        // The rows already shown stay until the new ones arrive: no blank
        // list on a reload.
        self.list.request = None;
        if load == ListLoad::Open {
            self.list.refill = None;
            self.list.dropped = 0;
        } else {
            self.list.refill = Some(Vec::new());
            self.list.refill_target = target;
        }
        let request = self.next_request;
        self.next_request += 1;
        self.list.request = Some(request);
        self.pending.insert(request, Pending::List { generation: self.list_generation, first_page: true, load });
        Some(Effect::Call { request, method: method::LIST_THREADS, params })
    }

    /// Opens another list: the marks of the previous one go (section 8.2),
    /// and its first page is asked.
    fn open_list(&mut self) -> Option<Effect> {
        if !self.marks.is_empty() {
            self.marks.clear();
            self.status = Some(strings::MARKS_CLEARED.to_string());
        }
        self.list.selected = 0;
        self.load_list(ListLoad::Open)
    }

    /// Asks the next page, when the selection comes within a screen of the
    /// end (section 7.2). Not during a refresh, which asks its own pages.
    fn load_next_page(&mut self) -> Option<Effect> {
        let cursor = self.list.next_cursor.clone()?;
        if self.list.request.is_some() || self.list.refill.is_some() || self.list.query.is_some() {
            return None;
        }
        let params = self.list_params(Some(cursor), self.page_limit())?;
        let request = self.next_request;
        self.next_request += 1;
        self.list.request = Some(request);
        self.pending.insert(request, Pending::List { generation: self.list_generation, first_page: false, load: ListLoad::Open });
        Some(Effect::Call { request, method: method::LIST_THREADS, params })
    }

    /// Keeps the list under [`MAX_ROWS`]: the rows farthest from the
    /// selection — the head, as rows are added at the end — are forgotten
    /// (section 7.2), and `dropped` remembers how many, so that going back
    /// up reloads them.
    fn cap_rows(&mut self) {
        let len = self.list.items.len();
        if len <= MAX_ROWS {
            return;
        }
        // Keep a screen above the selection.
        let keep_above = self.list_height() as usize;
        let excess = (len - MAX_ROWS).min(self.list.selected.saturating_sub(keep_above));
        if excess == 0 {
            return;
        }
        self.list.items.drain(..excess);
        self.list.selected -= excess;
        self.list.dropped += excess;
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

/// How many hits `search` returns (section 8.3).
pub const SEARCH_LIMIT: u32 = 100;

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
            let first = state.screen == Screen::Connecting || state.keymap.is_none();
            state.screen = Screen::App;
            state.connection = Connection::Connected;
            state.banner = None;
            state.connect_message = String::new();
            if position.replayed && !first {
                // The core replays what was missed during the cut
                // (`evenements.md`, section 4): the events bring their own
                // reloads; only what was in flight at the cut is asked again.
                state.dirty.list = true;
                state.dirty.thread = true;
                state.dirty.folders = true;
            } else {
                state.dirty = Dirty { all: true, ..Default::default() };
            }
            state.touch();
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
            state.list.refill = None;
            if let Some(reader) = &mut state.reader {
                reader.request = None;
            }
            // A send whose answer was lost: the reply screen stays, its keys
            // work again (the core tells, at the reconnection, if it left).
            if let Some(c) = &mut state.compose {
                c.sending = false;
            }
            // What the reconnection reloads depends on the replay
            // (`Input::Connected`).
            state.touch();
            Vec::new()
        }
        Input::Event(event) => {
            on_event(state, event);
            Vec::new()
        }
        Input::Tick => on_tick(state),
        Input::Timer(timer) => on_timer(state, timer),
        Input::Paste(text) => on_paste(state, &text),
        Input::Response { request, result } => on_response(state, request, result),
        Input::Key(key) => on_key(state, key),
        Input::Note(message) => {
            // A message from an effect (a file saved, text copied…).
            state.status = Some(message);
            state.touch();
            Vec::new()
        }
        Input::EditorDone { path, content } => on_editor_done(state, &path, content),
        Input::FileContent { path, content } => on_file_content(state, &path, content),
        Input::DraftFiles { files } => on_draft_files(state, files),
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
        // The reply screen replaces the reader: its keys go to it (8.5).
        Overlay::None if state.compose.is_some() => on_compose_key(state, key),
        Overlay::None => on_mail_key(state, key),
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
fn on_paste(state: &mut State, text: &str) -> Vec<Effect> {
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
            let (_, line) = c.line_mut(f);
            crate::line::insert(line, &mut cursor, &text);
            c.cursor = cursor;
            commit_address_line(state, f, None)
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
            ChoiceAction::Move { threads, target } => move_threads(state, &threads, target, true),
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
                state.status = Some("Not moved".to_string());
                Vec::new()
            }
            // Discard the unsaved file: it is deleted (section 8.5), and
            // the next one, if any, is proposed.
            ChoiceAction::OrphanFile { path } => {
                state.orphan_files.retain(|(_, p, _)| p != &path);
                propose_next_orphan(state);
                vec![Effect::DeleteFile { path }]
            }
        };
    }
    Vec::new()
}

/// `esc`: back, like in the app — close the overlay, else the full-screen
/// mail in `v1`, else clear the status message.
fn on_esc(state: &mut State) -> Vec<Effect> {
    match &state.overlay {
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
                return close_compose(state);
            }
            if state.list.query.is_some() {
                // esc leaves the search results, back to the folder's list
                // (section 8.3).
                state.list.query = None;
                state.status = None;
                state.reader = None;
                return state.open_list().into_iter().collect();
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
                state.reader = None;
                return state.open_list().into_iter().collect();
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
    state.open_list().into_iter().collect()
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
            state.open_list().into_iter().collect()
        }
        PickerKind::Senders => {
            // Choose the address the mail is sent from (section 4 ter).
            if let Some((account_id, addr)) = action.strip_prefix("sender.").and_then(|s| s.split_once(':')).and_then(|(a, addr)| a.parse::<i64>().ok().map(|a| (a, addr.to_string()))) {
                if let Some(c) = &mut state.compose {
                    let name = c.senders.iter().find(|s| s.addr == addr).and_then(|s| s.name.clone());
                    c.from = AddressView { addr, name };
                    let _ = account_id;
                }
                return save_compose_field(state);
            }
            Vec::new()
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
    // In Quarantine, the actions on a mail other than moving and flagging
    // are refused first, whatever arm below would run them (ui.md,
    // "Quarantine").
    if quarantine_refused(action) && quarantine_listed(state) {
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
            let entries = picker_entries(state, PickerKind::Accounts, "");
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
            let entries = attachment_entries(state);
            if entries.is_empty() {
                state.status = Some(strings::NO_ATTACHMENTS.to_string());
                return Vec::new();
            }
            state.overlay = Overlay::Picker(PickerState::new(PickerKind::Attachments, entries));
            Vec::new()
        }
        "compose.reply_all" => start_reply(state, DraftKind::ReplyAll, None, None, String::new()),
        "compose.reply_sender" => start_reply(state, DraftKind::ReplySender, None, None, String::new()),
        "compose.forward" => start_reply(state, DraftKind::Forward, None, None, String::new()),
        "compose.new" => start_reply(state, DraftKind::New, None, None, String::new()),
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
            state.open_list().into_iter().collect()
        }
        "view.sort_modified" => {
            state.list.sort = ThreadSort::Modified;
            state.open_list().into_iter().collect()
        }
        a if a.starts_with("goto.") => goto(state, a),
        "list.down" => move_selection(state, 1),
        "list.up" => move_selection(state, -1),
        "list.half_page_down" => move_selection(state, state.list_height() as i32 / 2),
        "list.half_page_up" => move_selection(state, -(state.list_height() as i32 / 2)),
        "mail.open" => {
            // In Drafts, enter reopens the draft, as `r` does (reponse.md,
            // section 5): `prepare_draft` finds it by the message replied to.
            if state.scope_role() == Some(FolderRole::Drafts) {
                return start_reply(state, DraftKind::ReplyAll, None, None, String::new());
            }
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
                let page = reader_page(state);
                scroll_reader(state, page)
            }
        }
        "reader.page_down" => {
            let page = reader_page(state);
            scroll_reader(state, page)
        }
        "reader.page_up" => {
            let page = reader_page(state);
            scroll_reader(state, -page)
        }
        "message.next" => move_cursor(state, 1),
        "message.previous" => move_cursor(state, -1),
        "reader.toggle_all" => {
            // Every message unfolded and the hidden quotes shown, or back
            // (`docs/thread-display.md`).
            if let Some(reader) = &mut state.reader {
                reader.all_unfolded = !reader.all_unfolded;
                state.status = Some(if reader.all_unfolded { strings::QUOTES_SHOWN } else { strings::QUOTES_HIDDEN }.to_string());
            }
            clamp_reader_scroll(state);
            Vec::new()
        }
        "reader.skip_quoted" => skip_quoted(state),
        "view.toggle_html" => open_html(state),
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
                send_draft(state, Some(after))
            } else {
                if let Some(c) = &mut state.compose {
                    c.after_send = Some(after);
                }
                Vec::new()
            }
        }
        a if a.starts_with("move.") => match FolderRole::parse(&a[5..]) {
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
        state.list.query = None;
        state.reader = None;
        state.open_list().into_iter().collect()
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
    // Back at the first row kept, with rows forgotten above: asked again.
    if new == 0 && state.list.dropped > 0 && state.list.refill.is_none() {
        if let Some(e) = state.reload_above() {
            effects.push(e);
        }
    }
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

/// Scrolls the reader by `delta` rows as drawn (section 7.3): the rows
/// after wrapping, so that a page is a page of the screen and a long
/// paragraph is never skipped.
fn scroll_reader(state: &mut State, delta: i32) -> Vec<Effect> {
    if let Some(reader) = &mut state.reader {
        reader.scroll = (reader.scroll as i32 + delta).max(0) as u16;
    }
    clamp_reader_scroll(state);
    state.touch();
    Vec::new()
}

/// Keeps the reader's scroll within its rows: the last page ends on the
/// last row.
fn clamp_reader_scroll(state: &mut State) {
    let (width, height) = crate::view::reader_size(state);
    let rows = crate::view::reader_layout(state, width).lines.len();
    if let Some(reader) = &mut state.reader {
        let max = rows.saturating_sub(height as usize) as u16;
        reader.scroll = reader.scroll.min(max);
    }
}

/// A page of the reader: its height, less one row kept for the context.
fn reader_page(state: &State) -> i32 {
    let (_, height) = crate::view::reader_size(state);
    (height as i32 - 1).max(1)
}

/// `message.next` / `message.previous`: the reader's cursor, scrolled into
/// view.
fn move_cursor(state: &mut State, delta: i32) -> Vec<Effect> {
    let Some(reader) = &mut state.reader else { return Vec::new() };
    let Some(thread) = &reader.thread else { return Vec::new() };
    let len = thread.messages.len();
    if len == 0 {
        return Vec::new();
    }
    reader.cursor = (reader.cursor as i32 + delta).clamp(0, len as i32 - 1) as usize;
    let cursor = reader.cursor;
    let (width, height) = crate::view::reader_size(state);
    let layout = crate::view::reader_layout(state, width);
    if let (Some(row), Some(reader)) = (layout.message_rows.get(cursor).copied(), &mut state.reader) {
        let (top, bottom) = (reader.scroll as usize, reader.scroll as usize + height as usize);
        if row < top || row >= bottom {
            reader.scroll = row as u16;
        }
    }
    clamp_reader_scroll(state);
    Vec::new()
}

/// `S` (`reader.skip_quoted`): to the text after the next quote below the
/// top of the reader (`docs/thread-display.md`).
fn skip_quoted(state: &mut State) -> Vec<Effect> {
    let (width, _) = crate::view::reader_size(state);
    let layout = crate::view::reader_layout(state, width);
    let Some(reader) = &mut state.reader else { return Vec::new() };
    let top = reader.scroll as usize;
    match layout.after_quote_rows.iter().find(|&&r| r > top) {
        Some(&row) => reader.scroll = row as u16,
        None => state.status = Some(strings::NO_MORE_QUOTES.to_string()),
    }
    clamp_reader_scroll(state);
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
    clamp_reader_scroll(state);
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
            state.status = Some(strings::NO_HTML.to_string());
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
    // The targets the core allows from the folder listed: in "all", from
    // the folders of that role (the same in every account); in a virtual
    // folder, which mixes folders, from the selected mail's own folder.
    let mut targets: Vec<FolderRole> = match &state.scope {
        Some(Scope::Folder { id }) => state.folder(*id).map(|f| f.move_targets.clone()).unwrap_or_default(),
        Some(Scope::All { role }) => state.folders.iter().find(|f| f.role == Some(*role)).map(|f| f.move_targets.clone()).unwrap_or_default(),
        Some(Scope::Virtual { .. }) | None => {
            let folder = state.selected().map(|t| t.folder_id);
            folder.and_then(|id| state.folder(id)).map(|f| f.move_targets.clone()).unwrap_or_default()
        }
    };
    // A target appears once, in the core's order. Rust note: `retain` keeps
    // the elements for which the closure returns `true`; the closure may
    // change what it captured (`seen`), hence `FnMut`.
    let mut seen = Vec::new();
    targets.retain(|t| if seen.contains(t) { false } else { seen.push(*t); true });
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
    // A send in its cancellation delay comes first: `z` cancels it and
    // reopens the reply screen (section 8.5).
    if let Some(sending) = state.sending.take() {
        return vec![state.call(
            method::CANCEL_SEND,
            serde_json::to_value(DraftIdParams { id: sending.draft_id }).unwrap(),
            Pending::CancelSend { id: sending.draft_id, parked: sending.parked },
        )];
    }
    let Some(entry) = state.undo_tokens.pop() else {
        state.status = Some("Nothing to undo".to_string());
        return Vec::new();
    };
    match entry {
        UndoEntry::Move { token, .. } => {
            let effect = state.call(method::UNDO, serde_json::to_value(UndoParams { token: token.clone() }).unwrap(), Pending::Undo { token });
            vec![effect]
        }
        UndoEntry::DiscardedDraft { kind, reply_to, quote_header, body } => start_reply(state, kind, reply_to, Some(body), quote_header),
    }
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
            state.timer_seq += 1;
            let timer = state.timer_seq;
            state.read = Some(ReadState { thread_id: row.id, by_user, timer, due: false });
            effects.push(Effect::Timer(timer));
        } else {
            state.read = None;
        }
    }
    effects
}

/// A one-second timer fired. Only the timer of the current selection
/// counts: `j` at 0 s then `j` at 0.6 s arm two timers, and the first one,
/// firing at 1 s, must not mark the second mail read after 0.4 s.
fn on_timer(state: &mut State, timer: u64) -> Vec<Effect> {
    let current = state.selected().map(|t| t.id);
    let Some(read) = &mut state.read else { return Vec::new() };
    if read.timer != timer || current != Some(read.thread_id) {
        return Vec::new();
    }
    // One second elapsed on this mail.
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

/// What continues after an address line was committed (section 8.5).
#[derive(Debug, Clone, PartialEq)]
pub enum ParseThen {
    Send(Option<AfterSend>),
    Close,
}

/// `r` / `R` / `F` / `c` (and the `z` restore of an abandoned draft):
/// `prepare_draft` writes nothing, the reply screen opens on its proposal
/// (section 8.5). `restore_body` is the text of an abandoned draft.
fn start_reply(state: &mut State, kind: DraftKind, reply_to: Option<i64>, restore_body: Option<String>, quote_header: String) -> Vec<Effect> {
    // The message answered: the one under the reader's cursor, else the
    // latest of the open conversation.
    let message = if kind == DraftKind::New {
        None
    } else {
        state
            .reader
            .as_ref()
            .and_then(|r| r.thread.as_ref().and_then(|t| t.messages.get(r.cursor).or(t.messages.last())))
            .map(|m| (m.id, m.from_name.clone(), m.from_addr.clone(), m.date_sent))
    };
    let reply_to = reply_to.or_else(|| message.as_ref().map(|m| m.0));
    if kind != DraftKind::New && reply_to.is_none() {
        state.status = Some(if kind == DraftKind::Forward { "No mail to forward" } else { "No mail to answer" }.to_string());
        return Vec::new();
    }
    let header = if quote_header.is_empty() {
        message.map(|(_, n, a, d)| crate::compose::quote_header(n.as_deref(), a.as_deref(), d)).unwrap_or_default()
    } else {
        quote_header
    };
    let params = serde_json::to_value(CreateDraftParams { kind, reply_to, account: None, quote_header: header.clone(), body: restore_body, body_format: None }).unwrap();
    vec![state.call(method::PREPARE_DRAFT, params, Pending::PrepareDraft { kind, reply_to, quote_header: header })]
}

/// A key on the reply screen: the `compose` context chain (with `line_edit`
/// first in a line), plus the editing of the fields (section 8.5). `e` /
/// enter on the body opens the editor — a terminal-specific key, the app
/// edits inline.
fn on_compose_key(state: &mut State, key: Key) -> Vec<Effect> {
    let Some(c) = &state.compose else { return Vec::new() };
    // A send is being handed to the core: the screen waits for its answer
    // (Esc now would close a draft that is leaving).
    if c.sending {
        state.status = Some(strings::SEND_IN_PROGRESS.to_string());
        return Vec::new();
    }
    // The body field: `e` or enter opens the external editor (section 8.5).
    // A formatted draft (HTML, written in the app) is read-only here.
    if c.field == crate::compose::ComposeField::Body && (key == Key::char('e') || key == Key::enter()) {
        if c.draft.body_format == "html" {
            state.status = Some(strings::FORMATTED_DRAFT.to_string());
            return Vec::new();
        }
        return open_editor(state);
    }
    // The After field: enter chooses the filing, without sending.
    if c.field == crate::compose::ComposeField::After && key == Key::enter() {
        return open_after_send_menu(state, AFTER_CHOOSE_MENU);
    }
    let in_line = c.field == crate::compose::ComposeField::Subject || c.field.is_address();
    let chain = if in_line { keymap::chain("compose_line") } else { keymap::chain("compose") };
    let action = state.keymap.as_ref().and_then(|km| km.action(chain, key)).map(str::to_string);
    match action.as_deref() {
        Some("compose.send") => send_draft(state, None),
        Some("compose.file_and_send") => open_after_send_menu(state, AFTER_SEND_MENU),
        Some("compose.abandon") => abandon_draft(state),
        Some("compose.from") => open_from_picker(state),
        Some("compose.bcc") => {
            if let Some(c) = &mut state.compose {
                c.show_bcc = !c.show_bcc;
            }
            Vec::new()
        }
        Some("compose.next_field") => switch_field(state, true),
        Some("compose.previous_field") => switch_field(state, false),
        // Excluded from the v1 (section 4): said so, not an error.
        Some("compose.toggle_plain") | Some("compose.attach") | Some("compose.paste") | Some("compose.paste_plain") => {
            state.status = Some(strings::NOT_IN_TERMINAL.to_string());
            Vec::new()
        }
        Some(a) if in_line && a.starts_with("line.") => {
            let a = a.to_string();
            edit_line(state, &a);
            Vec::new()
        }
        _ => edit_compose_field(state, key),
    }
}

/// A `line_edit` action on the active line of the reply screen.
fn edit_line(state: &mut State, action: &str) {
    let Some(c) = &mut state.compose else { return };
    let mut cursor = c.cursor;
    let known = match c.field {
        crate::compose::ComposeField::Subject => crate::line::apply(action, &mut c.subject, &mut cursor),
        f if f.is_address() => {
            let (_, text) = c.line_mut(f);
            crate::line::apply(action, text, &mut cursor)
        }
        _ => true,
    };
    c.cursor = cursor;
    if !known {
        state.status = Some(strings::NOT_IN_TERMINAL.to_string());
    }
}

/// `tab` / `shift-tab`: the next / previous field, saving the one left
/// when it changed (reponse.md, section 6: saved when leaving the field).
fn switch_field(state: &mut State, next: bool) -> Vec<Effect> {
    let effects = save_compose_field(state);
    if let Some(c) = &mut state.compose {
        let show_bcc = c.show_bcc;
        let field = if next { c.field.next(show_bcc) } else { c.field.prev(show_bcc) };
        c.focus(field);
        c.suggestions.clear();
        c.sugg_field = None;
    }
    effects
}

/// Plain keys in the active field: text in the address lines and the
/// subject (with its case, at the cursor), suggestions and commits in the
/// address lines.
fn edit_compose_field(state: &mut State, key: Key) -> Vec<Effect> {
    let Some(c) = &state.compose else { return Vec::new() };
    let field = c.field;
    match field {
        crate::compose::ComposeField::Body => {
            state.status = Some(strings::EDIT_BODY_HINT.to_string());
            return Vec::new();
        }
        crate::compose::ComposeField::From | crate::compose::ComposeField::After => {
            state.status = Some(strings::no_command(&key.to_canonical()));
            return Vec::new();
        }
        _ => {}
    }
    // The arrows, home, end, del: the line's own keys.
    if let Some(action) = crate::line::native_action(key) {
        edit_line(state, action);
        return Vec::new();
    }
    if field == crate::compose::ComposeField::Subject {
        let c = state.compose.as_mut().unwrap();
        if let Some(text) = key.typed_text() {
            crate::line::insert(&mut c.subject, &mut c.cursor, &text);
        } else if key == (Key { code: KeyCode::Backspace, mods: 0 }) {
            crate::line::backspace(&mut c.subject, &mut c.cursor);
        } else if key == Key::enter() {
            return switch_field(state, true);
        }
        return Vec::new();
    }
    // An address line (To / Cc / Bcc).
    if key == Key::parse("down").unwrap() || key == Key::parse("up").unwrap() {
        let c = state.compose.as_mut().unwrap();
        if !c.suggestions.is_empty() {
            let n = c.suggestions.len();
            if key == Key::parse("down").unwrap() {
                c.sugg_selected = (c.sugg_selected + 1) % n;
            } else {
                c.sugg_selected = (c.sugg_selected + n - 1) % n;
            }
        }
        return Vec::new();
    }
    if key == Key::enter() {
        let c = state.compose.as_ref().unwrap();
        // A suggestion is open: enter takes the highlighted one.
        if c.sugg_field == Some(field) && !c.suggestions.is_empty() {
            let picked = c.suggestions[c.sugg_selected].clone();
            let c = state.compose.as_mut().unwrap();
            if !c.is_recipient(&picked.addr) {
                let (line, text) = c.line_mut(field);
                line.push(picked);
                text.clear();
                c.cursor = 0;
            } else {
                state.status = Some(strings::ALREADY_RECIPIENT.to_string());
            }
            let c = state.compose.as_mut().unwrap();
            c.suggestions.clear();
            c.sugg_field = None;
            return save_compose_field(state);
        }
        return commit_address_line(state, field, None);
    }
    if key == Key::char(',') || key == Key::char(';') {
        return commit_address_line(state, field, None);
    }
    let c = state.compose.as_mut().unwrap();
    let mut cursor = c.cursor;
    let (line, text) = c.line_mut(field);
    if key == (Key { code: KeyCode::Backspace, mods: 0 }) {
        if !crate::line::backspace(text, &mut cursor) && text.is_empty() {
            if let Some(last) = line.pop() {
                // ⌫ in an empty line takes the last address back into the
                // line (reponse.md, section 6).
                *text = format_addr(&last);
                cursor = crate::line::len(text);
            }
        }
    } else if let Some(typed) = key.typed_text() {
        crate::line::insert(text, &mut cursor, &typed);
    } else {
        return Vec::new();
    }
    let query = text.clone();
    c.cursor = cursor;
    // Suggest from the first letter (section 8.5).
    if !query.trim().is_empty() {
        return vec![state.call(method::SUGGEST_RECIPIENTS, json!({ "query": query, "limit": 8 }), Pending::Suggest { field, query })];
    }
    c.suggestions.clear();
    c.sugg_field = None;
    Vec::new()
}

/// `enter`, `,` or `;` on an address line: `parse_addresses` makes an
/// address of the typed text (reponse.md, section 6); `then` continues
/// after the commit (send, close).
fn commit_address_line(state: &mut State, field: crate::compose::ComposeField, then: Option<ParseThen>) -> Vec<Effect> {
    let text = state.compose.as_ref().map(|c| c.line(field).1.to_string()).unwrap_or_default();
    if text.trim().is_empty() {
        return Vec::new();
    }
    vec![state.call(method::PARSE_ADDRESSES, json!({ "text": text }), Pending::Parse { field, then: then.map(Box::new) })]
}

/// `e` on the body: the editor opens on the draft file in `tui-drafts/`
/// (0700 dir, 0600 file), the loop renders the terminal around it.
fn open_editor(state: &mut State) -> Vec<Effect> {
    let Some(c) = &mut state.compose else { return Vec::new() };
    let path = c.body_file_path(&state.drafts_dir).to_string_lossy().into_owned();
    let content = c.body.clone();
    c.body_file = Some(path.clone());
    vec![Effect::EditFile { path, content }]
}

/// The editor exited. The text is what counts, compared with the draft's
/// body the core knows (section 8.5):
/// - the same: nothing to save, and the file goes — an `r` quit without
///   writing leaves no "unsaved text" behind;
/// - different: `create_draft` the first time (a proposal has `id` 0),
///   `update_draft` with the known revision after. The file is deleted only
///   once the core acknowledged it; a refused revision keeps it.
fn on_editor_done(state: &mut State, path: &str, content: Option<String>) -> Vec<Effect> {
    let Some(c) = &mut state.compose else { return Vec::new() };
    if c.body_file.as_deref() != Some(path) {
        return Vec::new();
    }
    let Some(content) = content else {
        state.status = Some(strings::DRAFT_FILE_UNREADABLE.to_string());
        return Vec::new();
    };
    c.body = content;
    if c.body == c.draft.body {
        c.body_file = None;
        return vec![Effect::DeleteFile { path: path.to_string() }];
    }
    let (kind, reply_to, quote_header, id, revision) = (c.kind, c.reply_to, c.quote_header.clone(), c.draft.id, c.draft.revision);
    let body = c.body.clone();
    if id == 0 {
        let params = serde_json::to_value(CreateDraftParams { kind, reply_to, account: None, quote_header: quote_header.clone(), body: Some(body), body_format: None }).unwrap();
        vec![state.call(method::CREATE_DRAFT, params, Pending::CreateDraft { kind, reply_to, quote_header, send: false, close: false, after_send: None })]
    } else {
        let params = serde_json::to_value(UpdateDraftParams { id, revision, body: Some(body.clone()), ..Default::default() }).unwrap();
        vec![state.call(method::UPDATE_DRAFT, params, Pending::UpdateDraft { then_send: None, delete_file: Some(path.to_string()), body: Some(body) })]
    }
}

/// esc on the reply screen: the draft is kept — closed into Drafts when it
/// exists, created first when something was written on a proposal
/// (section 8.5). The body file is never deleted here: it is deleted when a
/// save of its text is acknowledged, so one still there holds a text the
/// core does not have (a refused revision, a save that failed) and is
/// proposed again at the next opening.
fn close_compose(state: &mut State) -> Vec<Effect> {
    let mut effects = save_compose_field(state);
    let pending = state.compose.as_ref().map(|c| c.pending_text()).unwrap_or_default();
    if !pending.trim().is_empty() {
        let field = state.compose.as_ref().unwrap().field;
        effects.push(state.call(method::PARSE_ADDRESSES, json!({ "text": pending }), Pending::Parse { field, then: Some(Box::new(ParseThen::Close)) }));
        return effects;
    }
    let Some(c) = state.compose.take() else { return effects };
    if c.draft.id == 0 {
        if c.is_dirty() {
            let params = serde_json::to_value(CreateDraftParams {
                kind: c.kind,
                reply_to: c.reply_to,
                account: None,
                quote_header: c.quote_header.clone(),
                body: Some(c.body.clone()),
                body_format: None,
            })
            .unwrap();
            effects.push(state.call(method::CREATE_DRAFT, params, Pending::CreateDraft { kind: c.kind, reply_to: c.reply_to, quote_header: c.quote_header.clone(), send: false, close: true, after_send: None }));
        } else {
            // A proposal left without anything written leaves nothing.
            state.status = Some(strings::NOTHING_WRITTEN.to_string());
        }
    } else {
        // A body the core does not have yet (an unsaved text restored, a
        // save that failed): saved before the close — the two requests reach
        // the core in this order (`core.rs`).
        if c.body != c.draft.body && !c.conflict && c.draft.body_format != "html" {
            let params = serde_json::to_value(UpdateDraftParams { id: c.draft.id, revision: c.draft.revision, body: Some(c.body.clone()), ..Default::default() }).unwrap();
            effects.push(state.call(method::UPDATE_DRAFT, params, Pending::UpdateDraft { then_send: None, delete_file: c.body_file.clone(), body: None }));
        }
        effects.push(state.call(method::CLOSE_DRAFT, serde_json::to_value(DraftIdParams { id: c.draft.id }).unwrap(), Pending::Other));
        state.status = Some(if c.conflict { strings::UNSAVED_FILE_KEPT } else { strings::DRAFT_KEPT }.to_string());
    }
    effects
}

/// `alt-esc`: abandon the draft (`discard_draft`); `z` restores it during
/// the session, text included (section 8.5). Its file goes once the core
/// has abandoned it: an abandoned draft must not come back at the next
/// start as an "unsaved text".
fn abandon_draft(state: &mut State) -> Vec<Effect> {
    let Some(c) = state.compose.take() else { return Vec::new() };
    let file = c.body_file.clone().or_else(|| {
        let p = c.body_file_path(&state.drafts_dir);
        p.exists().then(|| p.to_string_lossy().into_owned())
    });
    if c.draft.id == 0 {
        state.status = Some(strings::NOTHING_WRITTEN.to_string());
        return file.map(|path| vec![Effect::DeleteFile { path }]).unwrap_or_default();
    }
    state.undo_tokens.push(UndoEntry::DiscardedDraft { kind: c.kind, reply_to: c.reply_to, quote_header: c.quote_header.clone(), body: c.body.clone() });
    state.status = Some(strings::DRAFT_DISCARDED.to_string());
    vec![state.call(method::DISCARD_DRAFT, serde_json::to_value(DraftIdParams { id: c.draft.id }).unwrap(), Pending::Discard { delete_file: file })]
}

/// Saves the field left (its line committed and the header fields) when it
/// changed since the draft was loaded (reponse.md, section 6).
fn save_compose_field(state: &mut State) -> Vec<Effect> {
    let Some(c) = &state.compose else { return Vec::new() };
    if c.draft.id == 0 {
        return Vec::new();
    }
    let mut p = UpdateDraftParams { id: c.draft.id, revision: c.draft.revision, ..Default::default() };
    if c.to != c.draft.to {
        p.to = Some(c.to.clone());
    }
    if c.cc != c.draft.cc {
        p.cc = Some(c.cc.clone());
    }
    if c.bcc != c.draft.bcc {
        p.bcc = Some(c.bcc.clone());
    }
    if c.subject != c.draft.subject {
        p.subject = Some(c.subject.clone());
    }
    if c.from != c.draft.from {
        if let Some(s) = c.senders.iter().find(|s| s.addr == c.from.addr) {
            p.from = Some(nm_api::DraftSender { account_id: s.account_id, addr: s.addr.clone() });
        }
    }
    if p.to.is_none() && p.cc.is_none() && p.bcc.is_none() && p.subject.is_none() && p.from.is_none() {
        return Vec::new();
    }
    // Known at once: a second save before the answer sends only what
    // changed since (the revision follows with the answer).
    let c = state.compose.as_mut().unwrap();
    c.draft.to = c.to.clone();
    c.draft.cc = c.cc.clone();
    c.draft.bcc = c.bcc.clone();
    c.draft.subject = c.subject.clone();
    c.draft.from = c.from.clone();
    let params = serde_json::to_value(p).unwrap();
    vec![state.call(method::UPDATE_DRAFT, params, Pending::UpdateDraft { then_send: None, delete_file: None, body: None })]
}

/// `alt-enter` (send) / the choice of a filing then send: the pending text
/// of the active line becomes an address first; a send without any
/// recipient is refused (reponse.md, section 6).
fn send_draft(state: &mut State, after_send: Option<AfterSend>) -> Vec<Effect> {
    let pending = state.compose.as_ref().map(|c| c.pending_text()).unwrap_or_default();
    if !pending.trim().is_empty() {
        let c = state.compose.as_mut().unwrap();
        c.sending = true;
        let field = c.field;
        return vec![state.call(method::PARSE_ADDRESSES, json!({ "text": pending }), Pending::Parse { field, then: Some(Box::new(ParseThen::Send(after_send))) })];
    }
    do_send(state, after_send)
}

fn do_send(state: &mut State, after_send: Option<AfterSend>) -> Vec<Effect> {
    let Some(c) = &mut state.compose else { return Vec::new() };
    if c.to.is_empty() && c.cc.is_empty() && c.bcc.is_empty() {
        c.sending = false;
        state.status = Some(strings::NO_RECIPIENT.to_string());
        return Vec::new();
    }
    c.sending = true;
    let after_send = after_send.or(c.after_send);
    if c.draft.id == 0 {
        // A proposal is written first: the send follows the creation.
        let params = serde_json::to_value(CreateDraftParams {
            kind: c.kind,
            reply_to: c.reply_to,
            account: None,
            quote_header: c.quote_header.clone(),
            body: Some(c.body.clone()),
            body_format: None,
        })
        .unwrap();
        let (kind, reply_to, quote_header) = (c.kind, c.reply_to, c.quote_header.clone());
        return vec![state.call(method::CREATE_DRAFT, params, Pending::CreateDraft { kind, reply_to, quote_header, send: true, close: false, after_send })];
    }
    // Save the changed headers, then send in the same breath.
    let mut effects = save_compose_field(state);
    let c = state.compose.as_ref().unwrap();
    let params = serde_json::to_value(SendDraftParams { id: c.draft.id, revision: c.draft.revision, body: c.body.clone(), body_format: None, after_send }).unwrap();
    if effects.is_empty() {
        effects.push(state.call(method::SEND_DRAFT, params, Pending::SendDraft { after_send }));
    } else if let Some(Effect::Call { request, .. }) = effects.first() {
        // The save answers first; the send follows it (Pending::UpdateDraft).
        if let Some(Pending::UpdateDraft { then_send, .. }) = state.pending.get_mut(request) {
            *then_send = Some(after_send);
        }
    }
    effects
}

/// The filing after sending (reponse.md, section 8): `alt-shift-enter`
/// chooses then sends ([`AFTER_SEND_MENU`]); Enter on the After field only
/// chooses ([`AFTER_CHOOSE_MENU`]).
fn open_after_send_menu(state: &mut State, menu: &str) -> Vec<Effect> {
    let Some(c) = &state.compose else { return Vec::new() };
    let preselected = c.after_send.map(crate::compose::FolderRoleOf::from).or(c.draft.after_send_target.map(crate::compose::FolderRoleOf::from));
    let prefix = if menu == AFTER_SEND_MENU { "after_send" } else { "after_choose" };
    let rows: Vec<MenuRow> = crate::compose::after_send_rows(preselected)
        .into_iter()
        .map(|(a, label, marked)| MenuRow {
            key: Key::char(match a { AfterSend::Archive => 'a', AfterSend::Waiting => 'w', AfterSend::Todo => 't', AfterSend::Stay => 's' }),
            action: format!("{prefix}.{}", a.as_str()),
            label: if marked { format!("• {label}") } else { label.to_string() },
        })
        .collect();
    state.overlay = Overlay::Menu { name: menu.into(), rows, selected: 0 };
    Vec::new()
}

/// `alt-f`: the picker of the addresses the mail can be sent from
/// (`list_senders`, reponse.md, section 4 ter).
fn open_from_picker(state: &mut State) -> Vec<Effect> {
    let entries = picker_entries(state, PickerKind::Senders, "");
    if entries.is_empty() {
        return Vec::new();
    }
    state.overlay = Overlay::Picker(PickerState::new(PickerKind::Senders, entries));
    Vec::new()
}

/// The files found in `tui-drafts/` at startup: an unsaved text is
/// proposed, the newest first (section 8.5).
fn on_draft_files(state: &mut State, files: Vec<(String, i64)>) -> Vec<Effect> {
    state.orphan_files = files
        .iter()
        .filter_map(|(path, mtime)| {
            let stem = std::path::Path::new(path).file_stem()?.to_str()?.to_string();
            Some((stem, path.clone(), *mtime))
        })
        .collect();
    propose_next_orphan(state);
    Vec::new()
}

/// Asks about the newest orphan file left, if any and if nothing else is
/// asked.
fn propose_next_orphan(state: &mut State) {
    if state.overlay != Overlay::None {
        return;
    }
    let Some((_, path, mtime)) = state.orphan_files.iter().max_by_key(|f| f.2).cloned() else { return };
    state.overlay = Overlay::Choice {
        question: format!("Unsaved text from {} found: y restore · n discard", crate::text::format_date_time(mtime)),
        action: Box::new(ChoiceAction::OrphanFile { path }),
    };
}

/// A draft file was read back (the `y` of the orphan question): kept by
/// file stem, applied when that draft (or that proposal) opens; the reply
/// screen takes it at once when it is the one open (section 8.5).
fn on_file_content(state: &mut State, path: &str, content: Option<String>) -> Vec<Effect> {
    let Some(content) = content else { return Vec::new() };
    let stem = state
        .orphan_files
        .iter()
        .find(|(_, p, _)| p == path)
        .map(|(stem, _, _)| stem.clone())
        .or_else(|| std::path::Path::new(path).file_stem().and_then(|s| s.to_str()).map(str::to_string))
        .unwrap_or_default();
    state.orphan_files.retain(|(_, p, _)| p != path);
    if let Some(c) = &mut state.compose {
        if c.file_stem() == stem {
            c.body = content;
            c.body_file = Some(path.to_string());
            state.status = Some(strings::UNSAVED_RESTORED.to_string());
            return Vec::new();
        }
    }
    state.orphan_bodies.insert(stem, content);
    state.status = Some(strings::UNSAVED_KEPT.to_string());
    propose_next_orphan(state);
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
                action: Box::new(ChoiceAction::Move { threads: threads.clone(), target: *target }),
            };
            state.touch();
            return Vec::new();
        }
    }
    // Any RPC error becomes a message of the status bar, with its reason
    // (section 10), never an exit.
    if error.code == error_code::REVISION_CONFLICT {
        // The draft changed elsewhere: the local file is kept, the TUI does
        // not overwrite it (section 8.5), and Esc will not delete it.
        if let Some(c) = &mut state.compose {
            c.conflict = true;
            c.sending = false;
        }
        state.status = Some(strings::DRAFT_CHANGED_ELSEWHERE.to_string());
        state.touch();
        return Vec::new();
    }
    // A refused save or send leaves the reply screen usable (CANNOT_SEND:
    // the screen stays open with the reason).
    if matches!(pending, Pending::SendDraft { .. } | Pending::CreateDraft { .. } | Pending::UpdateDraft { .. } | Pending::Parse { .. }) {
        if let Some(c) = &mut state.compose {
            c.sending = false;
        }
    }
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
                vec![state.call(method::LIST_FOLDERS, json!({}), Pending::Folders { chain: true })]
            }
            Err(e) => {
                state.status = Some(e.to_string());
                Vec::new()
            }
        },
        Pending::Folders { chain } => match serde_json::from_value::<FolderList>(value) {
            Ok(list) => {
                state.folders = list.items;
                state.touch();
                let mut effects = Vec::new();
                if chain {
                    effects.push(state.call(method::KEYMAP_GET, json!({}), Pending::Keymap));
                }
                // The scope's folder may be gone: choose again.
                let keep = match &state.scope {
                    Some(Scope::Folder { id }) => state.folder(*id).map(|_| state.scope.clone().unwrap()),
                    other => other.clone(),
                };
                let same = keep.is_some();
                state.scope = keep.or_else(|| state.choose_scope());
                if !same {
                    if let Some(e) = state.open_list() {
                        effects.push(e);
                    }
                } else if chain {
                    // The startup (an empty list) or a resync: the same list,
                    // every row asked again.
                    if let Some(e) = state.load_list(ListLoad::Refresh) {
                        effects.push(e);
                    }
                }
                effects
            }
            Err(e) => {
                state.status = Some(e.to_string());
                Vec::new()
            }
        },
        Pending::Keymap => {
            // The draft files of `tui-drafts/` are scanned once the keymap
            // is in: an unsaved text is proposed (section 8.5). Once: a
            // later `KeymapChanged` does not ask again.
            let scan = if state.keymap.is_none() { vec![Effect::ScanDraftFiles] } else { Vec::new() };
            match serde_json::from_value::<nm_api::KeymapView>(value) {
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
                    scan
                }
                Err(e) => {
                    state.status = Some(e.to_string());
                    Vec::new()
                }
            }
        }
        Pending::List { generation, first_page, load } => {
            if generation != state.list_generation {
                // A stale answer: the list of a scope already left.
                return Vec::new();
            }
            state.list.request = None;
            let page = match serde_json::from_value::<Page<ThreadSummary>>(value) {
                Ok(page) => page,
                Err(e) => {
                    state.list.refill = None;
                    state.status = Some(e.to_string());
                    return Vec::new();
                }
            };
            // The rows shown before this answer, and the selected one: the
            // successor of a mail that left is looked for among them
            // (`docs/geek-ui.md`, `AppModel.successor`).
            let selected_id = state.selected().map(|t| t.id);
            let previous: Vec<i64> = state.list.items.iter().map(|t| t.id).collect();
            if load == ListLoad::Refresh {
                // A refresh collects its pages, then replaces the rows at once.
                let Some(buffer) = state.list.refill.as_mut() else { return Vec::new() };
                for item in page.items {
                    if !buffer.iter().any(|t| t.id == item.id) {
                        buffer.push(item);
                    }
                }
                if buffer.len() < state.list.refill_target {
                    if let Some(cursor) = page.next_cursor.clone() {
                        // The next page of the refresh, same generation.
                        let limit = nm_api::MAX_LIMIT;
                        if let Some(params) = state.list_params(Some(cursor), limit) {
                            let request = state.next_request;
                            state.next_request += 1;
                            state.list.request = Some(request);
                            state.pending.insert(request, Pending::List { generation, first_page: false, load });
                            return vec![Effect::Call { request, method: method::LIST_THREADS, params }];
                        }
                    }
                }
                state.list.items = state.list.refill.take().unwrap_or_default();
                state.list.dropped = 0;
                state.list.next_cursor = page.next_cursor;
            } else if first_page {
                state.list.items = page.items;
                state.list.next_cursor = page.next_cursor;
            } else {
                // A next page: append the rows not already there.
                for item in page.items {
                    if !state.list.items.iter().any(|t| t.id == item.id) {
                        state.list.items.push(item);
                    }
                }
                state.list.next_cursor = page.next_cursor;
            }
            let listed: Vec<i64> = state.list.items.iter().map(|t| t.id).collect();
            let next = if load == ListLoad::Open && first_page {
                // Another list: its first mail (section 7.2).
                listed.first().copied()
            } else {
                // The same list: the selected mail stays, or its successor —
                // the next one still listed, never the head.
                successor(selected_id, &previous, &listed)
            };
            state.list.selected = next.and_then(|id| state.list.items.iter().position(|t| t.id == id)).unwrap_or(0);
            state.cap_rows();
            // The marks of threads no longer listed go.
            let still: BTreeSet<i64> = state.list.items.iter().map(|t| t.id).collect();
            state.marks.retain(|id| still.contains(id));
            state.touch();
            // The read rule follows the selection only when it changed: a
            // refresh under a mail the user chose keeps their choice.
            let mut effects = if state.selected().map(|t| t.id) != selected_id {
                arm_read_timer(state, false)
            } else {
                Vec::new()
            };
            if let Some(e) = state.load_selected_thread() {
                effects.push(e);
            }
            effects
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
                    state.undo_tokens.push(UndoEntry::Move { token: token.clone(), desc: desc.clone() });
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
                            action: Box::new(ChoiceAction::Move { threads: left, target }),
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
        Pending::Search { query, refresh } => {
            if state.list.query.as_deref() != Some(query.as_str()) {
                return Vec::new(); // a stale search: the query changed since
            }
            match serde_json::from_value::<nm_api::SearchResult>(value) {
                Ok(result) => {
                    let selected_id = state.selected().map(|t| t.id);
                    let previous: Vec<i64> = state.list.items.iter().map(|t| t.id).collect();
                    // The hits become the rows of the list, so selecting,
                    // opening and moving work as in a folder list; one row
                    // per conversation (several messages of one thread can
                    // match).
                    let mut rows: Vec<ThreadSummary> = Vec::new();
                    for row in result.items.iter().filter_map(hit_summary) {
                        if !rows.iter().any(|r| r.id == row.id) {
                            rows.push(row);
                        }
                    }
                    state.list.items = rows;
                    state.list.next_cursor = None;
                    state.list.request = None;
                    state.list.refill = None;
                    let listed: Vec<i64> = state.list.items.iter().map(|t| t.id).collect();
                    let next = if refresh { successor(selected_id, &previous, &listed) } else { listed.first().copied() };
                    state.list.selected = next.and_then(|id| state.list.items.iter().position(|t| t.id == id)).unwrap_or(0);
                    let still: BTreeSet<i64> = listed.iter().copied().collect();
                    state.marks.retain(|id| still.contains(id));
                    if !refresh {
                        state.status = Some(strings::search_query(&query));
                    }
                    state.touch();
                    let mut effects = if state.selected().map(|t| t.id) != selected_id { arm_read_timer(state, false) } else { Vec::new() };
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
        Pending::PrepareDraft { kind, reply_to, quote_header } => match serde_json::from_value::<nm_api::CreateDraftResult>(value) {
            Ok(result) => {
                if result.draft.state == "sending" {
                    // Already on its way (as the app says): `z` cancels it
                    // while it can.
                    state.sending = Some(SendingState { draft_id: result.draft.id, send_at: result.draft.send_at.unwrap_or(0), parked: None });
                    state.status = Some(strings::REPLY_BEING_SENT.to_string());
                    state.touch();
                    return Vec::new();
                }
                let mut c = crate::compose::ComposeState::from_draft(result.draft.clone(), kind, reply_to, quote_header, Vec::new());
                // A new mail starts on To; a reply starts on the body, and
                // the editor opens at once on the proposed body (8.5).
                c.focus(if kind == DraftKind::New { crate::compose::ComposeField::To } else { crate::compose::ComposeField::Body });
                // An unsaved text read back for this draft — or this very
                // proposal (same kind, same mail) — is restored.
                let stem = c.file_stem();
                if let Some(body) = state.orphan_bodies.remove(&stem) {
                    c.body = body;
                    c.body_file = Some(c.body_file_path(&state.drafts_dir).to_string_lossy().into_owned());
                    state.status = Some(strings::UNSAVED_RESTORED.to_string());
                }
                state.compose = Some(c);
                state.touch();
                let mut effects = vec![state.call(method::LIST_SENDERS, json!({}), Pending::Senders)];
                // An orphan file for this draft: propose it before editing.
                if let Some((_, path, mtime)) = state.orphan_files.iter().find(|(s, _, _)| *s == stem).cloned() {
                    state.overlay = Overlay::Choice {
                        question: format!("Unsaved text from {} found: y restore · n discard", crate::text::format_date_time(mtime)),
                        action: Box::new(ChoiceAction::OrphanFile { path }),
                    };
                    return effects;
                }
                if kind != DraftKind::New {
                    if result.draft.body_format == "html" {
                        // Read-only: the headers stay editable, the send too.
                        state.status = Some(strings::FORMATTED_DRAFT.to_string());
                    } else {
                        effects.extend(open_editor(state));
                    }
                }
                effects
            }
            Err(e) => {
                state.status = Some(e.to_string());
                Vec::new()
            }
        },
        Pending::Senders => match serde_json::from_value::<nm_api::ListSendersResult>(value) {
            Ok(list) => {
                if let Some(c) = &mut state.compose {
                    c.senders = list.items;
                }
                Vec::new()
            }
            Err(_) => Vec::new(),
        },
        Pending::CreateDraft { send, close, after_send, .. } => match serde_json::from_value::<nm_api::CreateDraftResult>(value) {
            Ok(result) => {
                let mut effects = Vec::new();
                let saved_body = result.draft.body.clone();
                if let Some(c) = &mut state.compose {
                    // The proposal's file (`reply_all-1234.txt`) held the text
                    // now saved: it goes; the next edit uses the draft's id.
                    if c.draft.id == 0 {
                        if let Some(old) = c.body_file.take() {
                            if c.body == saved_body {
                                effects.push(Effect::DeleteFile { path: old });
                            } else {
                                c.body_file = Some(old);
                            }
                        }
                    }
                    let body = std::mem::take(&mut c.body);
                    c.draft = result.draft.clone();
                    c.body = body;
                }
                if close {
                    effects.push(state.call(method::CLOSE_DRAFT, serde_json::to_value(DraftIdParams { id: result.draft.id }).unwrap(), Pending::Other));
                    state.status = Some(strings::DRAFT_KEPT.to_string());
                }
                if send {
                    match &state.compose {
                        Some(c) => {
                            let params = serde_json::to_value(SendDraftParams { id: c.draft.id, revision: c.draft.revision, body: c.body.clone(), body_format: None, after_send }).unwrap();
                            effects.push(state.call(method::SEND_DRAFT, params, Pending::SendDraft { after_send }));
                        }
                        None => state.status = Some(strings::DRAFT_KEPT.to_string()),
                    }
                }
                state.touch();
                effects
            }
            Err(e) => {
                if let Some(c) = &mut state.compose {
                    c.sending = false;
                }
                state.status = Some(e.to_string());
                Vec::new()
            }
        },
        Pending::UpdateDraft { then_send, delete_file, body } => match serde_json::from_value::<nm_api::UpdateDraftResult>(value) {
            Ok(result) => {
                let mut effects = Vec::new();
                if let Some(c) = &mut state.compose {
                    c.draft.revision = result.revision;
                    if let Some(body) = body {
                        // The body the core now has: the next editor run is
                        // compared with it.
                        c.draft.body = body;
                        c.body_file = None;
                    }
                }
                // The file is deleted only once the core acknowledged it.
                if let Some(f) = delete_file {
                    effects.push(Effect::DeleteFile { path: f });
                }
                if let Some(after_send) = then_send {
                    if let Some(c) = &state.compose {
                        let params = serde_json::to_value(SendDraftParams { id: c.draft.id, revision: c.draft.revision, body: c.body.clone(), body_format: None, after_send }).unwrap();
                        effects.push(state.call(method::SEND_DRAFT, params, Pending::SendDraft { after_send }));
                    }
                }
                effects
            }
            Err(e) => {
                if let Some(c) = &mut state.compose {
                    c.sending = false;
                }
                state.status = Some(e.to_string());
                Vec::new()
            }
        },
        Pending::Discard { delete_file } => delete_file.map(|path| vec![Effect::DeleteFile { path }]).unwrap_or_default(),
        Pending::SendDraft { .. } => match serde_json::from_value::<nm_api::SendDraftResult>(value) {
            Ok(result) => {
                // Back to the mail; the send can still be cancelled with `z`.
                // The reply screen is parked for that. (Its keys waited for
                // this answer: it is still open.)
                let parked = state.compose.take();
                let draft_id = parked.as_ref().map(|c| c.draft.id).unwrap_or(0);
                let secs = (result.send_at - now_unix()).max(1);
                let mut effects = Vec::new();
                if let Some(c) = &parked {
                    // The text left with the mail: its file is no longer needed.
                    if let Some(f) = &c.body_file {
                        effects.push(Effect::DeleteFile { path: f.clone() });
                    }
                }
                state.sending = Some(SendingState { draft_id, send_at: result.send_at, parked: parked.map(|c| Box::new(crate::compose::ComposeState { sending: false, ..c })) });
                state.status = Some(strings::sending_in(secs));
                state.dirty.list = true;
                state.touch();
                effects
            }
            Err(e) => {
                // The screen stays open with the reason.
                if let Some(c) = &mut state.compose {
                    c.sending = false;
                }
                state.status = Some(e.to_string());
                Vec::new()
            }
        },
        Pending::CancelSend { id, parked } => match serde_json::from_value::<nm_api::DraftView>(value) {
            Ok(draft) => {
                let c = match parked {
                    Some(parked) => {
                        let mut c = crate::compose::ComposeState::from_draft(draft, parked.kind, parked.reply_to, parked.quote_header.clone(), parked.senders.clone());
                        c.body = parked.body.clone();
                        c
                    }
                    None => {
                        // A reply found in its delay by `r`: reopened from the
                        // core's draft alone.
                        let kind = match draft.kind.as_str() {
                            "reply_sender" => DraftKind::ReplySender,
                            "forward" => DraftKind::Forward,
                            "new" => DraftKind::New,
                            _ => DraftKind::ReplyAll,
                        };
                        let reply_to = draft.reply_to.or(draft.forward_of);
                        crate::compose::ComposeState::from_draft(draft, kind, reply_to, String::new(), Vec::new())
                    }
                };
                state.compose = Some(c);
                state.status = Some(strings::SEND_CANCELLED.to_string());
                state.touch();
                vec![state.call(method::LIST_SENDERS, json!({}), Pending::Senders)]
            }
            Err(e) => {
                state.status = Some(e.to_string());
                state.dirty.list = true;
                let _ = id;
                Vec::new()
            }
        },
        Pending::Parse { field, then } => match serde_json::from_value::<nm_api::ParseAddressesResult>(value) {
            Ok(result) => {
                let mut effects = Vec::new();
                let invalid = if let Some(c) = &mut state.compose {
                    let invalid = c.commit_addresses(field, result.addresses, result.invalid);
                    if c.field == field {
                        c.cursor = crate::line::len(c.line(field).1);
                    }
                    invalid
                } else {
                    result.invalid
                };
                if !invalid.is_empty() {
                    state.status = Some(strings::not_an_address(&invalid.join(", ")));
                }
                // Continue: send or close once the line is committed.
                match then {
                    Some(t) => match *t {
                        ParseThen::Send(after) => effects.extend(do_send(state, after)),
                        ParseThen::Close => effects.extend(close_compose(state)),
                    },
                    None => effects.extend(save_compose_field(state)),
                }
                effects
            }
            Err(e) => {
                if let Some(c) = &mut state.compose {
                    c.sending = false;
                }
                state.status = Some(e.to_string());
                Vec::new()
            }
        },
        Pending::Suggest { field, query } => match serde_json::from_value::<nm_api::SuggestRecipientsResult>(value) {
            Ok(result) => {
                if let Some(c) = &mut state.compose {
                    // Only if the line still holds the text it was asked
                    // for: the answer for an older prefix, late, is dropped.
                    if c.field == field && c.line(field).1 == query {
                        c.suggestions = result.items;
                        c.sugg_selected = 0;
                        c.sugg_field = Some(field);
                    }
                }
                Vec::new()
            }
            Err(_) => Vec::new(),
        },
        Pending::Other => Vec::new(),
    }
}

/// An event of the core: it only dirties what it concerns; the reloads happen
/// at the next tick, merged (section 8.4).
fn on_event(state: &mut State, event: Event) {
    match event {
        Event::FolderChanged { folder_id, threads_announced } => {
            // Its counts changed; its content too, unless every changed
            // thread has its own `ThreadChanged` (`threads_announced`).
            state.dirty.folders = true;
            if !threads_announced && state.lists_any_of(&[folder_id]) {
                state.dirty.list = true;
            }
        }
        Event::ThreadChanged { thread_id, folder_ids } => {
            // Only what concerns the screen is reloaded (section 8.4): a
            // sync of 10,000 mails elsewhere costs nothing here.
            let listed = state.list.items.iter().any(|t| t.id == thread_id);
            if listed || state.lists_any_of(&folder_ids) {
                state.dirty.list = true;
            }
            if state.reader.as_ref().map(|r| r.thread_id) == Some(thread_id) {
                state.dirty.thread = true;
            }
        }
        Event::MessageChanged { thread_id, .. } => {
            if let Some(reader) = &state.reader {
                if thread_id == Some(reader.thread_id) {
                    state.dirty.thread = true;
                }
            }
        }
        Event::SyncProgress { account_id, folder_id, stage, done, total } => {
            // The status bar follows the synchronization, as in the app: an
            // activity per account and stage, gone at its end.
            state.sync.retain(|a| !(a.account_id == account_id && a.stage == stage));
            if done < total {
                state.sync.push(SyncActivity { account_id, folder_id, stage, done, total, at: state.ticks });
            }
            state.touch();
        }
        Event::ImportProgress(status) => {
            let file = std::path::Path::new(&status.path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or(status.path.clone());
            state.status = Some(strings::importing_file(&file, status.imported));
            state.touch();
        }
        Event::AccountChanged { .. } => {
            state.dirty.accounts = true;
            state.dirty.folders = true;
        }
        Event::KeymapChanged {} => state.dirty.keymap = true,
        Event::ResyncRequired {} => state.dirty.all = true,
        Event::AccountError { error, .. } => {
            // Shown once per error (section 8.4).
            if state.last_account_error.as_ref() != Some(&error) {
                state.last_account_error = Some(error.clone());
                state.status = Some(error);
                state.touch();
            }
        }
        Event::DraftSent { draft_id, moved_to, .. } => {
            if state.sending.as_ref().map(|s| s.draft_id) == Some(draft_id) {
                state.sending = None;
            }
            state.status = Some(match moved_to {
                Some(role) => format!("Sent · moved to {}", role.as_str()),
                None => strings::SENT.to_string(),
            });
            state.dirty.list = true;
            state.touch();
        }
        Event::SendFailed { draft_id, message, .. } => {
            if state.sending.as_ref().map(|s| s.draft_id) == Some(draft_id) {
                state.sending = None;
            }
            state.status = Some(message);
            state.dirty.list = true;
            state.touch();
        }
        Event::SendPartial { draft_id, refused } => {
            if state.sending.as_ref().map(|s| s.draft_id) == Some(draft_id) {
                state.sending = None;
            }
            state.status = Some(format!("Sent, but refused: {}", refused.join(", ")));
            state.dirty.list = true;
            state.touch();
        }
        _ => {}
    }
}

/// The tick: the events of the 50 ms window are merged into one reload per
/// part of the screen (section 8.4).
fn on_tick(state: &mut State) -> Vec<Effect> {
    state.ticks += 1;
    // The sync activities the core no longer speaks of end (as in the app).
    let before = state.sync.len();
    let now = state.ticks;
    state.sync.retain(|a| now.saturating_sub(a.at) < SYNC_STALE_TICKS);
    if state.sync.len() != before {
        state.touch();
    }
    let mut dirty = std::mem::take(&mut state.dirty);
    // A refresh of the list still collecting its pages is not restarted —
    // under a steady flow of events it would never finish: the list is
    // refreshed again once it is done.
    if dirty.list && state.list.refill.is_some() && !dirty.all {
        state.dirty.list = true;
        dirty.list = false;
    }
    if dirty == Dirty::default() {
        return Vec::new();
    }
    state.touch();
    let mut effects = Vec::new();
    let chained = dirty.all || dirty.accounts;
    if chained {
        // The chain answers the rest: accounts → folders → keymap → list.
        effects.push(state.call(method::LIST_ACCOUNTS, json!({}), Pending::Accounts));
    } else if dirty.folders {
        // The counts of the folders (the `v3` column, the `;` menu).
        effects.push(state.call(method::LIST_FOLDERS, json!({}), Pending::Folders { chain: false }));
    }
    if dirty.keymap && !chained {
        effects.push(state.call(method::KEYMAP_GET, json!({}), Pending::Keymap));
    }
    if dirty.list && !chained {
        if let Some(e) = state.load_list(ListLoad::Refresh) {
            effects.push(e);
        }
    }
    if dirty.thread || dirty.all {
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
        "compose": state.compose.as_ref().map(|c| json!({
            "field": c.field.label(),
            "draft_id": c.draft.id,
            "kind": c.draft.kind,
            "subject": c.subject,
            "to": c.to.len(),
            "cc": c.cc.len(),
            "body_len": c.body.len(),
            "suggestions": c.suggestions.len(),
            "after_send": c.after_send.map(|a| a.as_str()),
            "sending": c.sending,
        })),
        "sending": state.sending.as_ref().map(|s| json!({ "draft_id": s.draft_id, "send_at": s.send_at })),
    })
}

/// `Name <addr>` for an address chip, `addr` alone when it has no name.
fn format_addr(a: &AddressView) -> String {
    match &a.name {
        Some(n) => format!("{n} <{}>", a.addr),
        None => a.addr.clone(),
    }
}

/// Unix seconds now (the loop would use the same clock).
fn now_unix() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// A search hit as a list row: the thread it belongs to, so selecting,
/// opening and moving a result work as in a folder list (section 8.3).
fn hit_summary(hit: &nm_api::SearchHit) -> Option<ThreadSummary> {
    let id = hit.thread_id?;
    let who = hit.from_name.clone().or(hit.from_addr.clone()).unwrap_or_default();
    Some(ThreadSummary {
        id,
        subject: hit.subject.clone(),
        custom_subject: hit.custom_subject.clone(),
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
            PickerKind::Senders => "from",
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
    json!({
        "count": state.list.items.len(),
        "selected_index": state.list.selected,
        "has_next_page": state.list.next_cursor.is_some(),
        // A list or a search asked and not answered yet (the rows shown are
        // the previous ones until then).
        "loading": state.list.request.is_some(),
    })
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
        assert_eq!(st.reader.as_ref().unwrap().scroll, height - 1, "page down scrolls a page of rows, one kept");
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
        // j selects 101 by the user: the timer is armed.
        let effects = update(&mut st, Input::Key(Key::char('j')));
        assert!(effects.iter().any(|e| matches!(e, Effect::Timer(_))));
        assert_eq!(st.read.as_ref().unwrap().thread_id, 101);
        assert!(st.read.as_ref().unwrap().by_user);
        // 20 ticks of 50 ms = one second.
        for _ in 0..20 {
            update(&mut st, Input::Tick);
        }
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
        assert_eq!(st.compose.as_ref().unwrap().to[0].addr, "alice@example.fr");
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
        update(&mut st, ok(req, json!({ "items": [ { "addr": "carol@y.fr", "name": "Carol" } ] })));
        assert_eq!(st.compose.as_ref().unwrap().suggestions.len(), 1);
        // enter takes the suggestion
        update(&mut st, Input::Key(Key::parse("enter").unwrap()));
        let c = st.compose.as_ref().unwrap();
        assert!(c.to.iter().any(|a| a.addr == "carol@y.fr"));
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
        update(&mut st, ok(req, json!({ "addresses": [ { "addr": "alice@example.fr", "name": "Alice" } ], "invalid": [] })));
        assert!(st.compose.as_ref().unwrap().to.iter().any(|a| a.addr == "alice@example.fr"));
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
        // esc on a proposal with nothing written: nothing is kept
        let effects = update(&mut st, Input::Key(Key::parse("esc").unwrap()));
        assert!(st.compose.is_none());
        assert_eq!(st.status.as_deref(), Some(strings::NOTHING_WRITTEN));
        assert!(effects.is_empty());
        // again, but write something first: the editor save creates the
        // draft, esc then closes it into Drafts
        open_reply(&mut st);
        let path = st.compose.as_ref().unwrap().body_file.clone().unwrap();
        let effects = update(&mut st, Input::EditorDone { path, content: Some("draft text\n".into()) });
        let create_req = match &effects[0] { Effect::Call { request, method: m, .. } => { assert_eq!(*m, method::CREATE_DRAFT); *request }, _ => panic!() };
        update(&mut st, ok(create_req, fake::create_draft_json(fake::draft_view(21))));
        let effects = update(&mut st, Input::Key(Key::parse("esc").unwrap()));
        assert!(st.compose.is_none());
        assert!(effects.iter().any(|e| matches!(e, Effect::Call { method: m, params, .. } if *m == method::CLOSE_DRAFT && params["id"] == json!(21))));
        // alt-esc abandons; z restores with the text
        open_reply(&mut st);
        let path = st.compose.as_ref().unwrap().body_file.clone().unwrap();
        let effects = update(&mut st, Input::EditorDone { path, content: Some("abandoned text\n".into()) });
        let create_req = match &effects[0] { Effect::Call { request, method: m, .. } => { assert_eq!(*m, method::CREATE_DRAFT); *request }, _ => panic!() };
        update(&mut st, ok(create_req, fake::create_draft_json(fake::draft_view(22))));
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
        st.pending.insert(999, Pending::SendDraft { after_send: None });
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
        // update_draft with the body, then close_draft, in that order.
        assert_eq!(calls(&effects), vec![method::UPDATE_DRAFT, method::CLOSE_DRAFT]);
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
        let hit = |t: i64| json!({ "message_id": t * 10, "thread_id": t, "folder_id": 10, "subject": "Devis", "from_addr": "a@x.fr", "date_received": 1, "highlight": "[devis]" });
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
        update(&mut st, ok(r2, suggestion("bob@x.fr")));
        update(&mut st, ok(r1, suggestion("barbara@x.fr")));
        assert_eq!(st.compose.as_ref().unwrap().suggestions[0].addr, "bob@x.fr");
    }

    #[test]
    fn a_paste_in_a_recipient_line_makes_addresses_at_once() {
        let mut st = with_message();
        reply_with(&mut st, fake::draft_view(7));
        st.compose.as_mut().unwrap().focus(ComposeField::Cc);
        let effects = update(&mut st, Input::Paste("bob@x.fr,\ncarol@y.fr".into()));
        // One parse, no suggestion per character.
        assert_eq!(calls(&effects), vec![method::PARSE_ADDRESSES]);
        match &effects[0] {
            Effect::Call { params, .. } => assert_eq!(params["text"], json!("bob@x.fr, carol@y.fr")),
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
