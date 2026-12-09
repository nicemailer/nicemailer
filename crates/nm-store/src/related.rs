//! The conversations of other accounts linked to a conversation
//! (`specifications/ui.md`, "Conversation suivie dans un autre compte";
//! `docs/thread-display.md`, "Conversation continued in another account").
//!
//! # Why
//!
//! Threading never joins two accounts (`modele de donnees.md`, "Une
//! conversation par compte"): each account files its mails in its own
//! folders, on its own server. So when an exchange moves from one account
//! to another, it becomes two conversations. The usual case: the user left
//! a mailbox, kept it as an mbox archive (`docs/import-mbox.md`), and the
//! next replies arrive in the new account. A correspondent who changes
//! address is not one: the threading reads `References`, never the sender.
//!
//! The model stays as it is; the reader only shows, above the messages, a
//! line per linked conversation, and a click (or its row in the links panel
//! `l`) opens it.
//!
//! # The rule
//!
//! The links are those of the threading (`insert.rs`), applied across
//! accounts, less the copies (below). Let S be the `Message-ID`s of the conversation's messages and
//! every identifier they cite. A conversation of another account is linked
//! when one of its messages has an identifier of S as its `Message-ID`
//! (the same mail received on both accounts, or a message cited here), or
//! cites one (a reply to a message of this conversation, or a reply to the
//! same message: the "phantom parent" of JWZ).
//!
//! # Copies
//!
//! Most linked conversations are copies: the same exchange received on two
//! accounts, or a mailbox present both as an IMAP account and as an
//! archive of its old mail. On a real mailbox (298,000 conversations, 20
//! accounts), 211,000 conversations had a linked one, and for 198,000 of
//! them every linked one held only mails the conversation already had. A
//! line on most conversations would be noise, so a linked conversation is
//! kept only when it holds a mail this one does not (`Message-ID`
//! compared): 7,800 conversations had a continuation without any mail in
//! common (the case above), 5,900 one that holds the same mails and more.
//! And of linked conversations that are copies of each other, only the
//! largest is named.
//!
//! # Cost
//!
//! Computed when a thread is opened (`get_thread`), never stored: nothing
//! to keep in step when a mail arrives, moves or is deleted. Two index
//! lookups per identifier of S, the first one for each other account
//! (`idx_message_msgid` starts with the account): a thread of 20 messages
//! citing each other gives about 20 identifiers, so a few hundred index
//! probes. A thread with a huge history is bounded by `MAX_IDS`.

use std::collections::BTreeSet;

use nm_api::{RelatedPosition, RelatedThread};
use rusqlite::OptionalExtension;

use crate::{Result, Store};

/// At most this many identifiers of the thread are looked up. A real
/// conversation stays far below it (the largest of a real mailbox of
/// 275,000 mails: see `docs/thread-display.md`); a mailing list thread of
/// thousands of messages could exceed it. The most recent messages are
/// read first, so the identifiers kept are those of the latest messages,
/// which cite the whole history before them anyway.
const MAX_IDS: usize = 2_000;

/// At most this many related conversations: more would push the messages
/// down the reader for a case that does not happen (an exchange moved
/// through more than a few accounts).
const MAX_RELATED: usize = 10;

/// The identifiers of the thread `?1`: the `Message-ID` of its messages,
/// then those they cite, latest messages first (`date_received DESC, id DESC`).
/// `idx_message_thread` gives the messages, the primary key of
/// `message_reference` their references.
pub(crate) const THREAD_IDS: &str = "SELECT id FROM (
  SELECT m.message_id_hdr AS id, 0 AS grp, m.date_received AS dt, m.id AS mid, 0 AS pos
    FROM message m
   WHERE m.thread_id = ?1 AND m.message_id_hdr IS NOT NULL
  UNION ALL
  SELECT r.ref_msgid AS id, 1 AS grp, m.date_received AS dt, m.id AS mid, r.position AS pos
    FROM message m CROSS JOIN message_reference r ON r.message_id = m.id
   WHERE m.thread_id = ?1
) ORDER BY grp, dt DESC, mid DESC, pos";

/// Threads of the other accounts (not `?2`) with a message whose
/// `Message-ID` is `?1`. The `IN` on the accounts lets SQLite use
/// `idx_message_msgid (account_id, message_id_hdr)` once per account; a
/// plain `account_id <> ?2` would read the whole table.
pub(crate) const OTHERS_BY_MESSAGE_ID: &str = "SELECT DISTINCT thread_id FROM message
  WHERE account_id IN (SELECT id FROM account WHERE id <> ?2) AND message_id_hdr = ?1 AND thread_id IS NOT NULL";

