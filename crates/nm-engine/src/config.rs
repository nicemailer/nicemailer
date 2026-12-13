//! `config.toml` and `accounts.toml`: reading and validating the settings
//! files (`specifications/configuration.md`).
//!
//! The files hold the user's intentions: intervals and display choices in
//! `config.toml`, servers and identities in `accounts.toml`, next to it.
//! Two files rather than one (`configuration.md`, section 3): the general
//! settings can be shared between Macs, or published in a dotfiles
//! repository, without the addresses and servers of the accounts, which
//! are personal and change from one Mac to the next.
//!
//! A key absent from a file takes its default value, and a missing file is
//! an empty file. The core creates both files at its start when they are
//! missing (`config_write::create_missing`), from [`config_template`] and
//! [`accounts_template`]: every key is listed there, commented out, so the
//! user sees what can be changed without any value being pinned.
//!
//! # Why a hand-written reader
//!
//! The usual way to read TOML in Rust is `serde`: derive `Deserialize` on
//! the structs below and let the library fill them. It is not used here
//! because the specification asks for three things serde does not give:
//!
//! - **the line of every error**, including the errors of *our* rules (a
//!   port out of range, a missing address), so the app can point at it;
//! - **unknown keys as warnings**, not errors, so a file written by a newer
//!   NiceMailer stays readable by an older one;
//! - **per-account overrides** of general settings (`[accounts.perso.sync]`),
//!   which start from the general values.
//!
//! So the file is parsed by `toml_edit` into a tree that keeps the position
//! of every key and value, and the functions below walk it: each reads the
//! keys it knows, checks them, and reports the keys left over.
//!
//! # All or nothing
//!
//! [`parse`] reads the two files together and returns either a complete
//! [`Config`] or the first problem. An invalid file is refused whole, and
//! with it the other one: applying part of the settings would produce a
//! state nobody wrote (`configuration.md`, section 4). The two are read
//! together anyway, because an account's `[accounts.<key>.sync]` starts
//! from the `[sync]` of `config.toml`.

use std::collections::BTreeMap;
use std::fmt;
use std::ops::{Range, RangeInclusive};
use std::path::{Path, PathBuf};

use nm_core::FolderRole;
use serde::Serialize;
use toml_edit::{Item, TableLike};

/// Version of the file format read by this code: the `version` key, the
/// same for both files.
pub const FORMAT_VERSION: i64 = 1;

/// Name of the file of general settings.
pub const CONFIG_FILE: &str = "config.toml";

/// Name of the file of accounts, always next to [`CONFIG_FILE`].
pub const ACCOUNTS_FILE: &str = "accounts.toml";

// ---------------------------------------------------------------------------
// The settings
// ---------------------------------------------------------------------------

/// Every setting of the file, with the defaults filled in.
///
/// `Serialize` is used only to list the keys that changed between two
/// versions of the file ([`changed_keys`]); the file itself is never
/// written from this struct (writes go through `config_write` and
/// `folder_settings` via `toml_edit`, preserving user comments).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Config {
    pub version: i64,
    pub core: CoreSettings,
    pub sync: SyncSettings,
    pub config_sync: ConfigSyncSettings,
    pub events: EventSettings,
    pub import: ImportSettings,
    pub raw: RawSettings,
    pub ui: UiSettings,
    pub audit: AuditSettings,
    pub compose: ComposeSettings,
    pub ai: AiSettings,
    pub mcp: McpSettings,
    pub unsubscribe: UnsubscribeSettings,
    pub oauth: OauthSettings,
    pub folder_names: FolderNames,
    pub folder_order: FolderOrder,
    /// Active IMAP accounts, by key (`[accounts.<key>]` of `accounts.toml`).
    ///
    /// Rust note: a `BTreeMap` is a map sorted by key, so accounts are
    /// always listed in the same order, whatever their order in the file.
    pub accounts: BTreeMap<String, AccountConfig>,
    /// Inactive accounts in `accounts.toml`: `[accounts.<key>]` is present,
    /// while its `[accounts.<key>.imap]` (and `.smtp`) sections are commented
    /// out. Kept here so the app still knows their address and display name
    /// and can reactivate them without losing their server settings.
    pub inactive_accounts: BTreeMap<String, InactiveAccountConfig>,
}

impl Default for Config {
    fn default() -> Config {
        Config {
            version: FORMAT_VERSION,
            core: CoreSettings::default(),
            sync: SyncSettings::default(),
            config_sync: ConfigSyncSettings::default(),
            events: EventSettings::default(),
            import: ImportSettings::default(),
            raw: RawSettings::default(),
            ui: UiSettings::default(),
            audit: AuditSettings::default(),
            compose: ComposeSettings::default(),
            ai: AiSettings::default(),
            mcp: McpSettings::default(),
            unsubscribe: UnsubscribeSettings::default(),
            oauth: OauthSettings::default(),
            folder_names: FolderNames::default(),
            folder_order: FolderOrder::default(),
            accounts: BTreeMap::new(),
            inactive_accounts: BTreeMap::new(),
        }
    }
}

/// `[core]` (`architecture.md`, section 6; `mise-a-jour.md`).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CoreSettings {
    pub background_sorting: bool,
    pub idle_exit_secs: u64,
    pub update_timeout_secs: u64,
}

impl Default for CoreSettings {
    fn default() -> Self {
        CoreSettings { background_sorting: true, idle_exit_secs: 60, update_timeout_secs: 900 }
    }
}

/// `[sync]`, which an account may override (`[accounts.<key>.sync]`).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SyncSettings {
    /// Interval between two checks of the folders other than the Inbox,
    /// which is followed live with IDLE (`dossiers.md`).
    pub poll_interval_secs: u64,
    /// IMAP connections per account (`plan-imap.md`, phase 4): 2, one for
    /// the folders and IDLE, one for downloading bodies; 1, both on the
    /// same connection, for a server that allows few.
    pub max_connections: u64,
}

impl Default for SyncSettings {
    fn default() -> Self {
        SyncSettings { poll_interval_secs: 300, max_connections: 2 }
    }
}

/// `[config_sync]` (`synchronisation-configuration.md`, section 12): the
/// pace of the configuration sync between Macs.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ConfigSyncSettings {
    /// Seconds between two reads of the folder `nicemailer-sync`. A read
    /// is one `STATUS` when nothing changed, so it can be more frequent
    /// than `sync.poll_interval_secs`.
    pub poll_interval_secs: u64,
    /// Seconds without a new local change before an update is written: a
    /// series of decisions (cleaning the Quarantine) makes one message.
    pub push_delay_secs: u64,
    /// Seconds at most between the first change waiting and the update,
    /// so that a long series does not hold everything back until its end.
    pub push_max_delay_secs: u64,
    /// Updates in the folder beyond which a Mac compacts them into the stock.
    pub compact_max_updates: u64,
    /// Age in days of the oldest update beyond which a Mac compacts.
    pub compact_max_age_days: u64,
}

impl Default for ConfigSyncSettings {
    /// The other Macs read every `poll_interval_secs`: a decision reaches
    /// them about `push_delay_secs + poll_interval_secs / 2` after it was
    /// taken, two minutes on average with these values. Writing sooner
    /// would gain almost nothing (`synchronisation-configuration.md`,
    /// section 7, "Écriture des updates").
    fn default() -> Self {
        ConfigSyncSettings {
            poll_interval_secs: 120,
            push_delay_secs: 60,
            push_max_delay_secs: 300,
            compact_max_updates: 200,
            compact_max_age_days: 14,
        }
    }
}

/// `[events]` (`evenements.md`).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EventSettings {
    pub replay_buffer: u64,
    pub client_queue: u64,
}

impl Default for EventSettings {
    fn default() -> Self {
        EventSettings { replay_buffer: 10_000, client_queue: 1_000 }
    }
}

/// `[import]` (`import-initial.md`), which an account may override.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ImportSettings {
    pub threshold_total: u64,
    pub threshold_unseen: u64,
    pub unseen_default_age_days: u64,
    pub batch_size: u64,
}

impl Default for ImportSettings {
    fn default() -> Self {
        ImportSettings { threshold_total: 100, threshold_unseen: 50, unseen_default_age_days: 30, batch_size: 1_000 }
    }
}

/// `[raw]` (`stockage-brut.md`).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RawSettings {
    /// Root of the raw store; `None` means `<data_dir>/raw.noindex`.
    #[serde(serialize_with = "serialize_opt_path")]
    pub dir: Option<PathBuf>,
    /// 9: measured on 300 MB of a real mailbox (`nm-store`, `raw.rs`).
    pub zstd_level: u64,
    pub fanout: u64,
    pub gc_grace_secs: u64,
    pub verify_on_read: bool,
}

impl Default for RawSettings {
    fn default() -> Self {
        RawSettings { dir: None, zstd_level: 9, fanout: 1, gc_grace_secs: 86_400, verify_on_read: true }
    }
}

/// `[ui]` (`tracabilite.md`; `docs/geek-ui.md`).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct UiSettings {
    pub view_threshold_ms: u64,
    /// The title bar of the window (its title and the red, orange and
    /// green buttons), only when the file writes it: replaced by
    /// `window.title_bar` of the theme (`themes.md`, section 9), it still
    /// wins while it is written, with a warning. `None`: the theme's.
    pub title_bar: Option<TitleBar>,
    /// The theme of the app: the name of a built-in theme or of a file of
    /// `themes/` (`themes.md`). Checked for its spelling here; a name that
    /// names no theme is a warning of the theme, not an error of this
    /// file, which would turn off the accounts.
    pub theme: String,
    /// Optional color palette override applied on top of a built-in theme
    /// (chosen via the Show menu `v` `p` or `nicemailer palette set`).
    /// `None` lets the active theme define its own colors and palette.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub palette: Option<crate::theme::palette::PaletteRef>,
    /// The app presses the green button of the confirmation macOS shows
    /// before it calls a number (`docs/geek-ui.md`, "Calling a number").
    /// Off by default: it needs the Accessibility permission, which lets
    /// the app drive the interface of other apps.
    pub auto_confirm_calls: bool,
    /// Text size of the app, in points, except the status bar: every size
    /// of the interface derives from it (`docs/geek-ui.md`, "Text size").
    /// ⌘+ and ⌘− change it for the session; ⌘0 comes back to this value.
    pub text_size: u64,
    /// Text size of the status bar, the line of blocks and commands at the
    /// top (or bottom) of the window, set apart from the rest so that a
    /// big reading text keeps a compact bar, or the reverse.
    pub status_bar_text_size: u64,
    /// Where the files the user asks to save are written: the attachments of
    /// the Files screen and of the menu `s` (mail list), a mail exported as
    /// .eml, text, Markdown or PDF. An absolute path, or one starting with
    /// `~/` (the home). `~/Downloads` by default (`ui.md`, "Enregistrer").
    pub export_directory: String,
}

/// The default of `ui.export_directory`: Downloads.
pub const DEFAULT_EXPORT_DIRECTORY: &str = "~/Downloads";

/// Expands a leading `~` (or `~/…`) of `path` to the home directory; any
/// other path is kept as it is. Used for `ui.export_directory`, written as
/// `~/Downloads` by default: the home is read at each use, so the setting
/// follows a moved home. Strips extra leading `/` after `~/` so `~//etc`
/// cannot replace `HOME` via `PathBuf::join`.
pub fn expand_tilde(path: &str) -> PathBuf {
    if path == "~" {
        home_dir()
    } else if let Some(rest) = path.strip_prefix("~/") {
        home_dir().join(rest.trim_start_matches('/'))
    } else {
        PathBuf::from(path)
    }
}

/// The home directory of the user (`HOME`).
fn home_dir() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default()
}

/// The range of `ui.text_size` and `ui.status_bar_text_size`, in points:
/// below 9 the monospaced letters are hard to read, above 32 a list shows
/// too few rows to be useful. ⌘+ and ⌘− stay within it too.
pub const TEXT_SIZE_RANGE: RangeInclusive<u64> = 9..=32;

impl Default for UiSettings {
    fn default() -> Self {
        UiSettings {
            view_threshold_ms: 2_000,
            title_bar: None,
            theme: crate::theme::catalog::DEFAULT_THEME.to_string(),
            palette: None,
            auto_confirm_calls: false,
            text_size: 16,
            status_bar_text_size: 18,
            export_directory: DEFAULT_EXPORT_DIRECTORY.to_string(),
        }
    }
}

/// `ui.title_bar`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TitleBar {
    Hidden,
    Shown,
}

impl TitleBar {
    pub fn as_str(self) -> &'static str {
        match self {
            TitleBar::Hidden => "hidden",
            TitleBar::Shown => "shown",
        }
    }
}

/// `[audit]` (`tracabilite.md`).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AuditSettings {
    pub retention_days: u64,
}

impl Default for AuditSettings {
    fn default() -> Self {
        AuditSettings { retention_days: 365 }
    }
}

/// `[compose]` (`reponse.md`, section 12).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ComposeSettings {
    /// Seconds a mail waits after `⌘↩` before it leaves, during which `z`
    /// cancels it; 0: at once, no cancelling.
    pub undo_send_seconds: u64,
    /// The mode a new mail, a reply or a forward starts in: `text` (text
    /// only, the default) or `html` (formatted), `edition.md`, section 3.
    pub format: &'static str,
}

impl Default for ComposeSettings {
    fn default() -> Self {
        ComposeSettings { undo_send_seconds: nm_core::compose::UNDO_SEND_DEFAULT_SECS, format: "text" }
    }
}

/// `[mcp]` (`mcp.md`, section 11): the bounds of the answers of the MCP
/// server, `nicemailer-mcp`, which reads them by `config_status`. None of
/// them is a right of the agent: those are constants of the core, or
/// protected settings (`mcp.md`, section 4), never keys of this file,
/// which an agent able to write files could change.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct McpSettings {
    /// Characters of one message in `get_conversation`.
    pub message_chars: u64,
    /// Characters of the text of a whole answer.
    pub response_chars: u64,
    /// Minutes before an agent's send request expires (`mcp.md`, section 6):
    /// a delay, not a right; the user still decides each mail.
    pub confirm_timeout_minutes: u64,
    /// Seconds the tool `send_draft` waits for the decision.
    pub send_wait_seconds: u64,
}

impl Default for McpSettings {
    fn default() -> Self {
        let d = nm_api::McpConfig::default();
        McpSettings {
            message_chars: d.message_chars,
            response_chars: d.response_chars,
            confirm_timeout_minutes: d.confirm_timeout_minutes,
            send_wait_seconds: d.send_wait_seconds,
        }
    }
}

/// `[unsubscribe]` (`ui.md`, "Désabonnement"). By default no unsubscribe
/// is offered in Junk, Quarantine or Banned: unsubscribing from a spam
/// tells the spammer that the address is read. Banned holds the senders the
/// user refused, often lists they signed up to once and now want gone:
/// `in_banned` lets those who know the risk unsubscribe from them, to clean
/// the folder. Junk and Quarantine stay closed, whatever the file says:
/// their senders were never chosen by the user.
///
/// Not a right of an AI agent: agents cannot unsubscribe at all
/// (`rights.rs`), so an agent writing this file gains nothing.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct UnsubscribeSettings {
    /// Offer and accept the unsubscribe of the mails in Banned.
    pub in_banned: bool,
}

