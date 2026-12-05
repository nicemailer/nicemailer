//! The subject of a sync message: `<timestamp>_<kind>_<author>`
//! (`synchronisation-configuration.md`, section 4, "Les messages"), for
//! example `1765000000_update_bob`.
//!
//! The timestamp and the kind never hold a `_`: the author is everything
//! after the second one, and may hold some itself
//! (`1765000000_update_jean_martin`). A non-ASCII author is written in
//! RFC 2047 encoded words like any subject ([`crate::message`]); here the
//! subject is already decoded.

use std::fmt;

/// Whether a message carries recent changes of one Mac, or the merge of
/// older ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Update,
    Stock,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Update => "update",
            Kind::Stock => "stock",
        }
    }

    pub fn parse(s: &str) -> Option<Kind> {
        match s {
            "update" => Some(Kind::Update),
            "stock" => Some(Kind::Stock),
            _ => None,
        }
    }

    /// Most bytes of JSON a message of this kind may hold (section 4).
    pub fn max_json_bytes(self) -> usize {
        match self {
            Kind::Update => crate::UPDATE_MAX_BYTES,
            Kind::Stock => crate::STOCK_MAX_BYTES,
        }
    }
}

/// A parsed subject.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Subject {
    /// When the message was made, Unix seconds UTC, by the clock of the Mac
    /// that wrote it.
    pub created_at: i64,
    pub kind: Kind,
    /// The `config_sync_author` of that Mac.
    pub author: String,
}

impl Subject {
    pub fn new(created_at: i64, kind: Kind, author: &str) -> Self {
        Subject { created_at, kind, author: author.to_string() }
    }

    /// Reads a decoded subject; `None` when it does not follow the model,
    /// and the message is then unreadable (section 9).
    pub fn parse(subject: &str) -> Option<Subject> {
        let (ts, rest) = subject.split_once('_')?;
        let (kind, author) = rest.split_once('_')?;
        // Digits only: `i64::from_str` would accept a sign.
        if ts.is_empty() || ts.len() > 12 || !ts.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let created_at: i64 = ts.parse().ok()?;
        let kind = Kind::parse(kind)?;
        if !crate::valid_author(author) {
            return None;
        }
        Some(Subject { created_at, kind, author: author.to_string() })
    }
}

/// Rust note: implementing `Display` gives the type a `to_string()` method
/// and lets `format!("{subject}")` write it.
impl fmt::Display for Subject {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}_{}_{}", self.created_at, self.kind.as_str(), self.author)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_author_is_everything_after_the_second_underscore() {
        let s = Subject::parse("1765000000_update_jean_martin").unwrap();
        assert_eq!(s, Subject::new(1_765_000_000, Kind::Update, "jean_martin"));
        assert_eq!(s.to_string(), "1765000000_update_jean_martin");
        let s = Subject::parse("1765000000_stock_Zoé Durand").unwrap();
        assert_eq!(s.author, "Zoé Durand");
        assert_eq!(s.kind, Kind::Stock);
    }

    #[test]
    fn subjects_off_the_model_are_refused() {
        for bad in [
            "",
            "1765000000",
            "1765000000_update",
            "1765000000_update_",
            "-1765000000_update_bob",
            "+1765000000_update_bob",
            "17650x0000_update_bob",
            "1765000000_Update_bob",
            "1765000000_patch_bob",
            "1765000000_update_ bob",
            "1765000000_update_bob\tx",
            "9999999999999_update_bob",
        ] {
            assert_eq!(Subject::parse(bad), None, "{bad:?}");
        }
        let long = format!("1_update_{}", "a".repeat(crate::AUTHOR_MAX_CHARS + 1));
        assert_eq!(Subject::parse(&long), None);
    }
}
