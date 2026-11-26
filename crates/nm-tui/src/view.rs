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

fn draw_app(state: &State, frame: &mut Frame, area: Rect) {
    // Vertical: the banner (while the core is unreachable), the main area,
    // the status bar — or the status bar on top (`v s`).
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
    let mut row = 0;
    if state.layout.status_bar == StatusBar::Top && bar == 1 {
        draw_status_bar(state, frame, rows[row]);
        row += 1;
    }
    if banner == 1 {
        if let Some(banner) = &state.banner {
            frame.render_widget(Paragraph::new(Line::from(Span::styled(banner.clone(), Style::default().fg(Color::Red)))), rows[row]);
        }
        row += 1;
    }
    let main = rows[row];
    if state.layout.status_bar == StatusBar::Bottom && bar == 1 {
        draw_status_bar(state, frame, rows[row + 1]);
    }
    draw_main(state, frame, main);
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
    // `v3`: the folder column on the left, titled by the view (section 7.1).
    let (folder_col, rest) = if state.layout.columns == Columns::Three {
        let cols = RLayout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Length(18), Constraint::Min(10)])
            .split(area);
        (Some(cols[0]), cols[1])
    } else {
        (None, area)
    };
    if let Some(col) = folder_col {
        draw_folder_column(state, frame, col);
    }
    let list_width = list_width(state.layout, rest.width);
    match state.layout.columns {
        Columns::One => {
            // `v1`: the list alone, at its standard width; the mail opened by
            // Enter takes the whole window.
            if state.reader.as_ref().map(|r| r.full).unwrap_or(false) || state.compose.is_some() {
                draw_right_pane(state, frame, rest);
            } else {
                let cols = RLayout::default()
                    .direction(Direction::Horizontal)
                    .constraints([Constraint::Length(list_width), Constraint::Min(0)])
                    .split(rest);
                draw_list(state, frame, cols[0]);
            }
        }
        Columns::Two | Columns::Three => {
            let cols = RLayout::default()
                .direction(Direction::Horizontal)
                .constraints([Constraint::Length(list_width), Constraint::Length(1), Constraint::Min(1)])
                .split(rest);
            draw_list(state, frame, cols[0]);
            // The vertical filet between the list and the reader.
            for y in cols[1].y..cols[1].y + cols[1].height {
                frame.render_widget(Paragraph::new("│"), Rect { x: cols[1].x, y, width: 1, height: 1 });
            }
            draw_right_pane(state, frame, cols[2]);
        }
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

/// The reply screen (section 8.5): the headers, the body, and the line of
/// commands with the keys in effect.
fn draw_compose(state: &State, frame: &mut Frame, area: Rect) {
    let Some(c) = &state.compose else { return };
    let w = area.width as usize;
    let mut lines: Vec<Line> = Vec::new();
    let field_style = |f: crate::compose::ComposeField| {
        if c.field == f {
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD)
        } else {
            Style::default().add_modifier(Modifier::DIM)
        }
    };
    let addr_line = |addrs: &[nm_api::AddressView], text: &str| -> String {
        let mut s: Vec<String> = addrs.iter().map(|a| match &a.name {
            Some(n) => format!("{n} <{}>", a.addr),
            None => a.addr.clone(),
        }).collect();
        if !text.is_empty() {
            s.push(text.to_string());
        }
        s.join(", ")
    };
    let from_label = format!("{} · {}", format_addr(&c.from), c.draft.account_id);
    lines.push(Line::from(vec![
        Span::styled(pad("From", 8), field_style(crate::compose::ComposeField::From)),
        Span::raw(format!(" {from_label}")),
        Span::styled("   alt-f", Style::default().add_modifier(Modifier::DIM)),
    ]));
    lines.push(Line::from(vec![
        Span::styled(pad("To", 8), field_style(crate::compose::ComposeField::To)),
        Span::raw(format!(" {}", addr_line(&c.to, &c.to_text))),
    ]));
    lines.push(Line::from(vec![
        Span::styled(pad("Cc", 8), field_style(crate::compose::ComposeField::Cc)),
        Span::raw(format!(" {}", addr_line(&c.cc, &c.cc_text))),
    ]));
    if c.show_bcc {
        lines.push(Line::from(vec![
            Span::styled(pad("Bcc", 8), field_style(crate::compose::ComposeField::Bcc)),
            Span::raw(format!(" {}", addr_line(&c.bcc, &c.bcc_text))),
        ]));
    }
    lines.push(Line::from(vec![
        Span::styled(pad("Subject", 8), field_style(crate::compose::ComposeField::Subject)),
        Span::raw(format!(" {}", truncate(&c.subject, w.saturating_sub(9)))),
    ]));
    let after = c.after_send.map(|a| a.as_str()).or(c.draft.after_send_target.map(|r| r.as_str())).unwrap_or("…");
    lines.push(Line::from(vec![
        Span::styled(pad("After", 8), Style::default().add_modifier(Modifier::DIM)),
        Span::raw(format!(" {after}")),
        Span::styled("   alt-shift-enter", Style::default().add_modifier(Modifier::DIM)),
    ]));
    // The suggestions under the active address line.
    if c.sugg_field == Some(c.field) && !c.suggestions.is_empty() {
        for (i, s) in c.suggestions.iter().enumerate() {
            let style = if i == c.sugg_selected { Style::default().add_modifier(Modifier::REVERSED) } else { Style::default() };
            let label = match &s.name {
                Some(n) => format!("{n} <{}>", s.addr),
                None => s.addr.clone(),
            };
            lines.push(Line::from(Span::styled(format!("    {label}"), style)));
        }
    }
    lines.push(Line::from(Span::styled("─".repeat(w.min(area.width as usize)), Style::default().add_modifier(Modifier::DIM))));
    // The body: the proposed quotation dimmed, or the hint while the
    // editor is not open.
    let body_lines = if c.body.is_empty() { 0 } else { c.body.lines().count() };
    if body_lines == 0 {
        lines.push(Line::from(Span::styled("(body: e to edit in $EDITOR)", Style::default().add_modifier(Modifier::DIM))));
    } else {
        for l in c.body.lines().take(area.height.saturating_sub(12) as usize) {
            lines.push(Line::from(Span::styled(truncate(l, w), Style::default().add_modifier(Modifier::DIM))));
        }
    }
    lines.push(Line::from(Span::styled("─".repeat(w.min(area.width as usize)), Style::default().add_modifier(Modifier::DIM))));
    lines.push(Line::from(Span::styled(
        "alt-enter send · e edit body · tab next field · esc keep · alt-esc discard",
        Style::default().add_modifier(Modifier::BOLD),
    )));
    let _ = field_style(crate::compose::ComposeField::Body);
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), area);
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

