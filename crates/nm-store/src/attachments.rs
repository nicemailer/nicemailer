//! Attachments: the list shown under each message, and the extraction of a
//! file from the raw message when the user wants it (`stockage-brut.md`,
//! section 6; `architecture.md`, section 5, "Pièces jointes : transfert par
//! chemin").
//!
//! The metadata (name, type, size) is extracted once, when the message
//! arrives (`ingest.rs`). The content stays in the raw file: it is decoded
//! and written to `attachments.noindex/<raw hash>/<part id>/<safe name>`
//! only on demand, then reused. Clients receive the path, never the bytes.
//! Extracted files are read-only (mode 0400) and carry macOS's quarantine
//! attribute, so that Gatekeeper warns before running a received program.

use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use mail_parser::{MessageParser, MessagePart};
use nm_api::{AttachmentKind, AttachmentView};
use rusqlite::OptionalExtension;

use crate::raw::{Hash, RawStore, hex};
use crate::{Result, Store, StoreError};

/// Small images are hidden by the Files screen: an `image/*` under this many
/// decoded bytes is a logo or a signature icon, not a photo (`fichiers.md`,
/// section 3; the threshold is fixed, not a setting — section 13).
pub const SMALL_IMAGE_BYTES: i64 = 20_480;

/// The SQL condition of "an image shown in the HTML body (`cid:`)", on the
/// attachment alias `a`: the same rule as `thread_attachments` below, so the
/// Files screen and the tiles under a message never diverge (`fichiers.md`,
/// section 3): an inline part whose `cid:` the sanitized HTML of its message
/// shows. `instr` is the SQL `contains`, on the stored `html_sanitized`. The
/// aliases of the attachment `a` and of its message `m` are parameters: the
/// Files query tests it on the listed row and on the older occurrences of
/// its file (`attachment_list.rs`). It names the message, not
/// `a.message_id`, so that SQLite tests it once the message is joined,
/// after the perimeter: it reads the message's HTML (`listed_sql`).
pub(crate) fn in_body_sql(a: &str, m: &str) -> String {
    format!(
        "{a}.is_inline = 1 AND {a}.content_id IS NOT NULL AND EXISTS (SELECT 1 FROM message_body b WHERE b.message_id = {m}.id AND instr(b.html_sanitized, 'src=\"cid:' || replace({a}.content_id, '&', '&amp;') || '\"') > 0)"
    )
}

/// The SQL condition of a small image (`fichiers.md`, section 3), with the
/// threshold of `SMALL_IMAGE_BYTES` written in: one value, never two that
/// could drift apart.
pub(crate) fn small_image_sql() -> String {
    format!("a.kind = 'image' AND a.size < {SMALL_IMAGE_BYTES}")
}

/// Whether an attachment is a small image, the rule of `small_image_sql`
/// for one row already read (`AttachmentView::small`).
pub(crate) fn is_small_image(kind: AttachmentKind, size: i64) -> bool {
    kind == AttachmentKind::Image && size < SMALL_IMAGE_BYTES
}

/// Directory of the extracted files, under the data directory.
pub const ATTACHMENTS_DIR: &str = "attachments.noindex";

/// Longest file name written, in bytes (APFS allows 255; some room is left
/// for the " (2)" a client may add when copying).
const MAX_NAME_BYTES: usize = 200;

/// Where extracted attachments live.
#[derive(Clone)]
pub struct AttachmentFiles {
    root: PathBuf,
}

/// An attachment ready to be read by a client.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttachmentFile {
    pub path: PathBuf,
    /// Name to show and to copy under: the sender's name, made safe.
    pub filename: String,
    pub mime_type: String,
    pub size: i64,
}

impl AttachmentFiles {
    /// Opens (and creates if needed) the directory under `data_dir`, mode
    /// 0700 like the raw storage.
    /// The directory of the extracted files (`attachments.noindex`).
    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn open(data_dir: &Path) -> io::Result<AttachmentFiles> {
        let root = data_dir.join(ATTACHMENTS_DIR);
        for dir in [root.clone(), root.join(".tmp")] {
            fs::create_dir_all(&dir)?;
            fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
        }
        Ok(AttachmentFiles { root })
    }