/// Threads of the other accounts (not `?2`) with a message citing `?1`.
/// `CROSS JOIN` keeps the order written, as in `insert.rs`
/// (`THREADS_CITING`): the few references to the identifier first, then
/// their messages by primary key.
pub(crate) const OTHERS_CITING: &str = "SELECT DISTINCT m.thread_id FROM message_reference r CROSS JOIN message m ON m.id = r.message_id
  WHERE r.ref_msgid = ?1 AND m.account_id <> ?2 AND m.thread_id IS NOT NULL";

/// The message to open in the thread `?1`, and its folder: the latest
/// received outside the bins, then outside Sent and Drafts, as a deep link
/// chooses (`Store::locate_link`), so that the conversation is shown where
/// it is filed.
const TARGET: &str = "SELECT m.id, m.folder_id FROM message m JOIN folder f ON f.id = m.folder_id
  WHERE m.thread_id = ?1
  ORDER BY coalesce(f.role IN ('deleted', 'junk', 'banned', 'quarantine'), 0),
           coalesce(f.role IN ('sent', 'drafts'), 0),
           m.date_received DESC, m.id DESC
  LIMIT 1";

impl Store {
    /// The conversations of the other accounts linked to the thread
    /// `thread_id` (module documentation), those that started before it
    /// first, then by date. Empty for a thread that does not exist.
    pub fn related_threads(&self, thread_id: i64) -> Result<Vec<RelatedThread>> {
        let Some(account) = self
            .conn
            .query_row("SELECT account_id FROM thread WHERE id = ?1", [thread_id], |r| r.get::<_, i64>(0))
            .optional()?
        else {
            return Ok(vec![]);
        };
        // With a single account, nothing to look for: the usual case of a
        // mailbox of one account costs one query.
        let others: i64 = self.conn.query_row("SELECT count(*) FROM account WHERE id <> ?1", [account], |r| r.get(0))?;
        if others == 0 {
            return Ok(vec![]);
        }

        // S, without duplicates (a message cited by every later one appears
        // once per citation), in the order read, at most `MAX_IDS`.
        let mut ids: Vec<String> = Vec::new();
        let mut seen: BTreeSet<String> = BTreeSet::new();
        let own = self.thread_message_ids(thread_id)?;
        let mut stmt = self.conn.prepare_cached(THREAD_IDS)?;
        let mut rows = stmt.query([thread_id])?;
        while let Some(r) = rows.next()? {
            let id: String = r.get(0)?;
            // Rust note: `insert` returns false when the set already had
            // the value; `clone` gives the set its own copy of the text.
            if seen.insert(id.clone()) {
                ids.push(id);
                if ids.len() == MAX_IDS {
                    break;
                }
            }
        }

        // The threads they lead to, in a set: sorted, without duplicates.
        let mut threads: BTreeSet<i64> = BTreeSet::new();
        let mut by_id = self.conn.prepare_cached(OTHERS_BY_MESSAGE_ID)?;
        let mut citing = self.conn.prepare_cached(OTHERS_CITING)?;
        for id in &ids {
            for t in by_id.query_map(rusqlite::params![id, account], |r| r.get::<_, i64>(0))? {
                threads.insert(t?);
            }
            for t in citing.query_map(rusqlite::params![id, account], |r| r.get::<_, i64>(0))? {
                threads.insert(t?);
            }
        }
        if threads.is_empty() {
            return Ok(vec![]);
        }

        let dates = |t: i64| -> Result<(i64, i64)> {
            Ok(self.conn.prepare_cached("SELECT min(date_received), max(date_received) FROM message WHERE thread_id = ?1")?.query_row(
                [t],
                |r| Ok((r.get::<_, Option<i64>>(0)?.unwrap_or(0), r.get::<_, Option<i64>>(1)?.unwrap_or(0))),
            )?)
        };
        // The copies are left out (module documentation, "Copies"): a
        // conversation whose mails are all in this one brings nothing.
        // Then, of conversations that are copies of each other, one is
        // kept: the one with the most mails (the lowest id on a tie, for
        // a stable choice), the others' mails being all in it.
        let mut candidates: Vec<(i64, BTreeSet<String>)> = Vec::new();
        for t in threads {
            let theirs = self.thread_message_ids(t)?;
            if !theirs.is_empty() && !theirs.is_subset(&own) {
                candidates.push((t, theirs));
            }
        }
        // Rust note: `Reverse` turns the order of the count around, so that
        // the largest comes first; the id stays in increasing order.
        candidates.sort_by_key(|(t, ids)| (std::cmp::Reverse(ids.len()), *t));
        let mut kept: Vec<(i64, BTreeSet<String>)> = Vec::new();
        for (t, theirs) in candidates {
            if !kept.iter().any(|(_, k)| theirs.is_subset(k)) {
                kept.push((t, theirs));
            }
        }

        let (own_first, _) = dates(thread_id)?;
        let mut out = Vec::with_capacity(kept.len());
        for (t, _) in kept {
            let row = self
                .conn
                .prepare_cached(
                    "SELECT t.account_id, a.config_key, t.subject, t.custom_subject, t.message_count
                       FROM thread t JOIN account a ON a.id = t.account_id
                      WHERE t.id = ?1",
                )?
                .query_row([t], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get(3)?, r.get(4)?)))
                .optional()?;
            let target = self.conn.prepare_cached(TARGET)?.query_row([t], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))).optional()?;
            // A thread without messages (emptied, about to be removed) has
            // nothing to open.
            let (Some((account_id, account_name, subject, custom_subject, message_count)), Some((message_id, folder_id))) = (row, target)
            else {
                continue;
            };
            let (date_first, date_last) = dates(t)?;
            out.push(RelatedThread {
                thread_id: t,
                account_id,
                account_name,
                subject,
                custom_subject,
                message_count,
                date_first,
                date_last,
                position: if date_first < own_first { RelatedPosition::Earlier } else { RelatedPosition::Later },
                message_id,
                folder_id,
            });
        }
        // Rust note: `sort_by_key` takes a function giving the key of each
        // element; a tuple compares field by field. `Earlier` first, then
        // by date, then by id for a stable order.
        out.sort_by_key(|r| (r.position == RelatedPosition::Later, r.date_first, r.thread_id));
        out.truncate(MAX_RELATED);
        Ok(out)
    }

    /// The `Message-ID`s of the messages of the thread `thread_id`
    /// (`idx_message_thread`, a handful of rows).
    fn thread_message_ids(&self, thread_id: i64) -> Result<BTreeSet<String>> {
        let mut stmt = self.conn.prepare_cached("SELECT message_id_hdr FROM message WHERE thread_id = ?1 AND message_id_hdr IS NOT NULL")?;
        let ids = stmt.query_map([thread_id], |r| r.get::<_, String>(0))?.collect::<std::result::Result<_, _>>()?;
        Ok(ids)
    }
}

