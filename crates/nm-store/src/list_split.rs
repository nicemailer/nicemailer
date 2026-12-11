//! Private replies to a list become conversations of their own
//! (`modele de donnees.md`, `thread`, "Réponses privées à une liste";
//! `docs/thread-display.md`, "Private replies to a list").
//!
//! # Why
//!
//! Threading joins whatever cites what (`insert.rs`, "Threading"). A mail
//! sent to a discussion list, then answered by several people to the user
//! alone, and each of those answered in turn, was one conversation: the
//! exchanges interleaved by date, filed together, and nothing said which
//! were waiting for the user. Each answer that leaves the list is in fact
//! a separate exchange with one person. [`crate::tree::split_by_list`]
//! says which messages go together; this module moves them.
//!
//! # When
//!
//! After threading, at the end of each batch of the [`crate::insert::Inserter`],
//! for the conversations the batch touched; and for the list mails stored
//! before version 31, once their list is read again ([`backfill`]). The threading of a
//! message may first merge back into one conversation exchanges that were
//! apart (a private reply cites the list's mail too): the split, run on the
//! merged conversation, takes them apart again. The result depends only on
//! the messages present, never on the order they came in.
//!
//! # Stable ids
//!
//! The ids of conversations are kept as far as possible: the reader, the
//! list's selection, the private titles all name a conversation by its id.
//! Each part takes the id of a conversation its messages were in before
//! the batch (`prior`), the smallest one not taken by an earlier part, so
//! an exchange that was apart stays where it was. A part none of whose
//! messages had a conversation of its own gets a new one.
//!
//! # Cost
//!
//! Only a conversation that holds a mail of a discussion list naming its
//! list (`message.list_addr`) is read: for every other one, a single
//! index lookup. A list conversation is read whole (headers, references,
//! To and Cc), `O(n log n)`.

use std::collections::{BTreeSet, HashMap};
use std::sync::Mutex;
use std::time::Instant;

use rusqlite::{Connection, OptionalExtension, params};

use crate::tree::{Audience, Headers};
use crate::{ChangeSet, Result, Store};

/// Whether the thread `?1` holds a mail of a discussion list that names
/// its list (`message.list_addr`).
const HAS_LIST_MAIL: &str = "SELECT EXISTS (SELECT 1 FROM message WHERE thread_id = ?1 AND list_addr <> '')";

/// The addresses of the user (`own_address`), lowercase: they are no one's
/// correspondent (`tree::split_by_list`, step 4).
pub(crate) fn own_addresses(conn: &Connection) -> Result<BTreeSet<String>> {
    let mut stmt = conn.prepare_cached("SELECT lower(addr) FROM own_address")?;
    let set = stmt.query_map([], |r| r.get::<_, String>(0))?.collect::<std::result::Result<_, _>>()?;
    Ok(set)
}