    /// Final path of an attachment: by raw hash (two copies of a message,
    /// in two folders, share one extraction), then part number.
    pub fn path(&self, hash: &Hash, part_id: &str, name: &str) -> PathBuf {
        self.root.join(hex(hash)).join(part_id).join(name)
    }

    /// Writes `bytes` to `path`: into `.tmp` first, read-only, quarantined,
    /// then renamed, so that a client never sees a half-written file.
    fn write(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        let tmp = self.root.join(".tmp").join(format!("{:016x}", rand::random::<u64>()));
        // The `{ }` block closes the file before the rename.
        {
            // Writable while it is being written: macOS refuses an extended
            // attribute on a read-only file, even through an open handle.
            let mut f = OpenOptions::new().write(true).create_new(true).mode(0o600).open(&tmp)?;
            f.write_all(bytes)?;
            quarantine(&f);
            f.set_permissions(fs::Permissions::from_mode(0o400))?;
        }
        let parent = path.parent().expect("path has a parent");
        if let Err(e) = fs::create_dir_all(parent).and_then(|_| fs::rename(&tmp, path)) {
            let _ = fs::remove_file(&tmp);
            return Err(e);
        }
        Ok(())
    }
}

impl Store {
    /// Metadata needed to extract an attachment without holding the store lock
    /// during decompression and disk I/O (`prepare_attachment` ->
    /// `extract_attachment` -> `record_attachment_path`).
    pub fn get_attachment(&mut self, raw: &RawStore, files: &AttachmentFiles, attachment_id: i64) -> Result<AttachmentFile> {
        let prepared = self.prepare_attachment(attachment_id)?;
        if let Some(ready) = prepared.ready {
            return Ok(ready);
        }
        let file = extract_attachment(raw, files, &prepared)?;
        self.record_attachment_path(attachment_id, &file.path)?;
        Ok(file)
    }