/// `[oauth]` (`specifications/oauth2.md`, section 11): OAuth2 sign-in
/// (Microsoft 365 and Outlook.com). By default the application id
/// compiled in the core is used.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct OauthSettings {
    /// Replaces the compiled application id (`oauth2.md`, section 4): for
    /// a development build, or for an organization that requires an app it
    /// registered itself. A non-zero GUID; another value refuses the file
    /// (`configuration.md`, section 4). Changing it asks every Microsoft
    /// account to sign in again: the tokens are bound to the id that got
    /// them.
    pub microsoft_client_id: Option<String>,
}

/// Whether `s` is a non-zero GUID: 8-4-4-4-12 hexadecimal digits, hyphens
/// included, not all zeros (`specifications/oauth2.md`, section 4).
pub fn is_client_id(s: &str) -> bool {
    let bytes = s.as_bytes();
    if bytes.len() != 36 {
        return false;
    }
    let hyphens_ok = [8, 13, 18, 23].iter().all(|&i| bytes[i] == b'-');
    let digits_ok = bytes.iter().enumerate().all(|(i, &b)| [8, 13, 18, 23].contains(&i) || b.is_ascii_hexdigit());
    hyphens_ok && digits_ok && bytes.iter().any(|&b| b != b'-' && b != b'0')
}

/// `[folder_names]` (`configuration.md`, "Noms des dossiers"): the name
/// the app shows for each folder of the workflow, by role, and for each of
/// its virtual folders ([`VIRTUAL_FOLDERS`]). English by default
/// ([`FolderRole::display_name`]); a name written here replaces it
/// in the app only. The role stays the identifier everywhere else: the
/// contract, the CLI (English only), the keymap, the MCP agent and the AI
/// prompts keep `waiting` and "Waiting", and the folders on the server keep
/// the names chosen for their roles (`account roles`). A display name never
/// renames an IMAP folder: the phone sees the server's name.
///
/// Also names the five screens of the menu `;` (Contacts, Tags, Groups,
/// Files, History, [`SCREENS`]): the Preferences rename them as the folders
/// (`configuration.md`, "Folder names"). Their English name is their
/// default too; the app, whose screens are named in the user's language
/// otherwise, shows a screen's name only when it is not the English one.
///
/// Always holds the 12 roles, the 3 virtual folders and the 5 screens (20
/// names), so that a client reads one complete map.
///
/// Rust note: `#[serde(transparent)]` serializes the struct as its only
/// field, a plain map: [`flatten`] then gives `folder_names.waiting`, the
/// key `ConfigChanged` announces.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(transparent)]
pub struct FolderNames(BTreeMap<&'static str, String>);

impl Default for FolderNames {
    fn default() -> Self {
        FolderNames(named_folders().map(|(id, english)| (id, english.to_string())).collect())
    }
}

impl FolderNames {
    /// The name shown for `role`.
    pub fn get(&self, role: FolderRole) -> &str {
        // Every role is in the map (`Default`, and the reader starts from it).
        self.0.get(role.as_str()).map(String::as_str).unwrap_or(role.display_name())
    }

    /// The name shown for the folder `id` (a role, or a virtual folder:
    /// `all_mail`); `None` for an id [`named_folders`] does not have.
    pub fn name(&self, id: &str) -> Option<&str> {
        self.0.get(id).map(String::as_str)
    }

    /// The names by role id (`inbox`…), as `config_status` sends them.
    pub fn to_map(&self) -> BTreeMap<String, String> {
        self.0.iter().map(|(k, v)| (k.to_string(), v.clone())).collect()
    }
}

/// The virtual folders of the app (`ui.md`, "Dossiers virtuels"): not
/// folders of the server but views gathering several, which the app lists
/// among the folders. Their id is that of their key (`goto.all_mail`,
/// `keymap.md`), and their English name the app's. The core does not list
/// them (`list_folders` has no row for them): it only names them, so that
/// a user who renames the folders can rename these too.
pub const VIRTUAL_FOLDERS: [(&str, &str); 3] = [("work", "Work"), ("all_mail", "All Mail"), ("everything", "Everything")];

/// The screens of the menu `;` (`ui.md`), as (id, English name): the id is
/// that of their key (`goto.contacts`). `[folder_names]` renames them, and
/// `screens` of `[folder_order]` orders them.
pub const SCREENS: [(&str, &str); 5] =
    [("contacts", "Contacts"), ("tags", "Tags"), ("groups", "Groups"), ("files", "Files"), ("history", "History")];

/// Every name `[folder_names]` holds, as (id, English name): the 12 roles
/// in their order, the 3 virtual folders, then the 5 screens.
///
/// Rust note: `impl Iterator<Item = …>` returns "some iterator" without
/// naming its type (here a `Chain` of a `Map`), which the caller only
/// walks; `'static` says the strings are constants of the program.
pub fn named_folders() -> impl Iterator<Item = (&'static str, &'static str)> {
    FolderRole::ALL.into_iter().map(|r| (r.as_str(), r.display_name())).chain(VIRTUAL_FOLDERS).chain(SCREENS)
}

/// `[folder_order]` (`configuration.md`, "Folder order"): the order of the
/// folders and of the screens wherever the app lists them (the folder
/// column, the menus `;` and `m`, the targets of Quarantine, the help), and
/// the gaps between their blocks. One order for every account and for
/// "all".
///
/// Each list holds ids and [`SEPARATOR`]s: `folders` the 12 roles and the
/// 3 virtual folders, `screens` the 5 screens, which keep a zone of their
/// own after the folders. Every id is always there once: an id the file
/// leaves out (one a later NiceMailer adds) is put at the end, so that no
/// folder is lost. The user's own folders of the server (without a role)
/// are not listed, and the app does not show them for now.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FolderOrder {
    pub folders: Vec<String>,
    pub screens: Vec<String>,
}

/// The gap between two blocks in [`FolderOrder`]: the same spelling as the
/// wide gap of the status bar's `blocks` (`themes.md`).
pub const SEPARATOR: &str = "|";

/// The order of the folders until November 2026 (`geek-ui.md`, "the `;`
/// menu"): four blocks, each ended by the virtual folder that gathers it or
/// more.
pub const DEFAULT_FOLDER_ORDER: [&str; 18] = [
    "inbox", "todo", "waiting", "work", SEPARATOR, //
    "archive", "newsletter", "paperwork", "quarantine", SEPARATOR, //
    "sent", "drafts", "all_mail", SEPARATOR, //
    "deleted", "junk", "banned", "everything",
];

/// The order of the screens: History on its own, as before.
pub const DEFAULT_SCREEN_ORDER: [&str; 6] = ["contacts", "tags", "groups", "files", SEPARATOR, "history"];

impl Default for FolderOrder {
    fn default() -> Self {
        FolderOrder {
            folders: DEFAULT_FOLDER_ORDER.iter().map(|s| s.to_string()).collect(),
            screens: DEFAULT_SCREEN_ORDER.iter().map(|s| s.to_string()).collect(),
        }
    }
}

impl FolderOrder {
    /// The ids `folders` must hold: the roles and the virtual folders.
    pub fn folder_ids() -> impl Iterator<Item = &'static str> {
        FolderRole::ALL.into_iter().map(|r| r.as_str()).chain(VIRTUAL_FOLDERS.iter().map(|(id, _)| *id))
    }

    /// The ids `screens` must hold.
    pub fn screen_ids() -> impl Iterator<Item = &'static str> {
        SCREENS.iter().map(|(id, _)| *id)
    }

    /// Checks one list as written (`folders` or `screens`, whose ids are
    /// `ids`) and completes it: the ids left out are added at the end.
    /// `Err` gives the reason a list is refused: an unknown id, an id twice,
    /// a separator first, last or next to another one (a gap with nothing
    /// on one of its sides).
    ///
    /// Used by the reader of the file and by the Preferences before they
    /// write ([`crate::folder_settings::apply_config`]).
    pub fn complete(written: &[String], ids: impl Iterator<Item = &'static str>) -> Result<Vec<String>, String> {
        let ids: Vec<&str> = ids.collect();
        let mut out: Vec<String> = Vec::new();
        for (i, id) in written.iter().enumerate() {
            if id == SEPARATOR {
                if i == 0 || i + 1 == written.len() {
                    return Err("a separator cannot be first or last".into());
                }
                if written[i - 1] == SEPARATOR {
                    return Err("two separators cannot follow each other".into());
                }
            } else if !ids.contains(&id.as_str()) {
                return Err(format!("{id:?} is unknown; the ids are {}, and \"{SEPARATOR}\" for a gap", ids.join(", ")));
            } else if out.contains(id) {
                return Err(format!("{id:?} is listed twice"));
            }
            out.push(id.clone());
        }
        for id in ids {
            if !out.iter().any(|x| x == id) {
                out.push(id.to_string());
            }
        }
        Ok(out)
    }
}

/// The longest folder name, in characters: the longest English one has 10,
/// the longest proposed French one 13. Beyond 24, the name no longer fits
/// the status bar block or the folder column of "Everything" at the usual
/// text sizes, and it is more likely a mistake than a name.
pub const FOLDER_NAME_MAX_CHARS: usize = 24;

/// Whether `name` can be the `config_sync_author` of an account, as the
/// file would accept it once trimmed: the rule of `nm_sync`, for a client
/// that gives the name (`add_account`, `update_account`).
pub fn valid_sync_author(name: &str) -> bool {
    nm_sync::valid_author(name.trim())
}

/// Longest `config_sync_author`: a name read in a history column, not a
/// sentence (`synchronisation-configuration.md`, section 8). The sync
/// format holds the rule (`nm-sync`), so a name this file accepts is one
/// a message subject accepts too.
pub const SYNC_AUTHOR_MAX_CHARS: usize = nm_sync::AUTHOR_MAX_CHARS;

/// The French names the created `config.toml` proposes, commented out
/// (`configuration.md`, "Noms des dossiers"): removing the `# ` of a line
/// gives that folder its French name. French only: it is the reference
/// language of the project and was reviewed; the other languages of the app
/// are machine-translated and awaiting review (`localisation.md`).
///
/// By id, in the order of [`named_folders`].
pub const FOLDER_NAMES_PROPOSED: [(&str, &str); 20] = [
    ("inbox", "Réception"),
    ("todo", "À faire"),
    ("waiting", "En attente"),
    ("archive", "Archives"),
    ("sent", "Envoyés"),
    ("drafts", "Brouillons"),
    ("newsletter", "Newsletters"),
    ("paperwork", "Administratif"),
    ("quarantine", "Quarantaine"),
    ("deleted", "Corbeille"),
    ("junk", "Indésirables"),
    ("banned", "Bannis"),
    // Work gathers Inbox, Todo and Waiting: what is in progress.
    ("work", "En cours"),
    ("all_mail", "Tous les mails"),
    ("everything", "Tout"),
    // The screens, under the names the app gives them in French.
    ("contacts", "Contacts"),
    ("tags", "Tags"),
    ("groups", "Groupes"),
    ("files", "Fichiers"),
    ("history", "Historique"),
];

/// `[ai]` (`ia.md`, sections 3 and 13): the AI assistance, off by default.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AiSettings {
    /// Allow mail to be sent to the AI provider, for every account. Off,
    /// the AI menu is not shown and the core refuses every run.
    pub enabled: bool,
    /// The provider in use. The settings of the others are kept, so that
    /// coming back to one asks nothing again (`ia.md`, section 3).
    pub provider: AiProvider,
    /// The table of each provider, `[ai.<provider>]`.
    ///
    /// Rust note: `#[serde(flatten)]` writes the fields of `providers` as if
    /// they were fields of `AiSettings`, so the keys `ConfigChanged` names
    /// are `ai.claude.models.fast`, as in the file, not
    /// `ai.providers.claude…`.
    #[serde(flatten)]
    pub providers: AiProviders,
    /// Longest duration of one run, in seconds.
    pub timeout_secs: u64,
    /// Runs at the same time.
    pub max_parallel: u64,
    /// Conversations per call of a batch (`selection` scope).
    pub batch_size: u64,
    /// Most conversations a prompt sends when it takes the whole folder.
    pub max_folder_items: u64,
    /// Days before the content of the run history is purged.
    pub history_days: u64,
}

impl Default for AiSettings {
    fn default() -> Self {
        AiSettings {
            enabled: false,
            provider: AiProvider::Claude,
            providers: AiProviders::default(),
            timeout_secs: 120,
            max_parallel: 2,
            batch_size: 20,
            max_folder_items: 500,
            history_days: 30,
        }
    }
}

impl AiSettings {
    /// The settings of `provider`.
    pub fn of(&self, provider: AiProvider) -> &AiProviderSettings {
        self.providers.get(provider)
    }

    /// The settings of the provider in use.
    pub fn active(&self) -> &AiProviderSettings {
        self.of(self.provider)
    }

    /// The route of the provider in use: what the layers below know, and
    /// what the history records (`ia.md`, section 3, "Fournisseurs et
    /// voies").
    pub fn route(&self) -> AiRoute {
        AiRoute::of(self.provider, self.active().access)
    }

    /// The model the provider in use gives to `level`; `None` when none is
    /// chosen (Ollama and OpenAI-compatible servers have no default).
    /// `fast` left empty takes the model of `default`.
    pub fn model(&self, level: AiLevel) -> Option<&str> {
        let m = &self.active().models;
        match level {
            AiLevel::Fast => m.fast.as_deref().or(m.default.as_deref()),
            AiLevel::Default => m.default.as_deref(),
            AiLevel::High => m.high.as_deref().or(m.default.as_deref()),
        }
    }
}

/// `ai.provider`: the six providers the user chooses from (`ia.md`,
/// section 3). The list is closed: the core knows each one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum AiProvider {
    Claude,
    /// OpenAI, shown as "ChatGPT", the name users know.
    Openai,
    Gemini,
    Mistral,
    Ollama,
    /// A server that speaks OpenAI's Chat Completions: LM Studio, vLLM,
    /// OpenRouter…
    OpenaiCompatible,
}

impl AiProvider {
    /// Every provider, in the order the Preferences list them.
    pub const ALL: [AiProvider; 6] =
        [AiProvider::Claude, AiProvider::Openai, AiProvider::Gemini, AiProvider::Mistral, AiProvider::Ollama, AiProvider::OpenaiCompatible];

