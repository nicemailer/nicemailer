//! Which mails the user sent, whatever folder they are in
//! (`MessageView::sent_by_me`; `ui.md`, "Pièces jointes").
//!
//! In Sent, the folder says it. But a sent mail can be filed elsewhere: one
//! still waiting for its answer goes to Waiting (`dossiers.md`, "Cibles
//! proposées"). There, its From is not a proof: anybody can write the user's
//! address in it, and such a spoofed mail must not be trusted as their own.
//!
//! What tells them apart is how the mail came. Each server that carries a
//! mail writes a `Received` header on it (RFC 5321, section 4.4), and the
//! last one often others (`Return-Path`, `Delivered-To`…). The copy a mail
//! client files in Sent never travelled: it has none of them. So a mail is
//! the user's when its From is one of their addresses **and** nothing in
//! its header shows a delivery.
//!
//! The doubt goes to the cautious side: some services write `Received` on
//! the sent copy too, and that mail, once out of Sent, is simply not
//! recognized. The other way round, a server that delivers a mail always
//! signs it.
//!
//! The header is read from the raw file when the conversation is opened
//! (`RawStore::read_header`: only the start of the file is decompressed),
//! for the few mails in doubt, rather than stored in a column: no
//! migration, and no reading again of every mail already there.

use rusqlite::params;

use crate::raw::{Hash, RawStore};
use crate::{Result, Store};

/// The headers only a server that delivers a mail writes, lowercase.
const DELIVERY_HEADERS: [&str; 7] = [
    "received",
    "return-path",
    "delivered-to",
    "x-original-to",
    "authentication-results",
    "arc-authentication-results",
    "received-spf",
];

/// Whether `header`, the header block of a mail, shows that a server
/// delivered it. A block without a single field (a truncated or damaged
/// file) proves nothing, and counts as delivered: the cautious answer.
pub fn was_delivered(header: &[u8]) -> bool {
    let mut fields = 0;
    for line in header.split(|b| *b == b'\n') {
        if line.is_empty() || line == b"\r" {
            // The empty line that ends the block: the rest is the body.
            break;
        }
        // A line that starts with a space continues the field above it
        // (a folded header): whatever it holds is not a field name.
        if line[0] == b' ' || line[0] == b'\t' {
            continue;
        }
        // Rust note: `let … else` leaves the loop body when the pattern
        // does not match; here, a line without a colon is not a field.
        let Some(colon) = line.iter().position(|b| *b == b':') else { continue };
        fields += 1;
        let name = line[..colon].trim_ascii();
        if DELIVERY_HEADERS.iter().any(|h| name.eq_ignore_ascii_case(h.as_bytes())) {
            return true;
        }
    }
    fields == 0
}

/// Among the mails in doubt `claimed` (`Store::claimed_by_me`), the ids of
/// those the user did send. A raw file that is missing or unreadable leaves
/// its mail out. Reads the disk: to call without holding a connection.
pub fn confirmed(raw: &RawStore, claimed: &[(i64, Hash)]) -> Vec<i64> {
    claimed
        .iter()
        .filter(|(_, hash)| raw.read_header(hash).is_ok_and(|header| !was_delivered(&header)))
        .map(|(id, _)| *id)
        .collect()
}

impl Store {
    /// The mails of a thread that carry an address of the user in their
    /// From without being in Sent, with the hash of their raw file: those
    /// `confirmed` has to decide on.
    ///
    /// Left out: Drafts (not sent), and Junk, Quarantine and Banned, where
    /// nothing is trusted whoever it claims to be from. `own`: as for
    /// `get_thread`.
    pub fn claimed_by_me(&self, thread_id: i64, own: &[String]) -> Result<Vec<(i64, Hash)>> {
        let own = self.own_addresses(own)?;
        let mut stmt = self.conn().prepare_cached(
            "SELECT m.id, m.from_addr, m.raw_hash
               FROM message m JOIN folder f ON f.id = m.folder_id
              WHERE m.thread_id = ?1 AND m.from_addr IS NOT NULL AND m.raw_hash IS NOT NULL
                -- IS NOT, for the folders without a role (NULL).
                AND f.role IS NOT 'sent' AND f.role IS NOT 'drafts'
                AND f.role IS NOT 'junk' AND f.role IS NOT 'quarantine' AND f.role IS NOT 'banned'",
        )?;
        let rows = stmt.query_map(params![thread_id], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, Hash>(2)?))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (id, from, hash) = row?;
            if own.contains(&from.trim().to_lowercase()) {
                out.push((id, hash));
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sent_copy_shows_no_delivery() {
        let sent = b"From: Me <me@example.com>\r\nSubject: Received: the parcel\r\nX-Note: one\r\n Received: folded\r\n\
                     Message-Id: <1@example.com>\r\nTo: bob@example.org\r\n\r\nReceived: in the body\r\n";
        assert!(!was_delivered(sent));
    }

    #[test]
    fn any_trace_of_a_delivery_counts_whatever_its_case() {
        for field in ["Received: from a by b", "RECEIVED: from a by b", "received : from a", "Return-Path: <x@example.org>",
                      "Delivered-To: me@example.com", "X-Original-To: me@example.com",
                      "Authentication-Results: mx.example.com; spf=fail"] {
            let header = format!("From: me@example.com\n{field}\nSubject: s\n\n");
            assert!(was_delivered(header.as_bytes()), "{field}");
        }
    }

    #[test]
    fn a_header_without_a_field_proves_nothing() {
        for header in [&b""[..], b"\r\n", b"garbage\nmore garbage\n\n"] {
            assert!(was_delivered(header));
        }
    }

    #[test]
    fn a_missing_raw_file_is_not_confirmed() {
        let dir = tempfile::tempdir().unwrap();
        let raw = RawStore::open(dir.path()).unwrap();
        let mine = raw.write(b"From: me@example.com\r\nSubject: s\r\n\r\nx").unwrap().hash;
        let spoofed = raw.write(b"Received: from a\r\nFrom: me@example.com\r\n\r\nx").unwrap().hash;
        let missing = crate::raw::hash(b"never stored");
        assert_eq!(confirmed(&raw, &[(1, mine), (2, spoofed), (3, missing)]), vec![1]);
    }
}
