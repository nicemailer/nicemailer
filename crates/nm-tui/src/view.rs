//! The drawing (`specifications/tui.md`, section 5.3): `view(&State, &mut
//! Frame)` reads the state and writes the terminal, with no state of its own.
//! Colors are the terminal's ANSI 16, plus bold, dim and reversed (section
//! 3): nothing relies on color alone — the unread dot is `●`, the flag `⚑`,
//! so a monochrome terminal stays usable.

use nm_api::{FolderRole, MessageView, SegmentView, ThreadSummary};
use ratatui::layout::{Constraint, Direction, Layout as RLayout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph, Wrap};
use ratatui::Frame;

use crate::state::{Columns, Connection, Layout, Screen, State};
use crate::strings;
use crate::text::{format_date, format_date_time, pad, truncate, width, wrap_line};

/// The accent color of marks (section 7.2): blue in ANSI 16.
pub const ACCENT: Color = Color::Blue;

pub fn view(state: &State, frame: &mut Frame) {
    let area = frame.area();
    if area.width < strings::MIN_WIDTH || area.height < strings::MIN_HEIGHT {
        // Nothing is lost: the state resumes when the terminal grows again
        // (section 5.4).
        let line = Line::from(strings::TOO_SMALL);
        let paragraph = Paragraph::new(line).alignment(ratatui::layout::Alignment::Center);
        let rows = RLayout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(0), Constraint::Length(1), Constraint::Min(0)])
            .split(area);
        frame.render_widget(paragraph, rows[1]);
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
        Line::from(Span::styled(format!("{RETRY}", RETRY = strings::RETRYING), Style::default().add_modifier(Modifier::DIM))),
        Line::from(""),
        Line::from(Span::styled(strings::QUIT_HINT, Style::default().add_modifier(Modifier::DIM))),
    ];
    if state.connection == Connection::Lost {
        lines.insert(2, Line::from(Span::styled(strings::CORE_UNREACHABLE, Style::default().fg(Color::Red))));
    }
    let height = lines.len() as u16;
    let block = Paragraph::new(lines).alignment(ratatui::layout::Alignment::Center);
    let rows = RLayout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(0), Constraint::Length(height), Constraint::Min(0)])
        .split(area);
    frame.render_widget(block, rows[1]);
}

fn draw_app(state: &State, frame: &mut Frame, area: Rect) {
    // Vertical: the banner (while the core is unreachable), the main area,
    // the status bar.
    let mut constraints = Vec::new();
    let mut banner_height = 0;
    if state.banner.is_some() {
        banner_height = 1;
        constraints.push(Constraint::Length(1));
    }
    constraints.push(Constraint::Min(1));
    constraints.push(Constraint::Length(1));
    let rows = RLayout::default().direction(Direction::Vertical).constraints(constraints).split(area);
    let mut row = 0;
    if let Some(banner) = &state.banner {
        frame.render_widget(Paragraph::new(Line::from(Span::styled(banner.clone(), Style::default().fg(Color::Red)))), rows[row]);
        row += 1;
    }
    let main = rows[row];
    let status_area = rows[row + 1];
    draw_main(state, frame, main);
    draw_status_bar(state, frame, status_area);
    let _ = banner_height;
}

fn draw_main(state: &State, frame: &mut Frame, area: Rect) {
    let list_width = list_width(state.layout, area.width);
    match state.layout.columns {
        Columns::One => {
            // `v1`: the list alone, at its standard width; the mail opened by
            // Enter takes the whole window.
            if state.reader.as_ref().map(|r| r.full).unwrap_or(false) {
                draw_reader(state, frame, area);
            } else {
                let cols = RLayout::default()
                    .direction(Direction::Horizontal)
                    .constraints([Constraint::Length(list_width), Constraint::Min(0)])
                    .split(area);
                draw_list(state, frame, cols[0]);
            }
        }
        Columns::Two => {
            let cols = RLayout::default()
                .direction(Direction::Horizontal)
                .constraints([Constraint::Length(list_width), Constraint::Length(1), Constraint::Min(1)])
                .split(area);
            draw_list(state, frame, cols[0]);
            // The vertical filet between the list and the reader.
            for y in cols[1].y..cols[1].y + cols[1].height {
                frame.render_widget(Paragraph::new("│"), Rect { x: cols[1].x, y, width: 1, height: 1 });
            }
            draw_reader(state, frame, cols[2]);
        }
    }
}

/// The width of the list column: a third of the window in one line per mail,
/// a quarter in three (section 7.1; the three-line layout is phase 2).
fn list_width(layout: Layout, total: u16) -> u16 {
    match layout.list_rows {
        crate::state::ListRows::One => (total / 3).max(20),
    }
}