/// The lines of the reader, as a pure function of the state: folded messages
/// on one line, unfolded ones with their segments (section 7.3).
pub fn reader_lines(state: &State) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    let Some(reader) = &state.reader else { return lines };
    let Some(thread) = &reader.thread else {
        lines.push(Line::from(Span::styled("Loading…", Style::default().add_modifier(Modifier::DIM))));
        return lines;
    };
    // The header: subject, folder, tags (read-only, section 4).
    lines.push(Line::from(Span::styled(thread.subject.clone(), Style::default().add_modifier(Modifier::BOLD))));
    let folder = state.folder(thread.messages.first().map(|m| m.folder_id).unwrap_or(0)).map(|f| f.name.clone()).unwrap_or_default();
    let mut header = vec![Span::styled(folder, Style::default().add_modifier(Modifier::DIM))];
    if !thread.tags.is_empty() {
        header.push(Span::styled(format!("  [{}]", thread.tags.join(", ")), Style::default().add_modifier(Modifier::DIM)));
    }
    lines.push(Line::from(header));
    // The spoofing warning under the header (section 7.3).
    if thread.messages.iter().any(|m| m.auth_result == "fail") {
        lines.push(Line::from(Span::styled(strings::AUTH_SUSPECT, Style::default().fg(Color::Red))));
    }
    lines.push(Line::from(""));
    for (i, message) in thread.messages.iter().enumerate() {
        let expanded = reader.all_unfolded || message.expanded || reader.unfolded.contains(&message.id);
        let cursor = i == reader.cursor;
        if expanded {
            lines.extend(message_lines(message, cursor));
        } else {
            lines.push(folded_line(message, cursor));
        }
    }
    lines
}