    /// Reads the database row for `attachment_id` without doing raw file I/O.
    /// Callers that hold a lock on the store can call this under the lock,
    /// drop the lock to run [`extract_attachment`], then call
    /// [`Store::record_attachment_path`].
    pub fn prepare_attachment(&self, attachment_id: i64) -> Result<PreparedAttachment> {
        type Row = (i64, String, Option<String>, String, Option<i64>, Option<String>, Option<Vec<u8>>);
        let (message_id, part_id, filename, mime_type, size, disk_path, hash): Row = self
            .conn
            .query_row(
                "SELECT a.message_id, a.part_id, a.filename, a.mime_type, a.size, a.disk_path, m.raw_hash
                   FROM attachment a JOIN message m ON m.id = a.message_id WHERE a.id = ?1",
                [attachment_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)),
            )
            .optional()?
            .ok_or_else(|| StoreError::NotFound(format!("attachment {attachment_id}")))?;
        let name = safe_name(filename.as_deref(), &mime_type, &part_id);
        let ready = disk_path
            .map(PathBuf::from)
            .filter(|p| p.is_file())
            .map(|path| AttachmentFile { path, filename: name.clone(), mime_type: mime_type.clone(), size: size.unwrap_or(0) });
        Ok(PreparedAttachment { attachment_id, message_id, part_id, name, mime_type, hash, ready })
    }

    /// Records the extracted `path` in `attachment.disk_path`.
    pub fn record_attachment_path(&mut self, attachment_id: i64, path: &Path) -> Result<()> {
        self.conn.execute(
            "UPDATE attachment SET disk_path = ?1 WHERE id = ?2",
            rusqlite::params![path.display().to_string(), attachment_id],
        )?;
        Ok(())
    }

    /// The attachments shown under each message of a thread, by message id,
    /// in MIME order. An image embedded in the HTML (`cid:`) belongs to the
    /// body and is not listed, unless the message has no HTML referencing
    /// it: some clients (Apple Mail) mark photos attached to a plain text
    /// mail as inline, and they would be invisible otherwise.
    ///
    /// When `html_by_msg` is passed (already loaded by `queries::get_thread`),
    /// `message_body` is not read a second time. The embedded images come back
    /// apart (`ThreadAttachments::inline`), for the reader to show them in the
    /// HTML (`queries.rs`, `get_thread`).
    pub(crate) fn thread_attachments(
        &self,
        thread_id: i64,
        html_by_msg: Option<&HashMap<i64, &str>>,
    ) -> Result<ThreadAttachments> {
        let mut cids_by_msg: HashMap<i64, std::collections::HashSet<String>> = HashMap::new();
        if let Some(map) = html_by_msg {
            for (&mid, html) in map {
                cids_by_msg.insert(mid, crate::ingest::referenced_cids(html));
            }
        }
        let sql = if html_by_msg.is_some() {
            "SELECT a.message_id, a.id, a.filename, a.mime_type, coalesce(a.size, 0), a.content_id, a.is_inline,
                    a.kind, NULL
               FROM attachment a
               JOIN message m ON m.id = a.message_id
              WHERE m.thread_id = ?1
              ORDER BY a.message_id, a.id"
        } else {
            "SELECT a.message_id, a.id, a.filename, a.mime_type, coalesce(a.size, 0), a.content_id, a.is_inline,
                    a.kind, b.html_sanitized
               FROM attachment a
               JOIN message m ON m.id = a.message_id
               LEFT JOIN message_body b ON b.message_id = m.id
              WHERE m.thread_id = ?1
              ORDER BY a.message_id, a.id"
        };
        let mut stmt = self.conn.prepare_cached(sql)?;
        let rows = stmt.query_map([thread_id], |r| {
            let message_id: i64 = r.get(0)?;
            let cid: Option<String> = r.get(5)?;
            let inline: bool = r.get(6)?;
            let kind = AttachmentKind::parse(r.get::<_, String>(7)?.as_str());
            let html: Option<String> = r.get(8)?;
            let (filename, mime_type): (Option<String>, String) = (r.get(2)?, r.get(3)?);
            let readable = crate::attachment_text::Kind::of(&mime_type, filename.as_deref()).is_some();
            let size: i64 = r.get(4)?;
            Ok((message_id, inline, cid, html, AttachmentView {
                id: r.get(1)?,
                filename,
                mime_type,
                size,
                small: is_small_image(kind, size),
                kind,
                readable,
            }))
        })?;
        let mut out = ThreadAttachments::default();
        for row in rows {
            let (message_id, inline, cid, html, view) = row?;
            if let Some(h) = html.as_deref() {
                cids_by_msg.entry(message_id).or_insert_with(|| crate::ingest::referenced_cids(h));
            }
            let in_body = inline
                && cid
                    .as_deref()
                    .is_some_and(|c| cids_by_msg.get(&message_id).is_some_and(|set| set.contains(c)));
            // Only images can be shown inline in an `<img>`; non-image parts
            // stay in `listed` so they are never silently hidden from the user.
            if in_body && view.mime_type.starts_with("image/") {
                if let Some(content_id) = cid {
                    out.inline.push(InlineImage { message_id, content_id, attachment_id: view.id });
                }
            } else {
                out.listed.push((message_id, view));
            }
        }
        Ok(out)
    }
}

/// Information read from SQLite before extracting an attachment from raw storage.
#[derive(Debug, Clone)]
pub struct PreparedAttachment {
    pub attachment_id: i64,
    pub message_id: i64,
    pub part_id: String,
    pub name: String,
    pub mime_type: String,
    hash: Option<Vec<u8>>,
    /// Already present on disk at the recorded `disk_path`.
    pub ready: Option<AttachmentFile>,
}

/// Extracts a prepared attachment from `raw` into `files` without needing the
/// database connection.
pub fn extract_attachment(raw: &RawStore, files: &AttachmentFiles, prepared: &PreparedAttachment) -> Result<AttachmentFile> {
    if let Some(ready) = &prepared.ready {
        return Ok(ready.clone());
    }
    // Messages without a raw file (generated by `seed`, or not downloaded yet)
    // have nothing to extract.
    let hash = prepared
        .hash
        .as_ref()
        .ok_or_else(|| StoreError::NotFound(format!("content of the attachment (message {})", prepared.message_id)))?;
    let hash: Hash = hash.as_slice().try_into().map_err(|_| StoreError::Io("invalid raw hash".into()))?;
    let bytes = raw.read(&hash).map_err(|e| crate::raw_error(&hash, e))?;
    let content = part_content(&bytes, &prepared.part_id)
        .ok_or_else(|| StoreError::NotFound(format!("part {} of message {}", prepared.part_id, prepared.message_id)))?;
    let path = files.path(&hash, &prepared.part_id, &prepared.name);
    if !path.is_file() {
        files.write(&path, &content).map_err(|e| StoreError::Io(e.to_string()))?;
    }
    Ok(AttachmentFile { path, filename: prepared.name.clone(), mime_type: prepared.mime_type.clone(), size: content.len() as i64 })
}