    pub fn as_str(self) -> &'static str {
        match self {
            AiProvider::Claude => "claude",
            AiProvider::Openai => "openai",
            AiProvider::Gemini => "gemini",
            AiProvider::Mistral => "mistral",
            AiProvider::Ollama => "ollama",
            AiProvider::OpenaiCompatible => "openai-compatible",
        }
    }

    pub fn parse(s: &str) -> Option<AiProvider> {
        AiProvider::ALL.into_iter().find(|p| p.as_str() == s)
    }

    /// The accesses the user chooses from: subscription (`cli`) or API key
    /// (`api`) for Claude, ChatGPT and Gemini; the key alone for Mistral
    /// (its CLI is not taken in v1); none for Ollama and OpenAI-compatible
    /// servers, reached at an address.
    pub fn accesses(self) -> &'static [AiAccess] {
        match self {
            AiProvider::Claude | AiProvider::Openai | AiProvider::Gemini => &[AiAccess::Cli, AiAccess::Api],
            AiProvider::Mistral => &[AiAccess::Api],
            AiProvider::Ollama | AiProvider::OpenaiCompatible => &[],
        }
    }

    /// The access when the file says none: the subscription for Claude,
    /// as before the other providers (the user who has Claude Code); the
    /// key for the others, whose CLI needs its phase 0 first.
    pub fn default_access(self) -> Option<AiAccess> {
        match self {
            AiProvider::Claude => Some(AiAccess::Cli),
            AiProvider::Openai | AiProvider::Gemini | AiProvider::Mistral => Some(AiAccess::Api),
            AiProvider::Ollama | AiProvider::OpenaiCompatible => None,
        }
    }

    /// Whether the provider takes an API key, kept in the Keychain: all
    /// but Ollama (`ia.md`, section 3). An OpenAI-compatible server takes
    /// one when it asks for it.
    pub fn takes_key(self) -> bool {
        self != AiProvider::Ollama
    }

    /// Whether the provider is reached at an address the user gives.
    pub fn has_url(self) -> bool {
        matches!(self, AiProvider::Ollama | AiProvider::OpenaiCompatible)
    }

    /// The models of the levels `fast`, `default` and `high` when the file
    /// names none. Fixed here and reviewed at each version of NiceMailer
    /// (`ia.md`, section 3, "Modèle"); none for Ollama and OpenAI-compatible
    /// servers, whose models are what the user installed.
    pub fn default_models(self) -> AiModels {
        let (fast, default, high) = match self {
            AiProvider::Claude => ("claude-haiku-5-5", "claude-sonnet-5-5", "claude-opus-5-5"),
            // Checked against each provider's list of models on 1 December
            // 2026: OpenAI shuts gpt-5 down on 11 December 2026, Google
            // routes the 2.5 models elsewhere.
            AiProvider::Openai => ("gpt-6-luna", "gpt-6.2-sol", "gpt-6.2-astra"),
            AiProvider::Gemini => ("gemini-3.5-flash-lite", "gemini-4-hydrogen", "gemini-4-neon"),
            // `mistral-small-latest` follows Mistral's newest small model;
            // the medium one is deprecated, and the large one has no
            // `-latest` name Mistral documents. Nothing above Large 4: the
            // standard level is already the most capable.
            AiProvider::Mistral => ("mistral-small-latest", "mistral-large-4-0", "mistral-large-4-0"),
            AiProvider::Ollama | AiProvider::OpenaiCompatible => return AiModels::default(),
        };
        AiModels { fast: Some(fast.into()), default: Some(default.into()), high: Some(high.into()) }
    }
}

/// `ai.<provider>.access`: how a provider is reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum AiAccess {
    /// The user's subscription, through the provider's CLI that the user
    /// installed and signed in to.
    Cli,
    /// An API key, kept in the Keychain, billed per use.
    Api,
}

impl AiAccess {
    pub fn as_str(self) -> &'static str {
        match self {
            AiAccess::Cli => "cli",
            AiAccess::Api => "api",
        }
    }
}

/// A route (`voie`, `ia.md`, section 3): a provider and its access, the
/// one name the layers below and the history know.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum AiRoute {
    ClaudeCode,
    AnthropicApi,
    Codex,
    OpenaiApi,
    /// Antigravity (`agy`), Google's CLI that replaced Gemini CLI.
    Antigravity,
    GeminiApi,
    MistralApi,
    Ollama,
    OpenaiCompatible,
}

impl AiRoute {
    /// The route of `provider` reached by `access`. An access the provider
    /// does not offer cannot be read from the file, so it falls back on the
    /// provider's only route.
    pub fn of(provider: AiProvider, access: Option<AiAccess>) -> AiRoute {
        let cli = access == Some(AiAccess::Cli);
        match provider {
            AiProvider::Claude if cli => AiRoute::ClaudeCode,
            AiProvider::Claude => AiRoute::AnthropicApi,
            AiProvider::Openai if cli => AiRoute::Codex,
            AiProvider::Openai => AiRoute::OpenaiApi,
            AiProvider::Gemini if cli => AiRoute::Antigravity,
            AiProvider::Gemini => AiRoute::GeminiApi,
            AiProvider::Mistral => AiRoute::MistralApi,
            AiProvider::Ollama => AiRoute::Ollama,
            AiProvider::OpenaiCompatible => AiRoute::OpenaiCompatible,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            AiRoute::ClaudeCode => "claude-code",
            AiRoute::AnthropicApi => "anthropic-api",
            AiRoute::Codex => "codex",
            AiRoute::OpenaiApi => "openai-api",
            AiRoute::Antigravity => "antigravity",
            AiRoute::GeminiApi => "gemini-api",
            AiRoute::MistralApi => "mistral-api",
            AiRoute::Ollama => "ollama",
            AiRoute::OpenaiCompatible => "openai-compatible",
        }
    }

    /// Whether the route runs a CLI with the user's subscription.
    pub fn is_cli(self) -> bool {
        matches!(self, AiRoute::ClaudeCode | AiRoute::Codex | AiRoute::Antigravity)
    }
}

/// The level of model a prompt asks for (`ia.md`, section 3, "Modèle"):
/// each provider maps each level to one of its models, so that prompts stay
/// the same whatever the provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum AiLevel {
    /// Quick and cheap: sorting the Quarantine.
    Fast,
    Default,
    /// The most capable model, for the prompts that need it.
    High,
}

impl AiLevel {
    pub fn as_str(self) -> &'static str {
        match self {
            AiLevel::Fast => "fast",
            AiLevel::Default => "default",
            AiLevel::High => "high",
        }
    }

    pub const ALL: [AiLevel; 3] = [AiLevel::Fast, AiLevel::Default, AiLevel::High];

    pub fn parse(s: &str) -> Option<AiLevel> {
        match s {
            "fast" => Some(AiLevel::Fast),
            "default" => Some(AiLevel::Default),
            "high" => Some(AiLevel::High),
            _ => None,
        }
    }
}

/// The table of each provider.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AiProviders {
    pub claude: AiProviderSettings,
    pub openai: AiProviderSettings,
    pub gemini: AiProviderSettings,
    pub mistral: AiProviderSettings,
    pub ollama: AiProviderSettings,
    #[serde(rename = "openai-compatible")]
    pub openai_compatible: AiProviderSettings,
}

impl Default for AiProviders {
    fn default() -> Self {
        AiProviders {
            claude: AiProviderSettings::default_of(AiProvider::Claude),
            openai: AiProviderSettings::default_of(AiProvider::Openai),
            gemini: AiProviderSettings::default_of(AiProvider::Gemini),
            mistral: AiProviderSettings::default_of(AiProvider::Mistral),
            ollama: AiProviderSettings::default_of(AiProvider::Ollama),
            openai_compatible: AiProviderSettings::default_of(AiProvider::OpenaiCompatible),
        }
    }
}

impl AiProviders {
    pub fn get(&self, p: AiProvider) -> &AiProviderSettings {
        match p {
            AiProvider::Claude => &self.claude,
            AiProvider::Openai => &self.openai,
            AiProvider::Gemini => &self.gemini,
            AiProvider::Mistral => &self.mistral,
            AiProvider::Ollama => &self.ollama,
            AiProvider::OpenaiCompatible => &self.openai_compatible,
        }
    }

    fn get_mut(&mut self, p: AiProvider) -> &mut AiProviderSettings {
        match p {
            AiProvider::Claude => &mut self.claude,
            AiProvider::Openai => &mut self.openai,
            AiProvider::Gemini => &mut self.gemini,
            AiProvider::Mistral => &mut self.mistral,
            AiProvider::Ollama => &mut self.ollama,
            AiProvider::OpenaiCompatible => &mut self.openai_compatible,
        }
    }
}

/// `[ai.<provider>]`. A key that has no sense for the provider (`url` for
/// Claude) is not read: it is an unknown key, a warning.
///
/// Rust note: `skip_serializing_if` leaves a `None` out of the serialized
/// form, so that [`flatten`] lists only the keys a provider has
/// (`ai.ollama.url`, not `ai.claude.url = null`).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AiProviderSettings {
    /// `cli` or `api`; `None` for a provider without the choice.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub access: Option<AiAccess>,
    /// The CLI binary (access `cli`); `None`: searched (`ia.md`, section 3).
    #[serde(skip_serializing_if = "Option::is_none", serialize_with = "serialize_opt_path")]
    pub path: Option<PathBuf>,
    /// The server's address (Ollama, OpenAI-compatible).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// The name shown for an OpenAI-compatible server.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub models: AiModels,
    /// Ollama: the largest context asked for, in tokens.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context: Option<u64>,
}

impl AiProviderSettings {
    /// The settings of `p` when its table is absent.
    pub fn default_of(p: AiProvider) -> Self {
        AiProviderSettings {
            access: p.default_access(),
            path: None,
            url: (p == AiProvider::Ollama).then(|| OLLAMA_URL.to_string()),
            name: None,
            models: p.default_models(),
            context: (p == AiProvider::Ollama).then_some(OLLAMA_CONTEXT),
        }
    }
}

/// `ai.<provider>.models`: the model of each level.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct AiModels {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fast: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub high: Option<String>,
}

/// Where Ollama listens when it is installed on the Mac.
pub const OLLAMA_URL: &str = "http://localhost:11434";
/// `ai.ollama.context` by default, in tokens: room for a long conversation
/// without asking a small Mac for more memory than it has.
pub const OLLAMA_CONTEXT: u64 = 32_768;

/// Why an address of `ai.<provider>.url` is refused, or `None` when it is
/// valid (`ia.md`, section 3, "Clés et adresses"): `http` or `https`, a host,
/// and no user name nor password, since the key goes to the Keychain.
pub fn ai_url_problem(url: &str) -> Option<&'static str> {
    if url.contains(char::is_whitespace) || url.contains(char::is_control) {
        return Some("must name a server");
    }
    let Some(rest) = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://")) else {
        return Some("must start with http:// or https://");
    };
    if rest.contains('?') || rest.contains('#') {
        return Some("must not hold a query string or a fragment");
    }
    let authority = rest.split('/').next().unwrap_or("");
    if authority.contains('@') {
        return Some("must not hold a user name or a password: the key goes to the Keychain (nicemailer ai key set)");
    }
    if authority.is_empty() || authority.starts_with(':') {
        return Some("must name a server");
    }
    let port_part = if let Some(after_open) = authority.strip_prefix('[') {
        let Some((v6, tail)) = after_open.split_once(']') else {
            return Some("must name a server");
        };
        if v6.parse::<std::net::Ipv6Addr>().is_err() {
            return Some("must name a server");
        }
        if tail.is_empty() {
            None
        } else if let Some(p) = tail.strip_prefix(':') {
            Some(p)
        } else {
            return Some("must name a server");
        }
    } else if let Some((host, p)) = authority.split_once(':') {
        if host.is_empty() || p.contains(':') {
            return Some("must name a server");
        }
        Some(p)
    } else {
        None
    };
    if let Some(p) = port_part {
        if p.parse::<u16>().ok().filter(|&n| n >= 1).is_none() {
            return Some("port must be between 1 and 65535");
        }
    }
    None
}

/// Extracts the normalized host (without brackets or port) from an `http://`
/// or `https://` URL, used for local-host checks and Keychain host binding.
pub fn ai_url_host(url: &str) -> Option<String> {
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"))?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = if let Some(v6) = authority.strip_prefix('[') {
        v6.split(']').next().unwrap_or("")
    } else {
        authority.split(':').next().unwrap_or("")
    };
    if host.is_empty() { None } else { Some(host.to_ascii_lowercase()) }
}

/// Whether `url` sends in clear text to another machine: `http` to a host
/// that is not this Mac (`localhost`, `127.0.0.0/8`, `::1`). Allowed, but
/// said (`ia.md`, section 3, "Clés et adresses").
pub fn ai_url_in_clear(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("http://") else { return false };
    !url_is_local_rest(rest)
}

/// Whether `url` names this Mac.
pub fn ai_url_is_local(url: &str) -> bool {
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://")).unwrap_or(url);
    url_is_local_rest(rest)
}

fn url_is_local_rest(rest: &str) -> bool {
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    // `[::1]:11434`: the brackets hold an IPv6 address, the port follows.
    let host = if let Some(v6) = authority.strip_prefix('[') {
        v6.split(']').next().unwrap_or("")
    } else {
        authority.split(':').next().unwrap_or("")
    };
    let host = host.to_ascii_lowercase();
    host == "localhost"
        || host.parse::<std::net::Ipv4Addr>().is_ok_and(|ip| ip.is_loopback())
        || host.parse::<std::net::Ipv6Addr>().is_ok_and(|ip| ip.is_loopback())
}

/// `save_sent` of an account (`reponse.md`, section 9).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SaveSent {
    /// Copy to Sent, unless the provider does it itself (Gmail, Fastmail).
    Auto,
    Always,
    Never,
}

impl SaveSent {
    pub fn rule(self) -> nm_core::compose::SaveSent {
        match self {
            SaveSent::Auto => nm_core::compose::SaveSent::Auto,
            SaveSent::Always => nm_core::compose::SaveSent::Always,
            SaveSent::Never => nm_core::compose::SaveSent::Never,
        }
    }
}

/// One `[accounts.<key>]` table.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AccountConfig {
    /// Main address of the account.
    pub email: String,
    pub display_name: Option<String>,
    pub auth: AuthMethod,
    /// Whether this account carries the synchronized configuration
    /// (`synchronisation-configuration.md`).
    pub config_sync: bool,
    /// The name this Mac signs its changes with in the synchronized
    /// configuration, shown in the other Macs' history
    /// (`synchronisation-configuration.md`, section 8). Required when
    /// `config_sync` is true.
    pub config_sync_author: Option<String>,
    /// Never change anything on this account's server: the mail is
    /// synchronized and screened "dry" (where each mail would go is
    /// journaled, nothing moves), and the commands that change mail are
    /// refused (`docs/sync.md`, "Read-only accounts").
    pub read_only: bool,
    /// Trusted `authserv-id` of `Authentication-Results`, replacing the
    /// detected one (`configuration.md`, section 6).
    pub authserv_id: Option<String>,
    pub imap: ServerConfig,
    /// The server mail is sent through; without it, the account cannot
    /// send (`reponse.md`, section 3).
    pub smtp: Option<ServerConfig>,
    /// Whether NiceMailer copies a sent mail to Sent (`reponse.md`,
    /// section 9).
    pub save_sent: SaveSent,
    /// Other sending addresses of the account.
    pub identities: Vec<Identity>,
    /// The signature of the main address (`signature`), plain text
    /// written under `-- ` in a new draft (`configuration.md`, section 6,
    /// "Signatures"). None: no signature.
    pub signature: Option<String>,
    /// Optional hex color (`#RRGGBB` or `#RRGGBBAA`) distinguishing this
    /// account in Settings, the account picker and the message list.
    pub color: Option<String>,
    /// General `[sync]` settings, overridden by `[accounts.<key>.sync]`.
    pub sync: SyncSettings,
    /// General `[import]` settings, overridden by `[accounts.<key>.import]`.
    pub import: ImportSettings,
}

