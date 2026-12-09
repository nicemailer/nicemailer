//! Display widths in terminal columns, terminal control sanitization, and
//! local date formatting (`specifications/tui.md`, section 5.4): accents,
//! emoji and CJK must not shift the columns of the list, untrusted mail text
//! must never inject terminal escape sequences, and cut text ends with `…`.

use std::borrow::Cow;

use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

/// Whether `c` is a Unicode bidirectional override or isolate control that
/// could spoof displayed text (e.g. reversing an attachment extension).
pub fn is_bidi_control(c: char) -> bool {
    matches!(
        c,
        '\u{061C}'
            | '\u{200E}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2066}'..='\u{2069}'
    )
}

/// Sanitizes untrusted text meant for a single-line terminal slot (subject,
/// sender name, snippet, attachment filename, folder name, status message):
/// line breaks and tabs become single spaces, and C0/C1/DEL/bidi controls are
/// stripped so incoming mail can never inject ANSI/OSC escape sequences or
/// desynchronize ratatui's cell buffer.
pub fn sanitize_inline(text: &str) -> Cow<'_, str> {
    let clean = !text.chars().any(|c| c.is_control() || is_bidi_control(c) || c == '\u{2028}' || c == '\u{2029}');
    if clean {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut prev_cr = false;
    for c in text.chars() {
        if c == '\r' {
            out.push(' ');
            prev_cr = true;
            continue;
        }
        if c == '\n' {
            if !prev_cr {
                out.push(' ');
            }
            prev_cr = false;
            continue;
        }
        prev_cr = false;
        if c == '\t' || c == '\u{2028}' || c == '\u{2029}' {
            out.push(' ');
        } else if !c.is_control() && !is_bidi_control(c) {
            out.push(c);
        }
    }
    Cow::Owned(out)
}

/// Sanitizes one line of body text for display in the reader: expands tabs to
/// 4-column stops and strips C0/C1/DEL/bidi controls so untrusted bodies cannot
/// inject terminal escape sequences or misalign columns.
pub fn sanitize_line(text: &str) -> Cow<'_, str> {
    let clean = !text.chars().any(|c| c.is_control() || is_bidi_control(c));
    if clean {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut col = 0usize;
    for g in text.graphemes(true) {
        if g == "\t" {
            let spaces = 4 - (col % 4);
            for _ in 0..spaces {
                out.push(' ');
            }
            col += spaces;
            continue;
        }
        let filtered: String = g.chars().filter(|&c| !c.is_control() && !is_bidi_control(c)).collect();
        if !filtered.is_empty() {
            col += width(&filtered);
            out.push_str(&filtered);
        }
    }
    Cow::Owned(out)
}

/// The width of `text` in terminal columns.
pub fn width(text: &str) -> usize {
    UnicodeWidthStr::width(text)
}

/// `text` cut to at most `max` columns, ending with `…` when cut. `max` counts
/// columns, not characters: a two-column emoji costs two, and cutting happens
/// on grapheme cluster boundaries so combining accents and VS16/ZWJ emoji are
/// never split in half.
pub fn truncate(text: &str, max: usize) -> String {
    let text = sanitize_inline(text);
    if width(&text) <= max {
        return text.into_owned();
    }
    if max == 0 {
        return String::new();
    }
    let ellipsis = "…";
    let ellipsis_w = width(ellipsis);
    if max <= ellipsis_w {
        return ellipsis.to_string();
    }
    let budget = max - ellipsis_w;
    let mut out = String::new();
    let mut boundaries: Vec<usize> = Vec::new();
    for g in text.graphemes(true) {
        let start = out.len();
        out.push_str(g);
        if width(&out) > budget {
            out.truncate(start);
            break;
        }
        boundaries.push(start);
    }
    // Defensive check in case contextual width of `out + "…"` exceeds `max`:
    // shrink strictly *before* pushing the ellipsis so this loop always ends.
    while !boundaries.is_empty() && width(&out) + ellipsis_w > max {
        let prev = boundaries.pop().unwrap();
        out.truncate(prev);
    }
    out.push_str(ellipsis);
    out
}

/// `text` padded on the right with spaces to exactly `max` columns (cut with
/// `…` when longer), so the columns of a row line up.
pub fn pad(text: &str, max: usize) -> String {
    let mut out = truncate(text, max);
    let missing = max.saturating_sub(width(&out));
    for _ in 0..missing {
        out.push(' ');
    }
    out
}

