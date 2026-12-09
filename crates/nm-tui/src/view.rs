//! The drawing (`specifications/tui.md`, section 5.3): `view(&State, &mut
//! Frame)` reads the state and writes the terminal, with no state of its own.
//! Colors are the terminal's ANSI 16, plus bold, dim and reversed (section
//! 3): nothing relies on color alone — the unread dot is `●`, the flag `⚑`,
//! so a monochrome terminal (or `NO_COLOR=1`) stays usable.

use std::sync::OnceLock;

use nm_api::{AddressView, FolderRole, MessageView, SegmentView, ThreadSummary};
use ratatui::layout::{Alignment, Constraint, Direction, Layout as RLayout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Paragraph, Wrap};
use ratatui::Frame;
use unicode_segmentation::UnicodeSegmentation;

use crate::keymap;
use crate::state::{Columns, Connection, Layout, ListRows, Overlay, Screen, State, StatusBar};
use crate::strings;
use crate::text::{
    format_date_at, format_date_time, pad, sanitize_inline, sanitize_line, truncate, utc_offset,
    width, wrap_ranges,
};

/// The accent color of marks (section 7.2): blue in ANSI 16.
pub const ACCENT: Color = Color::Blue;

/// Whether ANSI colors are enabled: disabled when `NO_COLOR` is set and
/// non-empty (https://no-color.org/). Modifiers (`BOLD`, `DIM`, `REVERSED`)
/// remain active so hierarchy stays legible.
fn color_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os("NO_COLOR").map(|v| v.is_empty()).unwrap_or(true))
}

/// Applies `color` as foreground unless `NO_COLOR` disables color output.
fn fg(color: Color) -> Style {
    if color_enabled() {
        Style::default().fg(color)
    } else {
        Style::default()
    }
}

pub fn view(state: &State, frame: &mut Frame) {
    let area = frame.area();
    if area.width < strings::MIN_WIDTH || area.height < strings::MIN_HEIGHT {
        // Nothing is lost: the state resumes when the terminal grows again
        // (section 5.4). Wrap the notice so even a very narrow terminal shows
        // the full minimum dimensions.
        let msg_h = area.height.min(3);
        let rows = RLayout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(0), Constraint::Length(msg_h), Constraint::Min(0)])
            .split(area);
        frame.render_widget(
            Paragraph::new(Line::from(strings::TOO_SMALL))
                .alignment(Alignment::Center)
                .wrap(Wrap { trim: true }),
            rows[1],
        );
        return;
    }
    match state.screen {
        Screen::Connecting => draw_connecting(state, frame, area),
        Screen::App => draw_app(state, frame, area),
    }
}

fn draw_connecting(state: &State, frame: &mut Frame, area: Rect) {
    let mut lines = vec![
        Line::from(Span::styled("NiceMailer", Style::default().add_modifier(Modifier::BOLD))),
        Line::from(""),
        Line::from(sanitize_inline(&state.connect_message).into_owned()),
    ];
    if state.connect_retriable {
        lines.push(Line::from(Span::styled(strings::RETRYING, Style::default().add_modifier(Modifier::DIM))));
    }
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(strings::QUIT_HINT, Style::default().add_modifier(Modifier::DIM))));
    if state.connection == Connection::Lost {
        let banner = if state.connect_retriable {
            strings::CORE_UNREACHABLE
        } else {
            strings::CORE_UNREACHABLE_FATAL
        };
        lines.insert(2, Line::from(Span::styled(banner, fg(Color::Red))));
    }
    let height = (lines.len().min(area.height as usize)) as u16;
    let block = Paragraph::new(lines).alignment(Alignment::Center).wrap(Wrap { trim: true });
    let rows = RLayout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(0), Constraint::Length(height), Constraint::Min(0)])
        .split(area);
    frame.render_widget(block, rows[1]);
}

/// The rows of the app's screen: the status bar (on top or at the bottom,
/// or none), the banner (while the core is unreachable), the main area. One
/// function for the drawing and for the state's sizes (the reader's page),
/// so they always agree.
struct AppRows {
    bar: Option<Rect>,
    banner: Option<Rect>,
    main: Rect,
}

fn app_rows(state: &State, area: Rect) -> AppRows {
    let bar = match state.layout.status_bar {
        StatusBar::Bottom | StatusBar::Top => 1,
        StatusBar::Hidden => 0,
    };
    let banner = if state.banner.is_some() { 1 } else { 0 };
    let mut constraints = Vec::new();
    if state.layout.status_bar == StatusBar::Top && bar == 1 {
        constraints.push(Constraint::Length(1));
    }
    if banner == 1 {
        constraints.push(Constraint::Length(1));
    }
    constraints.push(Constraint::Min(1));
    if state.layout.status_bar == StatusBar::Bottom && bar == 1 {
        constraints.push(Constraint::Length(1));
    }
    let rows = RLayout::default().direction(Direction::Vertical).constraints(constraints).split(area);
    let mut i = 0;
    let mut out = AppRows { bar: None, banner: None, main: area };
    if state.layout.status_bar == StatusBar::Top && bar == 1 {
        out.bar = Some(rows[i]);
        i += 1;
    }
    if banner == 1 {
        out.banner = Some(rows[i]);
        i += 1;
    }
    out.main = rows[i];
    if state.layout.status_bar == StatusBar::Bottom && bar == 1 {
        out.bar = Some(rows[i + 1]);
    }
    out
}

/// The columns of the main area (section 7.1): the folder column (`v3`) and
/// its vertical rule, the list, the vertical rule, the right pane (reader or
/// reply). In `v1`, the list takes the full width, or the right pane takes the
/// full width when a mail or reply is open.
struct MainColumns {
    folders: Option<Rect>,
    folders_rule: Option<Rect>,
    list: Option<Rect>,
    rule: Option<Rect>,
    right: Option<Rect>,
}

fn main_columns(state: &State, area: Rect) -> MainColumns {
    let (folders, folders_rule, rest) = if state.layout.columns == Columns::Three {
        let cols = RLayout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Length(18), Constraint::Length(1), Constraint::Min(10)])
            .split(area);
        (Some(cols[0]), Some(cols[1]), cols[2])
    } else {
        (None, None, area)
    };
    match state.layout.columns {
        Columns::One => {
            if state.reader.as_ref().map(|r| r.full).unwrap_or(false) || state.compose.is_some() {
                MainColumns { folders, folders_rule, list: None, rule: None, right: Some(rest) }
            } else {
                // One-column list mode gives the list the full window width (section 7.1).
                MainColumns { folders, folders_rule, list: Some(rest), rule: None, right: None }
            }
        }
        Columns::Two | Columns::Three => {
            let lw = list_width(state.layout, rest.width).min(rest.width.saturating_sub(2));
            let cols = RLayout::default()
                .direction(Direction::Horizontal)
                .constraints([Constraint::Length(lw), Constraint::Length(1), Constraint::Min(1)])
                .split(rest);
            MainColumns {
                folders,
                folders_rule,
                list: Some(cols[0]),
                rule: Some(cols[1]),
                right: Some(cols[2]),
            }
        }
    }
}

/// Where the reader is drawn in `area` (the whole screen), if it is and no
/// modal overlay covers it. Returning `None` while an overlay is open stops
/// post-frame OSC 8 hyperlink writes from overwriting menus/pickers or moving
/// the terminal cursor away from an active input line.
pub fn reader_area(state: &State, area: Rect) -> Option<Rect> {
    if state.screen != Screen::App
        || state.compose.is_some()
        || state.overlay != Overlay::None
        || area.width < strings::MIN_WIDTH
        || area.height < strings::MIN_HEIGHT
    {
        return None;
    }
    main_columns(state, app_rows(state, area).main).right
}

/// The width and height of the reader on the current screen, for the
/// scroll of the state: a page of the reader is its height.
pub fn reader_size(state: &State) -> (u16, u16) {
    let area = Rect { x: 0, y: 0, width: state.size.0, height: state.size.1 };
    let main = app_rows(state, area).main;
    match main_columns(state, main).right {
        Some(r) => (r.width.max(1), r.height.max(1)),
        // `v1` on the list: the mail would take the whole main area.
        None => (main.width.max(1), main.height.max(1)),
    }
}

fn draw_app(state: &State, frame: &mut Frame, area: Rect) {
    // Vertical: the banner (while the core is unreachable), the main area,
    // the status bar — or the status bar on top (`v s`).
    let rows = app_rows(state, area);
    if let Some(bar) = rows.bar {
        draw_status_bar(state, frame, bar);
    }
    if let (Some(rect), Some(banner)) = (rows.banner, &state.banner) {
        let clean = sanitize_inline(banner);
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(truncate(&clean, rect.width as usize), fg(Color::Red)))),
            rect,
        );
    }
    draw_main(state, frame, rows.main);
    // The overlays (section 7.4): menu, picker, help.
    match &state.overlay {
        Overlay::Menu { name, rows: menu_rows, selected } => {
            draw_menu(state, frame, area, rows.bar, name, menu_rows, *selected);
        }
        Overlay::Picker(p) => draw_picker(state, frame, area, rows.bar, p),
        Overlay::Help => draw_help(state, frame, area),
        // A question is drawn in the status bar itself (or at the bottom if hidden).
        Overlay::Choice { .. } => {
            if rows.bar.is_none() && area.height > 0 {
                let fallback = Rect { x: area.x, y: area.y + area.height - 1, width: area.width, height: 1 };
                draw_status_bar(state, frame, fallback);
            }
        }
        Overlay::None => {}
    }
}

/// Writes a 1-column vertical rule directly into the terminal buffer, avoiding
/// allocating one `Paragraph` widget per row.
fn draw_vrule(frame: &mut Frame, rect: Rect) {
    let buf = frame.buffer_mut();
    let style = Style::default().add_modifier(Modifier::DIM);
    for y in rect.y..rect.y.saturating_add(rect.height) {
        if let Some(cell) = buf.cell_mut((rect.x, y)) {
            cell.set_symbol("│").set_style(style);
        }
    }
}

fn draw_main(state: &State, frame: &mut Frame, area: Rect) {
    let cols = main_columns(state, area);
    if let Some(col) = cols.folders {
        draw_folder_column(state, frame, col);
    }
    if let Some(rule) = cols.folders_rule {
        draw_vrule(frame, rule);
    }
    if let Some(list) = cols.list {
        draw_list(state, frame, list);
    }
    if let Some(rule) = cols.rule {
        draw_vrule(frame, rule);
    }
    if let Some(right) = cols.right {
        draw_right_pane(state, frame, right);
    }
}