/// One row of the list (section 7.2): fixed columns for the icons, so the
/// rows line up like the app's `RowLayout`.
fn row_line(row: &ThreadSummary, selected: bool, width: u16) -> Line<'static> {
    let mut style = Style::default();
    if selected {
        style = style.add_modifier(Modifier::REVERSED);
    }
    let unread = row.unread_count > 0;
    let dot = if unread { Span::styled("●", Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD)) } else { Span::raw(" ") };
    let date = format_date(row.date_last_received, now());
    let who = if row.last_is_mine {
        format!("→ {}", row.correspondent.clone().unwrap_or_default())
    } else {
        row.correspondent.clone().unwrap_or_default()
    };
    let clip = if row.has_attachments { "📎" } else { " " };
    let tags = if row.tags.is_empty() { String::new() } else { format!(" [{}]", row.tags.join(", ")) };
    let subject = format!("{}{}", row.subject, tags);
    // Fixed columns for the icons, so the rows line up; the date takes 8. The
    // trailing columns (clip, count, flag) are dropped on a narrow list,
    // where they would eat the subject.
    let w = width as usize;
    let show_clip = w >= 30;
    let show_count = w >= 38;
    let show_flag = w >= 42;
    let mut fixed = 1 + 1 + 8 + 1; // dot, space, date, space
    if show_clip { fixed += 2; }
    if show_count { fixed += 4; }
    if show_flag { fixed += 2; }
    let remaining = w.saturating_sub(fixed);
    let who_w = (remaining / 3).max(4);
    let subj_w = remaining.saturating_sub(who_w + 1);
    let mut spans = vec![
        Span::raw(""),
        dot,
        Span::raw(" "),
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

fn draw_list(state: &State, frame: &mut Frame, area: Rect) {
    let height = area.height as usize;
    let mut lines = Vec::new();
    if state.list.items.is_empty() {
        let loading = if state.pending.values().any(|p| matches!(p, crate::state::Pending::List { .. })) { "Loading…" } else { "No mail" };
        lines.push(Line::from(Span::styled(loading, Style::default().add_modifier(Modifier::DIM))));
    }
    // Keep the selection visible.
    let first = if state.list.selected >= height { state.list.selected + 1 - height } else { 0 };
    for (i, row) in state.list.items.iter().enumerate().skip(first).take(height) {
        lines.push(row_line(row, i == state.list.selected, area.width));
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
        let expanded = message.expanded || reader.unfolded.contains(&message.id);
        let cursor = i == reader.cursor;
        if expanded {
            lines.extend(message_lines(state, message, cursor));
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
fn message_lines(_state: &State, message: &MessageView, cursor: bool) -> Vec<Line<'static>> {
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
    if size >= 1_000_000 {
        format!("{:.1} MB", size as f64 / 1_000_000.0)
    } else if size >= 1_000 {
        format!("{:.1} kB", size as f64 / 1_000.0)
    } else {
        format!("{size} B")
    }
}

fn draw_reader(state: &State, frame: &mut Frame, area: Rect) {
    let lines = reader_lines(state);
    let scroll = state.reader.as_ref().map(|r| r.scroll).unwrap_or(0) as usize;
    let visible = &lines[scroll.min(lines.len().saturating_sub(1))..];
    let paragraph = Paragraph::new(visible.to_vec()).wrap(Wrap { trim: false }).block(Block::default().borders(Borders::NONE));
    frame.render_widget(paragraph, area);
}

fn draw_status_bar(state: &State, frame: &mut Frame, area: Rect) {
    let mut left = Vec::new();
    if state.accounts.len() > 1 {
        if let Some(a) = state.accounts.first() {
            left.push(Span::styled(format!("@{} ", a.key), Style::default()));
        }
    }
    let scope_name = state
        .scope
        .as_ref()
        .and_then(|s| state.folder(s.folder_id))
        .map(|f| f.name.clone())
        .unwrap_or_else(|| "…".into());
    left.push(Span::styled(format!("; {scope_name}"), Style::default()));
    let mut right = Vec::new();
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

/// The role of a folder, for the status bar and the menus later.
#[allow(dead_code)]
pub fn role_name(role: Option<FolderRole>) -> String {
    role.map(|r| r.as_str().to_string()).unwrap_or_default()
}

/// Wraps the reader's body at `width` columns (used by the tests of the
/// wrapping, section 7.3).
#[allow(dead_code)]
pub fn wrap_body(text: &str, width: usize) -> Vec<String> {
    text.lines().flat_map(|l| wrap_line(l, width)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake;
    use crate::state::{Columns, Connection, Input, ListScope, Screen, State, update};
    use nm_api::{FolderRole, SubscribeResult, ThreadView};
    use std::sync::Arc;

    /// A state with a two-mail conversation: the second unfolded, with a
    /// hidden quote.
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
        st.scope = Some(ListScope { folder_id: 10 });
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
            fake::message(2, "Moi", Some("Merci !\n\n> Bonjour,\n> Voici le devis demandé."), vec![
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
        });
        st
    }

    #[test]
    fn the_two_columns_screen() {
        let st = reading_state();
        insta::assert_snapshot!(render_to_string(&st, 80, 24));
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
        // The list is still drawn, read-only.
        assert!(out.contains("À propos du devis"), "{out}");
        insta::assert_snapshot!(out);
    }

    #[test]
    fn a_suspect_mail_shows_the_warning() {
        let mut st = reading_state();
        st.reader.as_mut().unwrap().thread.as_mut().unwrap().messages[0].auth_result = "fail".into();
        let out = render_to_string(&st, 120, 30);
        assert!(out.contains("Suspected spoofing"), "{out}");
    }

    #[test]
    fn wide_terminal_and_cjk_do_not_shift_the_columns() {
        let mut st = reading_state();
        st.list.items[1].subject = "見積もりについての質問".into();
        st.list.items[1].correspondent = Some("日本語の差出人".into());
        let out = render_to_string(&st, 120, 30);
        insta::assert_snapshot!(out);
    }

    #[test]
    fn a_thread_not_downloaded_yet_says_so() {
        let mut st = reading_state();
        let r = st.reader.as_mut().unwrap();
        let mut view: ThreadView = fake::thread_view(100, "…");
        view.messages = vec![fake::message(1, "Alice", None, vec![], true)];
        r.thread = Some(view);
        let out = render_to_string(&st, 80, 24);
        assert!(out.contains(strings::DOWNLOADING), "{out}");
    }
}