/// The attachments of a thread (`thread_attachments`).
#[derive(Debug, Default)]
pub(crate) struct ThreadAttachments {
    /// The attachments shown under their message, with its id.
    pub listed: Vec<(i64, AttachmentView)>,
    /// The images the HTML of their message shows (`cid:`).
    pub inline: Vec<InlineImage>,
}

/// An image embedded in the HTML of a message: `<img src="cid:logo@x">`
/// shows the part whose `Content-ID` is `logo@x`.
#[derive(Debug)]
pub(crate) struct InlineImage {
    pub message_id: i64,
    pub content_id: String,
    pub attachment_id: i64,
}

/// The source the reader loads an embedded image from:
/// `nm-cid://image/<attachment id>`. A web view cannot resolve `cid:`
/// itself; the app's handler of this scheme asks the core for the part
/// (`get_attachment`). Only the core writes it: the sanitizer drops any
/// source of an unknown scheme a mail would write (`ingest.rs`), so a mail
/// cannot point at another mail's attachment.
pub const INLINE_SOURCE_PREFIX: &str = "nm-cid://image/";

/// `html` with each `src="cid:<content id>"` of `images` replaced by its
/// `nm-cid:` source. The HTML comes from the sanitizer's serializer, which
/// always writes ` src="…"` with double quotes; we decode `&amp;` and `%XX`
/// inside the `cid:` value to match `ingest::referenced_cids`, leaving
/// unmatched `cid:` references untouched (the reader hides them).
pub(crate) fn resolve_inline_images<'a>(html: &str, images: impl Iterator<Item = &'a InlineImage>) -> String {
    let by_cid: HashMap<&str, i64> = images.map(|i| (i.content_id.as_str(), i.attachment_id)).collect();
    if by_cid.is_empty() {
        return html.to_owned();
    }
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(pos) = rest.find(" src=\"cid:") {
        let value_start = pos + " src=\"cid:".len();
        let Some(end_rel) = rest[value_start..].find('"') else { break };
        let raw_cid = &rest[value_start..value_start + end_rel];
        let decoded = decode_cid_value(raw_cid);
        if let Some(&id) = by_cid.get(raw_cid).or_else(|| by_cid.get(decoded.as_str())) {
            out.push_str(&rest[..pos]);
            out.push_str(" src=\"");
            out.push_str(INLINE_SOURCE_PREFIX);
            out.push_str(&id.to_string());
            out.push('"');
        } else {
            out.push_str(&rest[..value_start + end_rel + 1]);
        }
        rest = &rest[value_start + end_rel + 1..];
    }
    out.push_str(rest);
    out
}

