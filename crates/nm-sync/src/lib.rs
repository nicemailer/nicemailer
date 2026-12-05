//! The configuration sync between Macs (`synchronisation-configuration.md`):
//! everything that depends neither on the database nor on the network.
//!
//! Each Mac drops small JSON documents in a folder of the IMAP server
//! (`nicemailer-sync`): *updates*, with its own recent changes, and from
//! time to time one *stock*, the merge of the older ones. This crate knows
//! how such a message is written and read ([`message`], [`subject`]), what
//! its JSON holds ([`document`]), how two documents merge ([`merge`]),
//! which entries are refused ([`check`]) and how a list of changes is cut
//! into updates ([`split`]). The engine (`nm-engine`) does the IMAP side,
//! the store (`nm-store`) reads and writes the database.
//!
//! The merge works on the JSON itself (`serde_json::Value`), not on typed
//! structs: a field or a section that this version does not know travels
//! untouched through a compaction, as the spec requires (section 4,
//! "Format du JSON"), and a typed view would have dropped it.

pub mod canonical;
pub mod check;
pub mod document;
pub mod merge;
pub mod message;
pub mod normalize;
pub mod split;
pub mod subject;

pub use document::Document;
pub use subject::{Kind, Subject};

/// Version of the format, written in the `X-NiceMailer-Config` header of
/// every message (`synchronisation-configuration.md`, section 4, "Les
/// messages"). A message of a higher version is still read, for the
/// sections this version knows, but the Mac no longer compacts (section 9).
pub const FORMAT: u32 = 1;

/// Most entries in one update (section 4).
pub const UPDATE_MAX_ENTRIES: usize = 100;
/// Most bytes of JSON in one update (section 4).
pub const UPDATE_MAX_BYTES: usize = 64 * 1024;
/// Most bytes of JSON in a stock (section 4).
pub const STOCK_MAX_BYTES: usize = 8 * 1024 * 1024;

/// How far past the server's `INTERNALDATE` of its message a date may be
/// before it is refused as being in the future (section 5, "Dates").
pub const FUTURE_TOLERANCE_SECS: i64 = 300;

/// Most characters of an author name (`config_sync_author`).
pub const AUTHOR_MAX_CHARS: usize = 64;

/// Whether `name` can be an author: one line, no control character, no
/// space at either end, 1 to [`AUTHOR_MAX_CHARS`] characters. Underscores
/// are allowed: the author is all of the subject after the second `_`
/// (section 4, "Les messages").
pub fn valid_author(name: &str) -> bool {
    !name.is_empty()
        && name.trim() == name
        && name.chars().count() <= AUTHOR_MAX_CHARS
        && !name.chars().any(char::is_control)
}
