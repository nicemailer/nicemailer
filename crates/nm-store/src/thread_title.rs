//! The private title of a conversation (`specifications/ui.md`, "Titre privé
//! d'une conversation"): a name the user gives a thread so that a list, a
//! Todo list above all, reads well when the subject of the mail says
//! nothing ("Re: suite", "Question").
//!
//! # What it is, and what it is not
//!
//! - It is stored on the thread (`thread.custom_subject`, schema version
//!   20), never on a message: the subject of every mail stays as it was
//!   received, and `thread.subject` stays the one of the first mail.
//! - It never reaches a mail: no IMAP keyword, no spool action. The places
//!   that write a mail (`compose.rs`, `drafts.rs`) read the subject of the
//!   mail, never this column; tests check it (`tests/thread_title.rs`).
//! - It is shared with the other Macs by the configuration sync
//!   (`synchronisation-configuration.md`, "Titres de conversation"). Thread
//!   ids differ from one Mac to the other, so the title is known there by
//!   `thread.custom_subject_key`: the Message-ID of a mail of the thread,
//!   chosen at the first title and never computed again (a mail older than
//!   the first one may arrive later; the key must not change). Its date,
//!   `thread.date_custom_subject_modified`, orders it against the same
//!   title changed elsewhere; removing the title keeps the date, a
//!   tombstone. When two threads merge, the most recent title wins
//!   (`insert.rs`).
//! - It is journaled like any change the user makes (`tracabilite.md`), so
//!   that `z` undoes it through the core's token like a move. The line is
//!   on the thread's first message (entity `message`, action
//!   `rename_thread`): `audit_log.entity` has no `thread` value, and
//!   adding one would rebuild the whole journal (SQLite changes a `CHECK`
//!   only by rebuilding the table). The message also says which thread to
//!   put back at undo time, even after the thread merged into another.
//! - Its folded copy, `thread.custom_subject_norm`, lets the search and the
//!   text filters find it as the full-text index finds words
//!   (`queries::titled_threads`).

use nm_core::Source;
use rusqlite::{OptionalExtension, Transaction, TransactionBehavior, params};
use serde_json::Value;

use crate::screening::{Outcome, audit_mark, undo_token};
use crate::{ChangeSet, Result, Store, StoreError};

impl Store {
    /// Gives the thread `thread_id` the private title `title`, or takes it
    /// away (`None`, or a text empty once trimmed). The text follows
    /// `nm_api::thread_title`: trimmed, 200 characters at most, one line.
    ///
    /// Returns the undo token (`None` when the title does not change) and,
    /// in `changes`, the thread and its folders, announced: a client that
    /// shows one of them reloads that row alone.
    ///
    /// Rust note: `Option<&str>` borrows the caller's text for the length
    /// of the call; nothing is copied until the value is written.
    pub fn rename_thread(&mut self, thread_id: i64, title: Option<&str>, source: Source) -> Result<Outcome> {
        let title = match title {
            Some(t) => nm_api::thread_title(t).map_err(StoreError::Invalid)?,
            None => None,
        };
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mark = audit_mark(&tx)?;
        let mut out = Outcome::default();
        if set_title(&tx, thread_id, title.as_deref(), None, source, &mut out.changes)?.is_none() {
            return Err(StoreError::NotFound(format!("conversation {thread_id}")));
        }
        out.undo = undo_token(&tx, mark)?;
        tx.commit()?;
        Ok(out)
    }

    /// The private title of a thread, `None` without one (or for a thread
    /// that does not exist: `get_thread` says that).
    pub fn thread_title(&self, thread_id: i64) -> Result<Option<String>> {
        Ok(self
            .conn
            .prepare_cached("SELECT custom_subject FROM thread WHERE id = ?1")?
            .query_row([thread_id], |r| r.get::<_, Option<String>>(0))
            .optional()?
            .flatten())
    }
}

