//! The attribute selector (`f`, `specifications/ui.md`, « Sélecteur
//! d'attributs »): the rows of the selector, their ranking by the typed
//! query, and the commit of a typed value into the `ThreadFilter` sent to
//! the core. The filter itself is the core's `ThreadFilter`, sent as it is
//! (the app does no more: `AppModel.filterParameters`); nothing is
//! recomputed here (specifications/tui.md, section 8.3).
//!
//! Tags and groups are not part of the v1 (section 4, "Exclus de la v1"):
//! the selector has no Tag… / Group… rows.

use nm_api::ThreadFilter;

use crate::text::civil_from_days;

/// One attribute of the selector that takes a value in a line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttrField {
    From,
    To,
    Text,
    Subject,
    /// `after` / `before`: the two bounds of "Conversation date…".
    After,
    Before,
    /// The two bounds of "Mail date…".
    MailAfter,
    MailBefore,
}

impl AttrField {
    pub fn key(self) -> &'static str {
        match self {
            AttrField::From => "from",
            AttrField::To => "to",
            AttrField::Text => "text",
            AttrField::Subject => "subject",
            AttrField::After => "after",
            AttrField::Before => "before",
            AttrField::MailAfter => "mail_after",
            AttrField::MailBefore => "mail_before",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            AttrField::From => "From…",
            AttrField::To => "To…",
            AttrField::Text => "Text…",
            AttrField::Subject => "Subject…",
            AttrField::After => "Conversation date after…",
            AttrField::Before => "Conversation date before…",
            AttrField::MailAfter => "Mail date after…",
            AttrField::MailBefore => "Mail date before…",
        }
    }
    /// The hidden words that find the row when typing (ui.md, « Accès au
    /// clavier »), in English: the TUI is English-only in v1.
    pub fn hidden(self) -> &'static str {
        match self {
            AttrField::From => "from sender author",
            AttrField::To => "to cc recipient copy",
            AttrField::Text => "text body words content",
            AttrField::Subject => "subject title object",
            AttrField::After | AttrField::Before => "date conversation when period",
            AttrField::MailAfter | AttrField::MailBefore => "date mail message when",
        }
    }
}

/// One yes / no attribute of the selector, as a `ThreadFilter` field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flag {
    Seen,
    Flagged,
    Attachments,
    Answered,
    Conversation,
    Human,
}

impl Flag {
    pub fn key(self) -> &'static str {
        match self {
            Flag::Seen => "seen",
            Flag::Flagged => "flagged",
            Flag::Attachments => "attachments",
            Flag::Answered => "answered",
            Flag::Conversation => "conversation",
            Flag::Human => "human",
        }
    }
    /// The two labels of the pair, as (when the attribute is true, when it
    /// is false) — `seen = true` is "Read" (ui.md, « Sélecteur d'attributs »:
    /// a pair shows the logic of the menu).
    pub fn pair(self) -> (&'static str, &'static str) {
        match self {
            Flag::Seen => ("Read", "Unread"),
            Flag::Flagged => ("Flagged", "Not flagged"),
            Flag::Attachments => ("With attachments", "Without attachments"),
            Flag::Answered => ("With my reply", "Without my reply"),
            Flag::Conversation => ("Conversations", "Single mails"),
            Flag::Human => ("Human", "Robot"),
        }
    }
    pub fn hidden(self) -> &'static str {
        match self {
            Flag::Seen => "unread read lu",
            Flag::Flagged => "flag drapeau star",
            Flag::Attachments => "attachment file joined pièce",
            Flag::Answered => "answered replied répondu",
            Flag::Conversation => "thread several conversation",
            Flag::Human => "person people humain robot machine",
        }
    }
    fn get(self, f: &ThreadFilter) -> Option<bool> {
        match self {
            Flag::Seen => f.seen,
            Flag::Flagged => f.flagged,
            Flag::Attachments => f.attachments,
            Flag::Answered => f.answered,
            Flag::Conversation => f.conversation,
            Flag::Human => f.human,
        }
    }
    fn set(self, f: &mut ThreadFilter, v: Option<bool>) {
        match self {
            Flag::Seen => f.seen = v,
            Flag::Flagged => f.flagged = v,
            Flag::Attachments => f.attachments = v,
            Flag::Answered => f.answered = v,
            Flag::Conversation => f.conversation = v,
            Flag::Human => f.human = v,
        }
    }
}