/// The right pane: the reply screen when it is open (it replaces the
/// reader, section 8.5), else the reader.
fn draw_right_pane(state: &State, frame: &mut Frame, area: Rect) {
    if state.compose.is_some() {
        draw_compose(state, frame, area);
    } else {
        draw_reader(state, frame, area);
    }
}

/// The key bound to `action` in the context chain of `context`, in the
/// notation of `keymap.toml`, after translation for the terminal.
fn key_for(state: &State, context: &str, action: &str) -> Option<String> {
    let km = state.keymap.as_ref()?;
    keymap::chain(context).iter().flat_map(|c| km.bindings(c)).find(|b| b.action == action).map(|b| b.key.to_canonical())
}

/// Horizontally scrolls a single-line editable text value so the cursor stays
/// within `0..avail` columns. Returns `(visible_slice, visible_cursor_col)`.
fn scroll_input(text: &str, cursor_col: usize, avail: usize) -> (String, usize) {
    if avail == 0 {
        return (String::new(), 0);
    }
    if width(text) < avail && cursor_col < avail {
        return (text.to_string(), cursor_col);
    }
    // Keep cursor inside the viewport: when cursor reaches the right edge,
    // scroll left so the cursor lands on the last visible column (`avail - 1`).
    let target_start = if cursor_col >= avail {
        cursor_col + 1 - avail
    } else {
        0
    };
    let mut col = 0usize;
    let mut start_col = 0usize;
    let mut started = false;
    let mut visible = String::new();
    let mut vis_w = 0usize;
    for g in text.graphemes(true) {
        let gw = width(g);
        if !started {
            if col >= target_start {
                started = true;
                start_col = col;
            } else {
                col += gw;
                continue;
            }
        }
        if vis_w + gw > avail {
            break;
        }
        visible.push_str(g);
        vis_w += gw;
        col += gw;
    }
    if !started {
        start_col = col;
    }
    let rel_cursor = cursor_col.saturating_sub(start_col).min(avail.saturating_sub(1));
    (visible, rel_cursor)
}

/// The reply screen (section 8.5): the headers, the body, and the line of
/// commands with the keys in effect (after translation and `keymap.toml`).
fn draw_compose(state: &State, frame: &mut Frame, area: Rect) {
    use crate::compose::ComposeField as F;
    let Some(c) = &state.compose else { return };
    let w = area.width as usize;
    let val_w = w.saturating_sub(9);
    let mut lines: Vec<Line> = Vec::new();
    let field_style = |f: F| {
        if c.field == f {
            fg(ACCENT).add_modifier(Modifier::BOLD)
        } else {
            Style::default().add_modifier(Modifier::DIM)
        }
    };
    let dim = Style::default().add_modifier(Modifier::DIM);
    let key_hint = |action: &str| key_for(state, "compose", action).map(|k| format!("   {k}")).unwrap_or_default();
    let committed = |addrs: &[AddressView]| -> String { addrs.iter().map(format_addr).collect::<Vec<_>>().join(", ") };
    // Where the cursor goes: (row, column) in the box.
    let mut cursor: Option<(usize, usize)> = None;
    // The From line: the address and the account it is sent from. Subtract the
    // hint width so the `compose.from` shortcut is never clipped.
    let account = c
        .senders
        .iter()
        .find(|s| s.addr == c.from.addr && s.account_id == c.from_account_id)
        .map(|s| sanitize_inline(&s.account).into_owned())
        .unwrap_or_default();
    let from_label = if account.is_empty() {
        format_addr(&c.from)
    } else {
        format!("{} · {account}", format_addr(&c.from))
    };
    let from_hint = key_hint("compose.from");
    let from_budget = val_w.saturating_sub(width(&from_hint));
    lines.push(Line::from(vec![
        Span::styled(pad(strings::COMPOSE_FROM, 8), field_style(F::From)),
        Span::raw(format!(" {}", truncate(&from_label, from_budget))),
        Span::styled(from_hint, dim),
    ]));
    let mut address_line = |lines: &mut Vec<Line>, label: &str, f: F| {
        let (addrs, raw_text) = c.line(f);
        let text = sanitize_inline(raw_text);
        let done = committed(addrs);
        let sep = if done.is_empty() || (text.is_empty() && c.field != f) { "" } else { ", " };
        let full = format!("{done}{sep}{text}");
        let shown = if c.field == f {
            let prefix_w = width(&done) + width(sep);
            let before: String = raw_text.chars().take(c.cursor).collect();
            let cursor_col = prefix_w + width(&sanitize_inline(&before));
            let (vis, rel) = scroll_input(&full, cursor_col, val_w);
            cursor = Some((lines.len(), 9 + rel));
            vis
        } else {
            truncate(&full, val_w)
        };
        lines.push(Line::from(vec![Span::styled(pad(label, 8), field_style(f)), Span::raw(format!(" {shown}"))]));
    };
    address_line(&mut lines, strings::COMPOSE_TO, F::To);
    address_line(&mut lines, strings::COMPOSE_CC, F::Cc);
    if c.show_bcc {
        address_line(&mut lines, strings::COMPOSE_BCC, F::Bcc);
    }
    let subj_clean = sanitize_inline(&c.subject);
    let subj_shown = if c.field == F::Subject {
        let before: String = c.subject.chars().take(c.cursor).collect();
        let cursor_col = width(&sanitize_inline(&before));
        let (vis, rel) = scroll_input(&subj_clean, cursor_col, val_w);
        cursor = Some((lines.len(), 9 + rel));
        vis
    } else {
        truncate(&subj_clean, val_w)
    };
    lines.push(Line::from(vec![
        Span::styled(pad(strings::COMPOSE_SUBJECT, 8), field_style(F::Subject)),
        Span::raw(format!(" {subj_shown}")),
    ]));
    let after = c.after_send.map(|a| a.as_str()).or(c.draft.after_send_target.map(|r| r.as_str())).unwrap_or("…");
    let after_hint = key_hint("compose.file_and_send");
    lines.push(Line::from(vec![
        Span::styled(pad(strings::COMPOSE_AFTER, 8), field_style(F::After)),
        Span::raw(format!(" {after}")),
        Span::styled(after_hint, dim),
    ]));
    // The suggestions under the active address line (capped so the body and
    // command bar always remain visible even on 15-row terminals).
    if c.sugg_field == Some(c.field) && !c.suggestions.is_empty() {
        let max_sugg = (area.height as usize).saturating_sub(lines.len() + 4).min(5);
        let first = scroll_window(c.sugg_selected, c.suggestions.len(), max_sugg);
        for (i, s) in c.suggestions.iter().enumerate().skip(first).take(max_sugg) {
            let style = if i == c.sugg_selected { Style::default().add_modifier(Modifier::REVERSED) } else { Style::default() };
            lines.push(Line::from(Span::styled(format!("    {}", truncate(&format_addr(s), w.saturating_sub(4))), style)));
        }
    }
    lines.push(Line::from(Span::styled("─".repeat(w), dim)));
    // Compute body rows dynamically from the remaining screen height so the
    // bottom separator and command bar are never pushed off-screen at 60×15.
    let body_rows = (area.height as usize).saturating_sub(lines.len() + 2);
    let body_style = if c.field == F::Body { Style::default() } else { dim };
    if body_rows > 0 {
        if c.body.is_empty() {
            lines.push(Line::from(Span::styled(truncate(strings::BODY_PLACEHOLDER, w), dim)));
        } else {
            for l in c.body.lines().take(body_rows) {
                let clean = sanitize_line(l);
                lines.push(Line::from(Span::styled(truncate(&clean, w), body_style)));
            }
        }
    }
    lines.push(Line::from(Span::styled("─".repeat(w), dim)));
    // The commands, with the keys in effect.
    let mut commands = Vec::new();
    for (action, label) in [
        ("compose.send", strings::COMPOSE_SEND),
        ("compose.next_field", strings::COMPOSE_NEXT_FIELD),
        ("compose.abandon", strings::COMPOSE_DISCARD),
    ] {
        if let Some(k) = key_for(state, "compose", action) {
            commands.push(format!("{k} {label}"));
        }
        if action == "compose.send" {
            commands.push(strings::COMPOSE_EDIT.to_string());
        }
    }
    commands.push(strings::COMPOSE_KEEP.to_string());
    lines.push(Line::from(Span::styled(truncate(&commands.join(" · "), w), Style::default().add_modifier(Modifier::BOLD))));
    // Each line on one row (cut, not wrapped), so the cursor lands where
    // the text is.
    let lines: Vec<Line> = lines.into_iter().map(|l| cut_line(l, w)).collect();
    frame.render_widget(Paragraph::new(lines), area);
    if let Some((row, col)) = cursor {
        if col < w && row < area.height as usize && state.overlay == Overlay::None {
            let x = area.x.saturating_add(col.min(u16::MAX as usize) as u16);
            let y = area.y.saturating_add(row.min(u16::MAX as usize) as u16);
            frame.set_cursor_position((x, y));
        }
    }
}