/// Splits the thread `thread_id` if private replies to a list are in it
/// (module documentation). `prior` gives the conversation a message was
/// in before the batch, when it was not `thread_id` (a conversation merged
/// into it during the batch). Returns the conversations that now hold the
/// parts other than the one left in `thread_id`, empty when nothing moved.
/// Messages moved are put in `changes`, with their folders.
pub(crate) fn split(
    conn: &Connection,
    thread_id: i64,
    prior: &HashMap<i64, i64>,
    own: &BTreeSet<String>,
    changes: &mut ChangeSet,
) -> Result<Vec<i64>> {
    if !conn.prepare_cached(HAS_LIST_MAIL)?.query_row([thread_id], |r| r.get::<_, bool>(0))? {
        return Ok(vec![]);
    }
    let (headers, audience) = load(conn, thread_id)?;
    let parts = crate::tree::split_by_list(&headers, &audience, own);
    let count = parts.iter().max().map_or(0, |m| m + 1);
    if count <= 1 {
        return Ok(vec![]);
    }

    // The messages of each part, in the order of the parts.
    let mut members: Vec<Vec<i64>> = vec![Vec::new(); count];
    for (h, &p) in headers.iter().zip(&parts) {
        members[p].push(h.id);
    }
    // The conversation each part goes to: the smallest of its messages'
    // conversations before the batch that no earlier part took. The part
    // of the list (0) comes first, so it keeps `thread_id` when its
    // messages were there.
    let mut taken: BTreeSet<i64> = BTreeSet::new();
    let mut target: Vec<Option<i64>> = vec![None; count];
    for (p, ids) in members.iter().enumerate() {
        let candidates: BTreeSet<i64> = ids.iter().map(|id| *prior.get(id).unwrap_or(&thread_id)).collect();
        if let Some(&t) = candidates.iter().find(|t| !taken.contains(t)) {
            taken.insert(t);
            target[p] = Some(t);
        }
    }

    let account: i64 = conn.query_row("SELECT account_id FROM thread WHERE id = ?1", [thread_id], |r| r.get(0))?;
    let mut moved_to = Vec::new();
    for (p, ids) in members.iter().enumerate() {
        let t = match target[p] {
            Some(t) if t == thread_id => continue,
            Some(t) => {
                // A conversation merged during the batch, kept for this
                // (`Inserter::thread_for`): its row is still there.
                t
            }
            None => {
                let subject: String = conn
                    .prepare_cached("SELECT coalesce(subject, '') FROM message WHERE id = ?1")?
                    .query_row([ids[0]], |r| r.get(0))?;
                conn.prepare_cached("INSERT INTO thread (account_id, subject) VALUES (?1, ?2)")?
                    .execute(params![account, subject])?;
                conn.last_insert_rowid()
            }
        };
        for &id in ids {
            let folder: i64 = conn
                .prepare_cached("UPDATE message SET thread_id = ?2 WHERE id = ?1 RETURNING folder_id")?
                .query_row(params![id, t], |r| r.get(0))?;
            changes.folders.insert(folder);
            changes.messages.remove(&(id, Some(thread_id)));
            changes.messages.insert((id, Some(t)));
        }
        moved_to.push(t);
    }
    // The list's part did not keep `thread_id` (its messages were in a
    // conversation merged into it): `thread_id` keeps nothing but what
    // no part claimed, which is nothing. The caller removes it if empty.
    Ok(moved_to)
}

/// The headers and audience of the messages of `thread_id`, by date.
fn load(conn: &Connection, thread_id: i64) -> Result<(Vec<Headers>, Vec<Audience>)> {
    let mut headers = Vec::new();
    let mut audience = Vec::new();
    {
        let mut stmt = conn.prepare_cached(
            "SELECT id, message_id_hdr, in_reply_to, min(coalesce(date_sent, date_received), date_received),
                    coalesce(sender_signals, 0) & 256 <> 0, nullif(list_addr, ''), lower(from_addr)
               FROM message WHERE thread_id = ?1
              ORDER BY date_received, id",
        )?;
        let mut rows = stmt.query([thread_id])?;
        while let Some(r) = rows.next()? {
            headers.push(Headers {
                id: r.get(0)?,
                msgid: r.get(1)?,
                in_reply_to: r.get(2)?,
                references: Vec::new(),
                date: r.get(3)?,
            });
            audience.push(Audience { discussion: r.get(4)?, list: r.get(5)?, from: r.get(6)?, recipients: Vec::new() });
        }
    }
    crate::tree::add_references(conn, thread_id, &mut headers)?;
    // To and Cc, in one query.
    let at: HashMap<i64, usize> = headers.iter().enumerate().map(|(i, h)| (h.id, i)).collect();
    let mut stmt = conn.prepare_cached(
        "SELECT m.id, lower(a.addr)
           FROM message m
           JOIN message_address ma ON ma.message_id = m.id AND ma.role IN ('to', 'cc')
           JOIN address a ON a.id = ma.address_id
          WHERE m.thread_id = ?1",
    )?;
    let mut rows = stmt.query([thread_id])?;
    while let Some(r) = rows.next()? {
        if let Some(&i) = at.get(&r.get::<_, i64>(0)?) {
            audience[i].recipients.push(r.get(1)?);
        }
    }
    Ok((headers, audience))
}

/// What a [`backfill`] did.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BackfillReport {
    /// List mails whose headers were read.
    pub read: u64,
    /// Conversations created by the splits.
    pub created: u64,
    pub seconds: f64,
}

/// List mails stored before version 31 whose list is not read yet.
/// Counted on `idx_message_list_pending`, which holds only them (named, as
/// `senders::pending` does, for the same reason).
pub fn pending(store: &Store) -> Result<i64> {
    Ok(store.conn().query_row(PENDING, [], |r| r.get(0))?)
}

const PENDING: &str =
    "SELECT count(*) FROM message INDEXED BY idx_message_list_pending WHERE list_addr IS NULL AND sender_signals & 256 <> 0";