/// Splits `text` at word boundaries into byte ranges `(start, end)` fitting in
/// at most `max` columns, preserving leading indentation and grapheme clusters.
/// A word longer than `max` is broken across lines on grapheme boundaries so no
/// text is ever lost.
pub fn wrap_ranges(text: &str, max: usize) -> Vec<(usize, usize)> {
    let max = max.max(1);
    if text.is_empty() {
        return vec![(0, 0)];
    }
    let mut lines: Vec<(usize, usize)> = Vec::new();
    let mut line_start = 0usize;
    let mut line_end = 0usize;
    let mut line_w = 0usize;

    // Walk `text` as alternating runs of spaces and non-spaces so leading
    // indentation and internal spacing stay intact on the same line, while
    // breaking cleanly at space boundaries between words.
    let bytes = text.as_bytes();
    let mut pos = 0usize;
    while pos < bytes.len() {
        // 1. Space run starting at `pos`.
        let sp_start = pos;
        while pos < bytes.len() && bytes[pos] == b' ' {
            pos += 1;
        }
        let sp_end = pos;

        // 2. Word (non-space run) starting at `sp_end`.
        let word_start = pos;
        while pos < bytes.len() && bytes[pos] != b' ' {
            pos += 1;
        }
        let word_end = pos;

        let sp_len = sp_end - sp_start;
        let word = &text[word_start..word_end];
        let word_w = width(word);

        if word.is_empty() {
            // Trailing spaces at the end of `text`: keep if they fit on the
            // current line (or on an all-spaces line).
            if line_w == 0 && sp_len > 0 {
                let take = sp_len.min(max);
                line_start = sp_start;
                line_end = sp_start + take;
            }
            break;
        }

        if line_w == 0 {
            // Beginning of a line: preserve leading spaces if `sp + word` fits,
            // or as much of the leading spaces as fit before a long word.
            if sp_len + word_w <= max {
                line_start = sp_start;
                line_end = word_end;
                line_w = sp_len + word_w;
                continue;
            }
            if sp_len > 0 && sp_len < max && word_w <= max {
                // Indentation + word exceeds `max`, but word alone fits on next
                // line: keep indentation on current line if non-empty only when
                // it is the very first line, else drop the break space.
                if lines.is_empty() {
                    lines.push((sp_start, sp_end));
                }
                line_start = word_start;
                line_end = word_end;
                line_w = word_w;
                continue;
            }
            // Fall through to split an overlong word below.
        } else if line_w + sp_len + word_w <= max {
            line_end = word_end;
            line_w += sp_len + word_w;
            continue;
        } else {
            // Finish the current line (dropping the separating spaces between
            // lines) and put `word` on the next line.
            lines.push((line_start, line_end));
            line_start = word_start;
            if word_w <= max {
                line_end = word_end;
                line_w = word_w;
                continue;
            }
        }

        // `word` alone is wider than `max`: split it on grapheme boundaries.
        let mut g_start = word_start;
        let mut g_w = 0usize;
        for (rel, g) in word.grapheme_indices(true) {
            let abs = word_start + rel;
            let gw = width(g);
            if g_w > 0 && g_w + gw > max {
                lines.push((g_start, abs));
                g_start = abs;
                g_w = 0;
            }
            g_w += gw;
        }
        line_start = g_start;
        line_end = word_end;
        line_w = g_w;
    }

    if line_end > line_start || lines.is_empty() {
        lines.push((line_start, line_end));
    }
    lines
}

/// Splits `text` at word boundaries to fit `max` columns (the wrapping of the
/// reader, section 7.3). A word longer than a line is split across lines,
/// never cut: no text is lost.
pub fn wrap_line(text: &str, max: usize) -> Vec<String> {
    wrap_ranges(text, max).into_iter().map(|(a, b)| text[a..b].to_string()).collect()
}