/// Decodes `&amp;` and `%XX` escapes in a `cid:` attribute value so it matches
/// the raw `Content-ID` stored in `attachment.content_id`.
fn decode_cid_value(raw: &str) -> String {
    let unescaped = raw.replace("&amp;", "&");
    if !unescaped.contains('%') {
        return unescaped;
    }
    let bytes = unescaped.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Some(h) = (bytes[i + 1] as char).to_digit(16)
            && let Some(l) = (bytes[i + 2] as char).to_digit(16)
        {
            decoded.push(((h << 4) | l) as u8);
            i += 3;
        } else {
            decoded.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(decoded).unwrap_or(unescaped)
}

/// The transfer-decoded content of the part `part_id` (IMAP numbering, as
/// recorded by `ingest::collect_attachments`), or `None` if the message has
/// no such part.
pub fn part_content(raw: &[u8], part_id: &str) -> Option<Vec<u8>> {
    let message = MessageParser::default().parse(raw)?;
    part_content_of(message.root().root_part(), part_id)
}

/// Like [`part_content`], starting from an already-parsed MIME root part so
/// callers extracting several attachments parse the raw message once.
pub(crate) fn part_content_of(root: MessagePart<'_>, part_id: &str) -> Option<Vec<u8>> {
    let mut part: MessagePart<'_> = root;
    if !part.is_multipart() {
        // A single-part message has only part "1"; reject "1.1", "2", etc.
        return (part_id == "1").then(|| part.decoded().into_owned());
    }
    // Rust note: `split('.')` yields the numbers of the path ("2.1" → 2, 1);
    // each one picks a child of the current multipart, counted from 1.
    for n in part_id.split('.') {
        let n: usize = n.parse().ok()?;
        if !part.is_multipart() {
            return None;
        }
        part = part.children().nth(n.checked_sub(1)?)?;
    }
    if part.is_multipart() {
        return None;
    }
    Some(part.decoded().into_owned())
}

/// Whether `c` is a Unicode bidirectional override/isolate control character
/// that could spoof a file extension in Finder or the UI (e.g. RLO U+202E).
fn is_bidi_control(c: char) -> bool {
    matches!(c, '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

/// A file name that is safe to create: the sender chose it, so it may hold
/// a path (`../../.zshrc`), control or bidi-override characters, or be empty.
/// Separators, control and bidi characters are dropped, leading dots and
/// surrounding whitespace removed (no hidden file, no `.` or `..`), the length
/// bounded while keeping the extension. Without a usable name,
/// `"attachment-<part>"` with an extension guessed from the type.
pub fn safe_name(name: Option<&str>, mime_type: &str, part_id: &str) -> String {
    let cleaned: String = name
        .unwrap_or("")
        .chars()
        .filter(|c| !c.is_control() && !is_bidi_control(*c) && *c != '/' && *c != '\\' && *c != ':')
        .collect();
    let cleaned = cleaned.trim_start_matches(|c: char| c == '.' || c.is_whitespace()).trim_end().to_string();
    let name = if cleaned.is_empty() || cleaned == "." || cleaned == ".." {
        format!("attachment-{}{}", part_id.replace('.', "-"), extension_for(mime_type))
    } else {
        cleaned
    };
    truncate_keeping_extension(&name, MAX_NAME_BYTES)
}

/// Cuts `name` to at most `max` bytes, on a character boundary, keeping its
/// extension (".pdf") when it is short.
fn truncate_keeping_extension(name: &str, max: usize) -> String {
    if name.len() <= max {
        return name.to_string();
    }
    let (stem, ext) = match name.rfind('.') {
        Some(i) if name.len() - i <= 16 && i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    };
    let mut cut = max.saturating_sub(ext.len());
    // A UTF-8 character takes 1 to 4 bytes: step back to its first byte.
    while !stem.is_char_boundary(cut.min(stem.len())) {
        cut -= 1;
    }
    format!("{}{ext}", &stem[..cut.min(stem.len())])
}

/// Extension for an unnamed attachment, from its MIME type.
fn extension_for(mime_type: &str) -> &'static str {
    match mime_type {
        "application/pdf" => ".pdf",
        "image/jpeg" => ".jpg",
        "image/png" => ".png",
        "image/gif" => ".gif",
        "image/heic" => ".heic",
        "text/plain" => ".txt",
        "text/html" => ".html",
        "text/calendar" => ".ics",
        "text/vcard" | "text/x-vcard" => ".vcf",
        "message/rfc822" => ".eml",
        "application/zip" => ".zip",
        _ => "",
    }
}

/// Sets macOS's quarantine attribute, as Mail does: opening the file then
/// goes through Gatekeeper. Best effort: a failure (other system, other
/// file system) does not prevent reading the file.
#[cfg(target_os = "macos")]
fn quarantine(f: &std::fs::File) {
    use std::os::fd::AsRawFd;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    // Flags 0081 ("downloaded, not yet opened"), date in hex, agent name.
    let value = format!("0081;{now:08x};NiceMailer;");
    // Rust note: `unsafe` calls a C function; the file descriptor and the
    // buffers stay valid during the call.
    unsafe {
        libc::fsetxattr(f.as_raw_fd(), c"com.apple.quarantine".as_ptr(), value.as_ptr().cast(), value.len(), 0, 0);
    }
}

#[cfg(not(target_os = "macos"))]
fn quarantine(_f: &std::fs::File) {}

#[cfg(test)]
mod tests {
    use super::*;

    const MULTIPART: &[u8] = b"From: a@example.org\r\nSubject: Pieces\r\nMIME-Version: 1.0\r\n\
Content-Type: multipart/mixed; boundary=\"X\"\r\n\r\n\
--X\r\nContent-Type: text/plain\r\n\r\nBonjour\r\n\
--X\r\nContent-Type: application/pdf; name=\"devis.pdf\"\r\nContent-Disposition: attachment; filename=\"devis.pdf\"\r\n\
Content-Transfer-Encoding: base64\r\n\r\nJVBERi0xLjQK\r\n\
--X\r\nContent-Type: multipart/alternative; boundary=\"Y\"\r\n\r\n\
--Y\r\nContent-Type: text/plain\r\n\r\ninner\r\n\
--Y\r\nContent-Type: text/plain; name=\"notes.txt\"\r\nContent-Disposition: attachment; filename=\"notes.txt\"\r\n\
Content-Transfer-Encoding: quoted-printable\r\n\r\ncaf=C3=A9\r\n\
--Y--\r\n--X--\r\n";

    #[test]
    fn parts_are_found_by_their_imap_number_and_decoded() {
        // Base64 and quoted-printable are decoded.
        assert_eq!(part_content(MULTIPART, "2").unwrap(), b"%PDF-1.4\n");
        assert_eq!(String::from_utf8(part_content(MULTIPART, "3.2").unwrap()).unwrap().trim_end(), "café");
        // The numbers match the ones recorded at ingestion.
        let ids: Vec<String> = crate::ingest::parse(MULTIPART).attachments.into_iter().map(|a| a.part_id).collect();
        assert_eq!(ids, ["2", "3.2"]);
        // Missing or multipart parts: nothing.
        assert!(part_content(MULTIPART, "9").is_none());
        assert!(part_content(MULTIPART, "3").is_none());
        assert!(part_content(MULTIPART, "x").is_none());
        assert!(part_content(MULTIPART, "0").is_none());
    }

    #[test]
    fn a_small_image_is_an_image_under_the_threshold() {
        // The same rule as `small_image_sql`, on one row: an image under
        // 20 kB; a PDF or a text of any size is never one.
        assert!(is_small_image(AttachmentKind::Image, SMALL_IMAGE_BYTES - 1));
        assert!(!is_small_image(AttachmentKind::Image, SMALL_IMAGE_BYTES));
        assert!(!is_small_image(AttachmentKind::Pdf, 10));
        assert!(!is_small_image(AttachmentKind::Text, 10));
    }

    #[test]
    fn a_single_part_message_has_part_one() {
        let raw = b"From: a@example.org\r\nContent-Type: application/pdf\r\nContent-Transfer-Encoding: base64\r\n\r\nJVBERi0xLjQK\r\n";
        assert_eq!(part_content(raw, "1").unwrap(), b"%PDF-1.4\n");
        assert!(part_content(raw, "1.1").is_none());
        assert!(part_content(raw, "2").is_none());
        assert!(part_content(MULTIPART, "2.1").is_none());
    }

    #[test]
    fn names_from_the_sender_are_made_safe() {
        assert_eq!(safe_name(Some("devis.pdf"), "application/pdf", "2"), "devis.pdf");
        // No path, no hidden file, no control or bidi override character.
        assert_eq!(safe_name(Some("../../.zshrc"), "text/plain", "2"), "zshrc");
        assert_eq!(safe_name(Some(". .hidden.txt"), "text/plain", "2"), "hidden.txt");
        assert_eq!(safe_name(Some("report\u{202E}fdp.exe"), "application/octet-stream", "2"), "reportfdp.exe");
        assert_eq!(safe_name(Some("a/b\\c:d.txt"), "text/plain", "2"), "abcd.txt");
        assert_eq!(safe_name(Some("x\u{0}y\ny.txt"), "text/plain", "2"), "xyy.txt");
        // Nothing usable: a name from the part and the type.
        assert_eq!(safe_name(None, "application/pdf", "3.2"), "attachment-3-2.pdf");
        assert_eq!(safe_name(Some(" .. "), "image/png", "2"), "attachment-2.png");
        assert_eq!(safe_name(None, "application/x-unknown", "4"), "attachment-4");
        // Long names are cut, keeping the extension and whole characters.
        let long = format!("{}.pdf", "é".repeat(300));
        let cut = safe_name(Some(&long), "application/pdf", "2");
        assert!(cut.len() <= MAX_NAME_BYTES && cut.ends_with(".pdf") && cut.starts_with("éé"));
    }
}