/// Toggles a yes / no attribute: choosing the value already set removes the
/// attribute (as the app: the same row chooses and unchooses).
pub fn toggle_flag(f: &mut ThreadFilter, flag: Flag, value: bool) {
    let new = if flag.get(f) == Some(value) { None } else { Some(value) };
    flag.set(f, new);
}

/// Folds a label or a query for the ranking: lowercase, without accents
/// (including NFD combining diacritics from macOS pastes), so the ranking
/// ignores case and accents (ui.md, « Accès au clavier »).
pub fn fold(s: &str) -> String {
    s.chars()
        .filter(|&c| !('\u{0300}'..='\u{036F}').contains(&c))
        .flat_map(|c| c.to_lowercase())
        .map(|c| match c {
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => 'a',
            'ç' => 'c',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'ì' | 'í' | 'î' | 'ï' => 'i',
            'ñ' => 'n',
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' => 'o',
            'ù' | 'ú' | 'û' | 'ü' => 'u',
            'ý' | 'ÿ' => 'y',
            other => other,
        })
        .collect()
}

/// Strips the status-marker prefix (`"• "`, `"− "`, or leading spaces) that
/// [`attribute_rows`] puts in front of a row label, so ranking matches the
/// label itself.
fn strip_row_prefix(label: &str) -> &str {
    let trimmed = label.trim_start();
    trimmed
        .strip_prefix("• ")
        .or_else(|| trimmed.strip_prefix("− "))
        .unwrap_or(trimmed)
        .trim()
}

/// The rank of a row for a query, `None` when the query does not match. The
/// four rules of ui.md, « Accès au clavier », best first: the label starts
/// with the query; each typed word starts a word of the label; the typed
/// letters are the initials of the label's words (one typed word of at least
/// two letters); each typed word appears anywhere in the label (label and
/// hidden words).
pub fn rank(label: &str, hidden: &str, query: &str) -> Option<u8> {
    let q = fold(query.trim());
    if q.is_empty() {
        return Some(0);
    }
    let label = strip_row_prefix(label);
    let l = fold(label);
    let all = format!("{l} {}", fold(hidden));
    let qwords: Vec<&str> = q.split_whitespace().collect();
    if l.starts_with(&q) {
        return Some(1);
    }
    let lwords: Vec<&str> = l.split_whitespace().collect();
    if qwords.iter().all(|qw| lwords.iter().any(|lw| lw.starts_with(qw))) {
        return Some(2);
    }
    if qwords.len() == 1 && qwords[0].chars().count() >= 2 {
        let initials: String = lwords.iter().filter_map(|w| w.chars().next()).collect();
        if initials.starts_with(qwords[0]) {
            return Some(3);
        }
    }
    if qwords.iter().all(|qw| all.contains(qw)) {
        return Some(4);
    }
    None
}

