//! A sync message as it lies on the IMAP server
//! (`synchronisation-configuration.md`, section 4, "Les messages"): the
//! `X-NiceMailer-Config` header with the format version, the subject
//! `<timestamp>_<kind>_<author>`, a short text for whoever opens it in a
//! webmail, and the JSON as the attachment `nicemailer-config.json`.
//!
//! The message is never sent: the engine drops it in the folder with
//! `APPEND`. It still has a `From`, a `Date` and a `Message-ID`, as any mail
//! (RFC 5322), so that the webmails show it like one.

use std::fmt;

use mail_parser::MessageParser;
use nm_core::compose::{base64, rfc5322_date, unstructured};
use sha2::{Digest, Sha256};

use crate::document::Document;
use crate::subject::Subject;

/// The header that marks a sync message, with the format version as its
/// value. A message of the folder without it is not ours: ignored, never
/// deleted (section 4, "Le dossier").
pub const HEADER: &str = "X-NiceMailer-Config";

/// The name of the attachment that holds the JSON.
pub const ATTACHMENT: &str = "nicemailer-config.json";

/// Most bytes of a whole message: a stock at its largest, in base64 (4/3),
/// wrapped at 76 characters with `\r\n` (78/76), plus headers, text part,
/// and room for headers a server may add on `APPEND`. The engine checks
/// `RFC822.SIZE` before fetching anything bigger.
pub const MAX_MESSAGE_BYTES: usize = crate::STOCK_MAX_BYTES / 3 * 4 * 78 / 76 + 128 * 1024;

/// The `From` of every sync message: a name that says what it is, at a
/// domain that cannot exist (`.invalid`, RFC 2606), so that no reply can
/// ever leave.
const FROM: &str = "NiceMailer <sync@nicemailer.invalid>";

/// What the text part says, in English then French, for whoever finds the
/// message in a webmail.
const TEXT: &str = "This message holds settings that NiceMailer shares between the Macs that use this mailbox \
(screening decisions, folder roles, tags, contact groups, conversation titles). \
NiceMailer reads and replaces it by itself: please do not move or delete it. \
To stop sharing settings on every Mac, delete the nicemailer-sync folder.\r\n\
\r\n\
Ce message contient des réglages que NiceMailer partage entre les Mac qui utilisent cette boîte \
(décisions de tri, rôles des dossiers, tags, groupes de contacts, titres de conversation). \
NiceMailer le lit et le remplace lui-même : merci de ne pas le déplacer ni le supprimer. \
Pour arrêter le partage sur tous les Mac, supprimez le dossier nicemailer-sync.\r\n";

/// A message read from the folder.
#[derive(Debug, Clone, PartialEq)]
pub struct Message {
    pub subject: Subject,
    /// The version in [`HEADER`]; above [`crate::FORMAT`], this Mac reads
    /// the sections it knows and does not compact (section 9).
    pub format: u32,
    pub document: Document,
}

/// Why a message cannot be read. All but [`Unreadable::NotOurs`] are
/// logged; none is deleted (section 9).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unreadable {
    /// No [`HEADER`]: a message someone else put in the folder.
    NotOurs,
    TooBig,
    NotMime,
    BadVersion,
    BadSubject,
    NoAttachment,
    /// More JSON than its kind allows.
    JsonTooBig,
    BadJson(String),
}

impl fmt::Display for Unreadable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Unreadable::NotOurs => write!(f, "no {HEADER} header"),
            Unreadable::TooBig => write!(f, "message too big"),
            Unreadable::NotMime => write!(f, "not a MIME message"),
            Unreadable::BadVersion => write!(f, "invalid {HEADER} header"),
            Unreadable::BadSubject => write!(f, "subject off the model <timestamp>_<kind>_<author>"),
            Unreadable::NoAttachment => write!(f, "no {ATTACHMENT} attachment"),
            Unreadable::JsonTooBig => write!(f, "JSON too big"),
            Unreadable::BadJson(why) => write!(f, "{why}"),
        }
    }
}