/// `12,300`: a count with its thousands separated, as the app's status bar
/// writes them (English).
pub fn thousands(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// The offset forced by the tests (`i64::MIN`: none, the system's time zone).
static OFFSET_OVERRIDE: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(i64::MIN);

/// Forces the offset from UTC used for the dates (`None`: the system's time
/// zone again), so that the tests and the snapshots do not depend on the
/// machine's zone.
pub fn set_utc_offset(seconds: Option<i64>) {
    OFFSET_OVERRIDE.store(seconds.unwrap_or(i64::MIN), std::sync::atomic::Ordering::Relaxed);
}

/// The offset from UTC, in seconds, of the user's time zone at `ts`: the
/// dates are shown in local time, like the app (the core's timestamps are
/// UTC). The offset is asked at each date, since it changes with summer time.
///
/// Rust note: `localtime_r` is the C library's conversion, which reads the
/// system's time zone (`TZ` or `/etc/localtime`); `unsafe` because Rust
/// cannot check what a C function does with the pointers it is given.
pub fn utc_offset(ts: i64) -> i64 {
    let forced = OFFSET_OVERRIDE.load(std::sync::atomic::Ordering::Relaxed);
    if forced != i64::MIN {
        return forced;
    }
    let t: libc::time_t = ts as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    let ok = unsafe { !libc::localtime_r(&t, &mut tm).is_null() };
    if ok { tm.tm_gmtoff as i64 } else { 0 }
}

/// The Unix time of local midnight on a calendar day: the bound of a date
/// filter (`after 2026-11-01` starts at midnight here, not in London).
pub fn local_midnight(y: i64, m: u32, d: u32) -> i64 {
    local_midnight_with(y, m, d, utc_offset)
}

/// [`local_midnight`] with the zone given as a function, for the tests.
pub fn local_midnight_with(y: i64, m: u32, d: u32, offset: impl Fn(i64) -> i64) -> i64 {
    let utc = days_from_civil(y, m, d).saturating_mul(86_400);
    // The offset of that day (two passes settle a change of summer time).
    let first = utc.saturating_sub(offset(utc));
    utc.saturating_sub(offset(first))
}

/// Formats a Unix timestamp (seconds) the way the list shows dates, in a
/// fixed column: `07:30` today, `Nov 26` this year, `11/26/25` before — in
/// the user's time zone.
pub fn format_date(ts: i64, now: i64) -> String {
    format_date_at(ts, now, utc_offset(ts), utc_offset(now))
}

/// [`format_date`] with the offsets given: the pure part, tested alone.
pub fn format_date_at(ts: i64, now: i64, offset: i64, now_offset: i64) -> String {
    let local = ts.saturating_add(offset);
    let (y, m, d) = civil_from_days(local.div_euclid(86_400));
    let (ny, nm, nd) = civil_from_days(now.saturating_add(now_offset).div_euclid(86_400));
    if (y, m, d) == (ny, nm, nd) {
        let secs = local.rem_euclid(86_400);
        format!("{:02}:{:02}", secs / 3600, (secs % 3600) / 60)
    } else if y == ny {
        format!("{} {:>2}", MONTHS_EN[(m - 1) as usize], d)
    } else {
        format!("{m:02}/{d:02}/{:02}", y.rem_euclid(100))
    }
}

/// Formats a timestamp for the reader's header: `Nov 25, 2026 · 14:32`.
pub fn format_date_time(ts: i64) -> String {
    format_date_time_at(ts, utc_offset(ts))
}

/// [`format_date_time`] with the offset given.
pub fn format_date_time_at(ts: i64, offset: i64) -> String {
    let local = ts.saturating_add(offset);
    let (y, m, d) = civil_from_days(local.div_euclid(86_400));
    let secs = local.rem_euclid(86_400);
    format!("{} {}, {y:04} · {:02}:{:02}", MONTHS_EN[(m - 1) as usize], d, secs / 3600, (secs % 3600) / 60)
}

const MONTHS_EN: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// The inverse of `civil_from_days`: days since 1970-01-01 for a civil date
/// (Howard Hinnant's algorithm).
pub fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y.saturating_sub(1) } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m as i64 + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era.saturating_mul(146_097).saturating_add(doe - 719_468)
}

/// A size in bytes, as shown for an attachment (section 7.3).
pub fn human_size(size: i64) -> String {
    let size = size.max(0);
    if size >= 1_000_000_000 {
        format!("{:.1} GB", size as f64 / 1_000_000_000.0)
    } else if size >= 1_000_000 {
        format!("{:.1} MB", size as f64 / 1_000_000.0)
    } else if size >= 1_000 {
        format!("{:.1} kB", size as f64 / 1_000.0)
    } else {
        format!("{size} B")
    }
}

