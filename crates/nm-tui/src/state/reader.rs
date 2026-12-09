//! Conversation reader state: thread loading, scrolling, message cursor,
//! folding, HTML opening, and the 1-second reading rule
//! (`specifications/tui.md`, sections 7.3 and 8.2).

use nm_api::{FolderRole, ThreadSummary, method};
use serde_json::json;

use super::{Columns, Connection, Effect, Pending, ReadState, ReaderState, State};
use crate::strings;

impl State {
    /// Loads the selected thread in the reader, when it is not the one shown.
    /// Resets per-thread folding state (`unfolded`, `all_unfolded`) so toggling
    /// `T` or unfolding messages never leaks onto subsequent threads.
    pub(crate) fn load_selected_thread(&mut self) -> Option<Effect> {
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
            reader.unfolded.clear();
            reader.all_unfolded = false;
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
}

/// Opens the selected mail full-screen in one-column mode (`v1`), ensuring
/// `state.reader` exists first and marking unread non-Quarantine mails read
/// at once (`geek-ui.md`, "When a mail becomes read").
pub(crate) fn open_reader_full(state: &mut State) -> Vec<Effect> {
    let mut effects = Vec::new();
    if let Some(e) = state.load_selected_thread() {
        effects.push(e);
    }
    if let Some(reader) = &mut state.reader {
        reader.full = true;
    }
    if let Some(t) = state.selected().cloned() {
        if t.unread_count > 0 && !is_quarantine_thread(state, &t) {
            if state.read.as_ref().map(|r| r.thread_id) == Some(t.id) {
                state.read = None;
            }
            if !state.list.filter.is_empty() {
                state.list.keep_under_cursor = Some(t.clone());
            }
            effects.push(state.call(
                method::SET_THREAD_SEEN,
                json!({ "thread_id": t.id, "seen": true }),
                Pending::Seen { threads: vec![t.id], seen: true },
            ));
        }
    }
    state.touch();
    effects
}

/// Scrolls the reader by `delta` rows as drawn (section 7.3): the rows
/// after wrapping, so that a page is a page of the screen and a long
/// paragraph is never skipped.
pub(crate) fn scroll_reader(state: &mut State, delta: isize) -> Vec<Effect> {
    if let Some(reader) = &mut state.reader {
        reader.scroll = if delta >= 0 {
            reader.scroll.saturating_add(delta as usize)
        } else {
            reader.scroll.saturating_sub(delta.unsigned_abs())
        };
    }
    clamp_reader_scroll(state);
    state.touch();
    Vec::new()
}

/// Keeps the reader's scroll within its rows: the last page ends on the
/// last row.
pub(crate) fn clamp_reader_scroll(state: &mut State) {
    let (width, height) = crate::view::reader_size(state);
    let rows = crate::view::reader_layout(state, width).lines.len();
    if let Some(reader) = &mut state.reader {
        let max = rows.saturating_sub(height as usize);
        reader.scroll = reader.scroll.min(max);
    }
}

/// A page of the reader: its height, less one row kept for the context.
pub(crate) fn reader_page(state: &State) -> isize {
    let (_, height) = crate::view::reader_size(state);
    (height as isize - 1).max(1)
}

/// `message.next` / `message.previous`: the reader's cursor, scrolled into
/// view.
pub(crate) fn move_cursor(state: &mut State, delta: i32) -> Vec<Effect> {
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
        let (top, bottom) = (reader.scroll, reader.scroll.saturating_add(height as usize));
        if row < top || row >= bottom {
            reader.scroll = row;
        }
    }
    clamp_reader_scroll(state);
    Vec::new()
}

/// `S` (`reader.skip_quoted`): to the text after the next quote below the
/// top of the reader (`docs/thread-display.md`).
pub(crate) fn skip_quoted(state: &mut State) -> Vec<Effect> {
    let (width, _) = crate::view::reader_size(state);
    let layout = crate::view::reader_layout(state, width);
    let Some(reader) = &mut state.reader else { return Vec::new() };
    let top = reader.scroll;
    match layout.after_quote_rows.iter().find(|&&r| r > top) {
        Some(&row) => reader.scroll = row,
        None => state.status = Some(strings::NO_MORE_QUOTES.to_string()),
    }
    clamp_reader_scroll(state);
    Vec::new()
}