/// The bytes of the message for `subject` and `doc`, ready for `APPEND`.
/// The same arguments give the same bytes: the boundary and the
/// `Message-ID` come from a hash of the content, not from chance.
pub fn build(subject: &Subject, doc: &Document) -> Vec<u8> {
    let json = doc.to_json();
    let mut hasher = Sha256::new();
    hasher.update(subject.to_string().as_bytes());
    hasher.update(json.as_bytes());
    let hash: String = hasher.finalize().iter().take(12).map(|b| format!("{b:02x}")).collect();
    let boundary = format!("=_nm_sync_{hash}");

    let mut out = String::with_capacity(json.len() * 4 / 3 + 2048);
    let mut header = |name: &str, value: &str| {
        out.push_str(name);
        out.push_str(": ");
        out.push_str(value);
        out.push_str("\r\n");
    };
    header("From", FROM);
    header("Subject", &unstructured(&subject.to_string()));
    header("Date", &rfc5322_date(subject.created_at, 0));
    header("Message-ID", &format!("<{}.{}.{hash}@nicemailer.invalid>", subject.created_at, subject.kind.as_str()));
    header(HEADER, &crate::FORMAT.to_string());
    header("MIME-Version", "1.0");
    header("Content-Type", &format!("multipart/mixed; boundary=\"{boundary}\""));
    out.push_str("\r\n");

    out.push_str(&format!("--{boundary}\r\n"));
    out.push_str("Content-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: base64\r\n\r\n");
    push_base64(&mut out, TEXT.as_bytes());

    out.push_str(&format!("--{boundary}\r\n"));
    out.push_str(&format!("Content-Type: application/json; name=\"{ATTACHMENT}\"\r\n"));
    out.push_str(&format!("Content-Disposition: attachment; filename=\"{ATTACHMENT}\"\r\n"));
    out.push_str("Content-Transfer-Encoding: base64\r\n\r\n");
    push_base64(&mut out, json.as_bytes());
    out.push_str(&format!("--{boundary}--\r\n"));
    out.into_bytes()
}

/// Base64 in lines of 76 characters (RFC 2045).
fn push_base64(out: &mut String, bytes: &[u8]) {
    let encoded = base64(bytes);
    for line in encoded.as_bytes().chunks(76) {
        out.push_str(std::str::from_utf8(line).unwrap_or_default());
        out.push_str("\r\n");
    }
}

/// Reads the header of a message (`BODY.PEEK[HEADER]` or `HEADER.FIELDS`),
/// for the listing of the folder: whether the message is ours, its format
/// and its subject, without downloading its attachment. A stock of several
/// megabytes is downloaded only when it was never applied.
pub fn read_header(header: &[u8]) -> Result<(Subject, u32), Unreadable> {
    // An IMAP `HEADER.FIELDS` response for a foreign message that has none
    // of the requested headers is an empty `\r\n` block.
    if header.trim_ascii().is_empty() {
        return Err(Unreadable::NotOurs);
    }
    let parsed = MessageParser::default().parse_headers(header).ok_or(Unreadable::NotMime)?;
    parse_header(&parsed)
}

/// Reads a message fetched from the folder. The entries are not checked
/// yet: that is [`crate::check`], which needs the `INTERNALDATE`.
pub fn read(raw: &[u8]) -> Result<Message, Unreadable> {
    if raw.len() > MAX_MESSAGE_BYTES {
        return Err(Unreadable::TooBig);
    }
    let parsed = MessageParser::default().parse(raw).ok_or(Unreadable::NotMime)?;
    let (subject, format) = parse_header(&parsed)?;
    let json = parsed
        .attachments()
        .find(|p| p.attachment_name() == Some(ATTACHMENT))
        .ok_or(Unreadable::NoAttachment)?;
    // Rust note: `decoded_len()` rejects valid base64 attachments that exceed
    // the JSON cap before copying their decoded bytes; malformed base64 is
    // already bounded by `MAX_MESSAGE_BYTES` above.
    if json.decoded_len() > subject.kind.max_json_bytes() {
        return Err(Unreadable::JsonTooBig);
    }
    let document = Document::from_json(&json.decoded()).map_err(Unreadable::BadJson)?;
    Ok(Message { subject, format, document })
}