/// An inactive `[accounts.<key>]` table in `accounts.toml`, whose
/// `[accounts.<key>.imap]` (and `.smtp`) sections are commented out.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct InactiveAccountConfig {
    pub email: String,
    pub display_name: Option<String>,
    pub auth: AuthMethod,
    pub config_sync: bool,
    pub config_sync_author: Option<String>,
    pub read_only: bool,
    /// Identities declared on the inactive account: still count as the user's
    /// own addresses so `remove_own_from_groups` keeps them out of groups.
    pub identities: Vec<Identity>,
    /// The signature of the main address, kept while the account is off so
    /// that Settings can still show and edit it.
    pub signature: Option<String>,
    /// Optional hex color (`#RRGGBB` or `#RRGGBBAA`), kept while the account
    /// is inactive so Settings can still display and edit it.
    pub color: Option<String>,
}

enum ParsedAccount {
    Active(AccountConfig),
    Inactive(InactiveAccountConfig),
}

/// Whether `text` (`accounts.toml`) contains a commented-out
/// `[accounts.<key>.imap]` section header scoped under the live
/// `[accounts.<key>]` table (never matching the commented-out example account
/// `perso` in `accounts_template()`).
pub fn has_commented_imap(text: &str, key: &str) -> bool {
    let target = format!("accounts.{key}.imap");
    let account_prefix = format!("accounts.{key}");
    let account_sub = format!("accounts.{key}.");
    let mut in_live_account = false;
    for line in text.lines() {
        let t = line.trim_start();
        if let Some(rest) = t.strip_prefix('#') {
            if !in_live_account {
                continue;
            }
            let after = rest.trim_start();
            if let Some(h) = parse_header_name(after)
                && h == target
            {
                return true;
            }
        } else if let Some(h) = parse_header_name(t) {
            in_live_account = h == account_prefix || h.starts_with(&account_sub);
        }
    }
    false
}

/// Extracts the section name from a TOML header line (`[a.b]` or `[[a.b]]`),
/// ignoring a trailing `# ...` comment.
fn parse_header_name(trimmed: &str) -> Option<&str> {
    if !trimmed.starts_with('[') {
        return None;
    }
    let body = trimmed.split('#').next().unwrap_or("").trim();
    body.strip_prefix("[[").and_then(|s| s.strip_suffix("]]")).or_else(|| body.strip_prefix('[').and_then(|s| s.strip_suffix(']')))
}

/// `auth`: how the core proves who it is to the servers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthMethod {
    Password,
    /// A browser sign-in, its refresh token in the Keychain
    /// (`specifications/oauth2.md`).
    Oauth2,
}

/// `security` of a server.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Security {
    /// TLS from the first byte (IMAP 993, SMTP 465). The default.
    Tls,
    /// Plain connection upgraded to TLS by `STARTTLS` (IMAP 143, SMTP 587).
    Starttls,
    /// No encryption at all. Accepted only for a server on this Mac
    /// (`localhost`): elsewhere it would send the password in clear text.
    None,
}

/// `[accounts.<key>.imap]` or `[accounts.<key>.smtp]`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ServerConfig {
    pub host: String,
    pub port: u16,
    pub security: Security,
    /// Login name; the account's address by default.
    pub username: String,
    /// Extra certificate authority (PEM file) trusted for this server, on
    /// top of the system's: for a self-hosted server, and for the test
    /// servers (`dev/dovecot`). Certificate checks are never disabled.
    #[serde(serialize_with = "serialize_opt_path")]
    pub ca_file: Option<PathBuf>,
}

/// Serializes an optional `PathBuf` lossily as UTF-8 so [`flatten`] never
/// panics if `HOME` or a configured path contains non-UTF-8 bytes.
fn serialize_opt_path<S: serde::Serializer>(path: &Option<PathBuf>, s: S) -> Result<S::Ok, S::Error> {
    match path {
        Some(p) => s.serialize_some(&p.to_string_lossy()),
        None => s.serialize_none(),
    }
}

/// One entry of `[[accounts.<key>.identities]]`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Identity {
    pub email: String,
    pub name: Option<String>,
    /// The signature of this address (`signature`), plain text; None: no
    /// signature (`configuration.md`, section 6, "Signatures").
    pub signature: Option<String>,
}

/// Whether `v` reads as an email address for the file: something, `@`,
/// something, no space nor control character. The servers decide the
/// rest; this only keeps a typing mistake out of the file.
pub fn valid_email(v: &str) -> bool {
    matches!(v.split_once('@'), Some((local, domain)) if !local.is_empty() && !domain.is_empty())
        && !v.contains(char::is_whitespace)
        && !v.contains(char::is_control)
}

/// The longest signature accepted, in characters: a signature is a few
/// lines (a name, a role, a phone number), not a letter. The bound keeps a
/// pasted document out of every draft.
pub const SIGNATURE_MAX_CHARS: usize = 2_000;

/// A signature as drafts use it (`configuration.md`, section 6,
/// "Signatures"): line ends made `\n`, the spaces at the end of each line
/// and the blank lines around the text removed. `None` when nothing is
/// left: an empty signature is no signature.
///
/// The `-- ` separator is not part of it: it is written by the drafts, so
/// a signature typed with its own `-- ` first line loses it here rather
/// than showing two.
pub fn clean_signature(raw: &str) -> Option<String> {
    let unified = raw.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<&str> = unified.lines().map(str::trim_end).collect();
    let mut text = lines.join("\n");
    // Rust note: `trim_matches` with a closure removes the characters it
    // accepts at both ends; here the blank lines around the text.
    text = text.trim_matches('\n').to_string();
    if let Some(rest) = text.strip_prefix("--\n").or_else(|| text.strip_prefix("-- \n")) {
        text = rest.trim_start_matches('\n').to_string();
    } else if text == "--" {
        text.clear();
    }
    (!text.trim().is_empty()).then_some(text)
}

/// A secret (a password, an OAuth2 token) that never shows in logs or debug
/// output. Defined in `nm-core` so that `nm-proto`'s SASL modules take it
/// too (`specifications/oauth2.md`, section 7); re-exported here because
/// the engine's secrets (`secrets.rs`, `keychain.rs`) use it.
pub use nm_core::secret::SecretString;

// ---------------------------------------------------------------------------
// Problems
// ---------------------------------------------------------------------------

/// An error or a warning about the file, with where it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Problem {
    /// The file concerned: [`CONFIG_FILE`], [`ACCOUNTS_FILE`],
    /// `keymap.toml`, or a theme (`themes/clean.toml`). Needed since there
    /// are several: a line number alone would not say where to look. Rust
    /// note: a `String` rather than a `&'static str`, because the name of a
    /// theme file is only known at run time.
    pub file: String,
    /// Line of the file, from 1; `None` when the problem is not on a line
    /// (the file cannot be read).
    pub line: Option<u32>,
    /// Dotted key concerned, e.g. `accounts.perso.imap.port`.
    pub key: Option<String>,
    pub message: String,
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.file)?;
        if let Some(line) = self.line {
            write!(f, ", line {line}")?;
        }
        f.write_str(": ")?;
        if let Some(key) = &self.key {
            write!(f, "{key}: ")?;
        }
        f.write_str(&self.message)
    }
}

/// A valid file: its settings, and the warnings about it.
#[derive(Debug, Clone, PartialEq)]
pub struct Parsed {
    pub config: Config,
    /// Unknown keys.
    pub warnings: Vec<Problem>,
}

// ---------------------------------------------------------------------------
// Reading the file
// ---------------------------------------------------------------------------

/// Path of `config.toml`: `NICEMAILER_CONFIG` when set and non-empty,
/// otherwise `~/.config/nicemailer/config.toml` (`configuration.md`, section 3).
pub fn default_path() -> PathBuf {
    if let Some(p) = std::env::var_os("NICEMAILER_CONFIG").filter(|p| !p.is_empty()) {
        return PathBuf::from(p);
    }
    home().join(".config/nicemailer").join(CONFIG_FILE)
}

/// Path of `accounts.toml`: next to `config_path`, whatever its name. One
/// variable (`NICEMAILER_CONFIG`) thus moves both files, and they cannot
/// be separated by mistake (a test core reading the real accounts).
pub fn accounts_path(config_path: &Path) -> PathBuf {
    config_path.with_file_name(ACCOUNTS_FILE)
}

fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."))
}

/// Reads one of the files; `file` ([`CONFIG_FILE`] or [`ACCOUNTS_FILE`])
/// names it in the problems. A missing file is `Ok(None)`: it means "no
/// settings", not an error.
pub fn read(path: &Path, file: &'static str) -> Result<Option<String>, Problem> {
    match std::fs::read(path) {
        Ok(bytes) => String::from_utf8(bytes)
            .map(Some)
            .map_err(|_| Problem { file: file.into(), line: None, key: None, message: "the file is not valid UTF-8".into() }),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(Problem { file: file.into(), line: None, key: None, message: format!("cannot read {}: {e}", path.display()) }),
    }
}

/// Reads both files: `config_path`, and `accounts.toml` next to it.
pub fn read_both(config_path: &Path) -> Result<(Option<String>, Option<String>), Problem> {
    Ok((read(config_path, CONFIG_FILE)?, read(&accounts_path(config_path), ACCOUNTS_FILE)?))
}

/// Parses and validates the text of the two files (`""` for a missing
/// one). `config.toml` is read first: its `[sync]` and `[import]` are the
/// base of each account's overrides.
pub fn parse(config_text: &str, accounts_text: &str) -> Result<Parsed, Problem> {
    let doc = document(config_text, CONFIG_FILE)?;
    let mut r = Reader { text: config_text, file: CONFIG_FILE, warnings: Vec::new() };
    let mut config = r.config(doc.as_table())?;
    let mut warnings = r.warnings;

    let doc = document(accounts_text, ACCOUNTS_FILE)?;
    let mut r = Reader { text: accounts_text, file: ACCOUNTS_FILE, warnings: Vec::new() };
    let (accounts, inactive_accounts) = r.accounts_file(doc.as_table(), &config.sync, &config.import)?;
    config.accounts = accounts;
    config.inactive_accounts = inactive_accounts;
    warnings.append(&mut r.warnings);
    Ok(Parsed { config, warnings })
}

/// Validates `accounts.toml` alone, against the default general settings:
/// what a writer checks before saving it (`config_write`). The bounds of an
/// override do not depend on the general values, so a file valid here is
/// valid with any `config.toml`.
pub fn parse_accounts(text: &str) -> Result<BTreeMap<String, AccountConfig>, Problem> {
    Ok(parse("", text)?.config.accounts)
}

/// The TOML tree of a file, or its syntax error with the line.
fn document<'a>(text: &'a str, file: &'static str) -> Result<toml_edit::Document<&'a str>, Problem> {
    toml_edit::Document::parse(text).map_err(|e| Problem {
        file: file.into(),
        line: e.span().map(|s| line_of(text, s.start)),
        key: None,
        // The parser's message may span several lines (it quotes the
        // source); the first one says what is wrong.
        message: e.message().lines().next().unwrap_or("invalid TOML").to_string(),
    })
}

/// Line (from 1) of the byte `offset` of `text`.
pub(crate) fn line_of(text: &str, offset: usize) -> u32 {
    let end = offset.min(text.len());
    text.as_bytes()[..end].iter().filter(|&&b| b == b'\n').count() as u32 + 1
}

/// Walks the parsed tree of one file and builds its part of the [`Config`].
struct Reader<'t> {
    text: &'t str,
    /// The file read, named in every problem.
    file: &'static str,
    warnings: Vec<Problem>,
}

/// One table of the file being read: which keys it has, which were read.
///
/// Rust note: `'a` is a *lifetime*: the section borrows the parsed tree,
/// and the compiler checks that the tree outlives it. `&'a dyn TableLike`
/// is a reference to "any type implementing the `TableLike` trait", here
/// either a `[table]` or an inline `{ table }`, which `toml_edit` models as
/// two types with the same interface.
struct Section<'a> {
    table: &'a dyn TableLike,
    /// Dotted path of the table, `""` for the root.
    path: String,
    /// Line of the table's header, for the errors about a missing key.
    line: Option<u32>,
    /// Keys read so far; the others are unknown.
    read: Vec<&'static str>,
}

impl<'a> Section<'a> {
    fn key(&self, key: &str) -> String {
        if self.path.is_empty() { key.to_string() } else { format!("{}.{key}", self.path) }
    }

    /// The item of `key`, marked as known.
    fn get(&mut self, key: &'static str) -> Option<&'a Item> {
        self.read.push(key);
        // Rust note: `self.table` is a `&'a dyn TableLike`, so what `get`
        // returns lives as long as the tree (`'a`), not only as long as
        // this method call.
        let table: &'a dyn TableLike = self.table;
        table.get(key).filter(|i| !i.is_none())
    }
}

/// The `Result` of the reader: a value, or the problem that refuses the file.
type R<T> = Result<T, Problem>;

impl<'t> Reader<'t> {
    fn line(&self, span: Option<Range<usize>>) -> Option<u32> {
        span.map(|s| line_of(self.text, s.start))
    }

    fn problem(&self, item: Option<&Item>, key: String, message: impl Into<String>) -> Problem {
        Problem { file: self.file.into(), line: self.line(item.and_then(|i| i.span())), key: Some(key), message: message.into() }
    }

    /// Error on a missing required key, placed on the table's header.
    fn missing(&self, s: &Section, key: &str) -> Problem {
        Problem { file: self.file.into(), line: s.line, key: Some(s.key(key)), message: "required key missing".into() }
    }

    /// Ends a section: every key not read is reported as unknown.
    fn finish(&mut self, s: Section) {
        for (key, item) in s.table.iter() {
            if !s.read.contains(&key) && !item.is_none() {
                let line = s.table.get_key_value(key).and_then(|(k, _)| k.span()).or_else(|| item.span());
                self.warnings.push(Problem {
                    file: self.file.into(),
                    line: self.line(line),
                    key: Some(s.key(key)),
                    message: "unknown key, ignored".into(),
                });
            }
        }
    }

    /// The sub-table `key` of `s`, if present.
    fn table<'a>(&self, s: &mut Section<'a>, key: &'static str) -> R<Option<Section<'a>>> {
        let Some(item) = s.get(key) else { return Ok(None) };
        let Some(table) = item.as_table_like() else {
            return Err(self.problem(Some(item), s.key(key), "expected a table"));
        };
        let line = s.table.get_key_value(key).and_then(|(k, _)| k.span()).or_else(|| item.span());
        Ok(Some(Section { table, path: s.key(key), line: self.line(line), read: Vec::new() }))
    }

    fn bool(&self, s: &mut Section, key: &'static str, default: bool) -> R<bool> {
        match s.get(key) {
            None => Ok(default),
            Some(item) => item
                .as_value()
                .and_then(|v| v.as_bool())
                .ok_or_else(|| self.problem(Some(item), s.key(key), "expected true or false")),
        }
    }

