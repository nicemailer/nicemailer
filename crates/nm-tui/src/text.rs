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

/// Splits `text` at word boundaries to fit `max` columns (the wrapping of the
/// reader, section 7.3). A word longer than a line is split across lines,
/// never cut: no text is lost.
pub fn wrap_line(text: &str, max: usize) -> Vec<String> {
    let max = max.max(1);
    let mut lines = Vec::new();
    let mut current = String::new();
    let mut used = 0;
    for word in text.split(' ') {
        let w = width(word);
        if used > 0 && used + 1 + w > max {
            lines.push(std::mem::take(&mut current));
            used = 0;
        }
        if w > max {
            // A word longer than the line: as many full lines as it takes.
            if used > 0 {
                lines.push(std::mem::take(&mut current));
                used = 0;
            }
            for ch in word.chars() {
                let cw = width(ch.encode_utf8(&mut [0; 4]));
                if used + cw > max && used > 0 {
                    lines.push(std::mem::take(&mut current));
                    used = 0;
                }
                current.push(ch);
                used += cw;
            }
            continue;
        }
        if used > 0 {
            current.push(' ');
            used += 1;
        }
        current.push_str(word);
        used += w;
    }
    if !current.is_empty() || lines.is_empty() {
        lines.push(current);
    }
    lines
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
    let utc = days_from_civil(y, m, d) * 86_400;
    // The offset of that day (two passes settle a change of summer time).
    let first = utc - offset(utc);
    utc - offset(first)
}

/// Formats a Unix timestamp (seconds) the way the list shows dates, in a
/// fixed column: `07:30` today, `Nov 26` this year, `11/26/25` before — in
/// the user's time zone.
pub fn format_date(ts: i64, now: i64) -> String {
    format_date_at(ts, now, utc_offset(ts), utc_offset(now))
}

/// [`format_date`] with the offsets given: the pure part, tested alone.
pub fn format_date_at(ts: i64, now: i64, offset: i64, now_offset: i64) -> String {
    let local = ts + offset;
    let (y, m, d) = civil_from_days(local.div_euclid(86_400));
    let (ny, nm, nd) = civil_from_days((now + now_offset).div_euclid(86_400));
    if (y, m, d) == (ny, nm, nd) {
        let secs = local.rem_euclid(86_400);
        format!("{:02}:{:02}", secs / 3600, (secs % 3600) / 60)
    } else if y == ny {
        format!("{} {:>2}", MONTHS_EN[(m - 1) as usize], d)
    } else {
        format!("{m:02}/{d:02}/{}", y % 100)
    }
}

/// Formats a timestamp for the reader's header: `Nov 25, 2026 · 14:32`.
pub fn format_date_time(ts: i64) -> String {
    format_date_time_at(ts, utc_offset(ts))
}

/// [`format_date_time`] with the offset given.
pub fn format_date_time_at(ts: i64, offset: i64) -> String {
    let local = ts + offset;
    let (y, m, d) = civil_from_days(local.div_euclid(86_400));
    let secs = local.rem_euclid(86_400);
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
    fn counts_have_their_thousands_separated() {
        assert_eq!(thousands(0), "0");
        assert_eq!(thousands(999), "999");
        assert_eq!(thousands(12_300), "12,300");
        assert_eq!(thousands(1_044_829), "1,044,829");
    }
}
