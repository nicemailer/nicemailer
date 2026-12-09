//! The state of the TUI and its pure update (`specifications/tui.md`,
//! section 5.3): an Elm-like architecture, so that all the logic is testable
//! without a terminal or a core.
//!
//! - [`State`] is everything that is displayed.
//! - [`Input`] is one thing that happened: a key, a resize, an event of the
//!   core, the answer to a call, a tick of the clock.
//! - [`update`] is a **pure function**: no I/O, no randomness. It returns the
//!   [`Effect`]s to run (a call to the core, saving the layout, opening the
//!   browser, quitting), and the loop runs them in tasks; their results come
//!   back as `Input`s. A test plays the real order: keys, then the answers of
//!   a `FakeCore`.

mod compose;
mod events;
mod inspect;
mod list;
mod overlay;
mod reader;
mod response;
mod workflow;

#[cfg(test)]
mod tests;

use std::collections::{BTreeSet, HashMap};

use nm_api::{
    AccountView, AfterSend, DraftKind, EverythingScope, Event, FolderRole, FolderView, ListThreadsParams, RpcError,
    SubscribeResult, ThreadFilter, ThreadSort, ThreadSummary, ThreadView, UpdateDraftParams,
};
use serde_json::{Value, json};

use crate::keymap::Keymap;
use crate::keys::Key;
use crate::strings;

pub use self::inspect::state_json;
pub use self::list::{MAX_ROWS, SEARCH_LIMIT, successor};

/// Maximum number of undo entries kept in memory during a session (bounds
/// memory when discarded drafts hold full bodies in long-lived sessions).
pub const MAX_UNDO: usize = 100;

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
    pub(crate) fn params(&self, cursor: Option<String>, limit: u32, sort: ThreadSort, filter: &ThreadFilter) -> Value {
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
    /// A row kept under the cursor after the 1-second read rule made it stop
    /// matching an active filter (e.g. `Unread`), until the user moves away
    /// (`specifications/tui.md`, section 8.2).
    pub keep_under_cursor: Option<ThreadSummary>,
}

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
    /// First visible wrapped row of the reader (`usize` avoids `u16` wraparound
    /// on very long threads).
    pub scroll: usize,
    /// The message under the reader's cursor (`message.next` / `previous`).
    pub cursor: usize,
    /// Messages unfolded by hand, on top of the core's `expanded`.
    pub unfolded: BTreeSet<i64>,
    /// Whether every message is unfolded, quotes included
    /// (`reader.toggle_all`, `T`: "show / hide quotes, signatures, folded
    /// mails").
    pub all_unfolded: bool,
}

/// What continues after an address line was committed (section 8.5).
#[derive(Debug, Clone, PartialEq)]
pub enum ParseThen {
    Send(Option<AfterSend>),
    Close,
}