    fn int(&self, s: &mut Section, key: &'static str, default: u64, range: RangeInclusive<u64>) -> R<u64> {
        let Some(item) = s.get(key) else { return Ok(default) };
        let Some(v) = item.as_value().and_then(|v| v.as_integer()) else {
            return Err(self.problem(Some(item), s.key(key), "expected an integer"));
        };
        // Rust note: `u64::try_from` fails on a negative number instead of
        // wrapping it around, as `as u64` would.
        match u64::try_from(v) {
            Ok(v) if range.contains(&v) => Ok(v),
            _ => Err(self.problem(
                Some(item),
                s.key(key),
                format!("must be between {} and {}", range.start(), range.end()),
            )),
        }
    }

    /// `config_sync_author`: the name in the subject of the sync messages,
    /// after the second `_` (`synchronisation-configuration.md`, section 4).
    /// One line, no control character, 64 characters at most; required
    /// when `config_sync` is on, since every change carries it.
    fn sync_author(&self, s: &mut Section, config_sync: bool) -> R<Option<String>> {
        let item = s.table.get("config_sync_author");
        let Some(name) = self.string(s, "config_sync_author")? else {
            return if config_sync { Err(self.missing(s, "config_sync_author")) } else { Ok(None) };
        };
        if name.chars().any(char::is_control) {
            return Err(self.problem(item, s.key("config_sync_author"), "must be on one line, without control characters"));
        }
        if name.chars().count() > SYNC_AUTHOR_MAX_CHARS {
            return Err(self.problem(
                item,
                s.key("config_sync_author"),
                format!("must be at most {SYNC_AUTHOR_MAX_CHARS} characters"),
            ));
        }
        Ok(Some(name))
    }

    /// A string, trimmed; an empty one is refused (a key set to `""` is
    /// more likely a mistake than a wish for "nothing", which is said by
    /// leaving the key out).
    fn string(&self, s: &mut Section, key: &'static str) -> R<Option<String>> {
        let Some(item) = s.get(key) else { return Ok(None) };
        let Some(v) = item.as_value().and_then(|v| v.as_str()) else {
            return Err(self.problem(Some(item), s.key(key), "expected a string"));
        };
        let v = v.trim();
        if v.is_empty() {
            return Err(self.problem(Some(item), s.key(key), "must not be empty (leave the key out instead)"));
        }
        Ok(Some(v.to_string()))
    }

    /// `ui.title_bar`, written: its value, and a warning that the theme
    /// now says it (`themes.md`, section 9).
    fn title_bar(&mut self, t: &mut Section) -> R<Option<TitleBar>> {
        let item = t.table.get("title_bar");
        let value = match self.choice(t, "title_bar", &["hidden", "shown"])? {
            None => return Ok(None),
            Some("hidden") => TitleBar::Hidden,
            Some(_) => TitleBar::Shown,
        };
        let p = self.problem(
            item,
            t.key("title_bar"),
            "replaced by window.title_bar of the theme (themes/<name>.toml); still applied while it is written here",
        );
        self.warnings.push(p);
        Ok(Some(value))
    }