/// Days since 1970-01-01 to (year, month, day), UTC (Howard Hinnant's
/// algorithm, valid for the whole proleptic Gregorian calendar).
pub fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z.saturating_add(719_468);
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn widths_count_columns_not_chars() {
        assert_eq!(width("abc"), 3);
        assert_eq!(width("héllo"), 5);
        assert_eq!(width("日本語"), 6);
        assert_eq!(width("📎"), 2);
    }

    #[test]
    fn truncation_ends_with_an_ellipsis_and_fits() {
        assert_eq!(truncate("hello", 10), "hello");
        assert_eq!(truncate("hello world", 8), "hello w…");
        assert_eq!(width(&truncate("hello world", 8)), 8);
        assert_eq!(width(&truncate("日本語です", 5)), 5);
        assert_eq!(truncate("abc", 0), "");
        assert_eq!(truncate("abc", 1), "…");
        // A wide emoji cannot fill the last column exactly: the cut still fits.
        assert!(width(&truncate("📎📎📎", 4)) <= 4);
        assert!(truncate("📎📎📎", 4).ends_with('…'));
        // Multi-codepoint VS16 emoji (e.g. U+2764 + U+FE0F) must terminate
        // cleanly and never split the grapheme cluster or hang.
        for sample in ["❤️x", "A ❤️ world", "⚠️⚠️⚠️", "☀️ hello", "e\u{0301}x"] {
            for max in 0..=8 {
                let cut = truncate(sample, max);
                assert!(width(&cut) <= max, "{sample:?} at {max} -> {cut:?}");
            }
        }
    }

    #[test]
    fn sanitization_strips_controls_and_bidi_overrides() {
        assert_eq!(sanitize_inline("ok\x1b[31mred\x07\u{009B}2J\r\nnext\tend"), "ok[31mred2J next end");
        assert_eq!(sanitize_inline("invoice_\u{202E}fdp.exe"), "invoice_fdp.exe");
        assert_eq!(sanitize_line("a\tb\x1b]52;c;xx\x07"), "a   b]52;c;xx");
    }

    #[test]
    fn padding_lines_columns_up() {
        assert_eq!(pad("ab", 5), "ab   ");
        assert_eq!(width(&pad("日本", 5)), 5);
    }

    #[test]
    fn wrapping_keeps_every_word_indentation_and_cuts_the_long_ones() {
        assert_eq!(wrap_line("hello world", 5), vec!["hello", "world"]);
        // Leading indentation is preserved (code blocks, indented replies).
        assert_eq!(wrap_line("    indented code", 20), vec!["    indented code"]);
        // A word longer than the line goes on several lines, nothing lost.
        assert_eq!(wrap_line("a supercalifragilistic word", 10), vec!["a", "supercalif", "ragilistic", "word"]);
        assert_eq!(wrap_line("https://example.com/a/very/long/path", 12).concat(), "https://example.com/a/very/long/path");
        assert!(wrap_line("日本語日本語", 5).iter().all(|l| width(l) <= 5));
        assert_eq!(wrap_line("", 10), vec![""]);
        assert_eq!(wrap_line("one two", 40), vec!["one two"]);
    }

    #[test]
    fn dates_are_english_and_local() {
        // 2026-11-26 07:30:45 UTC.
        let ts: i64 = 1_795_678_245;
        assert_eq!(civil_from_days(ts.div_euclid(86_400)), (2026, 11, 26));
        assert_eq!(format_date_at(ts, ts, 0, 0), "07:30");
        assert_eq!(format_date_at(ts, ts + 86_400, 0, 0), "Nov 26");
        assert_eq!(format_date_at(ts - 400 * 86_400, ts, 0, 0), "10/22/25"); // an older year
        // Years 2000..=2009 keep their leading zero.
        let y2005 = days_from_civil(2005, 11, 26) * 86_400;
        assert_eq!(format_date_at(y2005, ts, 0, 0), "11/26/05");
        assert_eq!(format_date_time_at(ts, 0), "Nov 26, 2026 · 07:30");
        // In Paris (UTC+1 in November) the same instant is 08:30.
        assert_eq!(format_date_at(ts, ts, 3600, 3600), "08:30");
        assert_eq!(format_date_time_at(ts, 3600), "Nov 26, 2026 · 08:30");
        // 23:30 UTC on the 25th is already the 26th in Paris: "today".
        let late = 1_795_649_400; // 2026-11-25 23:30 UTC
        assert_eq!(format_date_at(late, ts, 3600, 3600), "00:30");
        assert_eq!(format_date_at(late, ts, 0, 0), "Nov 25");
        // Epoch itself: 1970-01-01.
        assert_eq!(civil_from_days(0), (1970, 1, 1));
    }

    #[test]
    fn local_midnight_follows_the_offset() {
        let day = days_from_civil(2026, 11, 26) * 86_400;
        assert_eq!(local_midnight_with(2026, 11, 26, |_| 3600), day - 3600);
        assert_eq!(local_midnight_with(2026, 11, 26, |_| 0), day);
        assert_eq!(local_midnight_with(2026, 11, 26, |_| -5 * 3600), day + 5 * 3600);
    }

    #[test]
    fn counts_and_sizes_format_cleanly() {
        assert_eq!(thousands(0), "0");
        assert_eq!(thousands(999), "999");
        assert_eq!(thousands(12_300), "12,300");
        assert_eq!(thousands(1_044_829), "1,044,829");
        assert_eq!(human_size(-5), "0 B");
        assert_eq!(human_size(512), "512 B");
        assert_eq!(human_size(12_500), "12.5 kB");
        assert_eq!(human_size(2_500_000), "2.5 MB");
        assert_eq!(human_size(1_500_000_000), "1.5 GB");
    }
}