fn folded_line(message: &MessageView, cursor: bool) -> Line<'static> {
    let author = message.from_name.clone().or(message.from_addr.clone()).unwrap_or_default();
    let date = message.date_sent.map(format_date_time).unwrap_or_default();
    let snippet = first_text(message).chars().take(60).collect::<String>();
    let mut style = Style::default().add_modifier(Modifier::DIM);
    if cursor {
        style = style.add_modifier(Modifier::REVERSED);
    }
    Line::from(vec![
        Span::styled(format!("{author} · {date}"), style),
        Span::styled(format!("  {snippet}"), style),
    ])
}

/// The lines of one unfolded message: its segments (section 7.3).
fn message_lines(message: &MessageView, cursor: bool) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    let head = format!(
        "{} · {}",
        message.from_name.clone().or(message.from_addr.clone()).unwrap_or_default(),
        message.date_sent.map(format_date_time).unwrap_or_default()
    );
    let mut head_style = Style::default().add_modifier(Modifier::BOLD);
    if cursor {
        head_style = head_style.add_modifier(Modifier::REVERSED);
    }
    lines.push(Line::from(Span::styled(head, head_style)));
    if message.body_text.is_none() {
        lines.push(Line::from(Span::styled(strings::DOWNLOADING, Style::default().add_modifier(Modifier::DIM))));
    } else if message.segments.is_empty() {
        if message.no_text {
            lines.push(Line::from(Span::styled(strings::NO_TEXT, Style::default().add_modifier(Modifier::DIM))));
        }
    } else {
        for segment in &message.segments {
            lines.extend(segment_lines(segment));
        }
        if message.only_quotes {
            lines.push(Line::from(Span::styled(strings::ONLY_QUOTES, Style::default().add_modifier(Modifier::DIM))));
        }
    }
    // The attachments, one line each (section 7.3).
    for att in &message.attachments {
        lines.push(Line::from(Span::styled(
            format!("📎 {} ({})", att.filename.clone().unwrap_or_else(|| "attachment".into()), human_size(att.size)),
            Style::default().add_modifier(Modifier::DIM),
        )));
    }
    lines.push(Line::from(""));
    lines
}

fn segment_lines(segment: &SegmentView) -> Vec<Line<'static>> {
    if segment.hidden {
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
    let lines = reader_lines(state);
    let scroll = state.reader.as_ref().map(|r| r.scroll).unwrap_or(0) as usize;
    let visible = &lines[scroll.min(lines.len().saturating_sub(1))..];
    let paragraph = Paragraph::new(visible.to_vec()).wrap(Wrap { trim: false });
    frame.render_widget(paragraph, area);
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
        let modern = if state.keymap.as_ref().and_then(|k| k.menu(name)).map(|m| m.entries.iter().any(|e| e.key == row.key && e.needs_modern_terminal)).unwrap_or(false) {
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
    let context = if state.scope_role() == Some(FolderRole::Quarantine) { "quarantine" } else { "mail" };
    let chain = keymap::chain(context);
    let mut lines = vec![Line::from(Span::styled("Keys", Style::default().add_modifier(Modifier::BOLD)))];
    // Every action bound in the chain, in the catalogue's order, with all its keys.
    let mut seen: Vec<String> = Vec::new();
    for ctx in chain {
        for b in km.bindings(ctx) {
            if b.action == "none" || seen.contains(&b.action) {
                continue;
            }
            seen.push(b.action.clone());
            let keys: Vec<String> = chain.iter().flat_map(|c| km.bindings(c)).filter(|b| Some(&b.action) == seen.last()).map(|b| b.key.to_canonical()).collect();
            let modern = if chain.iter().flat_map(|c| km.bindings(c)).any(|b| Some(&b.action) == seen.last() && b.needs_modern_terminal) { " *" } else { "" };
            lines.push(Line::from(vec![
                Span::styled(format!(" {:<14}", keys.join(" ")), Style::default().add_modifier(Modifier::BOLD)),
                Span::raw(format!(" {}{}", keymap::action_label(&b.action), modern)),
            ]));
        }
    }
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled("* needs a terminal with the kitty keyboard protocol", Style::default().add_modifier(Modifier::DIM))));
    lines.push(Line::from(Span::styled("On macOS, set Option as Meta key in your terminal (Terminal.app, iTerm2) so alt- keys arrive", Style::default().add_modifier(Modifier::DIM))));
    let w = (area.width * 3 / 4).max(40).min(area.width.saturating_sub(2));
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
}