    /// A string among `choices`.
    fn choice(&self, s: &mut Section, key: &'static str, choices: &[&'static str]) -> R<Option<&'static str>> {
        let item = s.table.get(key);
        match self.string(s, key)? {
            None => Ok(None),
            Some(v) => choices.iter().find(|c| **c == v).map(|c| Some(*c)).ok_or_else(|| {
                self.problem(item, s.key(key), format!("must be one of: {}", choices.join(", ")))
            }),
        }
    }

    /// An absolute path; `~/` at the start means the home folder.
    fn path(&self, s: &mut Section, key: &'static str) -> R<Option<PathBuf>> {
        let item = s.table.get(key);
        let Some(v) = self.string(s, key)? else { return Ok(None) };
        let path = match v.strip_prefix("~/") {
            Some(rest) if rest.starts_with('/') => {
                return Err(self.problem(item, s.key(key), "expected a path relative to ~/ (no extra leading /)"));
            }
            Some(rest) => home().join(rest),
            None => PathBuf::from(&v),
        };
        if !path.is_absolute() {
            return Err(self.problem(item, s.key(key), "expected an absolute path (or one starting with ~/)"));
        }
        Ok(Some(path))
    }

    /// An email address, lowercased. Only its shape is checked: the server
    /// is the judge of the rest.
    fn email(&self, s: &mut Section, key: &'static str) -> R<Option<String>> {
        let item = s.table.get(key);
        let Some(v) = self.string(s, key)? else { return Ok(None) };
        if valid_email(&v) {
            Ok(Some(v.to_lowercase()))
        } else {
            Err(self.problem(item, s.key(key), format!("not an email address: {v}")))
        }
    }

    /// `[ai]` and its tables of providers (`ia.md`, sections 3 and 13),
    /// with the keys written before December 2026 read as their new form,
    /// each with a warning that gives that form.
    fn ai(&mut self, mut t: Section) -> R<AiSettings> {
        let d = AiSettings::default();
        let mut providers = AiProviders::default();
        for p in AiProvider::ALL {
            if let Some(pt) = self.table(&mut t, p.as_str())? {
                *providers.get_mut(p) = self.ai_provider(p, pt)?;
            }
        }

        // `provider`: a provider, or one of the two routes of before
        // (`claude-code`, `anthropic-api`), which also says Claude's access.
        let provider_item = t.table.get("provider");
        let mut old_access = None;
        let provider = match self.string(&mut t, "provider")? {
            None => d.provider,
            Some(v) => match (AiProvider::parse(&v), v.as_str()) {
                (Some(p), _) => p,
                (None, "claude-code" | "anthropic-api") => {
                    let access = if v == "claude-code" { AiAccess::Cli } else { AiAccess::Api };
                    old_access = Some(access);
                    let w = self.problem(
                        provider_item,
                        t.key("provider"),
                        format!(
                            "{v:?} is now provider = \"claude\" with access = \"{}\" in [ai.claude]",
                            access.as_str()
                        ),
                    );
                    self.warnings.push(w);
                    AiProvider::Claude
                }
                _ => {
                    let names: Vec<&str> = AiProvider::ALL.iter().map(|p| p.as_str()).collect();
                    return Err(self.problem(provider_item, t.key("provider"), format!("must be one of: {}", names.join(", "))));
                }
            },
        };
        // The new key wins over the old one: the table of Claude may say
        // its access while an old `provider` still names a route.
        if let Some(access) = old_access {
            let claude_table = t.table.get("claude").and_then(|i| i.as_table_like());
            if claude_table.is_none_or(|c| c.get("access").is_none()) {
                providers.claude.access = Some(access);
            }
        }

        // `model`, the default model of Claude before the levels.
        let model_item = t.table.get("model");
        if let Some(m) = self.string(&mut t, "model")? {
            if m.contains(char::is_whitespace) {
                return Err(self.problem(model_item, t.key("model"), "a model id has no space"));
            }
            let written = t.table.get("claude").and_then(|i| i.as_table_like()).and_then(|c| c.get("models"))
                .and_then(|i| i.as_table_like())
                .is_some_and(|m| m.get("default").is_some());
            let message = if written {
                "replaced by ai.claude.models.default, which is also written: ignored"
            } else {
                providers.claude.models.default = Some(m);
                "now ai.claude.models.default (models = { default = \"…\" } in [ai.claude])"
            };
            let w = self.problem(model_item, t.key("model"), message);
            self.warnings.push(w);
        }

        // `claude_path`, the path of the `claude` binary before the tables.
        let path_item = t.table.get("claude_path");
        if let Some(path) = self.path(&mut t, "claude_path")? {
            let written = t.table.get("claude").and_then(|i| i.as_table_like()).is_some_and(|c| c.get("path").is_some());
            let message = if written {
                "replaced by ai.claude.path, which is also written: ignored"
            } else {
                providers.claude.path = Some(path);
                "now ai.claude.path (path = \"…\" in [ai.claude])"
            };
            let w = self.problem(path_item, t.key("claude_path"), message);
            self.warnings.push(w);
        }

        let a = AiSettings {
            enabled: self.bool(&mut t, "enabled", d.enabled)?,
            provider,
            providers,
            timeout_secs: self.int(&mut t, "timeout_secs", d.timeout_secs, 5..=600)?,
            max_parallel: self.int(&mut t, "max_parallel", d.max_parallel, 1..=8)?,
            batch_size: self.int(&mut t, "batch_size", d.batch_size, 1..=100)?,
            max_folder_items: self.int(&mut t, "max_folder_items", d.max_folder_items, 1..=5_000)?,
            history_days: self.int(&mut t, "history_days", d.history_days, 1..=3_650)?,
        };
        self.finish(t);
        Ok(a)
    }

    /// `[ai.<provider>]`: only the keys that make sense for `p` are read;
    /// the others are unknown keys, a warning.
    fn ai_provider(&mut self, p: AiProvider, mut t: Section) -> R<AiProviderSettings> {
        let mut out = AiProviderSettings::default_of(p);
        // An API key in this file would end up in a repository or a
        // backup: refused, the whole file, rather than warned about
        // (`ia.md`, section 3, "Clés et adresses").
        if let Some(item) = t.get("key") {
            return Err(self.problem(
                Some(item),
                t.key("key"),
                format!("an API key is never written here: remove it and run nicemailer ai key set {}", p.as_str()),
            ));
        }
        if !p.accesses().is_empty() {
            let item = t.table.get("access");
            if let Some(v) = self.string(&mut t, "access")? {
                out.access = Some(p.accesses().iter().copied().find(|a| a.as_str() == v).ok_or_else(|| {
                    let names: Vec<&str> = p.accesses().iter().map(|a| a.as_str()).collect();
                    self.problem(item, t.key("access"), format!("must be one of: {}", names.join(", ")))
                })?);
            }
        }
        if p.accesses().contains(&AiAccess::Cli) {
            out.path = self.path(&mut t, "path")?;
        }
        if p.has_url() {
            let item = t.table.get("url");
            if let Some(url) = self.string(&mut t, "url")? {
                if let Some(why) = ai_url_problem(&url) {
                    return Err(self.problem(item, t.key("url"), why));
                }
                out.url = Some(url);
            }
        }
        if p == AiProvider::OpenaiCompatible {
            out.name = self.string(&mut t, "name")?;
        }
        if p == AiProvider::Ollama {
            out.context = Some(self.int(&mut t, "context", OLLAMA_CONTEXT, 2_048..=1_048_576)?);
        }
        if let Some(mut m) = self.table(&mut t, "models")? {
            for level in AiLevel::ALL {
                let key = level.as_str();
                let item = m.table.get(key);
                if let Some(v) = self.string(&mut m, key)? {
                    // A model id is one word (`claude-sonnet-5-5`,
                    // `qwen3:14b`): a space is a typing mistake, better
                    // caught here than refused by the provider at the
                    // first run.
                    if v.contains(|c: char| c.is_whitespace() || c.is_control()) {
                        return Err(self.problem(item, m.key(key), "a model id has no space or control character"));
                    }
                    match level {
                        AiLevel::Fast => out.models.fast = Some(v),
                        AiLevel::Default => out.models.default = Some(v),
                        AiLevel::High => out.models.high = Some(v),
                    }
                }
            }
            self.finish(m);
        }
        self.finish(t);
        Ok(out)
    }

    // --- The tables of the file ------------------------------------------------

    /// The `version` key of a file's root, refused if newer than this code.
    fn version(&self, s: &mut Section) -> R<i64> {
        let version_item = s.table.get("version");
        let version = self.int(s, "version", FORMAT_VERSION as u64, 1..=u32::MAX as u64)? as i64;
        if version > FORMAT_VERSION {
            return Err(self.problem(
                version_item,
                "version".into(),
                format!("format {version} was written by a newer NiceMailer; this one reads format {FORMAT_VERSION}"),
            ));
        }
        Ok(version)
    }

    /// `config.toml`: every setting but the accounts.
    fn config(&mut self, root: &dyn TableLike) -> R<Config> {
        let mut s = Section { table: root, path: String::new(), line: None, read: Vec::new() };
        let d = Config::default();
        let version = self.version(&mut s)?;

        let core = match self.table(&mut s, "core")? {
            None => d.core,
            Some(mut t) => {
                let c = CoreSettings {
                    background_sorting: self.bool(&mut t, "background_sorting", d.core.background_sorting)?,
                    idle_exit_secs: self.int(&mut t, "idle_exit_secs", d.core.idle_exit_secs, 1..=86_400)?,
                    update_timeout_secs: self.int(&mut t, "update_timeout_secs", d.core.update_timeout_secs, 1..=86_400)?,
                };
                self.finish(t);
                c
            }
        };
        let sync = match self.table(&mut s, "sync")? {
            None => d.sync.clone(),
            Some(t) => self.sync(t, &d.sync)?,
        };
        let config_sync = match self.table(&mut s, "config_sync")? {
            None => d.config_sync,
            Some(mut t) => {
                let dc = &d.config_sync;
                let max_item = t.table.get("push_max_delay_secs");
                let c = ConfigSyncSettings {
                    poll_interval_secs: self.int(&mut t, "poll_interval_secs", dc.poll_interval_secs, 30..=86_400)?,
                    push_delay_secs: self.int(&mut t, "push_delay_secs", dc.push_delay_secs, 0..=3_600)?,
                    push_max_delay_secs: self.int(&mut t, "push_max_delay_secs", dc.push_max_delay_secs, 0..=86_400)?,
                    compact_max_updates: self.int(&mut t, "compact_max_updates", dc.compact_max_updates, 10..=100_000)?,
                    compact_max_age_days: self.int(&mut t, "compact_max_age_days", dc.compact_max_age_days, 1..=3_650)?,
                };
                if c.push_delay_secs > c.push_max_delay_secs {
                    return Err(self.problem(
                        max_item,
                        t.key("push_max_delay_secs"),
                        format!("must be at least push_delay_secs ({})", c.push_delay_secs),
                    ));
                }
                self.finish(t);
                c
            }
        };
        let events = match self.table(&mut s, "events")? {
            None => d.events,
            Some(mut t) => {
                let e = EventSettings {
                    replay_buffer: self.int(&mut t, "replay_buffer", d.events.replay_buffer, 100..=1_000_000)?,
                    client_queue: self.int(&mut t, "client_queue", d.events.client_queue, 10..=100_000)?,
                };
                self.finish(t);
                e
            }
        };
        let import = match self.table(&mut s, "import")? {
            None => d.import.clone(),
            Some(t) => self.import(t, &d.import)?,
        };
        let raw = match self.table(&mut s, "raw")? {
            None => d.raw,
            Some(mut t) => {
                let r = RawSettings {
                    dir: self.path(&mut t, "dir")?,
                    zstd_level: self.int(&mut t, "zstd_level", d.raw.zstd_level, 1..=19)?,
                    fanout: self.int(&mut t, "fanout", d.raw.fanout, 0..=2)?,
                    gc_grace_secs: self.int(&mut t, "gc_grace_secs", d.raw.gc_grace_secs, 0..=30 * 86_400)?,
                    verify_on_read: self.bool(&mut t, "verify_on_read", d.raw.verify_on_read)?,
                };
                self.finish(t);
                r
            }
        };
        let ui = match self.table(&mut s, "ui")? {
            None => d.ui,
            Some(mut t) => {
                let u = UiSettings {
                    view_threshold_ms: self.int(&mut t, "view_threshold_ms", d.ui.view_threshold_ms, 0..=60_000)?,
                    title_bar: self.title_bar(&mut t)?,
                    theme: match self.string(&mut t, "theme")? {
                        None => d.ui.theme.clone(),
                        Some(name) if crate::theme::catalog::valid_name(&name) => name,
                        Some(_) => {
                            return Err(self.problem(
                                t.table.get("theme"),
                                t.key("theme"),
                                "a theme is named by lowercase letters, digits and hyphens (the name of its file in themes/)",
                            ));
                        }
                    },
                    palette: match t.get("palette") {
                        None => None,
                        Some(item) => match crate::theme::palette::parse_ref(item) {
                            Ok(pref) => Some(pref),
                            Err(msg) => {
                                return Err(self.problem(Some(item), t.key("palette"), msg));
                            }
                        },
                    },
                    auto_confirm_calls: self.bool(&mut t, "auto_confirm_calls", d.ui.auto_confirm_calls)?,
                    text_size: self.int(&mut t, "text_size", d.ui.text_size, TEXT_SIZE_RANGE)?,
                    status_bar_text_size: self.int(&mut t, "status_bar_text_size", d.ui.status_bar_text_size, TEXT_SIZE_RANGE)?,
                    export_directory: match self.string(&mut t, "export_directory")? {
                        None => d.ui.export_directory.clone(),
                        Some(p) if expand_tilde(&p).is_absolute() => p,
                        Some(_) => {
                            return Err(self.problem(
                                t.table.get("export_directory"),
                                t.key("export_directory"),
                                "an absolute path, or one starting with ~/ (\"~/\" is your home)",
                            ));
                        }
                    },
                };
                self.finish(t);
                u
            }
        };
        let audit = match self.table(&mut s, "audit")? {
            None => d.audit,
            Some(mut t) => {
                let a = AuditSettings {
                    retention_days: self.int(&mut t, "retention_days", d.audit.retention_days, 1..=36_500)?,
                };
                self.finish(t);
                a
            }
        };

        let compose = match self.table(&mut s, "compose")? {
            None => d.compose,
            Some(mut t) => {
                let c = ComposeSettings {
                    undo_send_seconds: self.int(
                        &mut t,
                        "undo_send_seconds",
                        d.compose.undo_send_seconds,
                        0..=nm_core::compose::UNDO_SEND_MAX_SECS,
                    )?,
                    format: self.choice(&mut t, "format", &["text", "html"])?.unwrap_or(d.compose.format),
                };
                self.finish(t);
                c
            }
        };

        let ai = match self.table(&mut s, "ai")? {
            None => d.ai,
            Some(t) => self.ai(t)?,
        };

        let mcp = match self.table(&mut s, "mcp")? {
            None => d.mcp,
            Some(mut t) => {
                let m = McpSettings {
                    message_chars: self.int(&mut t, "message_chars", d.mcp.message_chars, 1_000..=100_000)?,
                    response_chars: self.int(&mut t, "response_chars", d.mcp.response_chars, 4_000..=200_000)?,
                    confirm_timeout_minutes: self.int(&mut t, "confirm_timeout_minutes", d.mcp.confirm_timeout_minutes, 1..=1_440)?,
                    send_wait_seconds: self.int(&mut t, "send_wait_seconds", d.mcp.send_wait_seconds, 0..=600)?,
                };
                self.finish(t);
                m
            }
        };

        let unsubscribe = match self.table(&mut s, "unsubscribe")? {
            None => d.unsubscribe,
            Some(mut t) => {
                let u = UnsubscribeSettings { in_banned: self.bool(&mut t, "in_banned", d.unsubscribe.in_banned)? };
                self.finish(t);
                u
            }
        };

        let oauth = match self.table(&mut s, "oauth")? {
            None => d.oauth,
            Some(mut t) => {
                let item = t.table.get("microsoft_client_id");
                let client_id = match self.string(&mut t, "microsoft_client_id")? {
                    None => d.oauth.microsoft_client_id,
                    Some(id) if !is_client_id(&id) => {
                        return Err(self.problem(
                            item,
                            t.key("microsoft_client_id"),
                            "must be a non-zero GUID (8-4-4-4-12 hexadecimal digits)",
                        ));
                    }
                    Some(id) => Some(id),
                };
                let o = OauthSettings { microsoft_client_id: client_id };
                self.finish(t);
                o
            }
        };

        let folder_names = match self.table(&mut s, "folder_names")? {
            None => d.folder_names,
            Some(mut t) => {
                let names = self.folder_names(&mut t, d.folder_names)?;
                self.finish(t);
                names
            }
        };

        let folder_order = match self.table(&mut s, "folder_order")? {
            None => d.folder_order,
            Some(mut t) => {
                let order = FolderOrder {
                    folders: self.order_list(&mut t, "folders", FolderOrder::folder_ids(), d.folder_order.folders)?,
                    screens: self.order_list(&mut t, "screens", FolderOrder::screen_ids(), d.folder_order.screens)?,
                };
                self.finish(t);
                order
            }
        };

        // The accounts are in `accounts.toml`. Found here, they are an error
        // rather than a warning: ignoring them would start the core without
        // the user's accounts, and silently.
        if let Some(item) = s.get("accounts") {
            let line = s.table.get_key_value("accounts").and_then(|(k, _)| k.span()).or_else(|| item.span());
            return Err(Problem {
                file: self.file.into(),
                line: self.line(line),
                key: Some("accounts".into()),
                message: format!("the accounts are declared in {ACCOUNTS_FILE}, next to this file: move the [accounts.…] tables there"),
            });
        }
        self.finish(s);
        Ok(Config {
            version,
            core,
            sync,
            config_sync,
            events,
            import,
            raw,
            ui,
            audit,
            compose,
            ai,
            mcp,
            unsubscribe,
            oauth,
            folder_names,
            folder_order,
            accounts: BTreeMap::new(),
            inactive_accounts: BTreeMap::new(),
        })
    }

    /// A list of `[folder_order]`: an array of strings, checked and
    /// completed by [`FolderOrder::complete`]; `default` when the key is
    /// absent.
    fn order_list(
        &self,
        t: &mut Section,
        key: &'static str,
        ids: impl Iterator<Item = &'static str>,
        default: Vec<String>,
    ) -> R<Vec<String>> {
        let Some(item) = t.get(key) else { return Ok(default) };
        let err = |message: String| self.problem(Some(item), t.key(key), message);
        let array = item.as_array().ok_or_else(|| err("expected a list of ids, [\"inbox\", \"todo\", …]".into()))?;
        let written: Vec<String> = array
            .iter()
            .map(|v| v.as_str().map(|s| s.trim().to_string()))
            .collect::<Option<_>>()
            .ok_or_else(|| err("expected a list of strings".into()))?;
        FolderOrder::complete(&written, ids).map_err(err)
    }

    /// `[folder_names]`: one optional name per role, starting from the
    /// English ones. A key that is not a role (a typo, `wating`) is left
    /// for [`Reader::finish`], which warns about it, like any unknown key.
    ///
    /// Refused, on the line of the name: an empty name (by `string`), one
    /// longer than [`FOLDER_NAME_MAX_CHARS`], one with a control character
    /// (a `\n` written in the string would break the lines of the
    /// interface), and a name another folder already has, compared without
    /// case: two folders called "Archive" could not be told apart in the
    /// menu of folders, nor found by typing their name. The other folder may
    /// keep its English name: `waiting = "Todo"` clashes with Todo.
    fn folder_names(&self, t: &mut Section, mut names: FolderNames) -> R<FolderNames> {
        // The names written in the file, with their item for the line.
        let mut written: Vec<(&'static str, &Item)> = Vec::new();
        for (id, _) in named_folders() {
            let item = t.table.get(id);
            let Some(name) = self.string(t, id)? else { continue };
            let key = t.key(id);
            if name.chars().count() > FOLDER_NAME_MAX_CHARS {
                return Err(self.problem(item, key, format!("must be at most {FOLDER_NAME_MAX_CHARS} characters")));
            }
            if name.chars().any(char::is_control) {
                return Err(self.problem(item, key, "must be on one line, without control characters"));
            }
            names.0.insert(id, name);
            // `string` returned a name, so the item exists.
            if let Some(item) = item {
                written.push((id, item));
            }
        }
        // A clash is reported on a name the user wrote: of the two, the
        // later in the file when both were written, so the walk goes from
        // the last line up.
        //
        // Rust note: `std::cmp::Reverse` wraps a value to invert its order,
        // so `sort_by_key` sorts from the largest offset to the smallest.
        written.sort_by_key(|(_, item)| std::cmp::Reverse(item.span().map(|s| s.start).unwrap_or(0)));
        // The virtual folders and the screens count: "Tout" for Everything
        // and for Archive could not be told apart in the menu `;` either.
        let name = |id: &str| names.name(id).unwrap_or_default().to_lowercase();
        for (id, item) in written {
            let mine = name(id);
            if let Some((other, _)) = named_folders().find(|(o, _)| *o != id && name(o) == mine) {
                return Err(self.problem(
                    Some(item),
                    t.key(id),
                    format!(
                        "\"{}\" is already the name of the {other} folder: two folders cannot have the same name",
                        names.name(id).unwrap_or_default()
                    ),
                ));
            }
        }
        Ok(names)
    }

    /// `accounts.toml`: its `version` and its `[accounts.<key>]` tables,
    /// each starting from the general `sync` and `import`. Accounts whose
    /// `[accounts.<key>.imap]` section is commented out go into the second map.
    fn accounts_file(
        &mut self,
        root: &dyn TableLike,
        sync: &SyncSettings,
        import: &ImportSettings,
    ) -> R<(BTreeMap<String, AccountConfig>, BTreeMap<String, InactiveAccountConfig>)> {
        let mut s = Section { table: root, path: String::new(), line: None, read: Vec::new() };
        self.version(&mut s)?;
        let mut accounts = BTreeMap::new();
        let mut inactive = BTreeMap::new();
        if let Some(all) = self.table(&mut s, "accounts")? {
            // Every key of `[accounts]` is an account: none is "unknown".
            let keys: Vec<&str> = all.table.iter().filter(|(_, i)| !i.is_none()).map(|(k, _)| k).collect();
            for key in keys {
                let item = all.table.get(key);
                if !valid_account_key(key) {
                    return Err(self.problem(
                        item,
                        all.key(key),
                        "an account key is made of letters, digits, - and _ (64 at most)",
                    ));
                }
                let Some(table) = item.and_then(|i| i.as_table_like()) else {
                    return Err(self.problem(item, all.key(key), "expected a table"));
                };
                let line = all.table.get_key_value(key).and_then(|(k, _)| k.span()).or_else(|| item?.span());
                let section = Section { table, path: all.key(key), line: self.line(line), read: Vec::new() };
                match self.account(key, section, sync, import)? {
                    ParsedAccount::Active(a) => {
                        accounts.insert(key.to_string(), a);
                    }
                    ParsedAccount::Inactive(a) => {
                        inactive.insert(key.to_string(), a);
                    }
                }
            }
            // `all` is not passed to `finish`: every key of `[accounts]`
            // was read above as an account, none can be unknown.
        }
        // Anything else at the root (a `[sync]` put here by mistake) is
        // reported as unknown, which says it has no effect.
        self.finish(s);
        Ok((accounts, inactive))
    }

    /// `[sync]`, or an account's override starting from `base`.
    fn sync(&mut self, mut t: Section, base: &SyncSettings) -> R<SyncSettings> {
        let s = SyncSettings {
            poll_interval_secs: self.int(&mut t, "poll_interval_secs", base.poll_interval_secs, 30..=86_400)?,
            max_connections: self.int(&mut t, "max_connections", base.max_connections, 1..=2)?,
        };
        self.finish(t);
        Ok(s)
    }

    /// `[import]`, or an account's override starting from `base`.
    fn import(&mut self, mut t: Section, base: &ImportSettings) -> R<ImportSettings> {
        let i = ImportSettings {
            threshold_total: self.int(&mut t, "threshold_total", base.threshold_total, 0..=1_000_000)?,
            threshold_unseen: self.int(&mut t, "threshold_unseen", base.threshold_unseen, 0..=1_000_000)?,
            unseen_default_age_days: self.int(&mut t, "unseen_default_age_days", base.unseen_default_age_days, 0..=36_500)?,
            batch_size: self.int(&mut t, "batch_size", base.batch_size, 1..=10_000)?,
        };
        self.finish(t);
        Ok(i)
    }

    fn account(&mut self, key: &str, mut s: Section, sync: &SyncSettings, import: &ImportSettings) -> R<ParsedAccount> {
        let email = self.email(&mut s, "email")?.ok_or_else(|| self.missing(&s, "email"))?;
        let display_name = self.string(&mut s, "display_name")?;
        let auth = match self.choice(&mut s, "auth", &["password", "oauth2"])? {
            Some("oauth2") => AuthMethod::Oauth2,
            _ => AuthMethod::Password,
        };
        let config_sync = self.bool(&mut s, "config_sync", false)?;
        let config_sync_author = self.sync_author(&mut s, config_sync)?;
        let read_only = self.bool(&mut s, "read_only", false)?;
        let authserv_id = self.string(&mut s, "authserv_id")?;
        let imap = match self.table(&mut s, "imap")? {
            Some(t) => Some(self.server(t, &email, Protocol::Imap)?),
            None if has_commented_imap(self.text, key) => None,
            None => return Err(self.missing(&s, "imap")),
        };
        let smtp = match self.table(&mut s, "smtp")? {
            Some(t) => Some(self.server(t, &email, Protocol::Smtp)?),
            None => None,
        };
        let identities = self.identities(&mut s)?;
        let signature = self.signature(&mut s)?;
        let color = self.account_color(&mut s)?;
        let save_sent = match self.choice(&mut s, "save_sent", &["auto", "always", "never"])? {
            Some("always") => SaveSent::Always,
            Some("never") => SaveSent::Never,
            _ => SaveSent::Auto,
        };
        let sync = match self.table(&mut s, "sync")? {
            Some(t) => self.sync(t, sync)?,
            None => sync.clone(),
        };
        let import = match self.table(&mut s, "import")? {
            Some(t) => self.import(t, import)?,
            None => import.clone(),
        };
        self.finish(s);
        match imap {
            Some(imap) => Ok(ParsedAccount::Active(AccountConfig {
                email,
                display_name,
                auth,
                config_sync,
                config_sync_author,
                read_only,
                authserv_id,
                imap,
                smtp,
                save_sent,
                identities,
                signature,
                color,
                sync,
                import,
            })),
            None => Ok(ParsedAccount::Inactive(InactiveAccountConfig {
                email,
                display_name,
                auth,
                config_sync,
                config_sync_author,
                read_only,
                identities,
                signature,
                color,
            })),
        }
    }

    fn server(&mut self, mut s: Section, email: &str, protocol: Protocol) -> R<ServerConfig> {
        let host_item = s.table.get("host");
        let host = self.string(&mut s, "host")?.ok_or_else(|| self.missing(&s, "host"))?.to_lowercase();
        if host.contains(char::is_whitespace) || host.contains(char::is_control) || host.contains('/') || host.contains("://") {
            return Err(self.problem(host_item, s.key("host"), "expected a host name, e.g. imap.example.com"));
        }
        let security_item = s.table.get("security");
        let security = match self.choice(&mut s, "security", &["tls", "starttls", "none"])? {
            Some("starttls") => Security::Starttls,
            Some("none") => Security::None,
            _ => Security::Tls,
        };
        if security == Security::None && !is_loopback(&host) {
            return Err(self.problem(
                security_item,
                s.key("security"),
                "\"none\" would send the password in clear text: allowed only for a server on this Mac (localhost)",
            ));
        }
        let port = self.int(&mut s, "port", protocol.default_port(security) as u64, 1..=65_535)? as u16;
        let user_item = s.table.get("username");
        let username = self.string(&mut s, "username")?.unwrap_or_else(|| email.to_string());
        if username.contains(char::is_control) {
            return Err(self.problem(user_item, s.key("username"), "username must not contain control characters"));
        }
        let ca_file = self.path(&mut s, "ca_file")?;
        // No secret in the file (`configuration.md`, section 2): a password
        // here is refused rather than ignored, so it does not stay, in clear
        // text, in a file the specification invites to keep in Git.
        if let Some(item) = s.get("password") {
            let account = s.path.split('.').nth(1).unwrap_or("<key>");
            return Err(self.problem(
                Some(item),
                s.key("password"),
                format!(
                    "passwords are not kept in accounts.toml: remove this line, and save the password in the \
                     Keychain with: nicemailer account password {account}"
                ),
            ));
        }
        self.finish(s);
        Ok(ServerConfig { host, port, security, username, ca_file })
    }

    /// `color` of an account: optional `#RRGGBB` or `#RRGGBBAA` hex color
    /// (normalized to uppercase, same format as themes).
    fn account_color(&mut self, s: &mut Section) -> R<Option<String>> {
        let item = s.table.get("color");
        let Some(raw) = self.string(s, "color")? else { return Ok(None) };
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Ok(None);
        }
        crate::theme::hex_color(trimmed)
            .map(Some)
            .ok_or_else(|| self.problem(item, s.key("color"), "expected \"#RRGGBB\" or \"#RRGGBBAA\""))
    }

    /// `signature` of an account or an identity: a string, cleaned
    /// ([`clean_signature`]), of at most [`SIGNATURE_MAX_CHARS`].
    fn signature(&mut self, s: &mut Section) -> R<Option<String>> {
        let item = s.table.get("signature");
        let Some(raw) = self.string(s, "signature")? else { return Ok(None) };
        if raw.chars().count() > SIGNATURE_MAX_CHARS {
            return Err(self.problem(item, s.key("signature"), format!("a signature holds {SIGNATURE_MAX_CHARS} characters at most")));
        }
        Ok(clean_signature(&raw))
    }

    /// `identities`, written as `[[accounts.<key>.identities]]` tables or as
    /// an inline array of `{ email = …, name = … }`.
    fn identities(&mut self, s: &mut Section) -> R<Vec<Identity>> {
        let Some(item) = s.get("identities") else { return Ok(Vec::new()) };
        let path = s.key("identities");
        let tables: Vec<(&dyn TableLike, Option<Range<usize>>)> = if let Some(aot) = item.as_array_of_tables() {
            aot.iter().map(|t| (t as &dyn TableLike, t.span())).collect()
        } else if let Some(array) = item.as_array() {
            let mut v = Vec::new();
            for value in array.iter() {
                match value.as_inline_table() {
                    Some(t) => v.push((t as &dyn TableLike, value.span())),
                    None => {
                        return Err(Problem {
                            file: self.file.into(),
                            line: self.line(value.span()),
                            key: Some(path),
                            message: "expected tables { email = … }".into(),
                        });
                    }
                }
            }
            v
        } else {
            return Err(self.problem(Some(item), path, "expected a list of identities"));
        };
        let mut out = Vec::new();
        for (i, (table, span)) in tables.into_iter().enumerate() {
            let mut t = Section { table, path: format!("{path}[{i}]"), line: self.line(span), read: Vec::new() };
            let email = self.email(&mut t, "email")?.ok_or_else(|| self.missing(&t, "email"))?;
            let name = self.string(&mut t, "name")?;
            let signature = self.signature(&mut t)?;
            self.finish(t);
            out.push(Identity { email, name, signature });
        }
        Ok(out)
    }
}

