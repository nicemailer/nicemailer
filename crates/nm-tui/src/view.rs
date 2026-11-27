//! The drawing (`specifications/tui.md`, section 5.3): `view(&State, &mut
//! Frame)` reads the state and writes the terminal, with no state of its own.
//! Colors are the terminal's ANSI 16, plus bold, dim and reversed (section
//! 3): nothing relies on color alone — the unread dot is `●`, the flag `⚑`,
//! so a monochrome terminal stays usable.

use nm_api::{FolderRole, MessageView, SegmentView, ThreadSummary};
use ratatui::layout::{Alignment, Constraint, Direction, Layout as RLayout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Paragraph, Wrap};
use ratatui::Frame;

use crate::keymap;
use crate::state::{Columns, Connection, Layout, ListRows, Overlay, Screen, State, StatusBar};
use crate::strings;
use crate::text::{format_date, format_date_time, pad, truncate, width};

/// The accent color of marks (section 7.2): blue in ANSI 16.
pub const ACCENT: Color = Color::Blue;

pub fn view(state: &State, frame: &mut Frame) {
    let area = frame.area();
    if area.width < strings::MIN_WIDTH || area.height < strings::MIN_HEIGHT {
        // Nothing is lost: the state resumes when the terminal grows again
        // (section 5.4).
        let rows = RLayout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(0), Constraint::Length(1), Constraint::Min(0)])
            .split(area);
        frame.render_widget(Paragraph::new(Line::from(strings::TOO_SMALL)).alignment(Alignment::Center), rows[1]);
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
        Line::from(state.connect_message.clone()),
        Line::from(Span::styled(strings::RETRYING, Style::default().add_modifier(Modifier::DIM))),
        Line::from(""),
        Line::from(Span::styled(strings::QUIT_HINT, Style::default().add_modifier(Modifier::DIM))),
    ];
    if state.connection == Connection::Lost {
        lines.insert(2, Line::from(Span::styled(strings::CORE_UNREACHABLE, Style::default().fg(Color::Red))));
    }
    let height = lines.len() as u16;
    let block = Paragraph::new(lines).alignment(Alignment::Center);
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

/// The columns of the main area (section 7.1): the folder column (`v3`),
/// the list, the filet, the right pane (reader or reply). In `v1`, the list
/// alone, or the right pane alone when a mail is open in the whole window.
struct MainColumns {
    folders: Option<Rect>,
    list: Option<Rect>,
    filet: Option<Rect>,
    right: Option<Rect>,
}

fn main_columns(state: &State, area: Rect) -> MainColumns {
    let (folders, rest) = if state.layout.columns == Columns::Three {
        let cols = RLayout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Length(18), Constraint::Min(10)])
            .split(area);
        (Some(cols[0]), cols[1])
    } else {
        (None, area)
    };
    let list_width = list_width(state.layout, rest.width);
    match state.layout.columns {
        Columns::One => {
            if state.reader.as_ref().map(|r| r.full).unwrap_or(false) || state.compose.is_some() {
                MainColumns { folders, list: None, filet: None, right: Some(rest) }
            } else {
                let cols = RLayout::default()
                    .direction(Direction::Horizontal)
                    .constraints([Constraint::Length(list_width), Constraint::Min(0)])
                    .split(rest);
                MainColumns { folders, list: Some(cols[0]), filet: None, right: None }
            }
        }
        Columns::Two | Columns::Three => {
            let cols = RLayout::default()
                .direction(Direction::Horizontal)
                .constraints([Constraint::Length(list_width), Constraint::Length(1), Constraint::Min(1)])
                .split(rest);
            MainColumns { folders, list: Some(cols[0]), filet: Some(cols[1]), right: Some(cols[2]) }
        }
    }
}

/// Where the reader is drawn in `area` (the whole screen), if it is.
pub fn reader_area(state: &State, area: Rect) -> Option<Rect> {
    if state.screen != Screen::App || state.compose.is_some() || area.width < strings::MIN_WIDTH || area.height < strings::MIN_HEIGHT {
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
        frame.render_widget(Paragraph::new(Line::from(Span::styled(banner.clone(), Style::default().fg(Color::Red)))), rect);
    }
    draw_main(state, frame, rows.main);
    // The overlays (section 7.4): menu, picker, help.
    match &state.overlay {
        Overlay::Menu { name, rows, selected } => draw_menu(state, frame, area, name, rows, *selected),
        Overlay::Picker(p) => draw_picker(state, frame, area, p),
        Overlay::Help => draw_help(state, frame, area),
        // A question is drawn in the status bar itself.
        Overlay::Choice { .. } | Overlay::None => {}
    }
}

