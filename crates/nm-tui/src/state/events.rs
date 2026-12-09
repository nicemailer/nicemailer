//! Core push events and 50 ms coalescing tick (`specifications/tui.md`,
//! section 8.4).

use nm_api::{Event, method};
use serde_json::json;

use super::{Connection, Dirty, Effect, ListLoad, Pending, SYNC_STALE_TICKS, State, SyncActivity};
use crate::strings;

/// An event of the core: it only dirties what it concerns; the reloads happen
/// at the next tick, merged (section 8.4).
pub(crate) fn on_event(state: &mut State, event: Event) {
    match event {
        Event::FolderChanged { folder_id, threads_announced } => {
            // Its counts changed; its content too, unless every changed
            // thread has its own `ThreadChanged` (`threads_announced`).
            state.dirty.folders = true;
            if !threads_announced && !state.dirty.list && state.lists_any_of(&[folder_id]) {
                state.dirty.list = true;
            }
        }
        Event::ThreadChanged { thread_id, folder_ids } => {
            // Only what concerns the screen is reloaded (section 8.4): a
            // sync of 10,000 mails elsewhere costs nothing here. Short-circuit
            // once `dirty.list` is already set so a burst avoids scanning items.
            if !state.dirty.list && (state.lists_any_of(&folder_ids) || state.list.items.iter().any(|t| t.id == thread_id)) {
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
/// part of the screen (section 8.4). Emits nothing while disconnected.
pub(crate) fn on_tick(state: &mut State) -> Vec<Effect> {
    state.ticks += 1;
    // The sync activities the core no longer speaks of end (as in the app).
    let before = state.sync.len();
    let now = state.ticks;
    state.sync.retain(|a| now.saturating_sub(a.at) < SYNC_STALE_TICKS);
    if state.sync.len() != before {
        state.touch();
    }
    if state.connection != Connection::Connected {
        return Vec::new();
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
