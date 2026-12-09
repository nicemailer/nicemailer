//! Reply / compose screen key handling, serialized draft persistence,
//! address parsing, sending, abandoning, and orphan draft recovery
//! (`specifications/tui.md`, section 8.5).

use nm_api::{
    AddressView, AfterSend, CreateDraftParams, DraftIdParams, DraftKind, SendDraftParams, UpdateDraftParams, method,
};
use serde_json::json;

use super::{
    AFTER_CHOOSE_MENU, AFTER_SEND_MENU, ChoiceAction, Effect, MenuRow, Overlay, ParseThen, Pending, PickerKind,
    PickerState, State, UndoEntry, overlay,
};
use crate::compose::ComposeField;
use crate::keymap;
use crate::keys::{Key, KeyCode};
use crate::strings;

/// `r` / `R` / `F` / `c` (and the `z` restore of an abandoned draft):
/// `prepare_draft` writes nothing, the reply screen opens on its proposal
/// (section 8.5). `restore_body` is the text of an abandoned draft.
pub(crate) fn start_reply(
    state: &mut State,
    kind: DraftKind,
    reply_to: Option<i64>,
    restore_body: Option<String>,
    quote_header: String,
) -> Vec<Effect> {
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
    state.prepare_seq += 1;
    let seq = state.prepare_seq;
    let params = serde_json::to_value(CreateDraftParams {
        kind,
        reply_to,
        account: None,
        quote_header: header.clone(),
        body: restore_body,
        body_format: None,
    })
    .unwrap();
    vec![state.call(method::PREPARE_DRAFT, params, Pending::PrepareDraft { seq, kind, reply_to, quote_header: header })]
}

/// A key on the reply screen: the `compose` context chain (with `line_edit`
/// first in a line), plus the editing of the fields (section 8.5). `e` /
/// enter on the body opens the editor — a terminal-specific key, the app
/// edits inline.
pub(crate) fn on_compose_key(state: &mut State, key: Key) -> Vec<Effect> {
    let Some(c) = &state.compose else { return Vec::new() };
    // A send is being handed to the core: the screen waits for its answer
    // (Esc now would close a draft that is leaving).
    if c.sending {
        state.status = Some(strings::SEND_IN_PROGRESS.to_string());
        return Vec::new();
    }
    // The body field: `e` or enter opens the external editor (section 8.5).
    // A formatted draft (HTML, written in the app) is read-only here.
    if c.field == ComposeField::Body && (key == Key::char('e') || key == Key::enter()) {
        if c.draft.body_format == "html" {
            state.status = Some(strings::FORMATTED_DRAFT.to_string());
            return Vec::new();
        }
        return open_editor(state);
    }
    // The After field: enter chooses the filing, without sending.
    if c.field == ComposeField::After && key == Key::enter() {
        return open_after_send_menu(state, AFTER_CHOOSE_MENU);
    }
    let in_line = c.field == ComposeField::Subject || c.field.is_address();
    let chain = if in_line { keymap::chain("compose_line") } else { keymap::chain("compose") };
    let action = state.keymap.as_ref().and_then(|km| km.action(chain, key)).map(str::to_string);
    match action.as_deref() {
        Some("compose.send") => send_draft(state, None),
        Some("compose.file_and_send") => open_after_send_menu(state, AFTER_SEND_MENU),
        Some("compose.filing") => open_after_send_menu(state, AFTER_CHOOSE_MENU),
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
        ComposeField::Subject => crate::line::apply(action, &mut c.subject, &mut cursor),
        f if f.is_address() => match c.line_mut(f) {
            Some((_, text)) => crate::line::apply(action, text, &mut cursor),
            None => true,
        },
        _ => true,
    };
    c.cursor = cursor;
    if !known {
        state.status = Some(strings::NOT_IN_TERMINAL.to_string());
    }
}