/// Which protocol a server table is for: they differ by their default ports.
#[derive(Clone, Copy)]
enum Protocol {
    Imap,
    Smtp,
}

impl Protocol {
    fn default_port(self, security: Security) -> u16 {
        match (self, security) {
            (Protocol::Imap, Security::Tls) => 993,
            (Protocol::Imap, _) => 143,
            (Protocol::Smtp, Security::Tls) => 465,
            (Protocol::Smtp, Security::Starttls) => 587,
            (Protocol::Smtp, Security::None) => 25,
        }
    }
}

/// Same rule as `config_write::check_key`: letters, digits, `-` and `_`, up to
/// 64 characters. Dots are forbidden so keys cannot collide with dotted TOML
/// table headers (`[accounts.a.b]`), prefix checks, or relative paths.
pub fn valid_account_key(key: &str) -> bool {
    !key.is_empty() && key.len() <= 64 && key.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
}

/// A host that is this Mac: the only one allowed without encryption.
fn is_loopback(host: &str) -> bool {
    matches!(host, "localhost" | "127.0.0.1" | "::1" | "[::1]")
}

// ---------------------------------------------------------------------------
// Comparing two versions of the file
// ---------------------------------------------------------------------------

/// Every setting as `dotted.key = value`, the values in JSON. Used to tell
/// which keys a new version of the file changed.
pub fn flatten(config: &Config) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    // Serializing these plain structs to JSON cannot fail.
    let value = serde_json::to_value(config).expect("config serializable");
    flatten_into(&value, String::new(), &mut out);
    out
}

fn flatten_into(value: &serde_json::Value, prefix: String, out: &mut BTreeMap<String, String>) {
    match value {
        serde_json::Value::Object(map) if !map.is_empty() => {
            for (k, v) in map {
                let key = if prefix.is_empty() { k.clone() } else { format!("{prefix}.{k}") };
                flatten_into(v, key, out);
            }
        }
        // An empty table (no account) has no key.
        serde_json::Value::Object(_) => {}
        // Scalars, and lists (identities) as a whole.
        other => {
            out.insert(prefix, other.to_string());
        }
    }
}

/// Keys whose value differs between `old` and `new`, added or removed
/// included, sorted. For an account, every key of its table is listed: a
/// new account `perso` lists `accounts.perso.email`, `accounts.perso.imap.host`…
pub fn changed_keys(old: &Config, new: &Config) -> Vec<String> {
    let (a, b) = (flatten(old), flatten(new));
    let mut keys: Vec<String> = a.keys().chain(b.keys()).filter(|k| a.get(*k) != b.get(*k)).cloned().collect();
    keys.sort();
    keys.dedup();
    keys
}

// ---------------------------------------------------------------------------
// The files of defaults
// ---------------------------------------------------------------------------

/// The output of `nicemailer config defaults`: a valid `config.toml` with
/// every key at its default value, and what it does in a comment
/// (`configuration.md`, sections 9 and 11). A test checks that it parses
/// back to `Config::default()`, so it cannot drift from the code.
pub fn defaults_file() -> String {
    format!(
        "# NiceMailer settings: every key at its default value.\n\
         # A real file needs only the keys that differ (docs/configuration.md).\n{}",
        settings_body()
    )
}

/// Settings whose only reason to be touched is to choose the other value,
/// the unusual one (`configuration.md`, section 3): the created
/// `config.toml` shows that value, `# key = value`, rather than the default,
/// so that removing the `# ` is all it takes. Each: the dotted key, and the
/// value written, as TOML. The comment of the setting says its default.
pub const OPT_IN_SWITCHES: &[(&str, &str)] = &[
    ("ui.auto_confirm_calls", "true"),
    ("ai.enabled", "true"),
    ("unsubscribe.in_banned", "true"),
];

/// The value the created `config.toml` shows for `dotted`, commented out,
/// when it is not the default: an opt-in switch's unusual value
/// ([`OPT_IN_SWITCHES`]), or a folder's proposed French name
/// ([`FOLDER_NAMES_PROPOSED`]), as TOML. `None` for every other key, shown
/// with its default.
///
/// The folder names follow the rule of the switches: their default, the
/// English name, is what the app shows without the file, so the only
/// reason to touch the line is another name. A second, English block
/// would not do: uncommenting both would write each key twice.
pub fn template_value(dotted: &str) -> Option<String> {
    if let Some((_, value)) = OPT_IN_SWITCHES.iter().find(|(k, _)| *k == dotted) {
        return Some(value.to_string());
    }
    let id = dotted.strip_prefix("folder_names.")?;
    // A screen whose French name is the English one (Contacts, Tags) is
    // shown with its default, as any other key.
    FOLDER_NAMES_PROPOSED
        .iter()
        .find(|(r, name)| *r == id && named_folders().all(|(i, english)| i != id || english != *name))
        .map(|(_, name)| toml_edit::Value::from(*name).to_string())
}

/// The `config.toml` the core creates when there is none
/// (`configuration.md`, section 3): [`defaults_file`] with every setting
/// commented out.
///
/// Commented out rather than written: a value written in the file is the
/// user's choice, and stays when a later NiceMailer changes its default; a
/// commented line shows the key, its default and its role, and changes
/// nothing. The table headers (`[sync]`) stay, so removing the `# ` of a
/// line is all it takes to change a setting. A test checks that the file
/// parses to the defaults, and still parses once any line is uncommented.
///
/// One exception: the keys of [`template_value`] (the opt-in switches and
/// the folder names) are written with another value than the default,
/// `# key = value`, so that removing the `# ` chooses it, which is the only
/// reason to touch them. The file still gives the
/// defaults, since the line is a comment; its own text says the default.
pub fn config_template() -> String {
    // Rust note: `mut` on a variable captured by the closure below lets it
    // remember the table of the lines read so far.
    let mut table = String::new();
    let body: String = settings_body()
        .lines()
        .map(|line| {
            if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
                table = name.to_string();
            }
            // A `key = value` line: neither a comment, a header, blank, nor
            // `version`, which says the format and is not a setting.
            if line.is_empty() || line.starts_with('#') || line.starts_with('[') || line.starts_with("version ") {
                return line.to_string();
            }
            let key = line.split(" = ").next().unwrap_or_default();
            let dotted = format!("{table}.{key}");
            match template_value(&dotted) {
                Some(value) => format!("# {key} = {value}"),
                None => format!("# {line}"),
            }
        })
        .map(|l| l + "\n")
        .collect();
    format!(
        "# NiceMailer settings (docs/configuration.md).\n\
         #\n\
         # Every setting is listed with its default value, commented out. To\n\
         # change one, remove the \"# \" in front of it and edit the value. A\n\
         # line left commented keeps the default, even when a later version of\n\
         # NiceMailer changes it. The accounts are in {ACCOUNTS_FILE}, next to\n\
         # this file. Passwords are never kept in either: they are in the\n\
         # Keychain.\n{body}"
    )
}

/// The `accounts.toml` the core creates when there is none, also printed by
/// `nicemailer config defaults --accounts`: no account, and an example one
/// commented out. A test checks that the example, uncommented, is valid.
pub fn accounts_template() -> String {
    format!(
        r##"# NiceMailer accounts (docs/accounts.md). The general settings are in
# {CONFIG_FILE}, next to this file.
#
# An account is best added from the app, or with `nicemailer account add`,
# which also saves its password in the Keychain. It can also be written
# here by hand; its password is then saved with
# `nicemailer account password <key>`. Passwords are never kept in this
# file.
version = {FORMAT_VERSION}

# An account. The key ("perso") names it; renaming it by hand creates a
# new account and disables the old one, whose data is kept. Rename it
# with `nicemailer account rename` instead.
#
# [accounts.perso]
# # The main address of the account: the only one required. It is the
# # login name on the servers unless `username` says otherwise, and the
# # default sender. Other addresses of the same mailbox are identities,
# # below.
# email = "me@example.com"
# display_name = "My Name"
# # Optional color distinguishing this account in Settings, the account
# # picker and the message list (#RRGGBB or #RRGGBBAA with opacity).
# color = "#2B7DE9"
# # Written under "-- " in each new mail, reply and forward sent from the
# # main address, above the quoted mail; plain text, several lines
# # between triple quotes. Each identity has its own, below.
# signature = """
# My Name
# +1 555 0100"""
# auth = "password"            # or "oauth2" (Microsoft 365 / Outlook.com)
# # Share the decisions of this mailbox with the other Macs (or the other
# # people) using it, through the mailbox itself: the screening of
# # addresses and domains, the roles of the folders, the tags, the groups
# # and conversation titles are written to a folder "nicemailer-sync" on its
# # server, and read back by the others. Off by default: anyone who can open
# # the mailbox, its administrator included, can read that folder. Neither
# # the passwords nor these two files are ever shared that way.
# config_sync = false
# # The name the other Macs see on the changes of this one, in their
# # history; required when config_sync is true.
# config_sync_author = "bob"
# read_only = false              # true: never change anything on the server
# authserv_id = "mx.example.com"   # only to replace the detected one
# save_sent = "auto"           # copy sent mail to Sent: auto (not on Gmail
#                              # and Fastmail, which do it), always, never
#
# [accounts.perso.imap]
# host = "imap.example.com"
# port = 993                   # default: 993 for tls, 143 otherwise
# security = "tls"             # tls, starttls, or none (localhost only)
# username = "me"              # default: the email
# ca_file = "~/certs/my-ca.pem"    # extra authority for this server
#
# [accounts.perso.smtp]            # without it, the account cannot send
# host = "smtp.example.com"
# port = 465                   # default: 465 for tls, 587 for starttls
# security = "tls"
# username = "me"              # default: the email
# # The password: the account's SMTP one if saved
# # (nicemailer account password perso --smtp), else the IMAP one.
#
# # Identities: the other addresses this mailbox sends from (aliases,
# # other domains delivered to it). Each is a [[...]] block, an item of
# # a list: repeat the block for each address. They are never used to
# # log in. With the main address, they are the only senders a draft
# # accepts, and a reply goes from the one the mail was sent to. They
# # also count as your own addresses: writing from one does not file it
# # as a correspondent. The SMTP server must allow sending from them,
# # which NiceMailer does not check: an address it refuses fails at
# # sending.
# [[accounts.perso.identities]]
# email = "contact@example.com"
# name = "My Company"            # the name shown; default: display_name
# signature = "The My Company team"   # default: no signature
#
# [[accounts.perso.identities]]
# email = "info@example.com"
#
# # The [sync] and [import] settings of config.toml, for this account
# # only.
# [accounts.perso.sync]
# poll_interval_secs = 600
"##
    )
}