/// A line cut to `width` columns, its styles kept.
fn cut_line(line: Line<'static>, width: usize) -> Line<'static> {
    let mut used = 0;
    let mut spans = Vec::new();
    for span in line.spans {
        let w = crate::text::width(&span.content);
        if used + w <= width {
            used += w;
            spans.push(span);
        } else {
            let left = width.saturating_sub(used);
            if left > 0 {
                spans.push(Span::styled(truncate(&span.content, left), span.style));
            }
            break;
        }
    }
    Line::from(spans)
}

/// Display width of a `Line` in terminal columns.
fn line_width(line: &Line<'_>) -> usize {
    line.spans.iter().map(|s| width(s.content.as_ref())).sum()
}

/// `Name <addr>` for an address chip, `addr` alone when it has no name, with
/// control characters stripped.
fn format_addr(a: &AddressView) -> String {
    let addr = sanitize_inline(&a.addr);
    match &a.name {
        Some(n) => {
            let name = sanitize_inline(n);
            if name.is_empty() || name.eq_ignore_ascii_case(&addr) {
                addr.into_owned()
            } else {
                format!("{name} <{addr}>")
            }
        }
        None => addr.into_owned(),
    }
}

/// The width of the list column: a third of the window in one line per mail,
/// a quarter in three (section 7.1).
fn list_width(layout: Layout, total: u16) -> u16 {
    match layout.list_rows {
        ListRows::One => (total / 3).max(20),
        ListRows::Three => (total / 4).max(20),
    }
}

/// Index of the first item visible in a scrolled viewport of `visible` rows.
fn scroll_window(selected: usize, len: usize, visible: usize) -> usize {
    if visible == 0 || len <= visible {
        return 0;
    }
    let selected = selected.min(len.saturating_sub(1));
    if selected >= visible {
        (selected + 1 - visible).min(len.saturating_sub(visible))
    } else {
        0
    }
}

/// The folder column of `v3`: the folders of the current view, with their
/// unread counts; the current one (by folder id or by role in `Scope::All`)
/// is highlighted and scrolled into view.
fn draw_folder_column(state: &State, frame: &mut Frame, area: Rect) {
    if area.height == 0 || area.width == 0 {
        return;
    }
    let w = area.width as usize;
    let view_title = state.view_title();
    let title = sanitize_inline(&view_title);
    let mut lines = vec![Line::from(Span::styled(truncate(&title, w), Style::default().add_modifier(Modifier::BOLD)))];
    let folders = state.menu_folders();
    let is_current = |folder: &nm_api::FolderView| -> bool {
        match &state.scope {
            Some(crate::state::Scope::Folder { id }) => *id == folder.id,
            Some(crate::state::Scope::All { role }) => folder.role == Some(*role),
            _ => false,
        }
    };
    let active_idx = folders.iter().position(is_current).unwrap_or(0);
    let visible = (area.height as usize).saturating_sub(1);
    let first = scroll_window(active_idx, folders.len(), visible);
    for folder in folders.iter().skip(first).take(visible) {
        let current = is_current(folder);
        let unread = if folder.unread_count > 0 { format!(" ({})", folder.unread_count) } else { String::new() };
        let name_budget = w.saturating_sub(1 + width(&unread));
        let name = sanitize_inline(&folder.name);
        let label = format!(" {}{}", truncate(&name, name_budget), unread);
        let style = if current { Style::default().add_modifier(Modifier::REVERSED) } else { Style::default() };
        lines.push(Line::from(Span::styled(pad(&label, w), style)));
    }
    frame.render_widget(Paragraph::new(lines), area);
}

/// One row of the list, one line (section 7.2): fixed columns for the icons,
/// so the rows line up like the app's `RowLayout`.
fn row_line(
    state: &State,
    row: &ThreadSummary,
    selected: bool,
    w: usize,
    now_ts: i64,
    now_offset: i64,
    show_kind: bool,
    is_mixed: bool,
) -> Line<'static> {
    let base = if selected { Style::default().add_modifier(Modifier::REVERSED) } else { Style::default() };
    let unread = row.unread_count > 0;
    let text_style = if unread { base.add_modifier(Modifier::BOLD) } else { base };
    let dim_style = base.add_modifier(Modifier::DIM);
    let dot = if unread {
        Span::styled("●", fg(Color::Yellow).add_modifier(Modifier::BOLD).patch(base))
    } else {
        Span::styled(" ", base)
    };
    // The mark, in the margin (section 7.2).
    let mark = if state.marks.contains(&row.id) {
        Span::styled("▌", fg(ACCENT).patch(base))
    } else {
        Span::styled(" ", base)
    };
    let date = format_date_at(row.date_last_received, now_ts, utc_offset(row.date_last_received), now_offset);
    let correspondent = sanitize_inline(row.correspondent.as_deref().unwrap_or("")).into_owned();
    let tags = if row.tags.is_empty() {
        String::new()
    } else {
        let joined: Vec<String> = row.tags.iter().map(|t| sanitize_inline(t).into_owned()).collect();
        format!(" [{}]", joined.join(", "))
    };
    let subject = format!("{}{}", sanitize_inline(&row.subject), tags);
    // The trailing columns (clip, folder in mixed views, count, flag) are
    // dropped on a narrow list, where they would eat the subject.
    let show_clip = w >= 30;
    let show_folder = is_mixed && w >= 54;
    let show_count = w >= 38;
    let show_flag = w >= 42;
    let mut fixed = 1 + 1 + 1 + 8 + 1; // mark, dot, space, date(8), space
    if show_kind {
        fixed += 3; // 2-col icon + space
    }
    if show_clip {
        fixed += 3; // 2-col clip ("📎" or "  ") + space
    }
    if show_folder {
        fixed += 9; // space + 8-col folder
    }
    if show_count {
        fixed += 4; // space + 3-col count
    }
    if show_flag {
        fixed += 2; // space + 1-col flag
    }
    let remaining = w.saturating_sub(fixed);
    let who_w = (remaining / 3).max(4).min(remaining);
    let subj_w = remaining.saturating_sub(who_w + 1);
    let mut spans = vec![mark, dot, Span::styled(" ", base)];
    if show_kind {
        // In Quarantine: silhouette or gear, by `correspondent_kind` (ui.md),
        // padded to a uniform 2-column slot so columns stay aligned.
        let icon = match row.correspondent_kind {
            Some(nm_api::SenderKind::Robot) => "⚙",
            Some(nm_api::SenderKind::Person) => "👤",
            None => "",
        };
        spans.push(Span::styled(pad(icon, 2), base));
        spans.push(Span::styled(" ", base));
    }
    spans.push(Span::styled(pad(&date, 8), dim_style));
    spans.push(Span::styled(" ", base));
    if row.last_is_mine && who_w >= 2 {
        spans.push(Span::styled("→ ", dim_style));
        spans.push(Span::styled(pad(&correspondent, who_w - 2), text_style));
    } else if row.last_is_mine {
        spans.push(Span::styled(pad(&format!("→ {correspondent}"), who_w), text_style));
    } else {
        spans.push(Span::styled(pad(&correspondent, who_w), text_style));
    }
    spans.push(Span::styled(" ", base));
    if show_clip {
        let clip = if row.has_attachments { pad("📎", 2) } else { "  ".to_string() };
        spans.push(Span::styled(clip, base));
        spans.push(Span::styled(" ", base));
    }
    spans.push(Span::styled(pad(&subject, subj_w), text_style));
    if show_folder {
        let folder = state.folder(row.folder_id).map(|f| sanitize_inline(&f.name).into_owned()).unwrap_or_default();
        spans.push(Span::styled(" ", base));
        spans.push(Span::styled(pad(&folder, 8), dim_style));
    }
    if show_count {
        spans.push(Span::styled(" ", base));
        spans.push(Span::styled(format!("{:>3}", row.message_count), dim_style));
    }
    if show_flag {
        spans.push(Span::styled(" ", base));
        spans.push(if row.is_flagged {
            Span::styled("⚑", fg(Color::LightRed).patch(base))
        } else {
            Span::styled(" ", base)
        });
    }
    cut_line(Line::from(spans), w)
}

/// One row of the list, three lines (section 7.1): person and date; subject,
/// folder, count; the beginning of the latest message, dimmed.
fn row_lines3(
    state: &State,
    row: &ThreadSummary,
    selected: bool,
    w: usize,
    now_ts: i64,
    now_offset: i64,
) -> Vec<Line<'static>> {
    let base = if selected { Style::default().add_modifier(Modifier::REVERSED) } else { Style::default() };
    let unread = row.unread_count > 0;
    let text_style = if unread { base.add_modifier(Modifier::BOLD) } else { base };
    let dim_style = base.add_modifier(Modifier::DIM);
    let dot = if unread {
        Span::styled("●", fg(Color::Yellow).add_modifier(Modifier::BOLD).patch(base))
    } else {
        Span::styled(" ", base)
    };
    let mark = if state.marks.contains(&row.id) {
        Span::styled("▌", fg(ACCENT).patch(base))
    } else {
        Span::styled(" ", base)
    };
    let correspondent = sanitize_inline(row.correspondent.as_deref().unwrap_or("")).into_owned();
    let date = format_date_at(row.date_last_received, now_ts, utc_offset(row.date_last_received), now_offset);
    let clip_w = if row.has_attachments { 2 } else { 0 };
    let flag_w = if row.is_flagged { 1 } else { 0 };
    let icons_w = clip_w + flag_w;
    // Line 1: mark(1) + dot(1) + " "(1) + who + " "(1) + icons + (space if icons) + date(8)
    let trailing1 = 1 + icons_w + usize::from(icons_w > 0) + 8;
    let who_w = w.saturating_sub(3 + trailing1);
    let mut l1 = vec![mark, dot, Span::styled(" ", base)];
    if row.last_is_mine && who_w >= 2 {
        l1.push(Span::styled("→ ", dim_style));
        l1.push(Span::styled(pad(&correspondent, who_w - 2), text_style));
    } else {
        let who = if row.last_is_mine { format!("→ {correspondent}") } else { correspondent };
        l1.push(Span::styled(pad(&who, who_w), text_style));
    }
    l1.push(Span::styled(" ", base));
    if row.has_attachments {
        l1.push(Span::styled(pad("📎", 2), base));
    }
    if row.is_flagged {
        l1.push(Span::styled("⚑", fg(Color::LightRed).patch(base)));
    }
    if icons_w > 0 {
        l1.push(Span::styled(" ", base));
    }
    l1.push(Span::styled(format!("{:>8}", date), dim_style));

    // Line 2: " "(1) + subject + " "(1) + folder(<=8) + " "(1) + count(3)
    let tags = if row.tags.is_empty() {
        String::new()
    } else {
        let joined: Vec<String> = row.tags.iter().map(|t| sanitize_inline(t).into_owned()).collect();
        format!(" [{}]", joined.join(", "))
    };
    let subject = format!("{}{}", sanitize_inline(&row.subject), tags);
    let folder = state.folder(row.folder_id).map(|f| sanitize_inline(&f.name).into_owned()).unwrap_or_default();
    let folder_shown = truncate(&folder, 8);
    let folder_w = width(&folder_shown);
    let subj_w = w.saturating_sub(1 + 1 + folder_w + usize::from(folder_w > 0) + 3);
    let mut l2 = vec![
        Span::styled(" ", base),
        Span::styled(pad(&subject, subj_w), text_style),
        Span::styled(" ", base),
    ];
    if folder_w > 0 {
        l2.push(Span::styled(folder_shown, dim_style));
        l2.push(Span::styled(" ", base));
    }
    l2.push(Span::styled(format!("{:>3}", row.message_count), dim_style));

    // Line 3: dimmed snippet.
    let snippet = sanitize_inline(row.snippet.as_deref().unwrap_or("")).into_owned();
    let l3 = vec![
        Span::styled(" ", base),
        Span::styled(pad(&snippet, w.saturating_sub(1)), dim_style),
    ];
    vec![cut_line(Line::from(l1), w), cut_line(Line::from(l2), w), cut_line(Line::from(l3), w)]
}