/// Writes the private title of a thread and its journal line. `title` is
/// already checked (`nm_api::thread_title`). `undo_of`: the `audit_log` row
/// this change undoes.
///
/// Returns `None` when the thread does not exist, `Some(false)` when the
/// title is already that one (nothing written, no line: undoing would have
/// nothing to do), `Some(true)` when it changed.
pub(crate) fn set_title(
    tx: &Transaction,
    thread_id: i64,
    title: Option<&str>,
    undo_of: Option<i64>,
    source: Source,
    changes: &mut ChangeSet,
) -> Result<Option<bool>> {
    // The current title, and the thread's first message: the one whose
    // subject is the thread's, which carries the journal line.
    let row: Option<(Option<String>, Option<i64>)> = tx
        .prepare_cached(
            "SELECT custom_subject,
                    (SELECT id FROM message WHERE thread_id = ?1 ORDER BY date_received, id LIMIT 1)
               FROM thread WHERE id = ?1",
        )?
        .query_row([thread_id], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?;
    let Some((before, first)) = row else { return Ok(None) };
    if before.as_deref() == title {
        return Ok(Some(false));
    }
    let norm = title.map(nm_api::fold_name);
    // The key is chosen once: the Message-ID of the first mail that has
    // one (`idx_message_thread`, then the few mails of the thread). The date
    // takes `max(now, previous + 1)`, so a change made here always wins over
    // what this Mac knew (`synchronisation-configuration.md`, section 5).
    tx.prepare_cached(
        "UPDATE thread SET custom_subject = ?2, custom_subject_norm = ?3,
                custom_subject_key = coalesce(custom_subject_key,
                    (SELECT message_id_hdr FROM message
                      WHERE thread_id = ?1 AND message_id_hdr IS NOT NULL
                      ORDER BY date_received, id LIMIT 1)),
                date_custom_subject_modified = max(unixepoch(), coalesce(date_custom_subject_modified, 0) + 1),
                custom_subject_by = ?4
          WHERE id = ?1",
    )?
    .execute(params![thread_id, title, norm, source.as_str()])?;
    // A thread always has a message (an empty one is deleted with its last
    // mail); without one, there is nothing to journal on, nor to undo.
    if let Some(message) = first {
        tx.prepare_cached(
            "INSERT INTO audit_log (created_by, entity, entity_id, action, detail)
             VALUES (?1, 'message', ?2, 'rename_thread',
                     json_object('thread_id', ?3, 'before', ?4, 'after', ?5, 'undo_of', ?6))",
        )?
        .execute(params![source.as_str(), message, thread_id, before, title, undo_of])?;
    }
    // The folders the thread is listed in: those of its mails
    // (`idx_message_thread`). No counter changes, so the folders are only
    // announced (`FolderChanged.threads_announced`): the clients reload the
    // row of this thread, not their whole list.
    announce(tx, thread_id, changes)?;
    Ok(Some(true))
}

/// Announces a thread whose title changed: its folders are announced with
/// it (`FolderChanged.threads_announced`), so the clients reload this row
/// alone; no counter changes.
pub(crate) fn announce(tx: &Transaction, thread_id: i64, changes: &mut ChangeSet) -> Result<()> {
    let folders: Vec<i64> = tx
        .prepare_cached("SELECT DISTINCT folder_id FROM message WHERE thread_id = ?1")?
        .query_map([thread_id], |r| r.get(0))?
        .collect::<std::result::Result<_, _>>()?;
    changes.folders.extend(folders.iter().copied());
    changes.announced.extend(folders.iter().copied());
    changes.threads.push((thread_id, folders));
    Ok(())
}

/// Undoes one `rename_thread` line (`Store::undo`): the thread the message
/// is in now gets the title back, if nobody changed it since. `row` is the
/// line undone, `message` its entity.
pub(crate) fn undo_rename(
    tx: &Transaction,
    row: i64,
    message: i64,
    detail: &Value,
    source: Source,
    changes: &mut ChangeSet,
) -> Result<()> {
    let thread: Option<i64> = tx
        .prepare_cached("SELECT thread_id FROM message WHERE id = ?1")?
        .query_row([message], |r| r.get::<_, Option<i64>>(0))
        .optional()?
        .flatten()
        // If the first message carrying the audit row was deleted meanwhile,
        // fall back to the `thread_id` recorded in the audit detail.
        .or_else(|| detail["thread_id"].as_i64());
    let Some(thread) = thread else { return Ok(()) };
    let current: Option<String> = tx
        .prepare_cached("SELECT custom_subject FROM thread WHERE id = ?1")?
        .query_row([thread], |r| r.get::<_, Option<String>>(0))
        .optional()?
        .flatten();
    // A title changed again since (here or by a later command) wins.
    if current.as_deref() != detail["after"].as_str() {
        return Ok(());
    }
    set_title(tx, thread, detail["before"].as_str(), Some(row), source, changes)?;
    Ok(())
}