#[cfg(test)]
mod plan_tests {
    use super::*;

    /// The plan of `sql`, one line per step.
    fn plan(store: &Store, sql: &str) -> String {
        let mut stmt = store.conn().prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
        let lines: Vec<String> =
            stmt.query_map(rusqlite::params!["x@y", 1], |r| r.get::<_, String>(3)).unwrap().collect::<std::result::Result<_, _>>().unwrap();
        lines.join("\n")
    }

    /// On an empty database, so without statistics: no query reads the
    /// whole `message` table, each goes through its index.
    #[test]
    fn every_lookup_goes_through_an_index() {
        let store = Store::open_in_memory().unwrap();
        let p = plan(&store, OTHERS_BY_MESSAGE_ID);
        assert!(p.contains("idx_message_msgid (account_id=? AND message_id_hdr=?)"), "{p}");
        let p = plan(&store, OTHERS_CITING);
        assert!(p.contains("idx_message_reference_ref (ref_msgid=?)"), "{p}");
        assert!(p.contains("INTEGER PRIMARY KEY (rowid=?)"), "{p}");
        let mut stmt = store.conn().prepare(&format!("EXPLAIN QUERY PLAN {THREAD_IDS}")).unwrap();
        let p: Vec<String> = stmt.query_map([1], |r| r.get::<_, String>(3)).unwrap().collect::<std::result::Result<_, _>>().unwrap();
        let p = p.join("\n");
        assert!(!p.contains("SCAN m"), "{p}");
        assert!(!p.contains("SCAN r"), "{p}");
    }
}
