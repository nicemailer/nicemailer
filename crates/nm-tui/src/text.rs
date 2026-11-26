//! Display widths in terminal columns (`specifications/tui.md`, section 5.4):
//! accents, emoji and CJK must not shift the columns of the list, and a cut
//! text ends with `…`.

use unicode_width::UnicodeWidthStr;

/// The width of `text` in terminal columns.
pub fn width(text: &str) -> usize {
    UnicodeWidthStr::width(text)
}

/// `text` cut to at most `max` columns, ending with `…` when cut. `max` counts
/// columns, not characters: a two-column emoji costs two.
pub fn truncate(text: &str, max: usize) -> String {
    if width(text) <= max {
        return text.to_string();
    }
    if max == 0 {
        return String::new();
    }
    let ellipsis = "…";
    let mut out = String::new();
    let mut used = 0;
    for ch in text.chars() {
        let w = UnicodeWidthStr::width(ch.to_string().as_str());
        if used + w + width(ellipsis) > max {
            break;
        }
        used += w;
        out.push(ch);
    }
    out.push_str(ellipsis);
    // The loop above may have stopped early on a wide character; make sure
    // the result really fits.
    while width(&out) > max && out.pop().is_some() {
        out.push('…');
        // Replace the tail by a single ellipsis: pop until only it remains.
        if out.ends_with('…') && width(&out) <= max {
            break;
        }
    }
    out
}

/// `text` padded on the right with spaces to exactly `max` columns (cut with
/// `…` when longer), so the columns of a row line up.
pub fn pad(text: &str, max: usize) -> String {
    let cut = truncate(text, max);
    let mut out = cut;
    let missing = max.saturating_sub(width(&out));
    out.push_str(&" ".repeat(missing));
    out
}

/// Splits `text` at a word boundary to fit `max` columns; the rest is
/// returned too, for the wrapping of the reader (section 7.3).
pub fn wrap_line(text: &str, max: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut current = String::new();
    let mut used = 0;
    for word in text.split(' ') {
        let w = width(word);
        if used > 0 && used + 1 + w > max {
            lines.push(std::mem::take(&mut current));
            used = 0;
        }
        if w > max && used == 0 {
            // A word longer than the line is cut, not dropped.
            let piece = truncate(word, max);
            lines.push(piece);
            continue;
        }
        if used > 0 {
            current.push(' ');
            used += 1;
        }
        current.push_str(word);
        used += w;
    }
    if !current.is_empty() {
        lines.push(current);
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

/// Formats a Unix timestamp (seconds) the way the list shows dates, in a
/// fixed column: `07:30` today, `Nov 26` this year, `11/26/25` before. UTC,
/// like the core's timestamps; the TUI draws what the core gives.
pub fn format_date(ts: i64, now: i64) -> String {
    let (y, m, d) = civil_from_days(ts.div_euclid(86_400));
    let (ny, nm, nd) = civil_from_days(now.div_euclid(86_400));
    if (y, m, d) == (ny, nm, nd) {
        let secs = ts.rem_euclid(86_400);
        format!("{:02}:{:02}", secs / 3600, (secs % 3600) / 60)
    } else if y == ny {
        format!("{} {:>2}", MONTHS_EN[(m - 1) as usize], d)
    } else {
        format!("{m:02}/{d:02}/{}", y % 100)
    }
}

/// Formats a timestamp for the reader's header: `Nov 25, 2026 · 14:32`.
pub fn format_date_time(ts: i64) -> String {
    let (y, m, d) = civil_from_days(ts.div_euclid(86_400));
    let secs = ts.rem_euclid(86_400);
    format!("{} {}, {y:04} · {:02}:{:02}", MONTHS_EN[(m - 1) as usize], d, secs / 3600, (secs % 3600) / 60)
}

const MONTHS_EN: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// The inverse of `civil_from_days`: days since 1970-01-01 for a civil date
/// (Howard Hinnant's algorithm).
pub fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m as i64 + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// A size in bytes, as shown for an attachment (section 7.3).
pub fn human_size(size: i64) -> String {
    if size >= 1_000_000 {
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
    let z = z + 719_468;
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
        // A wide emoji cannot fill the last column exactly: the cut still fits.
        assert!(width(&truncate("📎📎📎", 4)) <= 4);
        assert!(truncate("📎📎📎", 4).ends_with('…'));
    }

    #[test]
    fn padding_lines_columns_up() {
        assert_eq!(pad("ab", 5), "ab   ");
        assert_eq!(width(&pad("日本", 5)), 5);
    }

    #[test]
    fn wrapping_keeps_every_word_and_cuts_the_long_ones() {
        assert_eq!(wrap_line("hello world", 5), vec!["hello", "world"]);
        assert_eq!(wrap_line("a supercalifragilistic word", 10), vec!["a", "supercali…", "word"]);
        assert_eq!(wrap_line("", 10), vec![""]);
        assert_eq!(wrap_line("one two", 40), vec!["one two"]);
    }

    #[test]
    fn dates_are_english_and_utc() {
        // 2026-11-26 07:30:45 UTC.
        let ts: i64 = 1_795_678_245;
        assert_eq!(civil_from_days(ts.div_euclid(86_400)), (2026, 11, 26));
        assert_eq!(format_date(ts, ts), "07:30");
        assert_eq!(format_date(ts, ts + 86_400), "Nov 26");
        assert_eq!(format_date(ts - 400 * 86_400, ts), "10/22/25"); // an older year
        assert_eq!(format_date_time(ts), "Nov 26, 2026 · 07:30");
        // Epoch itself: 1970-01-01.
        assert_eq!(civil_from_days(0), (1970, 1, 1));
    }
}