fn draw_list(state: &State, frame: &mut Frame, area: Rect) {
    let row_height = match state.layout.list_rows {
        ListRows::One => 1,
        ListRows::Three => 3,
    };
    let height = (area.height as usize) / row_height;
    if height == 0 || area.width == 0 {
        return;
    }
    let mut lines: Vec<Line> = Vec::new();
    if state.list.items.is_empty() {
        let loading = if state.pending.values().any(|p| matches!(p, crate::state::Pending::List { .. })) {
            strings::LOADING
        } else {
            strings::NO_MAIL
        };
        lines.push(Line::from(Span::styled(loading, Style::default().add_modifier(Modifier::DIM))));
    } else {
        let now_ts = now();
        let now_offset = utc_offset(now_ts);
        // Silhouette / gear icons belong to Quarantine only (`ui.md`, "Quarantine").
        let show_kind = state.scope_role() == Some(FolderRole::Quarantine);
        let is_mixed = matches!(state.scope, Some(crate::state::Scope::Virtual { .. })) || state.list.query.is_some();
        let first = scroll_window(state.list.selected, state.list.items.len(), height);
        for (i, row) in state.list.items.iter().enumerate().skip(first).take(height) {
            match state.layout.list_rows {
                ListRows::One => lines.push(row_line(
                    state,
                    row,
                    i == state.list.selected,
                    area.width as usize,
                    now_ts,
                    now_offset,
                    show_kind,
                    is_mixed,
                )),
                ListRows::Three => lines.extend(row_lines3(
                    state,
                    row,
                    i == state.list.selected,
                    area.width as usize,
                    now_ts,
                    now_offset,
                )),
            }
        }
    }
    frame.render_widget(Paragraph::new(lines), area);
}

/// The reader laid out at a width: its rows as drawn (wrapped at word
/// boundaries), and where things are in them — the first row of each
/// message (for `ctrl-j` / `ctrl-k`, which scroll to it) and the row after
/// each quote (for `S`).
pub struct ReaderLayout {
    pub lines: Vec<Line<'static>>,
    pub message_rows: Vec<usize>,
    pub after_quote_rows: Vec<usize>,
}

/// The lines of the reader, before wrapping (kept for the tests that read
/// the content).
pub fn reader_lines(state: &State) -> Vec<Line<'static>> {
    reader_layout(state, u16::MAX).lines
}

/// The reader as a pure function of the state and its width (section 7.3):
/// folded messages on one line, unfolded ones with their segments, the
/// quotes the core hides shown as "… quoted text (12 lines)" unless `T`
/// shows them.
pub fn reader_layout(state: &State, width: u16) -> ReaderLayout {
    let mut out = ReaderLayout { lines: Vec::new(), message_rows: Vec::new(), after_quote_rows: Vec::new() };
    let width = width as usize;
    let Some(reader) = &state.reader else { return out };
    let push = |out: &mut ReaderLayout, line: Line<'static>| out.lines.extend(wrap(line, width));
    let Some(thread) = &reader.thread else {
        push(&mut out, Line::from(Span::styled(strings::LOADING, Style::default().add_modifier(Modifier::DIM))));
        return out;
    };
    // The header: subject, folder (and account in the view of all
    // accounts), tags (read-only, section 4).
    push(&mut out, Line::from(Span::styled(sanitize_inline(&thread.subject).into_owned(), Style::default().add_modifier(Modifier::BOLD))));
    // Resolve the thread's folder from the selected list summary first, then
    // the latest message (not the oldest, which may live in Sent or another
    // folder).
    let folder_id = state
        .list
        .items
        .get(state.list.selected)
        .filter(|t| t.id == thread.id)
        .map(|t| t.folder_id)
        .or_else(|| thread.messages.last().map(|m| m.folder_id))
        .unwrap_or(0);
    let folder = state.folder(folder_id);
    let mut where_ = folder.map(|f| sanitize_inline(&f.name).into_owned()).unwrap_or_default();
    if matches!(state.scope, Some(crate::state::Scope::All { .. }) | Some(crate::state::Scope::Virtual { .. })) && state.accounts.len() > 1 {
        if let Some(f) = folder {
            where_ = format!("{} · {}", where_, sanitize_inline(&f.account_name));
        }
    }
    let mut header = vec![Span::styled(where_, Style::default().add_modifier(Modifier::DIM))];
    if !thread.tags.is_empty() {
        let clean_tags: Vec<String> = thread.tags.iter().map(|t| sanitize_inline(t).into_owned()).collect();
        header.push(Span::styled(format!("  [{}]", clean_tags.join(", ")), Style::default().add_modifier(Modifier::DIM)));
    }
    push(&mut out, Line::from(header));
    // The spoofing warning under the header (section 7.3).
    if thread.messages.iter().any(|m| m.auth_result == "fail") {
        push(&mut out, Line::from(Span::styled(strings::AUTH_SUSPECT, fg(Color::Red))));
    }
    push(&mut out, Line::from(""));
    for (i, message) in thread.messages.iter().enumerate() {
        out.message_rows.push(out.lines.len());
        let expanded = reader.all_unfolded || message.expanded || reader.unfolded.contains(&message.id);
        let cursor = i == reader.cursor;
        if !expanded {
            // Folded messages always occupy a single line (section 7.3).
            out.lines.push(folded_line(message, cursor, width));
            continue;
        }
        push(&mut out, message_head(message, cursor));
        if message.show_recipients {
            if let Some(recips) = recipients_line(message) {
                push(&mut out, recips);
            }
        }
        if message.body_text.is_none() {
            push(&mut out, Line::from(Span::styled(strings::DOWNLOADING, Style::default().add_modifier(Modifier::DIM))));
        } else if message.segments.is_empty() {
            if message.no_text {
                push(&mut out, Line::from(Span::styled(strings::NO_TEXT, Style::default().add_modifier(Modifier::DIM))));
            }
        } else {
            for segment in &message.segments {
                for line in segment_lines(segment, reader.all_unfolded) {
                    push(&mut out, line);
                }
                if segment.kind != "text" || segment.hidden {
                    out.after_quote_rows.push(out.lines.len());
                }
            }
            if message.only_quotes {
                push(&mut out, Line::from(Span::styled(strings::ONLY_QUOTES, Style::default().add_modifier(Modifier::DIM))));
            }
        }
        // The attachments, one line each (section 7.3).
        for att in &message.attachments {
            let name = att.filename.as_deref().map(|f| sanitize_inline(f).into_owned()).unwrap_or_else(|| "attachment".into());
            push(
                &mut out,
                Line::from(Span::styled(
                    format!("📎 {} ({})", name, human_size(att.size)),
                    Style::default().add_modifier(Modifier::DIM),
                )),
            );
        }
        push(&mut out, Line::from(""));
    }
    out
}

/// Wraps a line at word boundaries to `width` columns in a single O(N) pass,
/// preserving the style of every span across line breaks. A width of
/// `u16::MAX` leaves the line whole.
pub fn wrap(line: Line<'static>, width: usize) -> Vec<Line<'static>> {
    let mut text = String::new();
    let mut span_bounds: Vec<(usize, usize, Style)> = Vec::with_capacity(line.spans.len());
    for span in &line.spans {
        let start = text.len();
        text.push_str(span.content.as_ref());
        let end = text.len();
        if end > start {
            span_bounds.push((start, end, span.style));
        }
    }
    if width == 0 || width >= u16::MAX as usize || crate::text::width(&text) <= width {
        return vec![line];
    }
    let ranges = wrap_ranges(&text, width);
    let mut out = Vec::with_capacity(ranges.len());
    let mut span_idx = 0usize;
    for (r_start, r_end) in ranges {
        if r_start >= r_end {
            out.push(Line::from(""));
            continue;
        }
        while span_idx < span_bounds.len() && span_bounds[span_idx].1 <= r_start {
            span_idx += 1;
        }
        let mut spans: Vec<Span<'static>> = Vec::new();
        let mut j = span_idx;
        while j < span_bounds.len() && span_bounds[j].0 < r_end {
            let (s_start, s_end, style) = span_bounds[j];
            let lo = s_start.max(r_start);
            let hi = s_end.min(r_end);
            if lo < hi {
                let piece = &text[lo..hi];
                match spans.last_mut() {
                    Some(last) if last.style == style => last.content.to_mut().push_str(piece),
                    _ => spans.push(Span::styled(piece.to_string(), style)),
                }
            }
            j += 1;
        }
        out.push(Line::from(spans));
    }
    out
}

fn folded_line(message: &MessageView, cursor: bool, width: usize) -> Line<'static> {
    let author = sanitize_inline(
        message.from_name.as_deref().or(message.from_addr.as_deref()).unwrap_or(""),
    );
    let date = message.date_sent.map(format_date_time).unwrap_or_default();
    let head = format!("{author} · {date}");
    let mut style = Style::default().add_modifier(Modifier::DIM);
    if cursor {
        style = style.add_modifier(Modifier::REVERSED);
    }
    let raw_snippet = first_text(message);
    let snippet_budget = width.saturating_sub(width_of(&head) + 2).min(200);
    let line = if raw_snippet.is_empty() || snippet_budget == 0 {
        Line::from(Span::styled(head, style))
    } else {
        let snippet = truncate(&raw_snippet, snippet_budget);
        Line::from(vec![Span::styled(head, style), Span::styled(format!("  {snippet}"), style)])
    };
    if width < u16::MAX as usize {
        cut_line(line, width)
    } else {
        line
    }
}

fn width_of(text: &str) -> usize {
    width(text)
}

