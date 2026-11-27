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
            AttrField::From => "from sender exp editor",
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

/// Folds a label or a query for the ranking: lowercase, without accents, so
/// the ranking ignores case and accents (ui.md, « Accès au clavier »).
pub fn fold(s: &str) -> String {
    s.chars()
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

/// The rank of a row for a query, `None` when the query does not match. The
/// four rules of ui.md, « Accès au clavier », best first: the label starts
/// with the query; each typed word starts a word of the label; the typed
/// letters are the initials of the label's words (one typed word of at least
/// two letters); each typed word appears anywhere in the label (label and
/// hidden words).
pub fn rank(label: &str, hidden: &str, query: &str) -> Option<u8> {
    let q = fold(query);
    if q.is_empty() {
        return Some(0);
    }
    // The rows carry a margin ("  Unread"); the ranking reads the label
    // without it.
    let label = label.trim();
    let text = format!("{label} {hidden}");
    let l = fold(label);
    let all = fold(&text);
    let qwords: Vec<&str> = q.split_whitespace().collect();
    if l.starts_with(&q) || all.starts_with(&q) {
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
    if query.is_empty() {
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

/// Commits a typed value into the filter, per field (ui.md, « Sélecteur
/// d'attributs »): from / to append a value (`-value` excludes it, into
/// `not_from` / `not_to`); text / subject replace; the dates set their bound.
/// Returns an error message when the value cannot be read.
pub fn commit_value(filter: &mut ThreadFilter, field: &str, value: &str) -> Result<(), String> {
    let value = value.trim();
    if value.is_empty() {
        return Err("Empty value".to_string());
    }
    match field {
        "from" | "to" => {
            let (neg, v) = match value.strip_prefix('-') {
                Some(rest) => (true, rest.trim()),
                None => (false, value),
            };
            if v.is_empty() {
                return Err("Empty value".to_string());
            }
            if field == "from" {
                if neg {
                    if !filter.not_from.contains(&v.to_string()) {
                        filter.not_from.push(v.to_string());
                    }
                } else if !filter.from.contains(&v.to_string()) {
                    filter.from.push(v.to_string());
                }
            } else if neg {
                if !filter.not_to.contains(&v.to_string()) {
                    filter.not_to.push(v.to_string());
                }
            } else if !filter.to.contains(&v.to_string()) {
                filter.to.push(v.to_string());
            }
            Ok(())
        }
        "text" => {
            filter.text = Some(value.to_string());
            Ok(())
        }
        "subject" => {
            filter.subject = Some(value.to_string());
            Ok(())
        }
        "after" | "before" | "mail_after" | "mail_before" => {
            let (bound, unix) = parse_date_bound(value).ok_or_else(|| format!("Not a date: {value} (after YYYY-MM-DD / before YYYY-MM-DD)"))?;
            let slot = match (field, bound) {
                ("after", false) | ("after", true) => &mut filter.after,
                ("before", _) => &mut filter.before,
                ("mail_after", _) => &mut filter.mail_after,
                ("mail_before", _) => &mut filter.mail_before,
                _ => unreachable!(),
            };
            *slot = Some(unix);
            Ok(())
        }
        _ => Err(format!("Unknown attribute {field}")),
    }
}

/// Parses one date bound: `after 2026-10-01`, `before 2026-10-01`, or a bare
/// `2026-10-01` (read as "after", the lower bound of the interval, ui.md,
/// « Deux critères de date »). Returns (is_before, Unix time at 00:00 UTC).
/// The v1 reads ISO dates only; the app's full grammar (durations, regional
/// orders) stays in the app.
pub fn parse_date_bound(s: &str) -> Option<(bool, i64)> {
    let s = s.trim();
    let (is_before, rest) = match s.strip_prefix("before ").or_else(|| s.strip_prefix("avant ")) {
        Some(rest) => (true, rest.trim()),
        None => match s.strip_prefix("after ").or_else(|| s.strip_prefix("après ").or_else(|| s.strip_prefix("apres "))) {
            Some(rest) => (false, rest.trim()),
            None => (false, s),
        },
    };
    let (y, m, d) = parse_iso_date(rest)?;
    // Local midnight: a day of the user's calendar, as in the app.
    Some((is_before, crate::text::local_midnight(y, m, d)))
}

/// `YYYY-MM-DD` (also `/` or `.` separators), a real calendar day.
pub fn parse_iso_date(s: &str) -> Option<(i64, u32, u32)> {
    let parts: Vec<&str> = s.split(['-', '/', '.']).collect();
    if parts.len() != 3 {
        return None;
    }
    let y: i64 = parts[0].parse().ok()?;
    let m: u32 = parts[1].parse().ok()?;
    let d: u32 = parts[2].parse().ok()?;
    if !(1..=12).contains(&m) || d < 1 || d > days_in_month(y, m) {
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
/// pastilles keep the lowercase), one per active attribute.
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
        out.push(format!("de: {v}"));
    }
    for v in &filter.not_from {
        out.push(format!("not de: {v}"));
    }
    for v in &filter.to {
        out.push(format!("à: {v}"));
    }
    for v in &filter.not_to {
        out.push(format!("not à: {v}"));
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

/// `YYYY-MM-DD` of a Unix time (UTC), for the chips.
pub fn iso_date(unix: i64) -> String {
    // The day of the user's calendar the bound starts.
    let days = (unix + crate::text::utc_offset(unix)).div_euclid(86_400);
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
        // 2. each typed word starts a word of the label, any order.
        assert_eq!(rank("Without attachments", "", "attachments without"), Some(2));
        // 3. initials, one typed word of at least two letters.
        assert_eq!(rank("Unread", "", "un"), Some(1)); // starts with, actually
        assert_eq!(rank("Not flagged", "flag drapeau", "nf"), Some(3));
        // 4. each typed word appears anywhere (hidden words included).
        assert_eq!(rank("From…", "from sender exp", "fro"), Some(1));
        assert_eq!(rank("From…", "from sender exp", "send"), Some(4));
        assert_eq!(rank("From…", "from sender exp", "zzz"), None);
        // case and accents are ignored.
        assert_eq!(rank("Pièce jointe", "", "PIECE"), Some(1));
    }

    #[test]
    fn attribute_rows_mark_the_active_pair() {
        let mut f = ThreadFilter::default();
        let rows = attribute_rows(&f, "");
        assert!(rows.iter().any(|(_, a)| a == "attr.toggle.seen.true"));
        assert!(rows.iter().any(|(_, a)| a == "attr.clear") == false);
        f.seen = Some(false);
        let rows = attribute_rows(&f, "");
        let (label, _) = rows.iter().find(|(_, a)| a == "attr.toggle.seen.false").unwrap();
        assert!(label.starts_with('−'), "the active opposite is marked: {label}");
        assert!(rows.iter().any(|(_, a)| a == "attr.clear"));
        // A query sorts by rank: "un" finds Unread first.
        let rows = attribute_rows(&ThreadFilter::default(), "un");
        assert_eq!(rows[0].1, "attr.toggle.seen.false");
    }

    #[test]
    fn commit_values_into_the_filter() {
        let mut f = ThreadFilter::default();
        commit_value(&mut f, "from", "alice").unwrap();
        commit_value(&mut f, "from", "-@acme.fr").unwrap();
        commit_value(&mut f, "to", "bob").unwrap();
        commit_value(&mut f, "text", "facture -devis").unwrap();
        commit_value(&mut f, "subject", "devis").unwrap();
        assert_eq!(f.from, vec!["alice".to_string()]);
        assert_eq!(f.not_from, vec!["@acme.fr".to_string()]);
        assert_eq!(f.to, vec!["bob".to_string()]);
        assert_eq!(f.text.as_deref(), Some("facture -devis"));
        assert!(commit_value(&mut f, "from", "").is_err());
        // A duplicate is not added twice.
        commit_value(&mut f, "from", "alice").unwrap();
        assert_eq!(f.from.len(), 1);
    }

    #[test]
    fn date_bounds_parse_iso_dates() {
        // The tests read dates in UTC (every test that forces the zone
        // forces this same one).
        crate::text::set_utc_offset(Some(0));
        let (before, unix) = parse_date_bound("2026-10-01").unwrap();
        assert!(!before);
        assert_eq!(unix, days_from_civil(2026, 10, 1) * 86_400);
        // 2026-02-30 is not a real day: no match.
        assert!(parse_date_bound("before 2026-02-30").is_none());
        assert!(parse_date_bound("after 2026-13-01").is_none());
        let (b, u) = parse_date_bound("before 1970-01-01").unwrap();
        assert!(b && u == 0);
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
    fn chips_list_the_active_attributes() {
        let mut f = ThreadFilter::default();
        assert!(chips(&f).is_empty());
        f.seen = Some(false);
        f.from.push("alice".into());
        f.after = Some(days_from_civil(2026, 10, 1) * 86_400);
        let c = chips(&f);
        assert!(c.contains(&"unread".to_string()));
        assert!(c.contains(&"de: alice".to_string()));
        assert!(c.contains(&"after 2026-10-01".to_string()));
    }
}
