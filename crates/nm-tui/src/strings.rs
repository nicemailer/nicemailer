//! Every user-facing string of the TUI, in one place (English only for v1,
//! like the CLI — `specifications/tui.md`, section 2, principle 5). A later
//! localization will replace this module with a catalog, without touching the
//! views.

/// The terminal is smaller than the minimum (section 5.4).
pub const TOO_SMALL: &str = "Terminal too small (60×15 minimum)";
/// Minimum size, in columns × rows.
pub const MIN_WIDTH: u16 = 60;
pub const MIN_HEIGHT: u16 = 15;

/// The connecting screen, before the first `hello` answer.
pub const CONNECTING: &str = "Connecting to the core…";
/// The core is absent or in maintenance, and is retried every second
/// (section 10).
pub const RETRYING: &str = "retrying every second";
pub const QUIT_HINT: &str = "q to quit";
/// The core is being updated (`mise-a-jour.md`, section 5).
pub const UPDATING: &str = "Updating NiceMailer…";

/// The banner shown at the top of the screen while the core is unreachable
/// (section 10).
pub const CORE_UNREACHABLE: &str = "Core unreachable · retrying";
/// A key pressed while the core is unreachable is refused, never queued
/// silently (section 10).
pub const NOT_CONNECTED: &str = "Not connected to the core";

/// The reader, when a body is not downloaded yet (section 7.3).
pub const DOWNLOADING: &str = "Downloading…";
/// A hidden segment, folded: `… quoted text (12 lines)` (section 7.3).
pub fn quoted_text(lines: usize) -> String {
    format!("… quoted text ({lines} lines)")
}
/// A message that only quotes earlier ones (`docs/thread-display.md`).
pub const ONLY_QUOTES: &str = "(only quotes)";
/// A downloaded body with nothing written and nothing quoted.
pub const NO_TEXT: &str = "(no text)";
/// The warning under the header of a mail whose sender is suspected of
/// spoofing (section 7.3).
pub const AUTH_SUSPECT: &str = "Suspected spoofing: the sender's domain does not authenticate this mail";

/// The status bar's reminder of the help key.
pub const HELP_HINT: &str = "?";
/// How many threads are marked (section 8.2).
pub fn marked(count: usize) -> String {
    format!("{count} marked")
}
/// After a move (section 8.2).
pub fn moved_one(subject: &str, folder: &str) -> String {
    format!("“{}” moved to {folder}", crate::text::truncate(subject, 50))
}
pub fn moved_many(count: usize, folder: &str) -> String {
    format!("{count} threads moved to {folder}")
}
/// After an undo (section 8.2).
pub const UNDONE: &str = "Undone";

/// An action of the app that the terminal does not do yet (section 4, "Exclus
/// de la v1").
pub const NOT_IN_TERMINAL: &str = "Not available in the terminal yet";
/// The refusal of an action in Quarantine (ui.md, "Quarantine"): a mail there
/// is only moved or flagged.
pub const QUARANTINE_REFUSED: &str = "In Quarantine, a mail can only be moved or flagged";
/// An unknown key.
pub fn no_command(key: &str) -> String {
    format!("No command {key}")
}

/// The search (`/`, section 8.3): the query the list shows.
pub fn search_query(query: &str) -> String {
    format!("search: {query}")
}
/// `l` on a mail without attachments (section 7.3).
pub const NO_ATTACHMENTS: &str = "No attachment in this mail";
/// A file was opened with the default app (section 7.3).
pub fn opened(name: &str) -> String {
    format!("Opened {name}")
}
/// A file was saved (section 7.3).
pub fn saved_to(path: &str) -> String {
    format!("Saved to {path}")
}
/// Text was copied, locally with `pbcopy` (section 9).
pub const COPIED: &str = "Copied to the clipboard";
/// Text was copied over SSH, through OSC 52 (section 9).
pub const COPIED_OSC52: &str = "Copied to the clipboard (OSC 52)";
/// Opening a file on the Mac's screen is local only (section 9).
pub const OPEN_ONLY_LOCAL: &str = "Opening a file is only available on this Mac";

/// The reply screen (section 8.5).
pub const EDIT_BODY_HINT: &str = "Edit the body in the editor: e";
/// A proposal left without anything written leaves nothing (reponse.md, section 5).
pub const NOTHING_WRITTEN: &str = "Nothing written: no draft kept";
/// esc kept the draft (it is a line of Drafts now).
pub const DRAFT_KEPT: &str = "Draft kept in Drafts";
/// alt-esc abandoned the draft; `z` restores it during the session.
pub const DRAFT_DISCARDED: &str = "Draft abandoned · z restores it";
/// The send is in its cancellation delay (reponse.md, section 7).
pub fn sending_in(secs: i64) -> String {
    format!("Sending in {secs} s · z to cancel")
}
pub const SEND_CANCELLED: &str = "Send cancelled · the reply is open again";
pub const SENT: &str = "Sent";
/// No recipient: the send is refused (reponse.md, section 6).
pub const NO_RECIPIENT: &str = "No recipient: the mail is not sent";
/// A piece of the typed line is not an address (reponse.md, section 6).
pub fn not_an_address(text: &str) -> String {
    format!("Not an address: {text}")
}
/// An address already in To, Cc or Bcc (reponse.md, section 6).
pub const ALREADY_RECIPIENT: &str = "Already a recipient";
/// The draft was changed elsewhere; the file is kept (section 8.5).
pub const DRAFT_CHANGED_ELSEWHERE: &str = "The draft changed elsewhere: the text was not overwritten";
/// The draft file could not be read back after the editor.
pub const DRAFT_FILE_UNREADABLE: &str = "The draft file could not be read back";
/// An unsaved text was restored into the open draft (section 8.5).
pub const UNSAVED_RESTORED: &str = "Unsaved text restored";
/// An unsaved text is kept, proposed when its draft reopens (section 8.5).
pub const UNSAVED_KEPT: &str = "Unsaved text kept for when the draft reopens";
/// A draft written in the app's formatted mode is read-only here (8.5).
pub const FORMATTED_DRAFT: &str = "Formatted draft: edit it in the app";