/// The first line of an unfolded message: author (`Name <addr>` when both are
/// present and differ) and date.
fn message_head(message: &MessageView, cursor: bool) -> Line<'static> {
    let author = match (&message.from_name, &message.from_addr) {
        (Some(name), Some(addr)) => {
            let name = sanitize_inline(name);
            let addr = sanitize_inline(addr);
            if name.is_empty() || name.eq_ignore_ascii_case(&addr) {
                addr.into_owned()
            } else {
                format!("{name} <{addr}>")
            }
        }
        (Some(name), None) => sanitize_inline(name).into_owned(),
        (None, Some(addr)) => sanitize_inline(addr).into_owned(),
        (None, None) => String::new(),
    };
    let head = format!("{} · {}", author, message.date_sent.map(format_date_time).unwrap_or_default());
    let mut head_style = Style::default().add_modifier(Modifier::BOLD);
    if cursor {
        head_style = head_style.add_modifier(Modifier::REVERSED);
    }
    Line::from(Span::styled(head, head_style))
}

/// Optional dimmed `To:` / `Cc:` line shown when `MessageView::show_recipients`
/// is true.
fn recipients_line(message: &MessageView) -> Option<Line<'static>> {
    let mut parts = Vec::new();
    if !message.to.is_empty() {
        let list: Vec<String> = message.to.iter().map(format_addr).collect();
        parts.push(format!("To: {}", list.join(", ")));
    }
    if !message.cc.is_empty() {
        let list: Vec<String> = message.cc.iter().map(format_addr).collect();
        parts.push(format!("Cc: {}", list.join(", ")));
    }
    if parts.is_empty() {
        None
    } else {
        Some(Line::from(Span::styled(parts.join(" · "), Style::default().add_modifier(Modifier::DIM))))
    }
}

/// The lines of a segment: a hidden one folded to its mention, unless `T`
/// shows the quotes (`show_hidden`).
fn segment_lines(segment: &SegmentView, show_hidden: bool) -> Vec<Line<'static>> {
    if segment.hidden && !show_hidden {
        let lines = segment.text.lines().count().max(1);
        return vec![Line::from(Span::styled(strings::quoted_text(lines), Style::default().add_modifier(Modifier::DIM)))];
    }
    let style = if segment.kind == "text" { Style::default() } else { Style::default().add_modifier(Modifier::DIM) };
    let prefix = if segment.depth > 0 { "│ ".repeat(segment.depth as usize) } else { String::new() };
    segment
        .text
        .lines()
        .map(|l| Line::from(Span::styled(format!("{prefix}{}", sanitize_line(l)), style)))
        .collect()
}

fn first_text(message: &MessageView) -> String {
    let raw = message
        .segments
        .iter()
        .find(|s| s.kind == "text" && !s.hidden)
        .map(|s| s.text.as_str())
        .or(message.body_text.as_deref())
        .unwrap_or("");
    sanitize_inline(raw).trim().to_string()
}

fn human_size(size: i64) -> String {
    crate::text::human_size(size)
}

fn draw_reader(state: &State, frame: &mut Frame, area: Rect) {
    let layout = reader_layout(state, area.width);
    let scroll = state.reader.as_ref().map(|r| r.scroll).unwrap_or(0).min(layout.lines.len().saturating_sub(1));
    let visible: Vec<Line> = layout.lines.into_iter().skip(scroll).take(area.height as usize).collect();
    // Already wrapped to the width: no second wrapping.
    frame.render_widget(Paragraph::new(visible), area);
}

/// The OSC 8 hyperlinks of the links shown in the reader (section 7.3): for
/// each `http://` or `https://` address drawn whole on one row of `area`,
/// the sequences that write it again over itself as a link. Written after
/// the frame wrapped in save/restore cursor (`\x1b7` / `\x1b8`); a terminal
/// that does not know OSC 8 ignores the sequence and shows the same text.
/// Only printable ASCII URL characters are accepted so untrusted content can
/// never inject OSC/ESC control bytes. An address that reaches the right edge
/// may wrap onto the next row and is left plain rather than linked in half.
pub fn hyperlinks(buffer: &ratatui::buffer::Buffer, area: Option<Rect>) -> Vec<u8> {
    let mut out = Vec::new();
    let Some(area) = area else { return out };
    let area = area.intersection(buffer.area);
    if area.width == 0 || area.height == 0 {
        return out;
    }
    let mut body = Vec::new();
    for y in area.y..area.y.saturating_add(area.height) {
        // Keep only single-byte printable ASCII and space; wide characters and
        // control characters become `\0` so they terminate any URL candidate.
        let mut row = String::with_capacity(area.width as usize);
        for x in area.x..area.x.saturating_add(area.width) {
            let sym = buffer[(x, y)].symbol();
            let b = sym.as_bytes();
            if b.len() == 1 && (b[0].is_ascii_graphic() || b[0] == b' ') {
                row.push(b[0] as char);
            } else {
                row.push('\u{0}');
            }
        }
        let mut from = 0;
        while let Some(found) = row[from..].find("http").map(|i| i + from) {
            let rest = &row[found..];
            if !(rest.starts_with("http://") || rest.starts_with("https://")) {
                from = found + 4;
                continue;
            }
            let mut end = found
                + rest
                    .find(|c: char| !c.is_ascii_graphic() || "<>\"'`".contains(c))
                    .unwrap_or(rest.len());
            // Strip trailing sentence punctuation, while preserving balanced
            // `(...)` and `[...]` pairs (e.g. Wikipedia URLs).
            while end > found {
                let last = row.as_bytes()[end - 1] as char;
                if ".,;:!?".contains(last) {
                    end -= 1;
                } else if last == ')' {
                    let slice = &row[found..end];
                    if slice.bytes().filter(|&b| b == b')').count() > slice.bytes().filter(|&b| b == b'(').count() {
                        end -= 1;
                    } else {
                        break;
                    }
                } else if last == ']' {
                    let slice = &row[found..end];
                    if slice.bytes().filter(|&b| b == b']').count() > slice.bytes().filter(|&b| b == b'[').count() {
                        end -= 1;
                    } else {
                        break;
                    }
                } else {
                    break;
                }
            }
            let reaches_edge = end >= row.len();
            if !reaches_edge && end > found + 8 {
                let cell = &buffer[(area.x + found as u16, y)];
                // Skip highlighted/reversed rows (e.g. cursor bar) so we never
                // clobber their background/inverse attributes.
                if !cell.modifier.contains(Modifier::REVERSED) && cell.bg == Color::Reset {
                    let url = &row[found..end];
                    let dim = cell.modifier.contains(Modifier::DIM);
                    let bold = cell.modifier.contains(Modifier::BOLD);
                    body.extend_from_slice(format!("\x1b[{};{}H", y + 1, area.x as usize + found + 1).as_bytes());
                    if dim {
                        body.extend_from_slice(b"\x1b[2m");
                    }
                    if bold {
                        body.extend_from_slice(b"\x1b[1m");
                    }
                    body.extend_from_slice(format!("\x1b]8;;{url}\x1b\\{url}\x1b]8;;\x1b\\").as_bytes());
                    if dim || bold {
                        body.extend_from_slice(b"\x1b[0m");
                    }
                }
            }
            from = end.max(found + 1);
        }
    }
    if !body.is_empty() {
        out.extend_from_slice(b"\x1b7");
        out.extend_from_slice(&body);
        out.extend_from_slice(b"\x1b8");
    }
    out
}

/// Truncates `text` to `max` columns while keeping a trailing `suffix` visible
/// (used for `Overlay::Choice` prompts so `y/n` is never clipped off).
fn truncate_keeping_suffix(text: &str, max: usize, suffix: &str) -> String {
    let clean = sanitize_inline(text);
    if width(&clean) <= max {
        return clean.into_owned();
    }
    if let Some(stem) = clean.strip_suffix(suffix) {
        let suf_w = width(suffix);
        if max > suf_w {
            return format!("{}{}", truncate(stem, max - suf_w), suffix);
        }
    }
    truncate(&clean, max)
}