/// The rows of the attribute selector: (label shown, action). Flag pairs
/// first, then the value fields, then "Clear all attributes" when a filter is
/// active (ui.md: the pairs, each line starting with a capital, and the clear
/// line after a separator). Rows are sorted by rank when a query is typed,
/// stable otherwise.
pub fn attribute_rows(filter: &ThreadFilter, query: &str) -> Vec<(String, String)> {
    let mut rows: Vec<(String, String)> = Vec::new();
    let flags = [Flag::Seen, Flag::Flagged, Flag::Attachments, Flag::Answered, Flag::Conversation, Flag::Human];
    for flag in flags {
        let (when_true, when_false) = flag.pair();
        let cur = flag.get(filter);
        // The active value of the pair is marked `•`, the opposite `−`.
        let (true_label, false_label) = match cur {
            Some(true) => (format!("• {when_true}"), format!("  {when_false}")),
            Some(false) => (format!("  {when_true}"), format!("− {when_false}")),
            None => (format!("  {when_true}"), format!("  {when_false}")),
        };
        rows.push((true_label, format!("attr.toggle.{}.true", flag.key())));
        rows.push((false_label, format!("attr.toggle.{}.false", flag.key())));
    }
    for field in [
        AttrField::From,
        AttrField::To,
        AttrField::Text,
        AttrField::Subject,
        AttrField::After,
        AttrField::Before,
        AttrField::MailAfter,
        AttrField::MailBefore,
    ] {
        rows.push((format!("  {}", field.label()), format!("attr.edit.{}", field.key())));
    }
    if !filter.is_empty() {
        rows.push(("  Clear all attributes".to_string(), "attr.clear".to_string()));
    }
    if query.trim().is_empty() {
        return rows;
    }
    let hidden_of = |action: &str| -> String {
        if let Some(rest) = action.strip_prefix("attr.toggle.") {
            let key = rest.split('.').next().unwrap_or("");
            flags.iter().find(|f| f.key() == key).map(|f| f.hidden().to_string()).unwrap_or_default()
        } else if let Some(key) = action.strip_prefix("attr.edit.") {
            [
                AttrField::From,
                AttrField::To,
                AttrField::Text,
                AttrField::Subject,
                AttrField::After,
                AttrField::Before,
                AttrField::MailAfter,
                AttrField::MailBefore,
            ]
            .iter()
            .find(|f| f.key() == key)
            .map(|f| f.hidden().to_string())
            .unwrap_or_default()
        } else {
            String::new()
        }
    };
    let mut ranked: Vec<(u8, usize, (String, String))> = rows
        .into_iter()
        .enumerate()
        .filter_map(|(i, (label, action))| rank(&label, &hidden_of(&action), query).map(|r| (r, i, (label, action))))
        .collect();
    ranked.sort_by_key(|(r, i, _)| (*r, *i));
    ranked.into_iter().map(|(_, _, row)| row).collect()
}

/// Pushes `v` into `list` if no case-insensitive match is already present.
fn push_unique_ci(list: &mut Vec<String>, v: &str) {
    if !list.iter().any(|existing| existing.eq_ignore_ascii_case(v)) {
        list.push(v.to_string());
    }
}

/// Commits a typed value into the filter, per field (ui.md, « Sélecteur
/// d'attributs »): from / to append a value (`-value` excludes it, into
/// `not_from` / `not_to`); text / subject replace (empty clears); the dates
/// set their bound (respecting an explicit `before ` / `after ` prefix, or
/// clearing on empty input). Returns an error message when the value cannot
/// be read.
pub fn commit_value(filter: &mut ThreadFilter, field: &str, value: &str) -> Result<(), String> {
    let value = value.trim();
    match field {
        "from" | "to" => {
            if value.is_empty() {
                return Err("Empty value".to_string());
            }
            let (neg, v) = match value.strip_prefix('-') {
                Some(rest) => (true, rest.trim()),
                None => (false, value),
            };
            if v.is_empty() {
                return Err("Empty value".to_string());
            }
            if field == "from" {
                if neg {
                    push_unique_ci(&mut filter.not_from, v);
                } else {
                    push_unique_ci(&mut filter.from, v);
                }
            } else if neg {
                push_unique_ci(&mut filter.not_to, v);
            } else {
                push_unique_ci(&mut filter.to, v);
            }
            Ok(())
        }
        "text" => {
            filter.text = (!value.is_empty()).then(|| value.to_string());
            Ok(())
        }
        "subject" => {
            filter.subject = (!value.is_empty()).then(|| value.to_string());
            Ok(())
        }
        "after" | "before" | "mail_after" | "mail_before" => {
            if value.is_empty() {
                match field {
                    "after" => filter.after = None,
                    "before" => filter.before = None,
                    "mail_after" => filter.mail_after = None,
                    "mail_before" => filter.mail_before = None,
                    _ => unreachable!(),
                }
                return Ok(());
            }
            let (explicit_bound, unix) =
                parse_date_bound_explicit(value).ok_or_else(|| format!("Not a date: {value} (YYYY-MM-DD, after YYYY-MM-DD, or before YYYY-MM-DD)"))?;
            let is_before = explicit_bound.unwrap_or(matches!(field, "before" | "mail_before"));
            let slot = match (matches!(field, "mail_after" | "mail_before"), is_before) {
                (false, false) => &mut filter.after,
                (false, true) => &mut filter.before,
                (true, false) => &mut filter.mail_after,
                (true, true) => &mut filter.mail_before,
            };
            *slot = Some(unix);
            Ok(())
        }
        _ => Err(format!("Unknown attribute {field}")),
    }
}

