//! Paginated list loading, refresh buffering, selection navigation, row
//! capping, and `successor` (`specifications/tui.md`, sections 7.2 and 8.4).

use nm_api::{ThreadSummary, method};
use serde_json::json;

use super::{Effect, ListLoad, Pending, State, reader};
use crate::strings;

/// The most rows the list keeps (section 7.2): beyond, the farthest from the
/// selection (the head, since rows are added at the end) are forgotten, and
/// asked again when the selection goes back up to them.
pub const MAX_ROWS: usize = 5_000;

/// How many hits `search` returns (section 8.3).
pub const SEARCH_LIMIT: u32 = 100;

impl State {
    /// Loads the current list: its first page (`Open`), or every row loaded
    /// so far again (`Refresh`, section 8.4). Bumps the generation, so that
    /// the answers of an older load are dropped. A search is run again
    /// rather than replaced by the folder's list.
    pub fn load_list(&mut self, load: ListLoad) -> Option<Effect> {
        // Cap refresh target to `MAX_ROWS` so refreshing after scrolling far
        // past `MAX_ROWS` does not fetch tens of thousands of dropped rows.
        let target = self.list.items.len().min(MAX_ROWS);
        self.load_list_to(load, target)
    }

    /// The selection went back up to the first row kept, with rows
    /// forgotten above it (section 7.2: "redemandées au besoin"): the list
    /// is asked again from its head down to a few screens below the
    /// selection — the rows far below are the ones forgotten now.
    pub(crate) fn reload_above(&mut self) -> Option<Effect> {
        let target = (self.list.dropped + 3 * self.list_height() as usize).min(MAX_ROWS);
        self.load_list_to(ListLoad::Refresh, target)
    }

    pub(crate) fn load_list_to(&mut self, load: ListLoad, target: usize) -> Option<Effect> {
        // Always bump the generation and drop any in-flight folder refill,
        // including for searches, so an older folder response can never
        // overwrite search results.
        self.list_generation += 1;
        let generation = self.list_generation;
        if let Some(query) = self.list.query.clone() {
            self.list.refill = None;
            let refresh = load == ListLoad::Refresh;
            let effect = self.call(method::SEARCH, json!({ "query": query, "limit": SEARCH_LIMIT }), Pending::Search { generation, query, refresh });
            if let Effect::Call { request, .. } = &effect {
                self.list.request = Some(*request);
            }
            return Some(effect);
        }
        let (limit, target) = match load {
            ListLoad::Open => (self.page_limit(), 0),
            ListLoad::Refresh => (self.page_limit().max(target.min(nm_api::MAX_LIMIT as usize) as u32), target),
        };
        let params = self.list_params(None, limit)?;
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
        self.pending.insert(request, Pending::List { generation, first_page: true, load });
        Some(Effect::Call { request, method: method::LIST_THREADS, params })
    }

    /// Opens another list: settles any due app-selected read timer before the
    /// rows change, clears the marks of the previous list (section 8.2), and
    /// asks for the first page.
    pub(crate) fn open_list(&mut self) -> Vec<Effect> {
        let mut effects = reader::settle_due_read(self);
        self.list.keep_under_cursor = None;
        if !self.marks.is_empty() {
            self.marks.clear();
            self.status = Some(strings::MARKS_CLEARED.to_string());
        }
        self.list.selected = 0;
        if let Some(e) = self.load_list(ListLoad::Open) {
            effects.push(e);
        }
        effects
    }

    /// Asks the next page, when the selection comes within a screen of the
    /// end (section 7.2). Not during a refresh, which asks its own pages.
    pub(crate) fn load_next_page(&mut self) -> Option<Effect> {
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
    pub(crate) fn cap_rows(&mut self) {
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
}

/// Moves the selection, asking the next page when it comes within a screen of
/// the end of the loaded rows (section 7.2), and loading the selected thread
/// in the reader.
pub(crate) fn move_selection(state: &mut State, delta: i32) -> Vec<Effect> {
    let len = state.list.items.len();
    if len == 0 {
        return Vec::new();
    }
    let current = state.list.selected as i32;
    let new = (current + delta).clamp(0, len as i32 - 1) as usize;
    if new == state.list.selected {
        return Vec::new();
    }
    // Leaving a row that only stayed visible under a filter because of the
    // 1-second read rule: drop the retention pin now that the cursor moved.
    if let Some(kept) = &state.list.keep_under_cursor {
        if state.list.items.get(new).map(|t| t.id) != Some(kept.id) {
            state.list.keep_under_cursor = None;
            state.dirty.list = true;
        }
    }
    state.list.selected = new;
    let mut effects = reader::arm_read_timer(state, true);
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

/// A search hit as a list row: the thread it belongs to, so selecting,
/// opening and moving a result work as in a folder list (section 8.3).
pub(crate) fn hit_summary(hit: &nm_api::SearchHit) -> Option<ThreadSummary> {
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