fn draw_status_bar(state: &State, frame: &mut Frame, area: Rect) {
    let total = area.width as usize;
    if total == 0 || area.height == 0 {
        return;
    }
    let bar_style = Style::default().add_modifier(Modifier::REVERSED);
    // An active confirmation question owns the whole status bar so urgent
    // prompts (spoofing warning, orphan draft restore) are never clipped by
    // the scope or Quarantine hints.
    if let Overlay::Choice { question, .. } = &state.overlay {
        let inner = total.saturating_sub(2);
        let text = truncate_keeping_suffix(question, inner, " y/n");
        let padded = format!(" {} ", pad(&text, inner));
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(padded, fg(Color::Red).add_modifier(Modifier::BOLD)))).style(bar_style),
            area,
        );
        return;
    }

    let mut left = Vec::new();
    if state.accounts.len() > 1 {
        let title = sanitize_inline(&state.view_title()).into_owned();
        left.push(Span::styled(format!("@{title} "), Style::default()));
    }
    let scope_name = match &state.scope {
        Some(crate::state::Scope::Folder { id }) => {
            state.folder(*id).map(|f| sanitize_inline(&f.name).into_owned()).unwrap_or_else(|| "…".into())
        }
        Some(crate::state::Scope::All { role }) => role.as_str().to_string(),
        Some(crate::state::Scope::Virtual { scope }) => {
            if scope.work {
                strings::SCOPE_WORK.into()
            } else if scope.all_mail {
                strings::SCOPE_ALL_MAIL.into()
            } else {
                strings::SCOPE_EVERYTHING.into()
            }
        }
        None => "…".into(),
    };
    left.push(Span::styled(format!("; {scope_name}"), Style::default()));
    // The search in progress (`/`), and the attribute chips (`f`) — the
    // pastilles of the app, next to the folder (ui.md, "Sélecteur d'attributs").
    if let Some(q) = &state.list.query {
        let clean = sanitize_inline(q);
        left.push(Span::styled(format!("  / {clean}"), fg(ACCENT)));
    }
    let chips = crate::filter::chips(&state.list.filter);
    if !chips.is_empty() {
        let joined: Vec<String> = chips.iter().map(|c| sanitize_inline(c).into_owned()).collect();
        left.push(Span::styled(format!("  f {}", joined.join(" · ")), fg(ACCENT)));
    }
    if !state.marks.is_empty() {
        left.push(Span::styled(format!("  {}", strings::marked(state.marks.len())), fg(ACCENT)));
    }

    // Build the right side in priority order:
    // 1) `?` (always preserved at the far right)
    // 2) optional slow `…`
    // 3) status / sync text or Quarantine targets (truncated to fit between
    //    `left` and `?` so neither the current folder nor `?` is ever lost).
    let tail_str = strings::HELP_HINT;
    let slow_w = if state.slow { 2 } else { 0 }; // "… "
    let tail_w = slow_w + width(tail_str);

    let min_left = (total / 4).clamp(10, 18).min(total.saturating_sub(tail_w + 3));
    let middle_budget = total.saturating_sub(1 + min_left + 2 + tail_w + 1);

    let mut right_mid: Vec<Span<'static>> = Vec::new();
    let mut mid_used = 0usize;
    if state.scope_role() == Some(FolderRole::Quarantine) {
        if let Some(menu) = state.keymap.as_ref().and_then(|k| k.menu("move")) {
            let targets: Vec<String> = menu
                .entries
                .iter()
                .filter(|e| e.action.starts_with("move."))
                .map(|e| format!("{} {}", e.key.to_canonical(), keymap::action_label(&e.action)))
                .collect();
            if !targets.is_empty() && middle_budget > 3 {
                let joined = targets.join("  ");
                let shown = truncate(&joined, middle_budget.saturating_sub(2));
                if !shown.is_empty() {
                    mid_used += width(&shown) + 2;
                    right_mid.push(Span::styled(shown, fg(Color::Yellow)));
                    right_mid.push(Span::raw("  "));
                }
            }
        }
    }
    let status_budget = middle_budget.saturating_sub(mid_used + 2);
    if status_budget > 0 {
        if let Some(status) = &state.status {
            let clean = sanitize_inline(status);
            let shown = truncate(&clean, status_budget);
            if !shown.is_empty() {
                right_mid.push(Span::styled(shown, Style::default()));
                right_mid.push(Span::raw("  "));
            }
        } else if let Some(line) = sync_line(state) {
            // The synchronization in progress, when nothing else is said (the
            // app's status bar).
            let clean = sanitize_inline(&line);
            let shown = truncate(&clean, status_budget);
            if !shown.is_empty() {
                right_mid.push(Span::styled(shown, Style::default().add_modifier(Modifier::DIM)));
                right_mid.push(Span::raw("  "));
            }
        }
    }

    let mut right = right_mid;
    if state.slow {
        right.push(Span::styled("…", Style::default().add_modifier(Modifier::DIM)));
        right.push(Span::raw(" "));
    }
    right.push(Span::styled(tail_str, Style::default().add_modifier(Modifier::DIM)));

    let right_line = Line::from(right);
    let right_w = line_width(&right_line);
    // Reserve 1 leading space, at least 1 separating space, and 1 trailing space.
    let left_budget = total.saturating_sub(right_w + 3);
    let left_line = cut_line(Line::from(left), left_budget);
    let left_w = line_width(&left_line);
    let gap = total.saturating_sub(1 + left_w + right_w + 1);

    let mut spans = vec![Span::raw(" ")];
    spans.extend(left_line.spans);
    spans.push(Span::raw(" ".repeat(gap)));
    spans.extend(right_line.spans);
    spans.push(Span::raw(" "));
    frame.render_widget(Paragraph::new(Line::from(spans)).style(bar_style), area);
}

/// What the status bar says of the synchronizations (`State::sync`), as the
/// app's `syncLine`: the headers first (the most recent), else the bodies;
/// with several accounts, the account first.
pub fn sync_line(state: &State) -> Option<String> {
    let latest = |stage: &str| state.sync.iter().filter(|a| a.stage == stage).max_by_key(|a| a.at);
    let a = latest("headers").or_else(|| latest("bodies"))?;
    let text = if a.stage == "headers" {
        match a.folder_id.and_then(|id| state.folder(id)) {
            Some(folder) => strings::importing_folder(&sanitize_inline(&folder.name), a.done, a.total),
            None => strings::importing_mails(a.done, a.total),
        }
    } else {
        strings::downloading_left(a.total.saturating_sub(a.done))
    };
    if state.accounts.len() > 1 {
        if let Some(account) = state.accounts.iter().find(|x| x.id == a.account_id) {
            return Some(format!("{} · {text}", sanitize_inline(&account.key)));
        }
    }
    Some(text)
}

/// A menu: a box in overprint, anchored to the status bar (below it when on
/// top, above it when at the bottom, or at the bottom edge when hidden —
/// section 7.4). A letter chooses the row, and long menus scroll around
/// `selected`.
fn draw_menu(
    state: &State,
    frame: &mut Frame,
    area: Rect,
    bar: Option<Rect>,
    name: &str,
    rows: &[crate::state::MenuRow],
    selected: usize,
) {
    let w = (area.width / 2).max(30).min(area.width.saturating_sub(2));
    let max_h = area.height.saturating_sub(if bar.is_some() { 2 } else { 1 }).max(3);
    let h = ((rows.len().min(u16::MAX as usize - 2) as u16) + 2).min(max_h);
    let x = area.x.saturating_add(area.width.saturating_sub(w + 1));
    let y = match (state.layout.status_bar, bar) {
        (StatusBar::Top, Some(b)) => b.y.saturating_add(1),
        (StatusBar::Bottom, Some(b)) => b.y.saturating_sub(h),
        _ => area.y.saturating_add(area.height.saturating_sub(h)),
    };
    let rect = Rect { x, y, width: w, height: h };
    frame.render_widget(Clear, rect);
    let inner_w = w.saturating_sub(2) as usize;
    let inner_h = h.saturating_sub(2) as usize;
    let first = scroll_window(selected, rows.len(), inner_h);
    let mut lines = Vec::new();
    for (i, row) in rows.iter().enumerate().skip(first).take(inner_h) {
        let style = if i == selected { Style::default().add_modifier(Modifier::REVERSED) } else { Style::default() };
        let modern = if !state.enhancements
            && state
                .keymap
                .as_ref()
                .and_then(|k| k.menu(name))
                .map(|m| m.entries.iter().any(|e| e.key == row.key && e.needs_modern_terminal))
                .unwrap_or(false)
        {
            " *"
        } else {
            ""
        };
        let key_str = format!(" {} ", row.key.to_canonical());
        let label_budget = inner_w.saturating_sub(width(&key_str) + 1);
        let label = format!("{}{}", sanitize_inline(&row.label), modern);
        lines.push(cut_line(
            Line::from(vec![
                Span::styled(key_str, Style::default().add_modifier(Modifier::BOLD)),
                Span::styled(format!(" {}", truncate(&label, label_budget)), style),
            ]),
            inner_w,
        ));
    }
    let clean_name = sanitize_inline(name);
    let block = Paragraph::new(lines).block(Block::default().title(format!(" {clean_name} ")).borders(Borders::ALL));
    frame.render_widget(block, rect);
}

/// A picker: a query line on top, the filtered entries below (section 7.4),
/// with horizontal scrolling on the query and vertical scrolling on entries.
fn draw_picker(
    state: &State,
    frame: &mut Frame,
    area: Rect,
    bar: Option<Rect>,
    p: &crate::state::PickerState,
) {
    let w = (area.width / 2).max(30).min(area.width.saturating_sub(2));
    let max_h = area.height.saturating_sub(2).max(4);
    let h = ((p.entries.len().min(u16::MAX as usize - 3) as u16) + 3).min(max_h);
    let y = match (state.layout.status_bar, bar) {
        (StatusBar::Top, Some(b)) => b.y.saturating_add(1),
        _ => area.y.saturating_add(1),
    };
    let rect = Rect { x: area.x.saturating_add(1), y, width: w, height: h };
    frame.render_widget(Clear, rect);
    let inner_w = w.saturating_sub(2) as usize;
    let query_w = inner_w.saturating_sub(3); // `" > "` takes 3 columns
    let query_clean = sanitize_inline(&p.query);
    let before: String = p.query.chars().take(p.cursor).collect();
    let cursor_col = width(&sanitize_inline(&before));
    let (vis_query, rel_cursor) = scroll_input(&query_clean, cursor_col, query_w);
    let mut lines = vec![Line::from(vec![
        Span::styled(" > ", Style::default().add_modifier(Modifier::BOLD)),
        Span::raw(vis_query),
    ])];
    // The cursor of the query line (shown only in a line, section 5.4).
    if query_w > 0 {
        let cx = rect.x.saturating_add(1 + 3 + rel_cursor.min(u16::MAX as usize) as u16);
        if cx < rect.x.saturating_add(rect.width.saturating_sub(1)) {
            frame.set_cursor_position((cx, rect.y.saturating_add(1)));
        }
    }
    let entry_rows = (h.saturating_sub(3)) as usize;
    let first = scroll_window(p.selected, p.entries.len(), entry_rows);
    for (i, (value, _)) in p.entries.iter().enumerate().skip(first).take(entry_rows) {
        let style = if i == p.selected { Style::default().add_modifier(Modifier::REVERSED) } else { Style::default() };
        let clean = sanitize_inline(value);
        lines.push(Line::from(Span::styled(format!(" {}", truncate(&clean, inner_w.saturating_sub(1))), style)));
    }
    let title = match p.kind {
        crate::state::PickerKind::Accounts => strings::PICKER_ACCOUNTS.to_string(),
        crate::state::PickerKind::Search => strings::PICKER_SEARCH.to_string(),
        crate::state::PickerKind::Attributes => match &p.editing {
            // While a value is typed, the line holds it: say which attribute.
            Some(field) => strings::picker_editing(&sanitize_inline(field)),
            None => strings::PICKER_ATTRIBUTES.to_string(),
        },
        crate::state::PickerKind::Attachments => strings::PICKER_ATTACHMENTS.to_string(),
        crate::state::PickerKind::Senders => strings::PICKER_SENDERS.to_string(),
    };
    let block = Paragraph::new(lines).block(Block::default().title(format!(" {title} ")).borders(Borders::ALL));
    frame.render_widget(block, rect);
}