/// Mails read per transaction by [`backfill`].
pub const BATCH_SIZE: usize = 500;

/// Reads the list of every list mail stored before version 31, by batches
/// of `batch_size` in the order of their ids, then splits the
/// conversations they are in (module documentation). Each batch is one
/// transaction: a crash loses at most a batch, read again at the next
/// start.
///
/// `header(id, raw_hash)` gives the start of the raw file of a message
/// (`RawStore::read_header`), `None` when it cannot: the mail then names
/// no list (`''`). `on_batch` is called after each batch with what changed,
/// store lock held, so that the caller can announce it in order.
pub fn backfill(
    store: &Mutex<Store>,
    header: &dyn Fn(i64, Option<&[u8]>) -> Option<Vec<u8>>,
    batch_size: usize,
    on_batch: &mut dyn FnMut(&Store, &ChangeSet),
) -> Result<BackfillReport> {
    let started = Instant::now();
    let mut report = BackfillReport::default();
    let mut after = 0i64;
    loop {
        let todo: Vec<(i64, Option<Vec<u8>>)> = {
            let guard = store.lock().unwrap();
            let mut stmt = guard.conn().prepare_cached(
                "SELECT id, raw_hash FROM message INDEXED BY idx_message_list_pending
                  WHERE list_addr IS NULL AND sender_signals & 256 <> 0 AND id > ?1 ORDER BY id LIMIT ?2",
            )?;
            stmt.query_map(params![after, batch_size.max(1) as i64], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<std::result::Result<_, _>>()?
        };
        let Some(last) = todo.last() else { break };
        after = last.0;
        // The headers, without the store lock.
        let lists: Vec<String> = todo
            .iter()
            .map(|(id, hash)| {
                header(*id, hash.as_deref())
                    .and_then(|h| crate::ingest::parse_headers(&h).list_addr)
                    .unwrap_or_default()
            })
            .collect();
        let mut guard = store.lock().unwrap();
        let mut changes = ChangeSet::default();
        let tx = guard.transaction()?;
        let mut threads: BTreeSet<i64> = BTreeSet::new();
        for ((id, _), list) in todo.iter().zip(&lists) {
            // `list_addr IS NULL` again: inserted meanwhile, already read.
            let thread: Option<Option<i64>> = tx
                .prepare_cached("UPDATE message SET list_addr = ?2 WHERE id = ?1 AND list_addr IS NULL RETURNING thread_id")?
                .query_row(params![id, list], |r| r.get(0))
                .optional()?;
            report.read += 1;
            if let (Some(Some(t)), false) = (thread, list.is_empty()) {
                threads.insert(t);
            }
        }
        report.created += split_threads(&tx, &threads, &mut changes)? as u64;
        tx.commit()?;
        on_batch(&guard, &changes);
        drop(guard);
        // Let a waiting request take the lock (`senders::backfill`).
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    report.seconds = started.elapsed().as_secs_f64();
    Ok(report)
}

/// Splits `threads` and refreshes what that changed (subjects, counters
/// of the threads and folders). Returns the number of threads created.
fn split_threads(conn: &Connection, threads: &BTreeSet<i64>, changes: &mut ChangeSet) -> Result<usize> {
    let mut created = 0;
    let mut touched: BTreeSet<i64> = BTreeSet::new();
    let own = own_addresses(conn)?;
    for &t in threads {
        let new = split(conn, t, &HashMap::new(), &own, changes)?;
        if !new.is_empty() {
            created += new.len();
            touched.insert(t);
            touched.extend(new);
        }
    }
    for &t in &touched {
        refresh_subject(conn, t)?;
        for f in crate::refresh_thread(conn, t)? {
            changes.folders.insert(f);
        }
    }
    for f in &changes.folders {
        crate::refresh_folder_counts(conn, *f)?;
    }
    Ok(created)
}

/// The subject of a thread is the one of its first message (as
/// `Inserter::finish` sets it).
pub(crate) fn refresh_subject(conn: &Connection, thread_id: i64) -> Result<()> {
    conn.prepare_cached(
        "UPDATE thread SET subject = coalesce(
            (SELECT subject FROM message WHERE thread_id = ?1 ORDER BY date_received, id LIMIT 1), '')
          WHERE id = ?1",
    )?
    .execute([thread_id])?;
    Ok(())
}