/// What a request in flight was for, so that a stale answer (the list of a
/// scope already left, the conversation of a mail already left) is ignored
/// (section 5.3).
#[derive(Debug, Clone)]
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
    Undo { token: String, desc: String },
    /// `search` (`/`, section 8.3): `generation` and `query` drop stale answers;
    /// `refresh` keeps the selected mail across live-event reloads.
    Search { generation: u64, query: String, refresh: bool },
    /// `get_attachment` (section 7.3): `open` asks to open the file with the
    /// default app (local); otherwise it is saved to `~/Downloads`.
    Attachment { id: i64, filename: String, open: bool },
    /// `prepare_draft` (section 8.5): writes nothing; `seq` drops stale
    /// answers if the user opened another draft or moved away.
    PrepareDraft { seq: u64, kind: DraftKind, reply_to: Option<i64>, quote_header: String },
    /// `create_draft`: carries any edited headers (`header_diff`) and the
    /// proposal's `body_file` so creating from `do_send` or `close_compose`
    /// never loses header edits or leaks the file on disk.
    CreateDraft {
        kind: DraftKind,
        reply_to: Option<i64>,
        quote_header: String,
        send: bool,
        close: bool,
        after_send: Option<AfterSend>,
        header_diff: Option<UpdateDraftParams>,
        body_file: Option<String>,
    },
    /// `update_draft`: carries the fields sent (`sent`), optional follow-ups
    /// (`then_send`, `then_close`), the file to delete once acknowledged, and
    /// the saved `body` so `c.draft` is only updated after core confirmation.
    UpdateDraft {
        sent: Box<UpdateDraftParams>,
        then_send: Option<Option<AfterSend>>,
        then_close: bool,
        delete_file: Option<String>,
        body: Option<String>,
    },
    /// `discard_draft`: the file of the draft, if any, goes once the core
    /// has abandoned it (the text stays in memory for `z`).
    Discard { delete_file: Option<String> },
    /// `send_draft`: remembers `draft_id` even if `compose` was already parked.
    SendDraft { draft_id: i64, after_send: Option<AfterSend> },
    /// `cancel_send`; `parked` is the reply screen to reopen (`None` for a
    /// reply found already in its delay by `r`).
    CancelSend { parked: Option<Box<crate::compose::ComposeState>> },
    /// `parse_addresses` on the pending text of an address line (8.5);
    /// `sent_text` guards against erasing characters typed while in flight.
    Parse { field: crate::compose::ComposeField, sent_text: String, then: Option<Box<ParseThen>> },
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
    /// Whether the connection task is still retrying (false after a fatal
    /// refusal like `NotOurCore` or `NewerSchema`).
    pub connect_retriable: bool,
    pub accounts: Vec<AccountView>,
    pub folders: Vec<FolderView>,
    pub scope: Option<Scope>,
    pub list: ListState,
    /// Bumped every time the list is (re)loaded from scratch; a page or search
    /// answer carries the generation it was asked for.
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
    pub(crate) next_request: u64,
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
    /// What `z` can undo, a bounded stack for the session (at most [`MAX_UNDO`]):
    /// a move's token, or a draft abandoned (its text is kept in memory,
    /// section 8.5).
    pub undo_tokens: Vec<UndoEntry>,
    /// The reply screen, when open: it replaces the reader (section 8.5).
    pub compose: Option<crate::compose::ComposeState>,
    /// A send in its cancellation delay (section 8.5): `z` cancels it.
    pub sending: Option<SendingState>,
    /// The draft files found in `tui-drafts/` at startup: `(file stem, path,
    /// mtime)`, to propose a recovery (section 8.5).
    pub orphan_files: Vec<(String, String, i64)>,
    /// Unsaved texts read back from orphan files, by file stem, applied when
    /// that draft (or that same proposal) opens (section 8.5).
    pub orphan_bodies: HashMap<String, String>,
    /// The private directory of the draft files (`tui-drafts/`, 0700, files
    /// 0600), inside the data directory (section 8.5).
    pub drafts_dir: std::path::PathBuf,
    /// The "read after one second" rule (ui.md, "Lecture"): armed via
    /// `Effect::Timer(id)` when an unread mail is selected and shown, disarmed
    /// when left before one second or toggled manually with `u`.
    pub read: Option<ReadState>,
    /// The number of the last one-second timer armed.
    pub(crate) timer_seq: u64,
    /// Sequence counter for `prepare_draft` requests so late responses from
    /// earlier `r`/`R`/`F`/`c` presses are ignored.
    pub(crate) prepare_seq: u64,
    /// Whether the terminal accepted the kitty keyboard protocol (set by the
    /// loop): without it, some keys are ambiguous (section 6.3).
    pub enhancements: bool,
    /// The synchronizations in progress (`SyncProgress`), by account and
    /// stage, for the status bar as in the app.
    pub sync: Vec<SyncActivity>,
    /// The clock of the TUI in ticks of 50 ms (`Input::Tick`), for what
    /// expires (the sync activities).
    pub ticks: u64,
    /// The last `AccountError` shown, to show it once (section 8.4).
    pub(crate) last_account_error: Option<String>,
    /// The last keymap error shown, once (section 6.1).
    pub(crate) last_keymap_error: Option<String>,
    /// Whether the TUI runs on the Mac itself (not over SSH): the actions
    /// that touch the Mac's screen are local only (section 9).
    pub local: bool,
    /// Optional deterministic Unix clock override for pure unit tests.
    pub now_override: Option<i64>,
}