/// Enter in the reader: unfold / fold the message under the cursor
/// (section 7.3).
pub(crate) fn toggle_unfold(state: &mut State) -> Vec<Effect> {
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
pub(crate) fn open_html(state: &mut State) -> Vec<Effect> {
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

/// Whether the reader shows the selected mail's content: `v2`/`v3` always,
/// `v1` only when opened full-screen (geek-ui.md, "When a mail becomes
/// read").
pub(crate) fn reader_visible(state: &State) -> bool {
    state.layout.columns != Columns::One || state.reader.as_ref().map(|r| r.full).unwrap_or(false)
}

/// Whether a thread is in Quarantine (never marked read by viewing it,
/// wherever it is listed — ui.md, "Quarantine").
pub(crate) fn is_quarantine_thread(state: &State, row: &ThreadSummary) -> bool {
    state.folder(row.folder_id).and_then(|f| f.role) == Some(FolderRole::Quarantine)
}

/// Settles a `due` app-selected read timer before leaving a list (e.g. when
/// switching folders or accounts).
pub(crate) fn settle_due_read(state: &mut State) -> Vec<Effect> {
    let mut effects = Vec::new();
    if let Some(prev) = state.read.take() {
        if prev.due && !prev.by_user {
            if let Some(row) = state.list.items.iter().find(|t| t.id == prev.thread_id) {
                if row.unread_count > 0 && !is_quarantine_thread(state, row) {
                    effects.push(state.call(
                        method::SET_THREAD_SEEN,
                        json!({ "thread_id": prev.thread_id, "seen": true }),
                        Pending::Seen { threads: vec![prev.thread_id], seen: true },
                    ));
                }
            }
        }
    }
    effects
}

/// Arms the "read after one second" timer for the selected mail, after
/// settling the previous one (an app-selected mail is marked when left
/// after one second, a user-selected one at once). Only arms for unread
/// non-Quarantine mails so already-read mails emit no redundant RPCs.
pub(crate) fn arm_read_timer(state: &mut State, by_user: bool) -> Vec<Effect> {
    let mut effects = Vec::new();
    // Leaving the previous selection.
    if let Some(prev) = state.read.take() {
        if prev.due && !prev.by_user && state.selected().map(|t| t.id) != Some(prev.thread_id) {
            if let Some(row) = state.list.items.iter().find(|t| t.id == prev.thread_id) {
                if row.unread_count > 0 && !is_quarantine_thread(state, row) {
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
        if row.unread_count > 0 && !is_quarantine_thread(state, &row) && reader_visible(state) {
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
pub(crate) fn on_timer(state: &mut State, timer: u64) -> Vec<Effect> {
    if state.connection != Connection::Connected {
        return Vec::new();
    }
    let Some(row) = state.selected().cloned() else { return Vec::new() };
    let quarantine = is_quarantine_thread(state, &row);
    let Some(read) = &mut state.read else { return Vec::new() };
    if read.timer != timer || row.id != read.thread_id {
        return Vec::new();
    }
    // Already read (e.g. via live event): nothing to send.
    if row.unread_count == 0 || quarantine {
        state.read = None;
        return Vec::new();
    }
    // One second elapsed on this mail.
    read.due = true;
    if read.by_user {
        // A mail the user selected and kept one second is marked read
        // (ui.md, "Lecture"). Under a filtered list (e.g. `Unread`), keep the
        // row under the cursor until the user moves away (spec §8.2).
        let id = read.thread_id;
        state.read = None;
        if !state.list.filter.is_empty() {
            let mut kept = row;
            kept.unread_count = 0;
            state.list.keep_under_cursor = Some(kept);
        }
        return vec![state.call(
            method::SET_THREAD_SEEN,
            json!({ "thread_id": id, "seen": true }),
            Pending::Seen { threads: vec![id], seen: true },
        )];
    }
    // An app-selected mail is only marked when left after one second
    // (`arm_read_timer` / `settle_due_read`); the flag is enough here.
    Vec::new()
}