/// The help (`?`): the keys in effect in the current context chain, with their
/// action's label, plus the macOS Option line (section 6.2).
fn draw_help(state: &State, frame: &mut Frame, area: Rect) {
    let Some(km) = &state.keymap else { return };
    let context = if state.compose.is_some() {
        "compose"
    } else if state.scope_role() == Some(FolderRole::Quarantine) {
        "quarantine"
    } else {
        "mail"
    };
    let chain = keymap::chain(context);
    // The keys this terminal cannot tell apart are marked only where they
    // really are: without the kitty protocol (section 6.3).
    let mark_ambiguous = !state.enhancements;
    // Every action bound in the chain, in the catalogue's order, with all its
    // keys — but not the actions the terminal does not do (section 4).
    let mut entries: Vec<(String, String)> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for ctx in chain {
        for b in km.bindings(ctx) {
            if b.action == "none" || seen.contains(&b.action) || !keymap::in_terminal(&b.action) {
                continue;
            }
            seen.push(b.action.clone());
            let all: Vec<&crate::keymap::Binding> = chain.iter().flat_map(|c| km.bindings(c)).filter(|x| x.action == b.action).collect();
            let keys: Vec<String> = all.iter().map(|x| x.key.to_canonical()).collect();
            let modern = if mark_ambiguous && all.iter().any(|x| x.needs_modern_terminal) { " *" } else { "" };
            entries.push((keys.join(" "), format!("{}{}", keymap::action_label(&b.action), modern)));
        }
    }
    let header_notes = if mark_ambiguous { 4 } else { 3 };
    let room = (area.height as usize).saturating_sub(4 + 2 * header_notes);
    let columns = if entries.len() > room && area.width >= 60 { 2 } else { 1 };
    let per_column = entries.len().div_ceil(columns);
    let box_width = if columns == 2 {
        area.width.saturating_sub(2)
    } else {
        (area.width * 3 / 4).max(40).min(area.width.saturating_sub(2))
    };
    let inner = box_width.saturating_sub(2) as usize;
    // Wrap header notes explicitly so key columns below keep their exact
    // leading padding (no `Wrap { trim: true }` stripping indentation).
    let mut lines: Vec<Line<'static>> = vec![Line::from(Span::styled(
        strings::HELP_TITLE,
        Style::default().add_modifier(Modifier::BOLD),
    ))];
    lines.extend(wrap(Line::from(Span::styled(strings::HELP_OPTION_NOTE, Style::default().add_modifier(Modifier::DIM))), inner));
    if mark_ambiguous {
        lines.extend(wrap(Line::from(Span::styled(strings::HELP_AMBIGUOUS_NOTE, Style::default().add_modifier(Modifier::DIM))), inner));
    }
    lines.push(Line::from(""));
    let col_width = (inner / columns).max(1);
    let key_w = 14.min(col_width / 3);
    let label_w = col_width.saturating_sub(key_w + 2);
    for row in 0..per_column {
        let mut spans = Vec::new();
        for col in 0..columns {
            if let Some((keys, label)) = entries.get(col * per_column + row) {
                spans.push(Span::styled(format!(" {}", pad(keys, key_w)), Style::default().add_modifier(Modifier::BOLD)));
                spans.push(Span::raw(format!(" {}", pad(label, label_w))));
            }
        }
        lines.push(cut_line(Line::from(spans), inner));
    }
    let w = box_width;
    let h = ((lines.len().min(u16::MAX as usize - 2) as u16) + 2).min(area.height.saturating_sub(2)).max(3);
    let rect = Rect { x: area.x.saturating_add((area.width.saturating_sub(w)) / 2), y: area.y.saturating_add(1), width: w, height: h };
    frame.render_widget(Clear, rect);
    let block = Paragraph::new(lines).block(Block::default().title(" ? ").borders(Borders::ALL));
    frame.render_widget(block, rect);
}

/// The Unix time now, in seconds. The one impure input of the drawing; the
/// tests set it with [`set_now`] so that the snapshots are deterministic.
pub fn now() -> i64 {
    let override_now = NOW_OVERRIDE.load(std::sync::atomic::Ordering::Relaxed);
    if override_now != 0 {
        return override_now;
    }
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// `0` means "the real clock".
static NOW_OVERRIDE: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);

/// Fixes the clock of the drawing, for the tests.
pub fn set_now(ts: i64) {
    NOW_OVERRIDE.store(ts, std::sync::atomic::Ordering::Relaxed);
}

/// Renders the state into a string, for the tests (`insta` snapshots) and the
/// scripted scenarios (`snapshot`), through ratatui's `TestBackend`.
pub fn render_to_string(state: &State, width: u16, height: u16) -> String {
    let backend = ratatui::backend::TestBackend::new(width, height);
    let mut terminal = ratatui::Terminal::new(backend).unwrap();
    terminal.draw(|frame| view(state, frame)).unwrap();
    buffer_to_string(terminal.backend().buffer())
}