/// `tab` / `shift-tab`: commits any pending address on the leaving field,
/// saves changed headers (reponse.md, section 6), and moves focus.
fn switch_field(state: &mut State, next: bool) -> Vec<Effect> {
    let leaving = state.compose.as_ref().map(|c| (c.field, c.pending_text()));
    let mut effects = Vec::new();
    if let Some((field, pending)) = leaving {
        if field.is_address() && !pending.trim().is_empty() {
            effects.extend(commit_address_line(state, field, None));
        }
    }
    effects.extend(save_compose_field(state));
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
        ComposeField::Body => {
            state.status = Some(strings::EDIT_BODY_HINT.to_string());
            return Vec::new();
        }
        ComposeField::From | ComposeField::After => {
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
    if field == ComposeField::Subject {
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
    if key == Key::down() || key == Key::up() {
        let c = state.compose.as_mut().unwrap();
        if !c.suggestions.is_empty() {
            let n = c.suggestions.len();
            if key == Key::down() {
                c.sugg_selected = (c.sugg_selected + 1) % n;
            } else {
                c.sugg_selected = (c.sugg_selected + n - 1) % n;
            }
        }
        return Vec::new();
    }
    if key == Key::enter() {
        let picked = state.compose.as_ref().and_then(|c| {
            if c.sugg_field == Some(field) {
                c.suggestions.get(c.sugg_selected).cloned()
            } else {
                None
            }
        });
        if let Some(picked) = picked {
            let c = state.compose.as_mut().unwrap();
            if !c.is_recipient(&picked.addr) {
                if let Some((line, text)) = c.line_mut(field) {
                    line.push(picked);
                    text.clear();
                }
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
    let Some((line, text)) = c.line_mut(field) else { return Vec::new() };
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
pub(crate) fn commit_address_line(state: &mut State, field: ComposeField, then: Option<ParseThen>) -> Vec<Effect> {
    let text = state.compose.as_ref().map(|c| c.line(field).1.to_string()).unwrap_or_default();
    if text.trim().is_empty() {
        return Vec::new();
    }
    vec![state.call(
        method::PARSE_ADDRESSES,
        json!({ "text": text }),
        Pending::Parse { field, sent_text: text, then: then.map(Box::new) },
    )]
}

/// `e` on the body: the editor opens on the draft file in `tui-drafts/`
/// (0700 dir, 0600 file), the loop restores the terminal around it.
pub(crate) fn open_editor(state: &mut State) -> Vec<Effect> {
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
pub(crate) fn on_editor_done(state: &mut State, path: &str, content: Option<String>) -> Vec<Effect> {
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
    if c.save_in_flight {
        c.pending_save = true;
        return Vec::new();
    }
    let (kind, reply_to, quote_header, id, revision) = (c.kind, c.reply_to, c.quote_header.clone(), c.draft.id, c.draft.revision);
    let body = c.body.clone();
    if id == 0 {
        let header_diff = c.header_diff(0, 0, &c.draft);
        let body_file = c.body_file.clone();
        c.save_in_flight = true;
        let params = serde_json::to_value(CreateDraftParams {
            kind,
            reply_to,
            account: None,
            quote_header: quote_header.clone(),
            body: Some(body),
            body_format: None,
        })
        .unwrap();
        vec![state.call(
            method::CREATE_DRAFT,
            params,
            Pending::CreateDraft {
                kind,
                reply_to,
                quote_header,
                send: false,
                close: false,
                after_send: None,
                header_diff,
                body_file,
            },
        )]
    } else {
        let mut p = c.header_diff(id, revision, &c.draft).unwrap_or(UpdateDraftParams { id, revision, ..Default::default() });
        p.body = Some(body.clone());
        c.save_in_flight = true;
        let params = serde_json::to_value(&p).unwrap();
        vec![state.call(
            method::UPDATE_DRAFT,
            params,
            Pending::UpdateDraft {
                sent: Box::new(p),
                then_send: None,
                then_close: false,
                delete_file: Some(path.to_string()),
                body: Some(body),
            },
        )]
    }
}

/// `esc` on the reply screen: commits any uncommitted address line across
/// `To`/`Cc`/`Bcc`, creates or updates the draft with all modified headers
/// before closing into Drafts, and deletes the local body file only after
/// core acknowledgement (section 8.5).
pub(crate) fn close_compose(state: &mut State) -> Vec<Effect> {
    if let Some((field, pending)) = state.compose.as_ref().and_then(|c| c.first_pending_address()) {
        return vec![state.call(
            method::PARSE_ADDRESSES,
            json!({ "text": pending }),
            Pending::Parse { field, sent_text: pending, then: Some(Box::new(ParseThen::Close)) },
        )];
    }
    // If a write is already in flight, queue the close so it runs with the
    // updated draft id / revision instead of issuing a duplicate CREATE_DRAFT
    // or a conflicting UPDATE_DRAFT.
    if state.compose.as_ref().is_some_and(|c| c.save_in_flight) {
        if let Some(c) = &mut state.compose {
            c.pending_close = true;
        }
        return Vec::new();
    }
    let Some(c) = state.compose.take() else { return Vec::new() };
    let mut effects = Vec::new();
    if c.draft.id == 0 {
        if c.is_dirty() {
            let header_diff = c.header_diff(0, 0, &c.draft);
            let params = serde_json::to_value(CreateDraftParams {
                kind: c.kind,
                reply_to: c.reply_to,
                account: None,
                quote_header: c.quote_header.clone(),
                body: Some(c.body.clone()),
                body_format: None,
            })
            .unwrap();
            effects.push(state.call(
                method::CREATE_DRAFT,
                params,
                Pending::CreateDraft {
                    kind: c.kind,
                    reply_to: c.reply_to,
                    quote_header: c.quote_header.clone(),
                    send: false,
                    close: true,
                    after_send: None,
                    header_diff,
                    body_file: c.body_file.clone(),
                },
            ));
        } else {
            // A proposal left without anything written leaves nothing.
            if let Some(path) = c.body_file {
                effects.push(Effect::DeleteFile { path });
            }
            state.status = Some(strings::NOTHING_WRITTEN.to_string());
        }
    } else {
        let mut diff = c.header_diff(c.draft.id, c.draft.revision, &c.draft);
        let body_changed = c.body != c.draft.body && !c.conflict && c.draft.body_format != "html";
        if body_changed {
            let mut p = diff.unwrap_or(UpdateDraftParams { id: c.draft.id, revision: c.draft.revision, ..Default::default() });
            p.body = Some(c.body.clone());
            diff = Some(p);
        }
        if let Some(p) = diff {
            let params = serde_json::to_value(&p).unwrap();
            let delete_file = if body_changed { c.body_file.clone() } else { None };
            let body = if body_changed { Some(c.body.clone()) } else { None };
            effects.push(state.call(
                method::UPDATE_DRAFT,
                params,
                Pending::UpdateDraft { sent: Box::new(p), then_send: None, then_close: true, delete_file, body },
            ));
        } else {
            effects.push(state.call(method::CLOSE_DRAFT, serde_json::to_value(DraftIdParams { id: c.draft.id }).unwrap(), Pending::Other));
            state.status = Some(if c.conflict { strings::UNSAVED_FILE_KEPT } else { strings::DRAFT_KEPT }.to_string());
        }
    }
    effects
}

/// `alt-esc`: abandon the draft (`discard_draft`); `z` restores it during
/// the session, text included (section 8.5). Always emits `Effect::DeleteFile`
/// without calling `Path::exists()` inside the pure `update`.
pub(crate) fn abandon_draft(state: &mut State) -> Vec<Effect> {
    let Some(c) = state.compose.take() else { return Vec::new() };
    let file = Some(
        c.body_file
            .clone()
            .unwrap_or_else(|| c.body_file_path(&state.drafts_dir).to_string_lossy().into_owned()),
    );
    if c.draft.id == 0 {
        state.status = Some(strings::NOTHING_WRITTEN.to_string());
        return file.map(|path| vec![Effect::DeleteFile { path }]).unwrap_or_default();
    }
    state.push_undo(UndoEntry::DiscardedDraft {
        kind: c.kind,
        reply_to: c.reply_to,
        quote_header: c.quote_header.clone(),
        body: c.body.clone(),
    });
    state.status = Some(strings::DRAFT_DISCARDED.to_string());
    vec![state.call(
        method::DISCARD_DRAFT,
        serde_json::to_value(DraftIdParams { id: c.draft.id }).unwrap(),
        Pending::Discard { delete_file: file },
    )]
}

/// Saves changed header fields (and any unsaved body) of an existing draft
/// (`id != 0`), serialized behind `c.save_in_flight` so concurrent saves never
/// send a stale `revision`. `c.draft` is only updated once the core answers
/// `Ok`, never optimistically before the call.
pub(crate) fn save_compose_field(state: &mut State) -> Vec<Effect> {
    let Some(c) = &mut state.compose else { return Vec::new() };
    if c.draft.id == 0 || c.conflict {
        return Vec::new();
    }
    if c.save_in_flight {
        c.pending_save = true;
        return Vec::new();
    }
    let mut diff = c.header_diff(c.draft.id, c.draft.revision, &c.draft);
    let body_changed = c.body != c.draft.body && c.draft.body_format != "html";
    if body_changed {
        let mut p = diff.unwrap_or(UpdateDraftParams { id: c.draft.id, revision: c.draft.revision, ..Default::default() });
        p.body = Some(c.body.clone());
        diff = Some(p);
    }
    let Some(p) = diff else { return Vec::new() };
    c.save_in_flight = true;
    c.pending_save = false;
    let delete_file = if body_changed { c.body_file.clone() } else { None };
    let body = if body_changed { Some(c.body.clone()) } else { None };
    let params = serde_json::to_value(&p).unwrap();
    vec![state.call(
        method::UPDATE_DRAFT,
        params,
        Pending::UpdateDraft { sent: Box::new(p), then_send: None, then_close: false, delete_file, body },
    )]
}

/// `alt-enter` (send) / the choice of a filing then send: commits every
/// pending address line across `To`/`Cc`/`Bcc` first; a send without any
/// recipient is refused (reponse.md, section 6).
pub(crate) fn send_draft(state: &mut State, after_send: Option<AfterSend>) -> Vec<Effect> {
    if let Some((field, pending)) = state.compose.as_ref().and_then(|c| c.first_pending_address()) {
        if let Some(c) = &mut state.compose {
            c.sending = true;
        }
        return vec![state.call(
            method::PARSE_ADDRESSES,
            json!({ "text": pending }),
            Pending::Parse { field, sent_text: pending, then: Some(Box::new(ParseThen::Send(after_send))) },
        )];
    }
    do_send(state, after_send)
}

pub(crate) fn do_send(state: &mut State, after_send: Option<AfterSend>) -> Vec<Effect> {
    let Some(c) = &mut state.compose else { return Vec::new() };
    if c.to.is_empty() && c.cc.is_empty() && c.bcc.is_empty() {
        c.sending = false;
        state.status = Some(strings::NO_RECIPIENT.to_string());
        return Vec::new();
    }
    c.sending = true;
    let after_send = after_send.or(c.after_send);
    if c.save_in_flight {
        c.pending_send = Some(after_send);
        return Vec::new();
    }
    if c.draft.id == 0 {
        // A proposal is written first; edited headers (to/cc/bcc/subject/from)
        // are carried into `Pending::CreateDraft` so they are saved before
        // `SEND_DRAFT` runs.
        let header_diff = c.header_diff(0, 0, &c.draft);
        let body_file = c.body_file.clone();
        c.save_in_flight = true;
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
        return vec![state.call(
            method::CREATE_DRAFT,
            params,
            Pending::CreateDraft { kind, reply_to, quote_header, send: true, close: false, after_send, header_diff, body_file },
        )];
    }
    // Save any changed headers first, then send in the same breath once the
    // updated revision comes back.
    if let Some(p) = c.header_diff(c.draft.id, c.draft.revision, &c.draft) {
        c.save_in_flight = true;
        c.pending_save = false;
        let params = serde_json::to_value(&p).unwrap();
        return vec![state.call(
            method::UPDATE_DRAFT,
            params,
            Pending::UpdateDraft { sent: Box::new(p), then_send: Some(after_send), then_close: false, delete_file: None, body: None },
        )];
    }
    let draft_id = c.draft.id;
    let params = serde_json::to_value(SendDraftParams {
        id: draft_id,
        revision: c.draft.revision,
        body: c.body.clone(),
        body_format: None,
        after_send,
    })
    .unwrap();
    vec![state.call(method::SEND_DRAFT, params, Pending::SendDraft { draft_id, after_send })]
}

/// Flushes any write / close / send queued while an earlier `CREATE_DRAFT` or
/// `UPDATE_DRAFT` was in flight.
pub(crate) fn flush_compose_pending(state: &mut State) -> Vec<Effect> {
    let Some(c) = &mut state.compose else { return Vec::new() };
    if c.save_in_flight {
        return Vec::new();
    }
    if let Some(after) = c.pending_send.take() {
        c.pending_save = false;
        return do_send(state, after);
    }
    if c.pending_close {
        c.pending_close = false;
        c.pending_save = false;
        return close_compose(state);
    }
    if c.pending_save {
        c.pending_save = false;
        return save_compose_field(state);
    }
    Vec::new()
}

/// The filing after sending (reponse.md, section 8): `alt-shift-enter`
/// chooses then sends ([`AFTER_SEND_MENU`]); Enter on the After field only
/// chooses ([`AFTER_CHOOSE_MENU`]).
pub(crate) fn open_after_send_menu(state: &mut State, menu: &str) -> Vec<Effect> {
    let Some(c) = &state.compose else { return Vec::new() };
    let preselected = c
        .after_send
        .map(crate::compose::FolderRoleOf::from)
        .or_else(|| c.draft.after_send_target.and_then(crate::compose::FolderRoleOf::from_role));
    let prefix = if menu == AFTER_SEND_MENU { "after_send" } else { "after_choose" };
    let rows: Vec<MenuRow> = crate::compose::after_send_rows(preselected)
        .into_iter()
        .map(|(a, label, marked)| MenuRow {
            key: Key::char(match a {
                AfterSend::Archive => 'a',
                AfterSend::Waiting => 'w',
                AfterSend::Todo => 't',
                AfterSend::Stay => 's',
            }),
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
    let entries = overlay::picker_entries(state, PickerKind::Senders, "");
    if entries.is_empty() {
        return Vec::new();
    }
    state.overlay = Overlay::Picker(PickerState::new(PickerKind::Senders, entries));
    Vec::new()
}

/// The files found in `tui-drafts/` at startup: an unsaved text is
/// proposed, the newest first (section 8.5).
pub(crate) fn on_draft_files(state: &mut State, files: Vec<(String, i64)>) -> Vec<Effect> {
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
pub(crate) fn propose_next_orphan(state: &mut State) {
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
pub(crate) fn on_file_content(state: &mut State, path: &str, content: Option<String>) -> Vec<Effect> {
    let stem = state
        .orphan_files
        .iter()
        .find(|(_, p, _)| p == path)
        .map(|(stem, _, _)| stem.clone())
        .or_else(|| std::path::Path::new(path).file_stem().and_then(|s| s.to_str()).map(str::to_string))
        .unwrap_or_default();
    state.orphan_files.retain(|(_, p, _)| p != path);
    let Some(content) = content else {
        state.status = Some(strings::DRAFT_FILE_UNREADABLE.to_string());
        propose_next_orphan(state);
        return Vec::new();
    };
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

/// `Name <addr>` for an address chip, `addr` alone when it has no name.
fn format_addr(a: &AddressView) -> String {
    match &a.name {
        Some(n) => format!("{n} <{}>", a.addr),
        None => a.addr.clone(),
    }
}