fn draw_main(state: &State, frame: &mut Frame, area: Rect) {
    let cols = main_columns(state, area);
    if let Some(col) = cols.folders {
        draw_folder_column(state, frame, col);
    }
    if let Some(list) = cols.list {
        draw_list(state, frame, list);
    }
    if let Some(filet) = cols.filet {
        // The vertical filet between the list and the reader.
        for y in filet.y..filet.y + filet.height {
            frame.render_widget(Paragraph::new("│"), Rect { x: filet.x, y, width: 1, height: 1 });
        }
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

/// The reply screen (section 8.5): the headers, the body, and the line of
/// commands with the keys in effect (after translation and `keymap.toml`).
fn draw_compose(state: &State, frame: &mut Frame, area: Rect) {
    use crate::compose::ComposeField as F;
    let Some(c) = &state.compose else { return };
    let w = area.width as usize;
    let mut lines: Vec<Line> = Vec::new();
    let field_style = |f: F| {
        if c.field == f {
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD)
        } else {
            Style::default().add_modifier(Modifier::DIM)
        }
    };
    let dim = Style::default().add_modifier(Modifier::DIM);
    let key_hint = |action: &str| key_for(state, "compose", action).map(|k| format!("   {k}")).unwrap_or_default();
    let committed = |addrs: &[nm_api::AddressView]| -> String { addrs.iter().map(format_addr).collect::<Vec<_>>().join(", ") };
    // Where the cursor goes: (row, column) in the box.
    let mut cursor: Option<(usize, usize)> = None;
    // The From line: the address and the account it is sent from.
    let account = c.senders.iter().find(|s| s.addr == c.from.addr).map(|s| s.account.clone()).unwrap_or_default();
    let from_label = if account.is_empty() { format_addr(&c.from) } else { format!("{} · {account}", format_addr(&c.from)) };
    lines.push(Line::from(vec![
        Span::styled(pad("From", 8), field_style(F::From)),
        Span::raw(format!(" {}", truncate(&from_label, w.saturating_sub(9)))),
        Span::styled(key_hint("compose.from"), dim),
    ]));
    let mut address_line = |lines: &mut Vec<Line>, label: &str, f: F| {
        let (addrs, text) = c.line(f);
        let done = committed(addrs);
        let sep = if done.is_empty() || text.is_empty() && c.field != f { "" } else { ", " };
        let shown = format!("{done}{sep}");
        if c.field == f {
            let before: String = text.chars().take(c.cursor).collect();
            cursor = Some((lines.len(), 9 + width(&shown) + width(&before)));
        }
        lines.push(Line::from(vec![Span::styled(pad(label, 8), field_style(f)), Span::raw(format!(" {shown}{text}"))]));
    };
    address_line(&mut lines, "To", F::To);
    address_line(&mut lines, "Cc", F::Cc);
    if c.show_bcc {
        address_line(&mut lines, "Bcc", F::Bcc);
    }
    if c.field == F::Subject {
        let before: String = c.subject.chars().take(c.cursor).collect();
        cursor = Some((lines.len(), 9 + width(&before)));
    }
    lines.push(Line::from(vec![Span::styled(pad("Subject", 8), field_style(F::Subject)), Span::raw(format!(" {}", c.subject))]));
    let after = c.after_send.map(|a| a.as_str()).or(c.draft.after_send_target.map(|r| r.as_str())).unwrap_or("…");
    lines.push(Line::from(vec![
        Span::styled(pad("After", 8), field_style(F::After)),
        Span::raw(format!(" {after}")),
        Span::styled(key_hint("compose.file_and_send"), dim),
    ]));
    // The suggestions under the active address line.
    if c.sugg_field == Some(c.field) && !c.suggestions.is_empty() {
        for (i, s) in c.suggestions.iter().enumerate() {
            let style = if i == c.sugg_selected { Style::default().add_modifier(Modifier::REVERSED) } else { Style::default() };
            lines.push(Line::from(Span::styled(format!("    {}", format_addr(s)), style)));
        }
    }
    lines.push(Line::from(Span::styled("─".repeat(w), dim)));
    // The body, dimmed: it is edited in the editor.
    let body_style = if c.field == F::Body { Style::default() } else { dim };
    if c.body.is_empty() {
        lines.push(Line::from(Span::styled("(body: e to edit in $EDITOR)", dim)));
    } else {
        for l in c.body.lines().take(area.height.saturating_sub(12) as usize) {
            lines.push(Line::from(Span::styled(truncate(l, w), body_style)));
        }
    }
    lines.push(Line::from(Span::styled("─".repeat(w), dim)));
    // The commands, with the keys in effect.
    let mut commands = Vec::new();
    for (action, label) in [("compose.send", "send"), ("compose.next_field", "next field"), ("compose.abandon", "discard")] {
        if let Some(k) = key_for(state, "compose", action) {
            commands.push(format!("{k} {label}"));
        }
        if action == "compose.send" {
            commands.push("e edit body".to_string());
        }
    }
    commands.push("esc keep".to_string());
    lines.push(Line::from(Span::styled(truncate(&commands.join(" · "), w), Style::default().add_modifier(Modifier::BOLD))));
    // Each line on one row (cut, not wrapped), so the cursor lands where
    // the text is.
    let lines: Vec<Line> = lines.into_iter().map(|l| cut_line(l, w)).collect();
    frame.render_widget(Paragraph::new(lines), area);
    if let Some((row, col)) = cursor {
        if col < w && row < area.height as usize && state.overlay == Overlay::None {
            frame.set_cursor_position((area.x + col as u16, area.y + row as u16));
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

/// `Name <addr>` for an address chip, `addr` alone when it has no name.
fn format_addr(a: &nm_api::AddressView) -> String {
    match &a.name {
        Some(n) => format!("{n} <{}>", a.addr),
        None => a.addr.clone(),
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

/// The folder column of `v3`: the folders of the current view, with their
/// unread counts; the current one is highlighted.
fn draw_folder_column(state: &State, frame: &mut Frame, area: Rect) {
    let mut lines = vec![Line::from(Span::styled(state.view_title(), Style::default().add_modifier(Modifier::BOLD)))];
    for folder in state.menu_folders() {
        let current = match &state.scope {
            Some(crate::state::Scope::Folder { id }) => *id == folder.id,
            _ => false,
        };
        let unread = if folder.unread_count > 0 { format!(" ({})", folder.unread_count) } else { String::new() };
        let style = if current { Style::default().add_modifier(Modifier::REVERSED) } else { Style::default() };
        lines.push(Line::from(Span::styled(format!(" {}{}", folder.name, unread), style)));
    }
    frame.render_widget(Paragraph::new(lines), area);
}

/// One row of the list, one line (section 7.2): fixed columns for the icons,
/// so the rows line up like the app's `RowLayout`.
fn row_line(state: &State, row: &ThreadSummary, selected: bool, w: usize) -> Line<'static> {
    let mut style = Style::default();
    if selected {
        style = style.add_modifier(Modifier::REVERSED);
    }
    let unread = row.unread_count > 0;
    let dot = if unread { Span::styled("●", Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD)) } else { Span::raw(" ") };
    // The mark, in the margin (section 7.2).
    let mark = if state.marks.contains(&row.id) { Span::styled("▌", Style::default().fg(ACCENT)) } else { Span::raw(" ") };
    // In Quarantine: silhouette or gear, by `correspondent_kind` (ui.md).
    let kind_icon = match row.correspondent_kind {
        Some(nm_api::SenderKind::Robot) => "⚙",
        Some(nm_api::SenderKind::Person) => "👤",
        None => " ",
    };
    let date = format_date(row.date_last_received, now());
    let who = if row.last_is_mine {
        format!("→ {}", row.correspondent.clone().unwrap_or_default())
    } else {
        row.correspondent.clone().unwrap_or_default()
    };
    let clip = if row.has_attachments { "📎" } else { " " };
    let tags = if row.tags.is_empty() { String::new() } else { format!(" [{}]", row.tags.join(", ")) };
    let subject = format!("{}{}", row.subject, tags);
    // The trailing columns (clip, count, flag) are dropped on a narrow list,
    // where they would eat the subject.
    let show_clip = w >= 30;
    let show_count = w >= 38;
    let show_flag = w >= 42;
    let mut fixed = 1 + 1 + 2 + 8 + 1; // mark, dot, space+icon, date, space
    if show_clip { fixed += 2; }
    if show_count { fixed += 4; }
    if show_flag { fixed += 2; }
    let remaining = w.saturating_sub(fixed);
    let who_w = (remaining / 3).max(4);
    let subj_w = remaining.saturating_sub(who_w + 1);
    let mut spans = vec![
        mark,
        dot,
        Span::raw(" "),
        Span::raw(kind_icon),
        Span::styled(pad(&date, 8), Style::default().add_modifier(Modifier::DIM)),
        Span::raw(" "),
        Span::styled(pad(&truncate(&who, who_w), who_w), style),
        Span::raw(" "),
    ];
    if show_clip {
        spans.push(Span::raw(clip));
        spans.push(Span::raw(" "));
    }
    spans.push(Span::styled(truncate(&subject, subj_w), style));
    if show_count {
        spans.push(Span::raw(" "));
        spans.push(Span::styled(format!("{:>3}", row.message_count), Style::default().add_modifier(Modifier::DIM)));
    }
    if show_flag {
        spans.push(Span::raw(" "));
        spans.push(if row.is_flagged { Span::styled("⚑", Style::default().fg(Color::LightRed)) } else { Span::raw(" ") });
    }
    Line::from(spans)
}

/// One row of the list, three lines (section 7.1): person and date; subject,
/// folder, count; the beginning of the latest message, dimmed.
fn row_lines3(state: &State, row: &ThreadSummary, selected: bool, w: usize) -> Vec<Line<'static>> {
    let style = if selected { Style::default().add_modifier(Modifier::REVERSED) } else { Style::default() };
    let unread = row.unread_count > 0;
    let dot = if unread { Span::styled("●", Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD)) } else { Span::raw(" ") };
    let who = if row.last_is_mine {
        format!("→ {}", row.correspondent.clone().unwrap_or_default())
    } else {
        row.correspondent.clone().unwrap_or_default()
    };
    let date = format_date(row.date_last_received, now());
    let clip = if row.has_attachments { "📎" } else { "" };
    let flag = if row.is_flagged { "⚑" } else { "" };
    let tags = if row.tags.is_empty() { String::new() } else { format!(" [{}]", row.tags.join(", ")) };
    let folder = state.folder(row.folder_id).map(|f| f.name.clone()).unwrap_or_default();
    let mark = if state.marks.contains(&row.id) { Span::styled("▌", Style::default().fg(ACCENT)) } else { Span::raw(" ") };
    let line1 = Line::from(vec![
        mark,
        dot,
        Span::raw(" "),
        Span::styled(truncate(&who, w.saturating_sub(12)), style),
        Span::raw(" "),
        Span::raw(clip),
        Span::raw(flag),
        Span::raw(" "),
        Span::styled(format!("{:>8}", date), Style::default().add_modifier(Modifier::DIM)),
    ]);
    let line2 = Line::from(vec![
        Span::raw(" "),
        Span::styled(truncate(&format!("{}{}", row.subject, tags), w.saturating_sub(12)), style),
        Span::raw(" "),
        Span::styled(truncate(&folder, 8), Style::default().add_modifier(Modifier::DIM)),
        Span::raw(" "),
        Span::styled(format!("{:>3}", row.message_count), Style::default().add_modifier(Modifier::DIM)),
    ]);
    let snippet = row.snippet.clone().unwrap_or_default().replace('\n', " ");
    let line3 = Line::from(vec![
        Span::raw(" "),
        Span::styled(truncate(&snippet, w.saturating_sub(1)), Style::default().add_modifier(Modifier::DIM)),
    ]);
    vec![line1, line2, line3]
}

fn draw_list(state: &State, frame: &mut Frame, area: Rect) {
    let row_height = match state.layout.list_rows {
        ListRows::One => 1,
        ListRows::Three => 3,
    };
    let height = (area.height as usize) / row_height;
    let mut lines: Vec<Line> = Vec::new();
    if state.list.items.is_empty() {
        let loading = if state.pending.values().any(|p| matches!(p, crate::state::Pending::List { .. })) { "Loading…" } else { "No mail" };
        lines.push(Line::from(Span::styled(loading, Style::default().add_modifier(Modifier::DIM))));
    }
    // Keep the selection visible.
    let first = if state.list.selected >= height { state.list.selected + 1 - height } else { 0 };
    for (i, row) in state.list.items.iter().enumerate().skip(first).take(height) {
        match state.layout.list_rows {
            ListRows::One => lines.push(row_line(state, row, i == state.list.selected, area.width as usize)),
            ListRows::Three => lines.extend(row_lines3(state, row, i == state.list.selected, area.width as usize)),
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
        push(&mut out, Line::from(Span::styled("Loading…", Style::default().add_modifier(Modifier::DIM))));
        return out;
    };
    // The header: subject, folder (and account in the view of all
    // accounts), tags (read-only, section 4).
    push(&mut out, Line::from(Span::styled(thread.subject.clone(), Style::default().add_modifier(Modifier::BOLD))));
    let folder = state.folder(thread.messages.first().map(|m| m.folder_id).unwrap_or(0));
    let mut where_ = folder.map(|f| f.name.clone()).unwrap_or_default();
    if matches!(state.scope, Some(crate::state::Scope::All { .. }) | Some(crate::state::Scope::Virtual { .. })) && state.accounts.len() > 1 {
        if let Some(f) = folder {
            where_ = format!("{} · {}", where_, f.account_name);
        }
    }
    let mut header = vec![Span::styled(where_, Style::default().add_modifier(Modifier::DIM))];
    if !thread.tags.is_empty() {
        header.push(Span::styled(format!("  [{}]", thread.tags.join(", ")), Style::default().add_modifier(Modifier::DIM)));
    }
    push(&mut out, Line::from(header));
    // The spoofing warning under the header (section 7.3).
    if thread.messages.iter().any(|m| m.auth_result == "fail") {
        push(&mut out, Line::from(Span::styled(strings::AUTH_SUSPECT, Style::default().fg(Color::Red))));
    }
    push(&mut out, Line::from(""));
    for (i, message) in thread.messages.iter().enumerate() {
        out.message_rows.push(out.lines.len());
        let expanded = reader.all_unfolded || message.expanded || reader.unfolded.contains(&message.id);
        let cursor = i == reader.cursor;
        if !expanded {
            push(&mut out, folded_line(message, cursor, width));
            continue;
        }
        push(&mut out, message_head(message, cursor));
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
            push(
                &mut out,
                Line::from(Span::styled(
                    format!("📎 {} ({})", att.filename.clone().unwrap_or_else(|| "attachment".into()), human_size(att.size)),
                    Style::default().add_modifier(Modifier::DIM),
                )),
            );
        }
        push(&mut out, Line::from(""));
    }
    out
}

/// Wraps a line at word boundaries to `width` columns, keeping the style of
/// each piece (`text::wrap_line` on the text, then the styles laid back on
/// the characters). A width of `u16::MAX` leaves the line whole.
pub fn wrap(line: Line<'static>, width: usize) -> Vec<Line<'static>> {
    let text: String = line.spans.iter().map(|s| s.content.as_ref()).collect();
    if width == 0 || width >= u16::MAX as usize || crate::text::width(&text) <= width {
        return vec![line];
    }
    // The style of each character of the line.
    let styles: Vec<Style> = line.spans.iter().flat_map(|s| std::iter::repeat(s.style).take(s.content.chars().count())).collect();
    let mut out = Vec::new();
    let mut index = 0; // in characters of `text`
    for piece in crate::text::wrap_line(&text, width) {
        // Skip the space the wrap consumed between two pieces.
        let chars: Vec<char> = text.chars().collect();
        while index < chars.len() && !piece.starts_with(chars[index]) && chars[index] == ' ' {
            index += 1;
        }
        let mut spans: Vec<Span<'static>> = Vec::new();
        for ch in piece.chars() {
            let style = styles.get(index).copied().unwrap_or_default();
            match spans.last_mut() {
                Some(last) if last.style == style => last.content.to_mut().push(ch),
                _ => spans.push(Span::styled(ch.to_string(), style)),
            }
            index += 1;
        }
        out.push(Line::from(spans));
    }
    out
}

fn folded_line(message: &MessageView, cursor: bool, width: usize) -> Line<'static> {
    let author = message.from_name.clone().or(message.from_addr.clone()).unwrap_or_default();
    let date = message.date_sent.map(format_date_time).unwrap_or_default();
    let head = format!("{author} · {date}");
    // One line: the beginning of the text, cut to what is left.
    let left = width.saturating_sub(width_of(&head) + 2).min(200);
    let snippet = truncate(&first_text(message), left);
    let mut style = Style::default().add_modifier(Modifier::DIM);
    if cursor {
        style = style.add_modifier(Modifier::REVERSED);
    }
    Line::from(vec![Span::styled(head, style), Span::styled(format!("  {snippet}"), style)])
}

fn width_of(text: &str) -> usize {
    width(text)
}

/// The first line of an unfolded message: its author and date.
fn message_head(message: &MessageView, cursor: bool) -> Line<'static> {
    let head = format!(
        "{} · {}",
        message.from_name.clone().or(message.from_addr.clone()).unwrap_or_default(),
        message.date_sent.map(format_date_time).unwrap_or_default()
    );
    let mut head_style = Style::default().add_modifier(Modifier::BOLD);
    if cursor {
        head_style = head_style.add_modifier(Modifier::REVERSED);
    }
    Line::from(Span::styled(head, head_style))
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
    segment.text.lines().map(|l| Line::from(Span::styled(format!("{prefix}{l}"), style))).collect()
}

fn first_text(message: &MessageView) -> String {
    message
        .segments
        .iter()
        .find(|s| s.kind == "text" && !s.hidden)
        .map(|s| s.text.replace('\n', " "))
        .or_else(|| message.body_text.clone().map(|t| t.replace('\n', " ")))
        .unwrap_or_default()
}

fn human_size(size: i64) -> String {
    crate::text::human_size(size)
}

fn draw_reader(state: &State, frame: &mut Frame, area: Rect) {
    let layout = reader_layout(state, area.width);
    let scroll = (state.reader.as_ref().map(|r| r.scroll).unwrap_or(0) as usize).min(layout.lines.len().saturating_sub(1));
    let visible: Vec<Line> = layout.lines.into_iter().skip(scroll).take(area.height as usize).collect();
    // Already wrapped to the width: no second wrapping.
    frame.render_widget(Paragraph::new(visible), area);
}

/// The OSC 8 hyperlinks of the links shown in the reader (section 7.3): for
/// each `http://` or `https://` address drawn whole on one row of `area`,
/// the sequences that write it again over itself as a link. Written after
/// the frame; a terminal that does not know OSC 8 ignores the sequence and
/// shows the same text. An address that reaches the right edge may go on
/// the next row: it is left plain rather than linked half.
pub fn hyperlinks(buffer: &ratatui::buffer::Buffer, area: Option<Rect>) -> Vec<u8> {
    let mut out = Vec::new();
    let Some(area) = area else { return out };
    for y in area.y..area.y + area.height {
        // The row's text, one character per cell (ASCII only: a wide
        // character makes the columns differ from the characters).
        let cells: Vec<String> = (area.x..area.x + area.width).map(|x| buffer[(x, y)].symbol().to_string()).collect();
        let row: String = cells.iter().map(|c| if c.len() == 1 { c.chars().next().unwrap() } else { '\u{0}' }).collect();
        let mut from = 0;
        while let Some(found) = row[from..].find("http").map(|i| i + from) {
            let rest = &row[found..];
            if !(rest.starts_with("http://") || rest.starts_with("https://")) {
                from = found + 4;
                continue;
            }
            let mut end = found + rest.find(|c: char| c.is_whitespace() || c == '\u{0}' || "<>\"'`".contains(c)).unwrap_or(rest.len());
            // Trailing punctuation belongs to the sentence.
            while end > found && ".,;:!?)]".contains(row.as_bytes()[end - 1] as char) {
                end -= 1;
            }
            let reaches_edge = end >= row.len();
            if !reaches_edge && end > found + 8 {
                let url = &row[found..end];
                let cell = &buffer[(area.x + found as u16, y)];
                let dim = cell.modifier.contains(Modifier::DIM);
                out.extend_from_slice(format!("\x1b[{};{}H", y + 1, area.x as usize + found + 1).as_bytes());
                if dim {
                    out.extend_from_slice(b"\x1b[2m");
                }
                out.extend_from_slice(format!("\x1b]8;;{url}\x1b\\{url}\x1b]8;;\x1b\\").as_bytes());
                if dim {
                    out.extend_from_slice(b"\x1b[0m");
                }
            }
            from = end.max(found + 1);
        }
    }
    out
}

fn draw_status_bar(state: &State, frame: &mut Frame, area: Rect) {
    let mut left = Vec::new();
    if state.accounts.len() > 1 {
        left.push(Span::styled(format!("@{} ", state.view_title()), Style::default()));
    }
    let scope_name = match &state.scope {
        Some(crate::state::Scope::Folder { id }) => state.folder(*id).map(|f| f.name.clone()).unwrap_or_else(|| "…".into()),
        Some(crate::state::Scope::All { role }) => role.as_str().to_string(),
        Some(crate::state::Scope::Virtual { scope }) => {
            if scope.work { "Work".into() } else if scope.all_mail { "All Mail".into() } else { "Everything".into() }
        }
        None => "…".into(),
    };
    left.push(Span::styled(format!("; {scope_name}"), Style::default()));
    // The search in progress (`/`), and the attribute chips (`f`) — the
    // pastilles of the app, next to the folder (ui.md, « Sélecteur
    // d'attributs »).
    if let Some(q) = &state.list.query {
        left.push(Span::styled(format!("  / {q}"), Style::default().fg(ACCENT)));
    }
    let chips = crate::filter::chips(&state.list.filter);
    if !chips.is_empty() {
        left.push(Span::styled(format!("  f {}", chips.join(" · ")), Style::default().fg(ACCENT)));
    }
    if !state.marks.is_empty() {
        left.push(Span::styled(format!("  {}", crate::strings::marked(state.marks.len())), Style::default().fg(ACCENT)));
    }
    let mut right = Vec::new();
    // A question (`choice`) is one line in the status bar with its letters.
    if let Overlay::Choice { question, .. } = &state.overlay {
        right.push(Span::styled(question.clone(), Style::default().fg(Color::Red)));
        right.push(Span::raw("  "));
    }
    // In Quarantine, the targets and their keys at the far right (ui.md).
    if state.scope_role() == Some(FolderRole::Quarantine) {
        if let Some(menu) = state.keymap.as_ref().and_then(|k| k.menu("move")) {
            let targets: Vec<String> = menu
                .entries
                .iter()
                .filter(|e| e.action.starts_with("move."))
                .map(|e| format!("{} {}", e.key.to_canonical(), crate::keymap::action_label(&e.action)))
                .collect();
            right.push(Span::styled(targets.join("  "), Style::default().fg(Color::Yellow)));
            right.push(Span::raw("  "));
        }
    }
    if state.slow {
        right.push(Span::styled("…", Style::default().add_modifier(Modifier::DIM)));
        right.push(Span::raw(" "));
    }
    if let Some(status) = &state.status {
        right.push(Span::styled(status.clone(), Style::default()));
        right.push(Span::raw("  "));
    } else if let Some(line) = sync_line(state) {
        // The synchronization in progress, when nothing else is said (the
        // app's status bar).
        right.push(Span::styled(line, Style::default().add_modifier(Modifier::DIM)));
        right.push(Span::raw("  "));
    }
    right.push(Span::styled(strings::HELP_HINT, Style::default().add_modifier(Modifier::DIM)));
    let left_width: usize = left.iter().map(|s| width(s.content.as_ref())).sum();
    let right_width: usize = right.iter().map(|s| width(s.content.as_ref())).sum::<usize>() + 1;
    let gap = (area.width as usize).saturating_sub(left_width + right_width + 2);
    let mut spans = vec![Span::raw(" ")];
    spans.extend(left);
    spans.push(Span::raw(" ".repeat(gap)));
    spans.extend(right);
    frame.render_widget(Paragraph::new(Line::from(spans)).style(Style::default().add_modifier(Modifier::REVERSED)), area);
}

/// What the status bar says of the synchronizations (`State::sync`), as the
/// app's `syncLine`: the headers first (the most recent), else the bodies;
/// with several accounts, the account first.
pub fn sync_line(state: &State) -> Option<String> {
    let latest = |stage: &str| state.sync.iter().filter(|a| a.stage == stage).max_by_key(|a| a.at);
    let a = latest("headers").or_else(|| latest("bodies"))?;
    let text = if a.stage == "headers" {
        match a.folder_id.and_then(|id| state.folder(id)) {
            Some(folder) => strings::importing_folder(&folder.name, a.done, a.total),
            None => strings::importing_mails(a.done, a.total),
        }
    } else {
        strings::downloading_left(a.total.saturating_sub(a.done))
    };
    if state.accounts.len() > 1 {
        if let Some(account) = state.accounts.iter().find(|x| x.id == a.account_id) {
            return Some(format!("{} · {text}", account.key));
        }
    }
    Some(text)
}

/// A menu: a box in overprint, anchored on the status bar (section 7.4). A
/// letter chooses the row.
fn draw_menu(state: &State, frame: &mut Frame, area: Rect, name: &str, rows: &[crate::state::MenuRow], selected: usize) {
    let w = (area.width / 2).max(30).min(area.width.saturating_sub(2));
    let h = (rows.len() as u16 + 2).min(area.height.saturating_sub(2));
    let x = area.width.saturating_sub(w + 1);
    let y = area.height.saturating_sub(h + 1);
    let rect = Rect { x, y, width: w, height: h };
    frame.render_widget(Clear, rect);
    let mut lines = Vec::new();
    for (i, row) in rows.iter().enumerate() {
        let style = if i == selected { Style::default().add_modifier(Modifier::REVERSED) } else { Style::default() };
        let modern = if !state.enhancements && state.keymap.as_ref().and_then(|k| k.menu(name)).map(|m| m.entries.iter().any(|e| e.key == row.key && e.needs_modern_terminal)).unwrap_or(false) {
            " *"
        } else {
            ""
        };
        lines.push(Line::from(vec![
            Span::styled(format!(" {} ", row.key.to_canonical()), Style::default().add_modifier(Modifier::BOLD)),
            Span::styled(format!(" {}{}", row.label, modern), style),
        ]));
    }
    let block = Paragraph::new(lines).block(Block::default().title(format!(" {name} ")).borders(Borders::ALL));
    frame.render_widget(block, rect);
}

/// A picker: a query line on top, the filtered entries below (section 7.4).
fn draw_picker(_state: &State, frame: &mut Frame, area: Rect, p: &crate::state::PickerState) {
    let w = (area.width / 2).max(30).min(area.width.saturating_sub(2));
    let h = (p.entries.len() as u16 + 3).min(area.height.saturating_sub(2));
    let rect = Rect { x: 1, y: 1, width: w, height: h };
    frame.render_widget(Clear, rect);
    let mut lines = vec![Line::from(vec![
        Span::styled(" > ", Style::default().add_modifier(Modifier::BOLD)),
        Span::raw(p.query.clone()),
    ])];
    // The cursor of the query line (shown only in a line, section 5.4).
    let before: String = p.query.chars().take(p.cursor).collect();
    let x = rect.x + 1 + 3 + width(&before) as u16;
    if x < rect.x + rect.width.saturating_sub(1) {
        frame.set_cursor_position((x, rect.y + 1));
    }
    for (i, (value, _)) in p.entries.iter().enumerate() {
        let style = if i == p.selected { Style::default().add_modifier(Modifier::REVERSED) } else { Style::default() };
        lines.push(Line::from(Span::styled(format!(" {value}"), style)));
    }
    let title = match p.kind {
        crate::state::PickerKind::Accounts => "accounts".to_string(),
        crate::state::PickerKind::Search => "search (enter searches, esc cancels)".to_string(),
        crate::state::PickerKind::Attributes => match &p.editing {
            // While a value is typed, the line holds it: say which attribute.
            Some(field) => format!("{field}… (enter applies, esc cancels)"),
            None => "attributes (enter chooses, esc closes)".to_string(),
        },
        crate::state::PickerKind::Attachments => "attachments (enter opens, alt-enter saves)".to_string(),
        crate::state::PickerKind::Senders => "from (enter chooses the sending address)".to_string(),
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
    // The Option line first: it must be seen whatever the number of keys
    // ("en permanence", section 6.2), and a long help is cut at the bottom.
    let mut lines = vec![
        Line::from(Span::styled("Keys", Style::default().add_modifier(Modifier::BOLD))),
        Line::from(Span::styled("On macOS, set Option as Meta key in your terminal (Terminal.app, iTerm2) so alt- keys arrive", Style::default().add_modifier(Modifier::DIM))),
    ];
    if mark_ambiguous {
        lines.push(Line::from(Span::styled(
            "* not told apart by this terminal (no kitty keyboard protocol): another key arrives instead",
            Style::default().add_modifier(Modifier::DIM),
        )));
    }
    lines.push(Line::from(""));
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
    // Two columns when one does not fit the screen: a 24-row terminal still
    // shows every key.
    // The box's borders and top margin, and the notes above (which may wrap
    // on a second row each).
    let room = area.height.saturating_sub(4 + 2 * lines.len() as u16) as usize;
    let columns = if entries.len() > room { 2 } else { 1 };
    let per_column = entries.len().div_ceil(columns);
    let box_width = if columns == 2 { area.width.saturating_sub(2) } else { (area.width * 3 / 4).max(40).min(area.width.saturating_sub(2)) };
    let inner = box_width.saturating_sub(2) as usize;
    let col_width = inner / columns;
    for row in 0..per_column {
        let mut spans = Vec::new();
        for col in 0..columns {
            if let Some((keys, label)) = entries.get(col * per_column + row) {
                let key_w = 14.min(col_width / 3);
                spans.push(Span::styled(format!(" {}", pad(keys, key_w)), Style::default().add_modifier(Modifier::BOLD)));
                spans.push(Span::raw(format!(" {}", pad(label, col_width.saturating_sub(key_w + 2)))));
            }
        }
        lines.push(Line::from(spans));
    }
    let w = box_width;
    let h = (lines.len() as u16 + 2).min(area.height.saturating_sub(2));
    let rect = Rect { x: (area.width - w) / 2, y: 1, width: w, height: h };
    frame.render_widget(Clear, rect);
    let block = Paragraph::new(lines).block(Block::default().title(" ? ").borders(Borders::ALL)).wrap(Wrap { trim: true });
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
    let buffer = terminal.backend().buffer();
    let mut out = String::new();
    for y in 0..height {
        let mut line = String::new();
        for x in 0..width {
            line.push_str(buffer[(x, y)].symbol());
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
        insta::assert_snapshot!(render_to_string(&st, 120, 30));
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
        let mut buffer = ratatui::buffer::Buffer::empty(Rect { x: 0, y: 0, width: 40, height: 2 });
        buffer.set_string(0, 0, "see https://example.com/a. ok", Style::default());
        buffer.set_string(0, 1, "cut https://example.com/a-very-long-path", Style::default());
        let out = String::from_utf8(hyperlinks(&buffer, Some(Rect { x: 0, y: 0, width: 40, height: 2 }))).unwrap();
        // The first, without the final dot, at row 1 column 5.
        assert!(out.contains("\x1b[1;5H\x1b]8;;https://example.com/a\x1b\\https://example.com/a\x1b]8;;\x1b\\"), "{out:?}");
        // The second reaches the edge: it may go on, left plain.
        assert!(!out.contains("a-very-long-path"), "{out:?}");
        assert!(hyperlinks(&buffer, None).is_empty());
    }

    #[test]
    fn wrapping_keeps_the_styles_and_every_character() {
        let line = Line::from(vec![Span::styled("bold words here ", Style::default().add_modifier(Modifier::BOLD)), Span::raw("plain text that goes on")]);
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
}