/// The settings of [`defaults_file`], after its header.
fn settings_body() -> String {
    let d = Config::default();
    format!(
        r#"version = {version}

[core]
# Keep sorting incoming mail while NiceMailer is closed.
background_sorting = {background_sorting}
# Seconds before the core exits without any client, when background
# sorting is off.
idle_exit_secs = {idle_exit_secs}
# Longest duration of the maintenance mode during an update, in seconds.
update_timeout_secs = {update_timeout_secs}

[sync]
# Seconds between two checks of the folders other than the Inbox (the
# Inbox is followed live). 30 to 86400. An account may override it in
# its own sync table, in accounts.toml.
poll_interval_secs = {poll_interval_secs}
# IMAP connections per account: 2 (folders and new mail on one, bodies
# downloaded on the other) or 1 (everything on one, for a server that
# allows few). An account may override it too.
max_connections = {max_connections}

[config_sync]
# The configuration sync between Macs, for the accounts where config_sync
# is on. Seconds between two reads of the folder nicemailer-sync.
poll_interval_secs = {config_sync_poll_interval_secs}
# A change made here is written after push_delay_secs without a new one,
# and at most push_max_delay_secs after the first one waiting.
push_delay_secs = {push_delay_secs}
push_max_delay_secs = {push_max_delay_secs}
# The small update messages are merged into one when there are more than
# compact_max_updates of them, or when the oldest is compact_max_age_days old.
compact_max_updates = {compact_max_updates}
compact_max_age_days = {compact_max_age_days}

[events]
# Events kept in memory, replayed to a client that reconnects.
replay_buffer = {replay_buffer}
# Events a slow client may lag behind before it is told to reload.
client_queue = {client_queue}

[import]
# First import of an account: archiving the old mail of the Inbox is
# offered above this many mails...
threshold_total = {threshold_total}
# ...or this many unread mails.
threshold_unseen = {threshold_unseen}
# Default age, in days, of the unread mails archived.
unseen_default_age_days = {unseen_default_age_days}
# Mails moved per IMAP command. An account may override these in its
# own import table, in accounts.toml.
batch_size = {batch_size}

[raw]
# Root of the raw message store; by default raw.noindex in the data
# directory.
# dir = "~/Library/Application Support/NiceMailer/raw.noindex"
# zstd compression level, 1 to 19.
zstd_level = {zstd_level}
# Levels of subdirectories, 0 to 2.
fanout = {fanout}
# Seconds an unreferenced raw file is kept before it is deleted.
gc_grace_secs = {gc_grace_secs}
# Check the hash of every raw file read.
verify_on_read = {verify_on_read}

[ui]
# Milliseconds a mail must stay on screen to count as viewed.
view_threshold_ms = {view_threshold_ms}
# The theme of the app: "clean" (the default), "geek", "regular",
# "minimal", or the name of a file of the folder themes/ next to this file,
# which also holds the four built-in themes, to modify (docs/themes.md).
# Applied at once.
theme = "{theme}"
# Optional color palette override when using a built-in theme: a palette name
# or separate light and dark palettes (docs/themes.md). Built-in palettes and
# custom files dropped in palettes/ are available.
# palette = "catppuccin"
# Confirm the calls of the app for you: when it calls a number (Return on a
# number of the links, a tel: link), the app presses the green button of
# the notification macOS shows first. Needs the Accessibility permission
# (System Settings, Privacy & Security). Off by default (false). Applied
# at once.
auto_confirm_calls = {auto_confirm_calls}
# Text size of the app, in points (9 to 32), except the status bar. Cmd-+
# and Cmd-- change it for the session, Cmd-0 comes back to this value.
# Applied at once.
text_size = {text_size}
# Text size of the status bar, in points (9 to 32). Cmd-+ and Cmd-- change
# it with the rest. Applied at once.
status_bar_text_size = {status_bar_text_size}
# Where the files you ask to save are written: the attachments of the Files
# screen and of the Save menu (s), a mail exported as .eml, text, Markdown
# or PDF. An absolute path, or one starting with ~/ ("~/" is your home).
# Applied at once.
export_directory = "{export_directory}"

[folder_names]
# The names the app shows for the folders, by role. English by default:
# {english_names_1},
# {english_names_2},
# the views that gather folders: {english_names_3},
# and the screens: {english_names_4}.
# A name here replaces the English one in the app only: the folders on
# the server keep their names, and the command line, the keys, the MCP
# agent and the AI keep the English ones. 1 to 24 characters, and two
# folders cannot have the same name. Applied at once. Settings > Folders
# changes them too.
{folder_name_lines}
[folder_order]
# The order of the folders, and of the screens after them, in the folder
# column, the menus ; and m, Quarantine and the help. "|" is a gap
# between two blocks. A folder left out goes at the end. Applied at once.
# Settings > Folders changes it too, by drag and drop.
folders = {folder_order_folders}
screens = {folder_order_screens}

[audit]
# Days the history of changes is kept.
retention_days = {retention_days}

[compose]
# Seconds a mail waits after Cmd-Return before it leaves, during which
# z cancels it. 0 to 30; 0 sends at once.
undo_send_seconds = {undo_send_seconds}
# The mode a new mail starts in: "text" (text only) or "html"
# (formatted, with the formatting bar). Shift-Cmd-T switches a draft.
format = "{compose_format}"

[ai]
# Allow mail to be sent to an AI provider, to proofread a draft, summarize
# a conversation or sort the Quarantine. Nothing is ever sent without a
# key pressed. One switch for every account. Off by default (false).
enabled = {ai_enabled}
# The provider in use: "claude", "openai" (ChatGPT), "gemini", "mistral",
# "ollama" (a model on this Mac or your network) or "openai-compatible"
# (a server that speaks OpenAI's format: LM Studio, OpenRouter...). Each
# has its table below; the others keep theirs. API keys are never written
# here: they go to the Keychain (nicemailer ai key set <provider>).
provider = "{ai_provider}"
# Longest duration of one run, in seconds. 5 to 600.
timeout_secs = {ai_timeout_secs}
# Runs at the same time. 1 to 8.
max_parallel = {ai_max_parallel}
# Conversations sent per call when several are processed. 1 to 100.
batch_size = {ai_batch_size}
# Most conversations sent when a prompt takes the whole folder (sorting
# the Quarantine): beyond, the most recent ones. 1 to 5000.
max_folder_items = {ai_max_folder_items}
# Days before the texts sent and received are purged from the history
# of runs; the rest (prompt, date, cost) is kept. 1 to 3650.
history_days = {ai_history_days}

# Each provider maps the three levels of model the prompts ask for to one
# of its models: fast (quick and cheap, to sort the Quarantine), default,
# and high (the most capable, for the prompts that ask for it). fast and
# high left out take the model of default.
[ai.claude]
# "cli": your Claude subscription, through the claude binary of Claude
# Code (NiceMailer keeps no credential). "api": an Anthropic API key.
access = "{ai_claude_access}"
# path: the claude binary, an absolute path or one starting with ~/. Left
# out, it is searched in ~/.local/bin, ~/.claude/local, /opt/homebrew/bin
# and /usr/local/bin, in that order.
models = {{ fast = "{ai_claude_fast}", default = "{ai_claude_default}", high = "{ai_claude_high}" }}

[ai.openai]
# "api": an OpenAI API key. "cli": your ChatGPT subscription through the
# codex binary (not available: it cannot be run without tools, see
# specifications/ia.md, section 3).
access = "{ai_openai_access}"
# path: the codex binary; left out, it is searched.
models = {{ fast = "{ai_openai_fast}", default = "{ai_openai_default}", high = "{ai_openai_high}" }}

[ai.gemini]
# "api": a Google AI Studio key. "cli": your Google account through the
# agy binary of Antigravity (not available: it cannot be run without
# tools, see specifications/ia.md, section 3).
access = "{ai_gemini_access}"
# path: the agy binary; left out, it is searched.
models = {{ fast = "{ai_gemini_fast}", default = "{ai_gemini_default}", high = "{ai_gemini_high}" }}

[ai.mistral]
# "api", a Mistral API key: the only access for now.
access = "{ai_mistral_access}"
models = {{ fast = "{ai_mistral_fast}", default = "{ai_mistral_default}", high = "{ai_mistral_high}" }}

[ai.ollama]
# The address of Ollama. An http address to another machine sends mail in
# clear text over the network.
url = "{ai_ollama_url}"
# The largest context asked for, in tokens: a mail longer than that is
# not sent, rather than cut without a word. 2048 to 1048576.
context = {ai_ollama_context}
# models: the models you installed (ollama list), for example
# models = {{ fast = "llama3.2:3b", default = "qwen3:14b" }}

[ai.openai-compatible]
# url: the base address of the server, with its /v1, for example
# url = "http://localhost:1234/v1"
# name: the name the app shows for it, for example
# name = "LM Studio"
# models: the models it offers, for example
# models = {{ default = "mistral-small" }}

[mcp]
# AI agents (Claude Desktop, Claude Code) reading the mailbox through
# nicemailer-mcp. These only bound the length of its answers; what an
# agent may do is set in the app, not here.
# Characters of one message when an agent reads a conversation; the rest
# is read message by message. 1000 to 100000.
message_chars = {mcp_message_chars}
# Characters of the text of one answer. 4000 to 200000.
response_chars = {mcp_response_chars}
# Minutes NiceMailer keeps a mail an agent asks to send waiting for your
# decision; then it is refused, and stays in Drafts. 1 to 1440.
confirm_timeout_minutes = {mcp_confirm_timeout_minutes}
# Seconds the agent waits for your decision before it is told to ask
# again later. 0 to 600.
send_wait_seconds = {mcp_send_wait_seconds}

[unsubscribe]
# Show the unsubscribe button on the mails of Banned, and let it work.
# Off by default (false): unsubscribing from a spammer tells them that
# your address is read. true cleans Banned of the lists you once signed
# up to. Junk and Quarantine never offer it. Applied at once.
in_banned = {unsubscribe_in_banned}

[oauth]
# OAuth2 sign-in to Microsoft 365 and Outlook.com accounts
# (specifications/oauth2.md). Empty by default: the application id
# compiled in NiceMailer is used. Set this only for a development build,
# or for an organization that requires an app it registered itself. It
# must be a non-zero GUID, and changing it asks every Microsoft account
# to sign in again.
# microsoft_client_id = "11111111-2222-3333-4444-555555555555"
"#,
        version = d.version,
        background_sorting = d.core.background_sorting,
        idle_exit_secs = d.core.idle_exit_secs,
        update_timeout_secs = d.core.update_timeout_secs,
        poll_interval_secs = d.sync.poll_interval_secs,
        max_connections = d.sync.max_connections,
        config_sync_poll_interval_secs = d.config_sync.poll_interval_secs,
        push_delay_secs = d.config_sync.push_delay_secs,
        push_max_delay_secs = d.config_sync.push_max_delay_secs,
        compact_max_updates = d.config_sync.compact_max_updates,
        compact_max_age_days = d.config_sync.compact_max_age_days,
        replay_buffer = d.events.replay_buffer,
        client_queue = d.events.client_queue,
        threshold_total = d.import.threshold_total,
        threshold_unseen = d.import.threshold_unseen,
        unseen_default_age_days = d.import.unseen_default_age_days,
        batch_size = d.import.batch_size,
        zstd_level = d.raw.zstd_level,
        fanout = d.raw.fanout,
        gc_grace_secs = d.raw.gc_grace_secs,
        verify_on_read = d.raw.verify_on_read,
        view_threshold_ms = d.ui.view_threshold_ms,
        theme = d.ui.theme,
        auto_confirm_calls = d.ui.auto_confirm_calls,
        text_size = d.ui.text_size,
        status_bar_text_size = d.ui.status_bar_text_size,
        export_directory = d.ui.export_directory,
        retention_days = d.audit.retention_days,
        undo_send_seconds = d.compose.undo_send_seconds,
        compose_format = d.compose.format,
        ai_enabled = d.ai.enabled,
        ai_provider = d.ai.provider.as_str(),
        ai_claude_access = d.ai.providers.claude.access.map(AiAccess::as_str).unwrap_or_default(),
        ai_openai_access = d.ai.providers.openai.access.map(AiAccess::as_str).unwrap_or_default(),
        ai_gemini_access = d.ai.providers.gemini.access.map(AiAccess::as_str).unwrap_or_default(),
        ai_mistral_access = d.ai.providers.mistral.access.map(AiAccess::as_str).unwrap_or_default(),
        ai_claude_fast = d.ai.providers.claude.models.fast.as_deref().unwrap_or_default(),
        ai_claude_default = d.ai.providers.claude.models.default.as_deref().unwrap_or_default(),
        ai_claude_high = d.ai.providers.claude.models.high.as_deref().unwrap_or_default(),
        ai_openai_fast = d.ai.providers.openai.models.fast.as_deref().unwrap_or_default(),
        ai_openai_default = d.ai.providers.openai.models.default.as_deref().unwrap_or_default(),
        ai_openai_high = d.ai.providers.openai.models.high.as_deref().unwrap_or_default(),
        ai_gemini_fast = d.ai.providers.gemini.models.fast.as_deref().unwrap_or_default(),
        ai_gemini_default = d.ai.providers.gemini.models.default.as_deref().unwrap_or_default(),
        ai_gemini_high = d.ai.providers.gemini.models.high.as_deref().unwrap_or_default(),
        ai_mistral_fast = d.ai.providers.mistral.models.fast.as_deref().unwrap_or_default(),
        ai_mistral_default = d.ai.providers.mistral.models.default.as_deref().unwrap_or_default(),
        ai_mistral_high = d.ai.providers.mistral.models.high.as_deref().unwrap_or_default(),
        ai_ollama_url = d.ai.providers.ollama.url.as_deref().unwrap_or_default(),
        ai_ollama_context = d.ai.providers.ollama.context.unwrap_or_default(),
        ai_timeout_secs = d.ai.timeout_secs,
        ai_max_parallel = d.ai.max_parallel,
        ai_batch_size = d.ai.batch_size,
        ai_max_folder_items = d.ai.max_folder_items,
        ai_history_days = d.ai.history_days,
        mcp_message_chars = d.mcp.message_chars,
        mcp_response_chars = d.mcp.response_chars,
        mcp_confirm_timeout_minutes = d.mcp.confirm_timeout_minutes,
        mcp_send_wait_seconds = d.mcp.send_wait_seconds,
        unsubscribe_in_banned = d.unsubscribe.in_banned,
        // On two lines, to keep the comments of the file narrow.
        english_names_1 = FolderRole::ALL[..6].iter().map(|r| r.display_name()).collect::<Vec<_>>().join(", "),
        english_names_2 = FolderRole::ALL[6..].iter().map(|r| r.display_name()).collect::<Vec<_>>().join(", "),
        english_names_3 = VIRTUAL_FOLDERS.iter().map(|(_, n)| *n).collect::<Vec<_>>().join(", "),
        english_names_4 = SCREENS.iter().map(|(_, n)| *n).collect::<Vec<_>>().join(", "),
        // On one line each, so that removing the `# ` of the line in the
        // created file gives a valid list.
        folder_order_folders = toml_edit::Value::from(toml_edit::Array::from_iter(d.folder_order.folders.iter().map(String::as_str))),
        folder_order_screens = toml_edit::Value::from(toml_edit::Array::from_iter(d.folder_order.screens.iter().map(String::as_str))),
        // One `role = "Name"` line per role; TOML escapes from `toml_edit`,
        // so that a name with a quote would still give a valid line.
        folder_name_lines = named_folders()
            .map(|(id, _)| format!("{id} = {}\n", toml_edit::Value::from(d.folder_names.name(id).unwrap_or_default())))
            .collect::<String>(),
    )
}
