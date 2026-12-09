//! JSON projection of [`State`] for scripted scenarios (`wait` / `expect`,
//! `docs/testing.md`) and unit tests.

use serde_json::{Value, json};

use super::{Columns, Connection, ListRows, Overlay, PickerKind, Scope, Screen, State, StatusBar};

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
        Overlay::Picker(p) => json!({
            "kind": "picker",
            "picker": p.kind.kind_name(),
            "query": p.query,
            "entries": p.entries.len(),
            "selected_value": p.entries.get(p.selected).map(|(v, _)| v.clone()),
        }),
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
    json!(match state.screen {
        Screen::Connecting => "connecting",
        Screen::App => "app",
    })
}

fn conn_json(state: &State) -> Value {
    json!(match state.connection {
        Connection::Connecting => "connecting",
        Connection::Connected => "connected",
        Connection::Lost => "lost",
    })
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
    state
        .reader
        .as_ref()
        .map(|r| {
            json!({
                "open": true,
                "full": r.full,
                "thread_id": r.thread_id,
                "loaded": r.thread.is_some(),
                "subject": r.thread.as_ref().map(|t| t.subject.clone()),
                "messages": r.thread.as_ref().map(|t| t.messages.len()),
                "attachments": r.thread.as_ref().map(|t| t.messages.iter().map(|m| m.attachments.len()).sum::<usize>()).unwrap_or(0),
                "cursor": r.cursor,
                "scroll": r.scroll,
            })
        })
        .unwrap_or(Value::Null)
}

fn layout_json(state: &State) -> Value {
    json!({
        "columns": match state.layout.columns {
            Columns::One => "one",
            Columns::Two => "two",
            Columns::Three => "three",
        },
        "list_rows": match state.layout.list_rows {
            ListRows::One => "one",
            ListRows::Three => "three",
        },
        "status_bar": match state.layout.status_bar {
            StatusBar::Bottom => "bottom",
            StatusBar::Top => "top",
            StatusBar::Hidden => "hidden",
        },
    })
}

fn scope_json(state: &State) -> Value {
    match &state.scope {
        None => Value::Null,
        Some(Scope::Folder { id }) => json!({
            "kind": "folder",
            "folder_id": id,
            "role": state.folder(*id).and_then(|f| f.role).map(|r| r.as_str().to_string()),
        }),
        Some(Scope::All { role }) => json!({ "kind": "all", "role": role.as_str() }),
        Some(Scope::Virtual { scope }) => json!({
            "kind": "virtual",
            "work": scope.work,
            "all_mail": scope.all_mail,
            "account_id": scope.account_id,
        }),
    }
}
