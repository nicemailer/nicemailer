//! Routing of core RPC responses (`on_response` / `on_result`): error
//! recovery, stale-answer guards, O(N) list merging, draft save chaining,
//! and status updates (`specifications/tui.md`, sections 8 and 10).

use std::collections::{BTreeSet, HashSet};

use nm_api::{
    AccountView, DraftIdParams, DraftKind, FolderList, Items, Page, RpcError, SendDraftParams, ThreadSummary,
    ThreadView, UpdateDraftParams, WorkflowResult, error_code, method,
};
use serde_json::{Value, json};

use super::{
    ChoiceAction, Effect, ListLoad, Overlay, ParseThen, Pending, Scope, SendingState, State, UndoEntry, compose,
    list, reader,
};
use crate::keymap::Keymap;
use crate::strings;

/// The answer to a call.
pub(crate) fn on_response(state: &mut State, request: u64, result: Result<Value, RpcError>) -> Vec<Effect> {
    let Some(pending) = state.pending.remove(&request) else {
        // A response to a request already forgotten (a timeout, a
        // reconnection): ignored.
        return Vec::new();
    };
    let error = match result {
        Ok(value) => return on_result(state, request, pending, value),
        Err(error) => error,
    };

    // Release in-flight guards on error so pagination, live refreshes, reader
    // loads, and draft edits never stay permanently wedged.
    match &pending {
        Pending::List { generation, .. } if *generation == state.list_generation => {
            state.list.request = None;
            state.list.refill = None;
        }
        Pending::Search { generation, .. } if *generation == state.list_generation => {
            state.list.request = None;
        }
        Pending::Thread { .. } => {
            if let Some(r) = &mut state.reader {
                if r.request == Some(request) {
                    r.request = None;
                }
            }
        }
        _ => {}
    }

    // A suspect sender: the question asks before moving
    // (CONFIRMATION_REQUIRED, section 8.2).
    if error.code == error_code::CONFIRMATION_REQUIRED {
        if let Pending::Move { threads, target } = &pending {
            let addr = error.data.as_ref().and_then(|d| d.get("addr")).and_then(|a| a.as_str()).unwrap_or("");
            let verdict = error.data.as_ref().and_then(|d| d.get("verdict")).and_then(|a| a.as_str()).unwrap_or("");
            state.overlay = Overlay::Choice {
                question: strings::suspect_prompt(addr, verdict),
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
            c.save_in_flight = false;
            c.pending_send = None;
            c.pending_close = false;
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
            c.save_in_flight = false;
            c.pending_send = None;
            c.pending_close = false;
        }
    }

    let reason = error.reason().unwrap_or("");
    state.status = Some(if reason.is_empty() { error.message.clone() } else { format!("{} ({reason})", error.message) });
    state.touch();
    Vec::new()
}

fn on_result(state: &mut State, request: u64, pending: Pending, value: Value) -> Vec<Effect> {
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
                // The scope's folder may be gone, or accounts dropped to 1
                // while in `Scope::All` (where `@` is disabled): re-resolve.
                let keep = match &state.scope {
                    Some(Scope::Folder { id }) => state.folder(*id).map(|_| Scope::Folder { id: *id }),
                    Some(Scope::All { role }) if state.accounts.len() <= 1 => state
                        .accounts
                        .first()
                        .and_then(|a| state.folders.iter().find(|f| f.account_id == a.id && f.role == Some(*role)))
                        .map(|f| Scope::Folder { id: f.id }),
                    other => other.clone(),
                };
                let same = keep.is_some() && keep == state.scope;
                state.scope = keep.or_else(|| state.choose_scope());
                if !same {
                    effects.extend(state.open_list());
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
                    let km = Keymap::from_view(&view);
                    let error = km.error.as_deref().map(strings::keymap_refused);
                    state.keymap = Some(km);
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
                let mut seen: HashSet<i64> = buffer.iter().map(|t| t.id).collect();
                for item in page.items {
                    if seen.insert(item.id) {
                        buffer.push(item);
                    }
                }
                if buffer.len() < state.list.refill_target {
                    if let Some(cursor) = page.next_cursor.clone() {
                        // The next page of the refresh, same generation.
                        let limit = nm_api::MAX_LIMIT;
                        if let Some(params) = state.list_params(Some(cursor), limit) {
                            let req = state.next_request;
                            state.next_request += 1;
                            state.list.request = Some(req);
                            state.pending.insert(req, Pending::List { generation, first_page: false, load });
                            return vec![Effect::Call { request: req, method: method::LIST_THREADS, params }];
                        }
                    }
                }
                let mut items = state.list.refill.take().unwrap_or_default();
                // Filtered-list retention (spec §8.2): if the 1-second read rule
                // just marked the selected mail read under an active filter, keep
                // it at its position until the user moves away.
                if let Some(kept) = &state.list.keep_under_cursor {
                    if !items.iter().any(|t| t.id == kept.id) && selected_id == Some(kept.id) {
                        let idx = state.list.selected.min(items.len());
                        items.insert(idx, kept.clone());
                    }
                }
                state.list.items = items;
                state.list.dropped = 0;
                state.list.next_cursor = page.next_cursor;
            } else if first_page {
                state.list.items = page.items;
                state.list.next_cursor = page.next_cursor;
            } else {
                // A next page: O(N) dedup via HashSet.
                let mut seen: HashSet<i64> = state.list.items.iter().map(|t| t.id).collect();
                for item in page.items {
                    if seen.insert(item.id) {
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
                list::successor(selected_id, &previous, &listed)
            };
            state.list.selected = next.and_then(|id| state.list.items.iter().position(|t| t.id == id)).unwrap_or(0);
            state.cap_rows();
            // The marks of threads no longer listed go (except when rows were
            // only evicted above `MAX_ROWS` during pagination).
            if load == ListLoad::Refresh || first_page {
                let still: BTreeSet<i64> = state.list.items.iter().map(|t| t.id).collect();
                state.marks.retain(|id| still.contains(id));
            }
            state.touch();
            // The read rule follows the selection only when it changed: a
            // refresh under a mail the user chose keeps their choice.
            let mut effects = if state.selected().map(|t| t.id) != selected_id {
                reader::arm_read_timer(state, false)
            } else {
                Vec::new()
            };
            if let Some(e) = state.load_selected_thread() {
                effects.push(e);
            }
            effects
        }
        Pending::Thread { thread_id } => {
            // Check exact request id when a request is tracked so an older
            // response for the same thread never overwrites a newer refresh.
            let is_current = state
                .reader
                .as_ref()
                .map(|r| r.thread_id == thread_id && (r.request.is_none() || r.request == Some(request)))
                .unwrap_or(false);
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
            // with the batch details); parse the original value for both.
            let batch: Option<nm_api::MoveThreadsResult> = serde_json::from_value(value.clone()).ok();
            match serde_json::from_value::<WorkflowResult>(value) {
                Ok(result) => {
                    let folder = crate::keymap::action_label(&format!("goto.{}", target.as_str()));
                    let moved_count = batch
                        .as_ref()
                        .filter(|_| threads.len() > 1)
                        .map(|b| b.moved_threads.len())
                        .unwrap_or(threads.len());
                    let desc = if threads.len() == 1 {
                        let subject = state
                            .list
                            .items
                            .iter()
                            .find(|t| t.id == threads[0].0)
                            .map(|t| t.subject.clone())
                            .unwrap_or_default();
                        strings::moved_one(&subject, &folder)
                    } else if moved_count > 0 {
                        strings::moved_many(moved_count, &folder)
                    } else {
                        strings::NOT_MOVED.to_string()
                    };
                    if let Some(token) = &result.undo {
                        state.push_undo(UndoEntry::Move { token: token.clone(), desc: desc.clone() });
                    }
                    let mut status = desc;
                    if let Some(batch) = &batch {
                        if !batch.refused.is_empty() && threads.len() > 1 {
                            status = format!("{status} ({} refused)", batch.refused.len());
                        }
                    }
                    state.status = Some(status);
                    // A batch: the threads left aside (suspects) are asked in
                    // a confirmation choice.
                    if let Some(batch) = batch {
                        if !batch.suspects.is_empty() && threads.len() > 1 {
                            let n = batch.suspects.len();
                            let left: Vec<(i64, Option<i64>)> = threads
                                .iter()
                                .filter(|t| batch.suspects.iter().any(|s| s.thread_id == t.0))
                                .copied()
                                .collect();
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
                    t.unread_count = if seen { 0 } else { t.message_count.max(1) };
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
        Pending::Search { generation, query, refresh } => {
            if generation != state.list_generation || state.list.query.as_deref() != Some(query.as_str()) {
                return Vec::new(); // a stale search: generation or query changed since
            }
            state.list.request = None;
            match serde_json::from_value::<nm_api::SearchResult>(value) {
                Ok(result) => {
                    let selected_id = state.selected().map(|t| t.id);
                    let previous: Vec<i64> = state.list.items.iter().map(|t| t.id).collect();
                    let mut seen = HashSet::new();
                    let mut rows: Vec<ThreadSummary> = Vec::new();
                    for row in result.items.iter().filter_map(list::hit_summary) {
                        if seen.insert(row.id) {
                            rows.push(row);
                        }
                    }
                    state.list.items = rows;
                    state.list.next_cursor = None;
                    state.list.refill = None;
                    let listed: Vec<i64> = state.list.items.iter().map(|t| t.id).collect();
                    let next = if refresh { list::successor(selected_id, &previous, &listed) } else { listed.first().copied() };
                    state.list.selected = next.and_then(|id| state.list.items.iter().position(|t| t.id == id)).unwrap_or(0);
                    let still: BTreeSet<i64> = listed.iter().copied().collect();
                    state.marks.retain(|id| still.contains(id));
                    if !refresh {
                        state.status = Some(strings::search_query(&query));
                    }
                    state.touch();
                    let mut effects = if state.selected().map(|t| t.id) != selected_id {
                        reader::arm_read_timer(state, false)
                    } else {
                        Vec::new()
                    };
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
                    let name = if file.filename.is_empty() { filename } else { file.filename };
                    vec![Effect::SaveFile { from: file.path, name }]
                }
            }
            Err(e) => {
                state.status = Some(e.to_string());
                Vec::new()
            }
        },
        Pending::Undo { desc, .. } => {
            state.status = Some(strings::undone(&desc));
            state.dirty.list = true;
            state.touch();
            Vec::new()
        }
        Pending::PrepareDraft { seq, kind, reply_to, quote_header } => {
            if seq != state.prepare_seq {
                return Vec::new();
            }
            match serde_json::from_value::<nm_api::CreateDraftResult>(value) {
                Ok(result) => {
                    if result.draft.state == "sending" {
                        // Already on its way (as the app says): `z` cancels it
                        // while it can.
                        state.sending = Some(SendingState {
                            draft_id: result.draft.id,
                            send_at: result.draft.send_at.unwrap_or(0),
                            parked: None,
                        });
                        state.status = Some(strings::REPLY_BEING_SENT.to_string());
                        state.touch();
                        return Vec::new();
                    }
                    let mut c = crate::compose::ComposeState::from_draft(result.draft.clone(), kind, reply_to, quote_header, Vec::new());
                    c.focus(if kind == DraftKind::New {
                        crate::compose::ComposeField::To
                    } else {
                        crate::compose::ComposeField::Body
                    });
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
                            state.status = Some(strings::FORMATTED_DRAFT.to_string());
                        } else {
                            effects.extend(compose::open_editor(state));
                        }
                    }
                    effects
                }
                Err(e) => {
                    state.status = Some(e.to_string());
                    Vec::new()
                }
            }
        }
        Pending::Senders => match serde_json::from_value::<nm_api::ListSendersResult>(value) {
            Ok(list) => {
                if let Some(c) = &mut state.compose {
                    c.senders = list.items;
                }
                Vec::new()
            }
            Err(_) => Vec::new(),
        },
        Pending::CreateDraft { send, close, after_send, header_diff, body_file, .. } => {
            match serde_json::from_value::<nm_api::CreateDraftResult>(value) {
                Ok(result) => {
                    let mut effects = Vec::new();
                    let saved_body = result.draft.body.clone();
                    let draft_id = result.draft.id;
                    let revision = result.draft.revision;
                    // Update open compose state (if still open) and compute
                    // any remaining header diff against `result.draft`.
                    let mut live_diff = header_diff;
                    if let Some(c) = &mut state.compose {
                        c.save_in_flight = false;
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
                        live_diff = c.header_diff(draft_id, revision, &c.draft);
                    } else if let Some(old) = body_file {
                        // Closed via `close_compose` after taking `state.compose`:
                        // delete the proposal file now that the core has the body.
                        effects.push(Effect::DeleteFile { path: old });
                    }
                    // Fix any header diff's id/revision to match the newly created draft.
                    let live_diff = live_diff.map(|mut p| {
                        p.id = draft_id;
                        p.revision = revision;
                        p
                    });
                    if let Some(p) = live_diff {
                        // Persist edited headers before sending or closing!
                        if let Some(c) = &mut state.compose {
                            c.save_in_flight = true;
                        }
                        let params = serde_json::to_value(&p).unwrap();
                        effects.push(state.call(
                            method::UPDATE_DRAFT,
                            params,
                            Pending::UpdateDraft {
                                sent: Box::new(p),
                                then_send: send.then_some(after_send),
                                then_close: close,
                                delete_file: None,
                                body: None,
                            },
                        ));
                    } else if close {
                        effects.push(state.call(method::CLOSE_DRAFT, serde_json::to_value(DraftIdParams { id: draft_id }).unwrap(), Pending::Other));
                        state.status = Some(strings::DRAFT_KEPT.to_string());
                    } else if send {
                        match &state.compose {
                            Some(c) => {
                                let params = serde_json::to_value(SendDraftParams {
                                    id: draft_id,
                                    revision,
                                    body: c.body.clone(),
                                    body_format: None,
                                    after_send,
                                })
                                .unwrap();
                                effects.push(state.call(method::SEND_DRAFT, params, Pending::SendDraft { draft_id, after_send }));
                            }
                            None => state.status = Some(strings::DRAFT_KEPT.to_string()),
                        }
                    } else {
                        effects.extend(compose::flush_compose_pending(state));
                    }
                    state.touch();
                    effects
                }
                Err(e) => {
                    if let Some(c) = &mut state.compose {
                        c.sending = false;
                        c.save_in_flight = false;
                    }
                    state.status = Some(e.to_string());
                    Vec::new()
                }
            }
        }
        Pending::UpdateDraft { sent, then_send, then_close, delete_file, body } => {
            match serde_json::from_value::<nm_api::UpdateDraftResult>(value) {
                Ok(result) => {
                    let mut effects = Vec::new();
                    let mut delete_ok = true;
                    if let Some(c) = &mut state.compose {
                        c.save_in_flight = false;
                        c.draft.revision = result.revision;
                        apply_sent_headers(&mut c.draft, &sent);
                        if let Some(saved_body) = body {
                            c.draft.body = saved_body.clone();
                            if c.body == saved_body {
                                c.body_file = None;
                            } else {
                                // User edited the body again while this save was in flight.
                                delete_ok = false;
                            }
                        }
                    }
                    if delete_ok {
                        if let Some(f) = delete_file {
                            effects.push(Effect::DeleteFile { path: f });
                        }
                    }
                    if then_close {
                        effects.push(state.call(method::CLOSE_DRAFT, serde_json::to_value(DraftIdParams { id: sent.id }).unwrap(), Pending::Other));
                        state.status = Some(strings::DRAFT_KEPT.to_string());
                    } else if let Some(after_send) = then_send {
                        if let Some(c) = &state.compose {
                            let draft_id = c.draft.id;
                            let params = serde_json::to_value(SendDraftParams {
                                id: draft_id,
                                revision: c.draft.revision,
                                body: c.body.clone(),
                                body_format: None,
                                after_send,
                            })
                            .unwrap();
                            effects.push(state.call(method::SEND_DRAFT, params, Pending::SendDraft { draft_id, after_send }));
                        }
                    } else {
                        effects.extend(compose::flush_compose_pending(state));
                    }
                    effects
                }
                Err(e) => {
                    if let Some(c) = &mut state.compose {
                        c.sending = false;
                        c.save_in_flight = false;
                    }
                    state.status = Some(e.to_string());
                    Vec::new()
                }
            }
        }
        Pending::Discard { delete_file } => delete_file.map(|path| vec![Effect::DeleteFile { path }]).unwrap_or_default(),
        Pending::SendDraft { draft_id, .. } => match serde_json::from_value::<nm_api::SendDraftResult>(value) {
            Ok(result) => {
                // Back to the mail; the send can still be cancelled with `z`.
                let parked = state.compose.take();
                let draft_id = parked.as_ref().map(|c| c.draft.id).filter(|&id| id != 0).unwrap_or(draft_id);
                let secs = (result.send_at - state.now_unix()).max(1);
                let mut effects = Vec::new();
                if let Some(c) = &parked {
                    if let Some(f) = &c.body_file {
                        effects.push(Effect::DeleteFile { path: f.clone() });
                    }
                }
                state.sending = Some(SendingState {
                    draft_id,
                    send_at: result.send_at,
                    parked: parked.map(|c| Box::new(crate::compose::ComposeState { sending: false, save_in_flight: false, ..c })),
                });
                state.status = Some(strings::sending_in(secs));
                state.dirty.list = true;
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
        Pending::CancelSend { parked } => match serde_json::from_value::<nm_api::DraftView>(value) {
            Ok(draft) => {
                let c = match parked {
                    Some(parked) => {
                        let mut c = crate::compose::ComposeState::from_draft(draft, parked.kind, parked.reply_to, parked.quote_header.clone(), parked.senders.clone());
                        c.body = parked.body.clone();
                        c
                    }
                    None => {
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
                Vec::new()
            }
        },
        Pending::Parse { field, sent_text, then } => match serde_json::from_value::<nm_api::ParseAddressesResult>(value) {
            Ok(result) => {
                let mut effects = Vec::new();
                let invalid = if let Some(c) = &mut state.compose {
                    c.commit_addresses_guarded(field, result.addresses, result.invalid, Some(&sent_text))
                } else {
                    result.invalid
                };
                if !invalid.is_empty() {
                    // Never loop `close_compose` or send past a typo'd address:
                    // show the error, keep compose open, and save any valid
                    // addresses that were committed alongside it.
                    if let Some(c) = &mut state.compose {
                        c.sending = false;
                        c.focus(field);
                    }
                    state.status = Some(strings::not_an_address(&invalid.join(", ")));
                    effects.extend(compose::save_compose_field(state));
                    return effects;
                }
                // Continue: send or close once the line is committed cleanly.
                match then {
                    Some(t) => match *t {
                        ParseThen::Send(after) => effects.extend(compose::send_draft(state, after)),
                        ParseThen::Close => effects.extend(compose::close_compose(state)),
                    },
                    None => effects.extend(compose::save_compose_field(state)),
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

/// Applies the acknowledged `UpdateDraftParams` headers onto the local
/// `DraftView` snapshot so future diffs only send newly changed fields.
fn apply_sent_headers(draft: &mut nm_api::DraftView, sent: &UpdateDraftParams) {
    if let Some(to) = &sent.to {
        draft.to = to.clone();
    }
    if let Some(cc) = &sent.cc {
        draft.cc = cc.clone();
    }
    if let Some(bcc) = &sent.bcc {
        draft.bcc = bcc.clone();
    }
    if let Some(subject) = &sent.subject {
        draft.subject = subject.clone();
    }
    if let Some(from) = &sent.from {
        draft.from.addr = from.addr.clone();
        draft.send_account_id = from.account_id;
    }
}
