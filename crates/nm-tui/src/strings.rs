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
/// The banner shown when reconnection stopped on a non-retriable error.
pub const CORE_UNREACHABLE_FATAL: &str = "Core unreachable";
/// A key pressed while the core is unreachable is refused, never queued
/// silently (section 10).
pub const NOT_CONNECTED: &str = "Not connected to the core";

/// Empty / loading list placeholders.
pub const LOADING: &str = "Loading…";
pub const NO_MAIL: &str = "No mail";

/// Virtual scope titles.
pub const SCOPE_WORK: &str = "Work";
pub const SCOPE_ALL_MAIL: &str = "All Mail";
pub const SCOPE_EVERYTHING: &str = "Everything";
pub const SCOPE_ALL_ACCOUNTS: &str = "All";

/// The reader, when a body is not downloaded yet (section 7.3).
pub const DOWNLOADING: &str = "Downloading…";
/// A hidden segment, folded: `… quoted text (12 lines)` (section 7.3).
pub fn quoted_text(lines: usize) -> String {
    if lines == 1 {
        "… quoted text (1 line)".to_string()
    } else {
        format!("… quoted text ({lines} lines)")
    }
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
/// Marks cleared with Esc.
pub fn marks_removed(count: usize) -> String {
    if count == 1 {
        "1 mark removed".to_string()
    } else {
        format!("{count} marks removed")
    }
}
/// After a move (section 8.2).
pub fn moved_one(subject: &str, folder: &str) -> String {
    format!("“{}” moved to {folder}", crate::text::truncate(subject, 50))
}
pub fn moved_many(count: usize, folder: &str) -> String {
    if count == 1 {
        format!("1 thread moved to {folder}")
    } else {
        format!("{count} threads moved to {folder}")
    }
}
pub const NOT_MOVED: &str = "Not moved";
pub const NO_MOVE_TARGET: &str = "No move target from this folder";
pub const MOVE_NOT_ALLOWED: &str = "Move not allowed from this folder";
/// After an undo (section 8.2).
pub const UNDONE: &str = "Undone";
pub fn undone(detail: &str) -> String {
    if detail.is_empty() {
        UNDONE.to_string()
    } else {
        format!("Undone: {detail}")
    }
}
pub const NOTHING_TO_UNDO: &str = "Nothing to undo";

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
pub fn open_failed(err: &str) -> String {
    format!("Open failed: {err}")
}
/// A file was saved (section 7.3).
pub fn saved_to(path: &str) -> String {
    format!("Saved to {path}")
}
pub fn save_failed(err: &str) -> String {
    format!("Save failed: {err}")
}
/// Text was copied, locally with `pbcopy` (section 9).
pub const COPIED: &str = "Copied to the clipboard";
/// Text was copied over SSH, through OSC 52 (section 9).
pub const COPIED_OSC52: &str = "Copied to the clipboard (OSC 52)";
pub const COPY_FAILED: &str = "Could not copy to the clipboard";
/// Opening a file on the Mac's screen is local only (section 9).
pub const OPEN_ONLY_LOCAL: &str = "Opening a file is only available on this Mac";

/// The reply screen (section 8.5).
pub const EDIT_BODY_HINT: &str = "Edit the body in the editor: e";
pub const BODY_PLACEHOLDER: &str = "(body: e to edit in $EDITOR)";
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
pub const UNSAVED_ORPHAN_PROMPT: &str = "Unsaved draft text found on disk — restore? y/n";
pub const UNSAVED_NEWER_PROMPT: &str = "Unsaved text found on disk for this draft — restore? y/n";
/// A draft written in the app's formatted mode is read-only here (8.5).
pub const FORMATTED_DRAFT: &str = "Formatted draft: edit it in the app";
/// `h` over SSH: the browser is on the Mac's screen (section 9).
pub const HTML_LOCAL_ONLY: &str = "HTML view is only available on this Mac";
/// `h`: the HTML of the mail went to the browser (section 7.3).
pub const HTML_OPENED: &str = "HTML opened in the browser";
/// `h` on a mail without an HTML part.
pub const NO_HTML: &str = "No HTML part";
/// A key while a send is being handed to the core: the reply screen waits
/// for the answer (section 8.5).
pub const SEND_IN_PROGRESS: &str = "Sending…";
/// A reply already handed to the core and in its cancellation delay, found
/// again by `r` (as the app says it).
pub const REPLY_BEING_SENT: &str = "This reply is being sent · z to cancel";
/// The draft changed elsewhere and the local text was kept: Esc keeps the
/// file for the next opening (section 8.5).
pub const UNSAVED_FILE_KEPT: &str = "The unsaved text stays in tui-drafts/ and is proposed when the draft reopens";
/// The marks were dropped because the list changed (section 8.2).
pub const MARKS_CLEARED: &str = "Marks removed: another list";
/// Suspect sender confirmation prompt.
pub fn suspect_prompt(addr: &str, verdict: &str) -> String {
    format!("Probable spoofing of {addr} (verdict {verdict}): move anyway? y/n")
}
/// Sync & config notifications.
pub fn keymap_refused(err: &str) -> String {
    format!("keymap.toml refused: {err}")
}
pub fn account_error(msg: &str) -> String {
    format!("Account error: {msg}")
}
pub fn config_error(file: &str, msg: &str) -> String {
    format!("{file}: {msg}")
}
/// Progress of the first synchronization of a folder (`SyncProgress`, the
/// status bar of the app: "Importing Inbox: 12,300 of 44,829").
pub fn importing_folder(folder: &str, done: u64, total: u64) -> String {
    format!("Importing {folder}: {} of {}", crate::text::thousands(done), crate::text::thousands(total))
}
/// The same, for a folder not known yet (a new account).
pub fn importing_mails(done: u64, total: u64) -> String {
    format!("Importing mails: {} of {}", crate::text::thousands(done), crate::text::thousands(total))
}
/// The bodies left to download (`SyncProgress`, stage `bodies`).
pub fn downloading_left(left: u64) -> String {
    format!("Downloading mails: {} left", crate::text::thousands(left))
}
/// An mbox import in progress (`ImportProgress`).
pub fn importing_file(file: &str, imported: u64) -> String {
    if imported == 1 {
        format!("Importing {file}: 1 mail")
    } else {
        format!("Importing {file}: {} mails", crate::text::thousands(imported))
    }
}
/// The help line of the quoted text a key unfolds (section 7.3).
pub const QUOTES_SHOWN: &str = "Quoted text shown";
pub const QUOTES_HIDDEN: &str = "Quoted text hidden";
/// `S` with no quote further down (section 7.3).
pub const NO_MORE_QUOTES: &str = "No more quoted text";

/// Picker titles.
pub const PICKER_ACCOUNTS: &str = "accounts";
pub const PICKER_SEARCH: &str = "search (enter searches, esc cancels)";
pub const PICKER_ATTRIBUTES: &str = "attributes (enter chooses, esc closes)";
pub fn picker_editing(field: &str) -> String {
    format!("{field}… (enter applies, esc cancels)")
}
pub const PICKER_ATTACHMENTS: &str = "attachments (enter opens, alt-enter saves)";
pub const PICKER_SENDERS: &str = "from (enter chooses the sending address)";

/// Help overlay strings.
pub const HELP_TITLE: &str = "Keys";
pub const HELP_OPTION_NOTE: &str = "On macOS, set Option as Meta key in your terminal (Terminal.app, iTerm2) so alt- keys arrive";
pub const HELP_AMBIGUOUS_NOTE: &str = "* not told apart by this terminal (no kitty keyboard protocol): another key arrives instead";

/// Compose field and command bar labels.
pub const COMPOSE_FROM: &str = "From";
pub const COMPOSE_TO: &str = "To";
pub const COMPOSE_CC: &str = "Cc";
pub const COMPOSE_BCC: &str = "Bcc";
pub const COMPOSE_SUBJECT: &str = "Subject";
pub const COMPOSE_AFTER: &str = "After";
pub const COMPOSE_SEND: &str = "send";
pub const COMPOSE_NEXT_FIELD: &str = "next field";
pub const COMPOSE_EDIT: &str = "e edit body";
pub const COMPOSE_KEEP: &str = "esc keep";
pub const COMPOSE_DISCARD: &str = "discard";