/// The state of the "read after one second" rule: armed with `Effect::Timer(timer)`
/// and settled when `Input::Timer(timer)` fires.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadState {
    pub thread_id: i64,
    /// Whether the user selected this mail themselves (`j`/`k`): an
    /// app-selected mail is only marked when the user leaves it after 1 s.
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
    /// A non-retriable connection failure (e.g. `NotOurCore` or `NewerSchema`):
    /// the UI stops claiming that it is retrying.
    ConnectFatal(String),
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
            Input::ConnectFatal(m) => write!(f, "ConnectFatal({m})"),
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
    /// Copy a file into `~/Downloads`, never overwriting (section 7.3).
    SaveFile { from: String, name: String },
    /// Copy text to the clipboard: `pbcopy` locally, OSC 52 over SSH
    /// (section 9).
    CopyText(String),
    /// Open the body file in `$VISUAL` / `$EDITOR`: the loop restores the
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
    /// Suspend like vim (`ctrl-z`, section 5.4): the loop restores the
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
            connect_retriable: true,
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
            prepare_seq: 0,
            enhancements: true,
            sync: Vec::new(),
            ticks: 0,
            last_account_error: None,
            last_keymap_error: None,
            local: true,
            now_override: None,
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
            Some(Scope::Virtual { .. }) | None => None,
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
    pub(crate) fn call(&mut self, method: &'static str, params: Value, pending: Pending) -> Effect {
        let request = self.next_request;
        self.next_request += 1;
        self.pending.insert(request, pending);
        Effect::Call { request, method, params }
    }

    pub(crate) fn touch(&mut self) {
        self.needs_draw = true;
    }

    /// Pushes an undo entry while capping the session history to [`MAX_UNDO`].
    pub(crate) fn push_undo(&mut self, entry: UndoEntry) {
        self.undo_tokens.push(entry);
        if self.undo_tokens.len() > MAX_UNDO {
            let excess = self.undo_tokens.len() - MAX_UNDO;
            self.undo_tokens.drain(..excess);
        }
    }

    /// Unix seconds now, using `now_override` when set by tests.
    pub(crate) fn now_unix(&self) -> i64 {
        self.now_override.unwrap_or_else(|| {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0)
        })
    }

    /// The scope the TUI opens on (section 8.1): with several accounts, "all"
    /// Inbox; with one, its Inbox; else the first folder.
    pub(crate) fn choose_scope(&mut self) -> Option<Scope> {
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
    pub(crate) fn list_params(&self, cursor: Option<String>, limit: u32) -> Option<Value> {
        let scope = self.scope.clone()?;
        let mut params = scope.params(cursor, limit, self.list.sort, &self.list.filter);
        if let Scope::All { role } = &scope {
            params["folder_ids"] = json!(self.listed_folder_ids_of(*role));
            params["folder_id"] = Value::Null;
        }
        Some(params)
    }

    /// The folders of a role in every account (the unified view "all").
    pub(crate) fn listed_folder_ids_of(&self, role: FolderRole) -> Vec<i64> {
        self.folders.iter().filter(|f| f.role == Some(role)).map(|f| f.id).collect()
    }

    /// Whether a change in `folder_ids` concerns the list shown (section
    /// 8.4: a `ThreadChanged` "dont un folder_id est listé"). Zero heap
    /// allocations in the hot event path.
    pub fn lists_any_of(&self, folder_ids: &[i64]) -> bool {
        if self.list.query.is_some() {
            return true;
        }
        match &self.scope {
            Some(Scope::Folder { id }) => folder_ids.contains(id),
            Some(Scope::All { role }) => self.folders.iter().any(|f| f.role == Some(*role) && folder_ids.contains(&f.id)),
            Some(Scope::Virtual { .. }) => true,
            None => false,
        }
    }

    /// The folders of the current view, for the `;` menu and the `v3`
    /// column: every folder of the account, or, in "all", one row per role
    /// with unread/total counts summed across all accounts.
    pub fn menu_folders(&self) -> Vec<FolderView> {
        match &self.scope {
            Some(Scope::All { .. }) => {
                let mut seen: Vec<FolderRole> = Vec::new();
                for f in &self.folders {
                    if let Some(role) = f.role {
                        if !seen.contains(&role) {
                            seen.push(role);
                        }
                    }
                }
                seen.into_iter()
                    .filter_map(|role| {
                        let mut iter = self.folders.iter().filter(|f| f.role == Some(role));
                        let mut first = iter.next()?.clone();
                        for other in iter {
                            first.unread_count += other.unread_count;
                            first.total_count += other.total_count;
                        }
                        Some(first)
                    })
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
            let first = state.screen == Screen::Connecting || state.keymap.is_none();
            state.screen = Screen::App;
            state.connection = Connection::Connected;
            state.connect_retriable = true;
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
                // Without replay we may have missed `DraftSent` while disconnected:
                // drop any stale sending state so `z` does not stay hijacked.
                state.sending = None;
                state.dirty = Dirty { all: true, ..Default::default() };
            }
            state.touch();
            events::on_tick(state)
        }
        Input::ConnectFailed(message) => {
            state.connect_message = message;
            state.connect_retriable = true;
            if state.screen == Screen::App {
                state.banner = Some(strings::CORE_UNREACHABLE.to_string());
            }
            state.touch();
            Vec::new()
        }
        Input::ConnectFatal(message) => {
            state.connect_message = message;
            state.connect_retriable = false;
            if state.screen == Screen::App {
                state.banner = Some(strings::CORE_UNREACHABLE_FATAL.to_string());
            }
            state.touch();
            Vec::new()
        }
        Input::Lost => {
            state.connection = Connection::Lost;
            state.connect_retriable = true;
            state.banner = Some(strings::CORE_UNREACHABLE.to_string());
            state.pending.clear();
            state.dirty = Dirty::default();
            state.list.request = None;
            state.list.refill = None;
            if let Some(reader) = &mut state.reader {
                reader.request = None;
            }
            // A send or save whose answer was lost: the reply screen stays,
            // its keys work again (the core tells, at reconnection, if it left).
            if let Some(c) = &mut state.compose {
                c.sending = false;
                c.save_in_flight = false;
                c.pending_send = None;
                c.pending_close = false;
            }
            state.touch();
            Vec::new()
        }
        Input::Event(event) => {
            events::on_event(state, event);
            Vec::new()
        }
        Input::Tick => events::on_tick(state),
        Input::Timer(timer) => reader::on_timer(state, timer),
        Input::Paste(text) => overlay::on_paste(state, &text),
        Input::Response { request, result } => response::on_response(state, request, result),
        Input::Key(key) => overlay::on_key(state, key),
        Input::Note(message) => {
            state.status = Some(message);
            state.touch();
            Vec::new()
        }
        Input::EditorDone { path, content } => compose::on_editor_done(state, &path, content),
        Input::FileContent { path, content } => compose::on_file_content(state, &path, content),
        Input::DraftFiles { files } => compose::on_draft_files(state, files),
    }
}