fn parse_header(parsed: &mail_parser::Message<'_>) -> Result<(Subject, u32), Unreadable> {
    let version = parsed.headers().get(HEADER).map(|h| String::from_utf8_lossy(h.raw_value()).into_owned()).ok_or(Unreadable::NotOurs)?;
    let trimmed = version.trim();
    if trimmed.is_empty() || !trimmed.bytes().all(|b| b.is_ascii_digit()) {
        return Err(Unreadable::BadVersion);
    }
    let format: u32 = trimmed.parse().map_err(|_| Unreadable::BadVersion)?;
    if format == 0 {
        return Err(Unreadable::BadVersion);
    }
    let subject = parsed.subject().and_then(|s| Subject::parse(s.trim())).ok_or(Unreadable::BadSubject)?;
    Ok((subject, format))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::{EntryPath, section};
    use crate::subject::Kind;
    use serde_json::json;

    fn sample() -> Document {
        let mut doc = Document::new();
        doc.set_attribute(section::ADDRESSES, "info@banque.example", "screening", json!("newsletter"), 1_765_000_000, "app", None);
        doc.set_block(&EntryPath::new(section::THREAD_TITLES, "a1b2c3@mail.example.com"), Some(json!({"title": "Payer la facture de mars"})), 1_765_000_900, "app", None);
        doc
    }

    #[test]
    fn a_message_reads_back_as_written() {
        for author in ["bob", "jean_martin", "Zoé Durand", &"é".repeat(64)] {
            let subject = Subject::new(1_765_000_000, Kind::Update, author);
            let raw = build(&subject, &sample());
            assert_eq!(build(&subject, &sample()), raw, "deterministic");
            let text = String::from_utf8(raw.clone()).unwrap();
            assert!(text.contains("\r\nX-NiceMailer-Config: 1\r\n"));
            assert!(text.lines().all(|l| l.len() <= 998));
            let m = read(&raw).unwrap();
            assert_eq!(m.subject, subject);
            assert_eq!(m.format, 1);
            assert_eq!(m.document, sample());
        }
    }

    #[test]
    fn the_header_alone_gives_the_subject_and_the_format() {
        let subject = Subject::new(1_765_000_000, Kind::Stock, "jean_martin");
        let raw = build(&subject, &sample());
        let end = raw.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
        assert_eq!(read_header(&raw[..end]), Ok((subject, 1)));
        assert_eq!(read_header(b"Subject: hello\r\n\r\n"), Err(Unreadable::NotOurs));
        assert_eq!(read_header(b"Subject: hello\r\nX-NiceMailer-Config: 1\r\n\r\n"), Err(Unreadable::BadSubject));
    }

    #[test]
    fn unreadable_messages_say_why() {
        let subject = Subject::new(1_765_000_000, Kind::Update, "bob");
        let good = String::from_utf8(build(&subject, &sample())).unwrap();
        let cases = [
            (good.replace("X-NiceMailer-Config: 1\r\n", ""), Unreadable::NotOurs),
            (good.replace("X-NiceMailer-Config: 1\r\n", "X-NiceMailer-Config: one\r\n"), Unreadable::BadVersion),
            (good.replace("1765000000_update_bob", "réglages"), Unreadable::BadSubject),
            (good.replace(ATTACHMENT, "other.json"), Unreadable::NoAttachment),
        ];
        for (raw, why) in cases {
            assert_eq!(read(raw.as_bytes()), Err(why));
        }
        let mut big = Document::new();
        for i in 0..2000 {
            big.set_attribute(section::ADDRESSES, &format!("a{i}@x.example"), "screening", json!("newsletter"), 10, "app", None);
        }
        assert_eq!(read(&build(&subject, &big)), Err(Unreadable::JsonTooBig));
        let stock = Subject::new(1_765_000_000, Kind::Stock, "bob");
        assert!(read(&build(&stock, &big)).is_ok());
    }

    #[test]
    fn a_newer_format_is_still_read() {
        let subject = Subject::new(1_765_000_000, Kind::Stock, "bob");
        let raw = String::from_utf8(build(&subject, &sample())).unwrap().replace("X-NiceMailer-Config: 1\r\n", "X-NiceMailer-Config: 2\r\n");
        assert_eq!(read(raw.as_bytes()).unwrap().format, 2);
    }

    #[test]
    fn rfc2047_like_ascii_author_and_empty_headers_round_trip() {
        let subject = Subject::new(1_765_000_000, Kind::Update, "alice =?utf-8?q?bob?=");
        let raw = build(&subject, &sample());
        assert_eq!(read(&raw).unwrap().subject, subject);
        assert_eq!(read_header(b"\r\n"), Err(Unreadable::NotOurs));
        assert_eq!(read_header(b"X-NiceMailer-Config: +1\r\nSubject: 10_update_bob\r\n\r\n"), Err(Unreadable::BadVersion));
        assert_eq!(read_header(b"X-NiceMailer-Config: 0\r\nSubject: 10_update_bob\r\n\r\n"), Err(Unreadable::BadVersion));
    }

    #[test]
    fn a_stock_at_the_8mib_json_limit_fits_in_max_message_bytes() {
        // Verify that a full-size 8 MiB stock encoded with 76-char base64 lines
        // still fits under `MAX_MESSAGE_BYTES` and reads back without `TooBig`.
        let subject = Subject::new(1_765_000_000, Kind::Stock, "bob");
        let mut doc = Document::new();
        let pad = "x".repeat(crate::STOCK_MAX_BYTES - 128);
        doc.set_block(&EntryPath::new("notes", "k"), Some(json!({"text": pad})), 10, "app", Some("bob"));
        assert!(doc.to_json().len() <= crate::STOCK_MAX_BYTES);
        assert!(doc.to_json().len() > crate::STOCK_MAX_BYTES - 256);
        let raw = build(&subject, &doc);
        assert!(raw.len() <= MAX_MESSAGE_BYTES, "{} > {MAX_MESSAGE_BYTES}", raw.len());
        assert_eq!(read(&raw).unwrap().document, doc);
    }
}