/// Parses one date bound: `after 2026-10-01`, `before 2026-10-01`, or a bare
/// `2026-10-01` (read as "after", the lower bound of the interval, ui.md,
/// « Deux critères de date »). Returns `(is_before, Unix time at local midnight)`.
/// The v1 reads ISO dates only; the app's full grammar (durations, regional
/// orders) stays in the app.
pub fn parse_date_bound(s: &str) -> Option<(bool, i64)> {
    let (bound, unix) = parse_date_bound_explicit(s)?;
    Some((bound.unwrap_or(false), unix))
}

/// Like [`parse_date_bound`], returning `Some(true)` for an explicit `before`
/// prefix, `Some(false)` for an explicit `after` prefix, and `None` for a bare
/// ISO date.
fn parse_date_bound_explicit(s: &str) -> Option<(Option<bool>, i64)> {
    let s = s.trim();
    let lower = s.to_lowercase();
    let (bound, rest) = if let Some(prefix_len) = ["before ", "avant "].iter().find_map(|p| lower.starts_with(p).then_some(p.len())) {
        (Some(true), s[prefix_len..].trim())
    } else if let Some(prefix_len) = ["after ", "après ", "apres "].iter().find_map(|p| lower.starts_with(p).then_some(p.len())) {
        (Some(false), s[prefix_len..].trim())
    } else {
        (None, s)
    };
    let (y, m, d) = parse_iso_date(rest)?;
    // Local midnight: a day of the user's calendar, as in the app.
    Some((bound, crate::text::local_midnight(y, m, d)))
}

/// `YYYY-MM-DD` (also `/` or `.` separators), a real calendar day in `1..=9999`
/// (preventing integer overflow in Unix timestamp conversion).
pub fn parse_iso_date(s: &str) -> Option<(i64, u32, u32)> {
    let parts: Vec<&str> = s.split(['-', '/', '.']).collect();
    if parts.len() != 3 {
        return None;
    }
    let y: i64 = parts[0].parse().ok()?;
    let m: u32 = parts[1].parse().ok()?;
    let d: u32 = parts[2].parse().ok()?;
    if !(1..=9999).contains(&y) || !(1..=12).contains(&m) || d < 1 || d > days_in_month(y, m) {
        return None;
    }
    Some((y, m, d))
}

fn is_leap(y: i64) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