/// Converts a ratatui buffer to plain text, skipping wide-character
/// continuation cells so CJK and emoji align in snapshots the same way they
/// align in a terminal.
pub fn buffer_to_string(buffer: &ratatui::buffer::Buffer) -> String {
    let area = buffer.area;
    let mut out = String::new();
    for y in area.y..area.y.saturating_add(area.height) {
        let mut line = String::new();
        let mut x = area.x;
        let x_end = area.x.saturating_add(area.width);
        while x < x_end {
            let cell = &buffer[(x, y)];
            if cell.skip {
                x += 1;
                continue;
            }
            let sym = cell.symbol();
            let w = width(sym).max(1) as u16;
            line.push_str(sym);
            x = x.saturating_add(w);
        }
        out.push_str(line.trim_end());
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake;
    use crate::keymap::Keymap;
    use crate::state::{Columns, Connection, Input, ListRows, Scope, StatusBar, update};
    use nm_api::FolderRole;

    /// A state with a two-mail conversation and a keymap, for the snapshots.
    fn reading_state() -> State {
        set_now(1_795_700_000); // 2026-11-26, later the same day
        crate::text::set_utc_offset(Some(0));
        let mut st = State::new((80, 24));
        st.screen = Screen::App;
        st.connection = Connection::Connected;
        st.accounts = vec![fake::account(1, "perso")];
        st.folders = vec![
            fake::folder(10, 1, Some(FolderRole::Inbox), "Inbox"),
            fake::folder(11, 1, Some(FolderRole::Archive), "Archive"),
        ];
        st.scope = Some(Scope::Folder { id: 10 });
        st.keymap = Some(Keymap::from_view(&fake::keymap_view()));
        st.list.items = vec![
            fake::thread(100, "À propos du devis pour la rénovation", 1, 10),
            fake::thread(101, "la réunion de jeudi", 0, 10),
            fake::thread(102, "Question sur le projet de site web", 2, 10),
        ];
        st.list.selected = 0;
        let mut view = fake::thread_view(100, "À propos du devis pour la rénovation");
        view.messages = vec![
            fake::message(1, "Alice", Some("Bonjour,\nVoici le devis demandé."), vec![
                fake::segment("text", "Bonjour,\nVoici le devis demandé.", 0, false),
            ], false),
            fake::message(2, "Moi", Some("Merci !"), vec![
                fake::segment("text", "Merci !", 0, false),
                fake::segment("quote", "Bonjour,\nVoici le devis demandé.", 1, true),
            ], true),
        ];
        st.reader = Some(crate::state::ReaderState {
            thread_id: 100,
            thread: Some(view),
            request: None,
            full: false,
            scroll: 0,
            cursor: 1,
            unfolded: Default::default(),
            all_unfolded: false,
        });
        st
    }

    #[test]
    fn the_two_columns_screen() {
        insta::assert_snapshot!(render_to_string(&reading_state(), 80, 24));
    }

    #[test]
    fn the_three_columns_screen_with_the_folder_column() {
        let mut st = reading_state();
        st.layout.columns = Columns::Three;
        let out = render_to_string(&st, 100, 24);
        assert!(out.contains("perso"), "the folder column is titled by the view: {out}");
        assert!(out.contains("Inbox") && out.contains("Archive"));
        insta::assert_snapshot!(out);
    }

    #[test]
    fn the_three_line_rows() {
        let mut st = reading_state();
        st.layout.list_rows = ListRows::Three;
        let out = render_to_string(&st, 100, 24);
        assert!(out.contains("Bonjour,"), "the snippet shows on the third line: {out}");
        insta::assert_snapshot!(out);
    }

    #[test]
    fn the_goto_menu_over_the_status_bar() {
        let mut st = reading_state();
        update(&mut st, Input::Key(crate::keys::Key::char(';')));
        let out = render_to_string(&st, 80, 24);
        assert!(out.contains("goto") && out.contains("Inbox") && out.contains("Everything"), "{out}");
        insta::assert_snapshot!(out);
    }

    #[test]
    fn the_help_lists_the_keys_of_the_context() {
        let mut st = reading_state();
        update(&mut st, Input::Key(crate::keys::Key::char('?')));
        let out = render_to_string(&st, 100, 44);
        assert!(out.contains("Next mail") && out.contains("j"), "{out}");
        assert!(out.contains("alt-r"), "the translated cmd-r shows as alt-r: {out}");
        assert!(out.contains("Option as Meta"), "the macOS Option line is always in the help: {out}");
        insta::assert_snapshot!(out);
    }

    #[test]
    fn the_status_bar_on_top() {
        let mut st = reading_state();
        st.layout.status_bar = StatusBar::Top;
        let out = render_to_string(&st, 80, 24);
        assert!(out.lines().next().unwrap().contains("Inbox"), "{out}");
        insta::assert_snapshot!(out);
    }

    #[test]
    fn the_accounts_picker() {
        let mut st = reading_state();
        st.accounts.push(fake::account(2, "pro"));
        st.scope = Some(Scope::All { role: FolderRole::Inbox });
        update(&mut st, Input::Key(crate::keys::Key::char('@')));
        let out = render_to_string(&st, 80, 24);
        assert!(out.contains("accounts") && out.contains("all") && out.contains("perso") && out.contains("pro"), "{out}");
        insta::assert_snapshot!(out);
    }

    #[test]
    fn the_one_column_screen_with_the_mail_full_screen() {
        let mut st = reading_state();
        st.layout.columns = Columns::One;
        st.reader.as_mut().unwrap().full = true;
        insta::assert_snapshot!(render_to_string(&st, 80, 24));
    }

    #[test]
    fn the_one_column_list_uses_full_width() {
        let mut st = reading_state();
        st.layout.columns = Columns::One;
        st.reader.as_mut().unwrap().full = false;
        let out = render_to_string(&st, 80, 24);
        // Full subject fits on a wide one-column list without truncation.
        assert!(out.contains("À propos du devis pour la rénovation"), "{out}");
        insta::assert_snapshot!(out);
    }

    #[test]
    fn a_too_small_terminal_says_so_and_loses_nothing() {
        let st = reading_state();
        let out = render_to_string(&st, 40, 10);
        assert!(out.contains(strings::TOO_SMALL), "{out}");
    }

    #[test]
    fn the_connecting_screen_shows_the_message_and_quit() {
        let mut st = State::new((80, 24));
        st.connect_message = strings::CONNECTING.to_string();
        let out = render_to_string(&st, 80, 24);
        assert!(out.contains("NiceMailer") && out.contains(strings::CONNECTING) && out.contains(strings::QUIT_HINT), "{out}");
        insta::assert_snapshot!(out);
    }

    #[test]
    fn fatal_connect_hides_retrying_hint() {
        let mut st = State::new((80, 24));
        st.connect_message = "Incompatible core".into();
        st.connect_retriable = false;
        st.connection = Connection::Lost;
        let out = render_to_string(&st, 80, 24);
        assert!(out.contains("Incompatible core"));
        assert!(!out.contains(strings::RETRYING), "fatal error must not claim retrying: {out}");
    }

    #[test]
    fn a_lost_core_shows_the_banner_and_keeps_the_screen() {
        let mut st = reading_state();
        update(&mut st, Input::Lost);
        let out = render_to_string(&st, 80, 24);
        assert!(out.contains(strings::CORE_UNREACHABLE), "{out}");
        assert!(out.contains("À propos du devis"), "{out}");
        insta::assert_snapshot!(out);
    }

    #[test]
    fn wide_terminal_and_cjk_do_not_shift_the_columns() {
        let mut st = reading_state();
        st.list.items[1].subject = "見積もりについての質問".into();
        st.list.items[1].correspondent = Some("日本語の差出人".into());
        let out = render_to_string(&st, 120, 30);
        // Wide CJK glyphs must not pick up spurious spaces from continuation cells.
        assert!(out.contains("日本語"), "{out}");
        insta::assert_snapshot!(out);
    }

    #[test]
    fn without_the_kitty_protocol_the_help_marks_the_keys_that_do_not_arrive() {
        let mut st = reading_state();
        let mut view = fake::keymap_view();
        view.contexts.get_mut("mail").unwrap().push(nm_api::KeyBinding { key: "shift-space".into(), action: "reader.page_up".into() });
        st.keymap = Some(Keymap::from_view(&view));
        update(&mut st, Input::Key(crate::keys::Key::char('?')));
        let with = render_to_string(&st, 120, 50);
        assert!(!with.contains("shift-space    Page up *"), "a modern terminal tells them apart: {with}");
        st.enhancements = false;
        let without = render_to_string(&st, 120, 50);
        assert!(without.contains("Page up *"), "{without}");
        assert!(without.contains("not told apart by this terminal"), "{without}");
        // An action the terminal does not do is not in the help (section 4).
        assert!(!without.contains("picker tag") && !without.contains(" t "), "{without}");
    }

    #[test]
    fn the_reader_names_the_account_in_the_view_of_all() {
        let mut st = reading_state();
        st.accounts.push(fake::account(2, "pro"));
        st.scope = Some(Scope::All { role: FolderRole::Inbox });
        let lines = reader_lines(&st);
        let header: String = lines[1].spans.iter().map(|s| s.content.to_string()).collect();
        assert_eq!(header, "Inbox · perso");
    }

    #[test]
    fn links_become_osc8_hyperlinks_when_whole_on_a_row() {
        let mut buffer = ratatui::buffer::Buffer::empty(Rect { x: 0, y: 0, width: 60, height: 3 });
        buffer.set_string(0, 0, "see https://example.com/a. ok", Style::default());
        buffer.set_string(0, 1, "wiki https://example.org/Rust_(lang) ok", Style::default());
        buffer.set_string(0, 2, "cut https://example.com/a-very-long-path-that-reaches-the-edge", Style::default());
        let out = String::from_utf8(hyperlinks(&buffer, Some(Rect { x: 0, y: 0, width: 60, height: 3 }))).unwrap();
        assert!(out.starts_with("\x1b7") && out.ends_with("\x1b8"), "cursor must be saved and restored: {out:?}");
        // The first, without the final dot, at row 1 column 5.
        assert!(out.contains("\x1b[1;5H\x1b]8;;https://example.com/a\x1b\\https://example.com/a\x1b]8;;\x1b\\"), "{out:?}");
        // Balanced parentheses stay inside the URL.
        assert!(out.contains("\x1b]8;;https://example.org/Rust_(lang)\x1b\\"), "{out:?}");
        // The third reaches the edge: it may go on, left plain.
        assert!(!out.contains("a-very-long-path"), "{out:?}");
        assert!(hyperlinks(&buffer, None).is_empty());
    }

    #[test]
    fn reader_area_is_none_while_overlay_is_open() {
        let mut st = reading_state();
        let area = Rect { x: 0, y: 0, width: 80, height: 24 };
        assert!(reader_area(&st, area).is_some());
        update(&mut st, Input::Key(crate::keys::Key::char(';')));
        assert!(reader_area(&st, area).is_none());
    }

    #[test]
    fn untrusted_escape_sequences_are_stripped_from_rendered_mail() {
        let mut st = reading_state();
        st.list.items[0].subject = "Hello \x1b[31mRED\x1b[0m\u{202E}exe".into();
        st.reader.as_mut().unwrap().thread.as_mut().unwrap().subject = "Subj \x1b]52;c;YQ==\x07ok".into();
        let out = render_to_string(&st, 100, 24);
        assert!(!out.contains('\x1b') && !out.contains('\x07') && !out.contains('\u{202E}'), "{out:?}");
    }

    #[test]
    fn wrapping_keeps_the_styles_and_every_character() {
        let line = Line::from(vec![
            Span::styled("bold words here ", Style::default().add_modifier(Modifier::BOLD)),
            Span::raw("plain text that goes on"),
        ]);
        let rows = wrap(line, 12);
        let text: Vec<String> = rows.iter().map(|l| l.spans.iter().map(|s| s.content.to_string()).collect()).collect();
        assert_eq!(text.join(" "), "bold words here plain text that goes on");
        assert!(rows.iter().all(|l| l.spans.iter().map(|s| width(&s.content)).sum::<usize>() <= 12));
        assert!(rows[0].spans[0].style.add_modifier.contains(Modifier::BOLD));
        let last = rows.last().unwrap();
        assert!(!last.spans[0].style.add_modifier.contains(Modifier::BOLD));
    }

    #[test]
    fn the_reply_screen_shows_the_after_field_and_the_keys_in_effect() {
        let mut st = reading_state();
        let mut c = crate::compose::ComposeState::from_draft(fake::draft_view(7), nm_api::DraftKind::ReplyAll, Some(1), String::new(), Vec::new());
        c.focus(crate::compose::ComposeField::After);
        st.compose = Some(c);
        let out = render_to_string(&st, 120, 30);
        assert!(out.contains("After") && out.contains("archive") && out.contains("alt-shift-enter"), "{out}");
        assert!(out.contains("alt-enter send") && out.contains("tab next field") && out.contains("alt-esc discard"), "{out}");
    }

    #[test]
    fn minimum_size_60x15_and_compose_keep_command_bar_visible() {
        let mut st = reading_state();
        let mut c = crate::compose::ComposeState::from_draft(fake::draft_view(7), nm_api::DraftKind::ReplyAll, Some(1), String::new(), Vec::new());
        c.show_bcc = true;
        c.body = "line 1\nline 2\nline 3\nline 4\nline 5\nline 6\nline 7\nline 8\n".into();
        c.suggestions = vec![AddressView { name: Some("Bob".into()), addr: "bob@example.org".into() }];
        c.sugg_field = Some(crate::compose::ComposeField::To);
        c.focus(crate::compose::ComposeField::To);
        st.compose = Some(c);
        let out = render_to_string(&st, 60, 15);
        assert!(out.contains("alt-enter send"), "command bar must stay visible at 60x15:\n{out}");
        insta::assert_snapshot!(out);
    }

    #[test]
    fn quarantine_rows_align_icons_and_show_targets_in_status_bar() {
        let mut st = reading_state();
        st.folders.push(fake::folder(12, 1, Some(FolderRole::Quarantine), "Quarantine"));
        st.scope = Some(Scope::Folder { id: 12 });
        st.list.items[0].folder_id = 12;
        st.list.items[0].correspondent_kind = Some(nm_api::SenderKind::Person);
        st.list.items[0].has_attachments = true;
        st.list.items[0].is_flagged = true;
        st.list.items[1].folder_id = 12;
        st.list.items[1].correspondent_kind = Some(nm_api::SenderKind::Robot);
        st.list.items[1].last_is_mine = true;
        st.marks.insert(102);
        let out = render_to_string(&st, 140, 24);
        assert!(out.contains("👤") && out.contains("⚙") && out.contains("📎") && out.contains("⚑") && out.contains("▌"), "{out}");
        let bar = out.lines().last().unwrap();
        assert!(bar.contains("; Quarantine") && bar.contains("?"), "status bar must keep scope and help: {bar}");
        insta::assert_snapshot!(out);
    }

    #[test]
    fn choice_prompt_takes_full_status_bar_with_yn_visible() {
        let mut st = reading_state();
        st.overlay = Overlay::Choice {
            question: strings::suspect_prompt("very-long-sender-address@sub.example.org", "fail"),
            action: Box::new(crate::state::ChoiceAction::Move {
                threads: vec![(100, Some(10))],
                target: FolderRole::Archive,
            }),
        };
        let out = render_to_string(&st, 60, 15);
        let last = out.lines().last().unwrap();
        assert!(last.contains("y/n"), "y/n must never be clipped: {last}");
        insta::assert_snapshot!(out);
    }

    #[test]
    fn status_bar_hidden_gives_main_full_height() {
        let mut st = reading_state();
        st.layout.status_bar = StatusBar::Hidden;
        let out = render_to_string(&st, 80, 20);
        assert!(!out.contains("; Inbox"), "{out}");
        insta::assert_snapshot!(out);
    }
}