fn days_in_month(y: i64, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap(y) {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

/// The chips of the status bar (ui.md, « Sélecteur d'attributs »: the
/// pastilles keep the lowercase), one per active attribute, in English
/// (`specifications/tui.md`, section 2, principle 5).
pub fn chips(filter: &ThreadFilter) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(v) = filter.seen {
        out.push(if v { "read".into() } else { "unread".into() });
    }
    if let Some(v) = filter.flagged {
        out.push(if v { "flagged".into() } else { "not flagged".into() });
    }
    if let Some(v) = filter.attachments {
        out.push(if v { "attachments".into() } else { "no attachments".into() });
    }
    if let Some(v) = filter.answered {
        out.push(if v { "my reply".into() } else { "no reply".into() });
    }
    if let Some(v) = filter.conversation {
        out.push(if v { "conversations".into() } else { "single mails".into() });
    }
    if let Some(v) = filter.human {
        out.push(if v { "human".into() } else { "robot".into() });
    }
    for v in &filter.from {
        out.push(format!("from: {v}"));
    }
    for v in &filter.not_from {
        out.push(format!("not from: {v}"));
    }
    for v in &filter.to {
        out.push(format!("to: {v}"));
    }
    for v in &filter.not_to {
        out.push(format!("not to: {v}"));
    }
    if let Some(v) = &filter.text {
        out.push(format!("text: {v}"));
    }
    if let Some(v) = &filter.subject {
        out.push(format!("subject: {v}"));
    }
    if let Some(v) = filter.after {
        out.push(format!("after {}", iso_date(v)));
    }
    if let Some(v) = filter.before {
        out.push(format!("before {}", iso_date(v)));
    }
    if let Some(v) = filter.mail_after {
        out.push(format!("mail after {}", iso_date(v)));
    }
    if let Some(v) = filter.mail_before {
        out.push(format!("mail before {}", iso_date(v)));
    }
    out
}

/// `YYYY-MM-DD` of a Unix time (in the user's local calendar), for the chips.
pub fn iso_date(unix: i64) -> String {
    let days = unix.saturating_add(crate::text::utc_offset(unix)).div_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::days_from_civil;

    #[test]
    fn ranking_follows_the_four_rules_of_the_app() {
        // 1. the label starts with the query.
        assert_eq!(rank("Unread", "", "un"), Some(1));
        // Active-flag markers (`• `, `− `) do not degrade prefix or initials ranking.
        assert_eq!(rank("− Unread", "", "un"), Some(1));
        assert_eq!(rank("− Not flagged", "flag", "nf"), Some(3));
        assert_eq!(rank("• With attachments", "file", "wa"), Some(3));
        // Whitespace-only query behaves like empty query.
        assert_eq!(rank("Unread", "", "   "), Some(0));
        // 2. each typed word starts a word of the label, any order.
        assert_eq!(rank("Without attachments", "", "attachments without"), Some(2));
        // 3. initials, one typed word of at least two letters.
        assert_eq!(rank("Not flagged", "flag drapeau", "nf"), Some(3));
        // 4. each typed word appears anywhere (hidden words included).
        assert_eq!(rank("From…", "from sender", "fro"), Some(1));
        assert_eq!(rank("From…", "from sender", "send"), Some(4));
        assert_eq!(rank("From…", "from sender", "zzz"), None);
        // Case and accents (NFC and NFD) are ignored.
        assert_eq!(rank("Pièce jointe", "", "PIECE"), Some(1));
        assert_eq!(rank("Pie\u{0300}ce jointe", "", "piece"), Some(1));
    }

    #[test]
    fn attribute_rows_mark_the_active_pair() {
        let mut f = ThreadFilter::default();
        let rows = attribute_rows(&f, "");
        assert!(rows.iter().any(|(_, a)| a == "attr.toggle.seen.true"));
        assert!(!rows.iter().any(|(_, a)| a == "attr.clear"));
        f.seen = Some(false);
        let rows = attribute_rows(&f, "");
        let (label, _) = rows.iter().find(|(_, a)| a == "attr.toggle.seen.false").unwrap();
        assert!(label.starts_with('−'), "the active opposite is marked: {label}");
        assert!(rows.iter().any(|(_, a)| a == "attr.clear"));
        // A query sorts by rank: "un" finds Unread first even when active.
        let rows = attribute_rows(&f, "un");
        assert_eq!(rows[0].1, "attr.toggle.seen.false");
    }

    #[test]
    fn commit_values_into_the_filter() {
        let mut f = ThreadFilter::default();
        commit_value(&mut f, "from", "alice").unwrap();
        commit_value(&mut f, "from", "-@example.org").unwrap();
        commit_value(&mut f, "to", "bob").unwrap();
        commit_value(&mut f, "text", "invoice -quote").unwrap();
        commit_value(&mut f, "subject", "quote").unwrap();
        assert_eq!(f.from, vec!["alice".to_string()]);
        assert_eq!(f.not_from, vec!["@example.org".to_string()]);
        assert_eq!(f.to, vec!["bob".to_string()]);
        assert_eq!(f.text.as_deref(), Some("invoice -quote"));
        assert!(commit_value(&mut f, "from", "").is_err());
        // Case-insensitive duplicate is not added twice.
        commit_value(&mut f, "from", "ALICE").unwrap();
        assert_eq!(f.from.len(), 1);
        // Empty clears single-value attributes.
        commit_value(&mut f, "text", "").unwrap();
        assert_eq!(f.text, None);
    }

    #[test]
    fn date_bounds_parse_iso_dates_and_respect_prefixes() {
        // The tests read dates in UTC (every test that forces the zone
        // forces this same one).
        crate::text::set_utc_offset(Some(0));
        let (before, unix) = parse_date_bound("2026-10-01").unwrap();
        assert!(!before);
        assert_eq!(unix, days_from_civil(2026, 10, 1) * 86_400);
        // Case-insensitive prefix.
        let (b, u) = parse_date_bound("BEFORE 2026-10-01").unwrap();
        assert!(b && u == unix);
        // Out-of-range year is rejected without overflowing.
        assert!(parse_date_bound("999999999999999-01-01").is_none());
        assert!(parse_date_bound("0000-01-01").is_none());
        // 2026-02-30 is not a real day: no match.
        assert!(parse_date_bound("before 2026-02-30").is_none());
        assert!(parse_date_bound("after 2026-13-01").is_none());
        let (b, u) = parse_date_bound("before 1970-01-01").unwrap();
        assert!(b && u == 0);
        // Explicit `before` typed in `after` sets `before` instead of inverting.
        let mut f = ThreadFilter::default();
        commit_value(&mut f, "after", "before 2026-10-01").unwrap();
        assert_eq!(f.after, None);
        assert_eq!(f.before, Some(unix));
        // round trip through the chip
        assert_eq!(iso_date(days_from_civil(2026, 10, 1) * 86_400), "2026-10-01");
        assert_eq!(iso_date(0), "1970-01-01");
        assert_eq!(iso_date(-86_400), "1969-12-31");
    }

    #[test]
    fn toggle_flag_chooses_and_unchooses() {
        let mut f = ThreadFilter::default();
        toggle_flag(&mut f, Flag::Seen, false);
        assert_eq!(f.seen, Some(false));
        toggle_flag(&mut f, Flag::Seen, false);
        assert_eq!(f.seen, None);
        toggle_flag(&mut f, Flag::Seen, true);
        assert_eq!(f.seen, Some(true));
    }

    #[test]
    fn chips_list_the_active_attributes_in_english() {
        let mut f = ThreadFilter::default();
        assert!(chips(&f).is_empty());
        f.seen = Some(false);
        f.from.push("alice".into());
        f.not_from.push("bot".into());
        f.to.push("bob".into());
        f.not_to.push("list".into());
        f.after = Some(days_from_civil(2026, 10, 1) * 86_400);
        let c = chips(&f);
        assert!(c.contains(&"unread".to_string()));
        assert!(c.contains(&"from: alice".to_string()));
        assert!(c.contains(&"not from: bot".to_string()));
        assert!(c.contains(&"to: bob".to_string()));
        assert!(c.contains(&"not to: list".to_string()));
        assert!(c.contains(&"after 2026-10-01".to_string()));
    }
}
