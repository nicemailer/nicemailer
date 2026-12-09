//! The Files screen's list (`specifications/fichiers.md`, section 9): one
//! page of the attachments of the current list of mails, with its perimeter
//! (the same as `list_threads`), its filters, its exclusions and its sort.
//!
//! The category and the folded name are columns ingestion computed (`kind`,
//! `name_norm`), so the query filters and sorts on them. The image shown in
//! the HTML body is the same rule as `attachments.rs::thread_attachments`
//! (`in_body_sql`), so the screen and the tiles under a message never
//! diverge. The duplicates are decided by the query, relative to what is
//! listed (`first_occurrence_sql`).
//!
//! The sort by date walks the messages in the order of
//! `idx_message_received` and stops after `limit` rows; the other sorts walk
//! the matching `attachment` index (`idx_attachment_name`, `…_size`,
//! `…_kind`) or sort the rows found. The cursor is opaque and only valid with
//! the sort that produced it (`fichiers.md`, section 5).

use nm_core::FolderRole;
use nm_api::{AttachmentDirection, AttachmentKind, AttachmentRow, AttachmentSort, ThreadFilter, fold_name};
use rusqlite::types::Value;

use crate::attachments::{in_body_sql, small_image_sql};
use crate::queries::{address_condition, fts_phrase, fts_words, is_literal, literal_condition};
use crate::{Result, Store, StoreError};

/// The perimeter of a Files list: exactly one variant, as in `list_threads`
/// (`folder_id` / `folder_ids` / `everything`, resolved by the caller).
#[derive(Debug, Clone, PartialEq)]
pub enum AttachmentScope {
    /// One or several real folders: `m.folder_id IN (…)`. The ids are
    /// integers from the store, written into the SQL text.
    Folders(Vec<i64>),
    /// Everything: every message, of one account (`Some`) or of all (`None`).
    Everything(Option<i64>),
    /// All Mail: every folder but Deleted, Junk and Banned
    /// (`FolderRole::OUT_OF_ALL_MAIL`), as `list_all_mail` reads them.
    AllMail(Option<i64>),
    /// Work: Inbox, Todo and Waiting (`FolderRole::WORK`).
    Work(Option<i64>),
}

/// The perimeter resolved to a test on the message alone (`resolve_scope`):
/// its folders, or its account.
///
/// Why on the message, never through a join on `folder`: SQLite tests each
/// condition as soon as the tables it reads are joined. A condition on
/// `folder.role` waits for the folder, after the message; the duplicates'
/// `NOT EXISTS` and the test of the HTML body's images, which read only
/// the attachment and the message, then ran first, on every attachment of
/// the mailbox, before the perimeter dropped them. In a small perimeter
/// (Work) sorted by name, that was the whole index of names: seconds, up to
/// a minute on 160,000 attachments. On the message, the perimeter is
/// tested first (it comes first in the `WHERE`, `listed_sql`), and the
/// subqueries run only for the rows it keeps.
#[derive(Debug, Clone, PartialEq)]
enum MessageScope {
    /// `m.folder_id IN (…)`: integers from the store, written into the SQL
    /// text. Empty: nothing.
    Folders(Vec<i64>),
    /// Every message, of one account (`Some`) or of all (`None`).
    Account(Option<i64>),
    /// Every message but those of these folders, of one account or of all:
    /// All Mail, which leaves out a few folders (Deleted, Junk, Banned).
    /// Said this way rather than as the list of the folders it keeps: a
    /// `folder_id IN (…)` of nearly every folder leads SQLite to read each
    /// folder through its index and sort the whole mailbox (over a second
    /// on 160,000 attachments), where `NOT IN` lets the date sort walk
    /// `idx_message_received` and stop after the page.
    AllBut(Vec<i64>, Option<i64>),
}

/// The SQL condition of the perimeter, on the message alias `m` (that of
/// the listed row, or of an older occurrence of its file,
/// `first_occurrence_sql`). The account id is a bound parameter: no client
/// text is written into the SQL.
fn scope_sql(scope: &MessageScope, m: &str, unindexed: bool, bind: &mut dyn FnMut(Value) -> String) -> String {
    match scope {
        MessageScope::Folders(ids) if ids.is_empty() => "0".to_string(),
        MessageScope::Folders(ids) => {
            let set = ids.iter().map(i64::to_string).collect::<Vec<_>>().join(",");
            // SQL note: the unary `+` makes the column an expression, which
            // no index serves (`unindexed`). The date sort of a large
            // perimeter then walks the dates instead of reading the folders
            // and sorting them (`Store::is_large`); and the duplicates'
            // check starts from the conversation and the copies of the
            // message, not from every older message of the folders
            // (`first_occurrence_sql`).
            let plus = if unindexed { "+" } else { "" };
            format!("{plus}{m}.folder_id IN ({set})")
        }
        MessageScope::Account(None) => "1".to_string(),
        MessageScope::Account(Some(account)) => {
            let a = bind(Value::Integer(*account));
            format!("{m}.account_id = {a}")
        }
        MessageScope::AllBut(out, account) => {
            let set = out.iter().map(i64::to_string).collect::<Vec<_>>().join(",");
            let mut sql = format!("{m}.folder_id NOT IN ({set})");
            if let Some(account) = account {
                let a = bind(Value::Integer(*account));
                sql.push_str(&format!(" AND {m}.account_id = {a}"));
            }
            sql
        }
    }
}

/// What makes a mail the user's own (`fichiers.md`, section 3): the rule
/// of the mail list (`queries.rs`, `is_mine`) written in SQL — its sender
/// is one of the mailbox's addresses, or it is in Sent or Drafts — wherever
/// it is filed: a reply filed with its conversation in Archive is still
/// sent. Read once per request (`Store::mine`).
pub(crate) struct Mine {
    /// The folders of Sent and Drafts, of every account.
    folders: Vec<i64>,
    /// The rows of `address` of the mailbox's addresses.
    addresses: Vec<i64>,
}

impl Mine {
    /// The condition on the message alias `m`: integers of the store
    /// written into the SQL, so the same text serves in the `WHERE`, the
    /// columns and the sort without numbering parameters again. A test on
    /// ids, not on `lower(from_addr)`: the sort by From / To runs it on
    /// every row of the perimeter, and a text function per row cost a
    /// fifth more; `coalesce` keeps a mail without sender "not mine"
    /// rather than unknown.
    fn sql(&self, m: &str) -> String {
        let mut ors = Vec::new();
        if !self.folders.is_empty() {
            let set = self.folders.iter().map(i64::to_string).collect::<Vec<_>>().join(",");
            ors.push(format!("{m}.folder_id IN ({set})"));
        }
        if !self.addresses.is_empty() {
            let set = self.addresses.iter().map(i64::to_string).collect::<Vec<_>>().join(",");
            ors.push(format!("coalesce({m}.from_address_id, 0) IN ({set})"));
        }
        if ors.is_empty() { "0".to_string() } else { format!("({})", ors.join(" OR ")) }
    }
}

/// What a request lists, shared by the row and by the older occurrences of
/// its file (`first_occurrence_sql`): the perimeter, the criteria, the
/// direction (Received / Sent) and what makes a mail the user's.
struct Listing<'a> {
    scope: &'a MessageScope,
    filter: &'a ThreadFilter,
    tags: &'a crate::queries::TagIds,
    mine: &'a Mine,
    direction: Option<AttachmentDirection>,
}

/// What makes an attachment a row of the list, before the duplicates and
/// the screen's own filters: in the perimeter, on a message that satisfies
/// the criteria itself (`fichiers.md`, section 3), in the direction asked,
/// and not an image of the HTML body (`in_body_sql`). `a` and `m` are the
/// aliases of the attachment and its message.
///
/// In that order, cheapest first: SQLite tests the conditions of one join
/// level in the order of the `WHERE`, and the body test reads the HTML of
/// the message. It names the message `m` rather than `a.message_id`, so
/// that it waits for the message's level, after the perimeter
/// (`MessageScope`).
///
/// The direction is part of what is listed, and so is tested on the older
/// occurrences of a file too: with Received, a file Helen sent back after
/// the user sent it is listed, the user's own copy not being listed and
/// hiding nothing (section 3, "les doublons").
fn listed_sql(l: &Listing, (a, m): (&str, &str), unindexed: bool, bind: &mut dyn FnMut(Value) -> String) -> String {
    let mut sql = scope_sql(l.scope, m, unindexed, bind);
    sql.push_str(&filter_sql(l.filter, l.tags, m, bind));
    match l.direction {
        Some(AttachmentDirection::Sent) => sql.push_str(&format!(" AND {}", l.mine.sql(m))),
        Some(AttachmentDirection::Received) => sql.push_str(&format!(" AND NOT {}", l.mine.sql(m))),
        None => {}
    }
    sql.push_str(&format!(" AND NOT ({})", in_body_sql(a, m)));
    sql
}

/// The duplicates (`fichiers.md`, section 3): the row is kept only if no
/// older occurrence of its file is itself listed. An occurrence is the same
/// file (same size, type and name) on the same message (two identical
/// parts), in the same conversation (attached again to a reply), or on a
/// copy of the message (same `link_key`: another folder, another account);
/// "older" is by the reception date of its message, then the ids, so that
/// exactly one occurrence is kept: the one of the message that brought the
/// file, which "aller au mail" opens.
///
/// Why at query time, not a flag stored at ingestion: whether a file is a
/// repeat depends on what is listed. A flag computed when the body arrives
/// is wrong when the bodies come newest first (the first synchronization,
/// `bodies_missing`), hides the file when its oldest occurrence is outside
/// the perimeter (sent by the user, in another folder or account, from
/// another sender than the one filtered), and stays wrong after the oldest
/// occurrence is deleted or two conversations are merged. Here nothing is
/// stored, and the check is made in two steps, each bounded by a few rows:
/// - is there another copy of the file at all? One probe of
///   `idx_attachment_file` (same size, type and name); for most files, no,
///   and the check ends there;
/// - if so, the messages related to the row's — itself, its conversation
///   (`idx_message_thread`), its copies (`idx_message_link`) — and their
///   attachments (`idx_attachment_cid`, by message), tested for the same
///   file, older, and themselves listed.
///
/// Not the other way round, from every copy of the file: a nameless text
/// part of 119 bytes can come back 8,000 times in a mailbox, and reading
/// every copy for each copy cost a minute. The `+` before `pa.size` keeps
/// SQLite from reading the attachments of a related message through the
/// file's index, which would bring back those thousands of copies; and the
/// perimeter of the copy is tested without its index (`scope_sql`,
/// `unindexed`), so that the walk starts from the conversation, not from
/// every older message of the perimeter's folders.
///
/// The screen's other filters (`/`, Type…, small images) need not be tested on
/// the occurrence: the same name, type and size give the same folded name,
/// the same category and the same smallness.
fn first_occurrence_sql(l: &Listing, bind: &mut dyn FnMut(Value) -> String) -> String {
    // `IS` rather than `=`: a file without name (NULL) is the same file as
    // another without name, and SQLite uses the index for `IS` too.
    format!(
        "NOT (EXISTS (SELECT 1 FROM attachment c
                        WHERE c.size IS a.size AND c.mime_type = a.mime_type AND c.filename IS a.filename
                          AND c.id <> a.id)
              AND EXISTS (SELECT 1 FROM message pm
               CROSS JOIN attachment pa ON pa.message_id = pm.id
              WHERE (pm.id = m.id OR pm.thread_id = m.thread_id OR pm.link_key = m.link_key)
                AND +pa.size IS a.size AND pa.mime_type = a.mime_type AND pa.filename IS a.filename
                AND pa.id <> a.id
                AND (pm.date_received, pm.id, pa.id) < (m.date_received, m.id, a.id)
                AND {}))",
        listed_sql(l, ("pa", "pm"), true, bind)
    )
}

/// The SQL conditions of the attribute filters, applied to the message (alias
/// `m`: the listed row's message, or an older occurrence's) that carries the
/// attachment (`fichiers.md`, section 3): the criteria
/// that apply to a message are tested on the message — with « De : alice »,
/// the files Bob attached in the same thread do not appear — and the ones
/// that only apply to the conversation (conversation or single mail,
/// conversation dates, answered) are tested on the thread, so every message
/// of a retained conversation qualifies.
///
/// Each condition is a set of message ids computed once, or a test on the row
/// itself: never a subquery run for each row of the list.
fn filter_sql(f: &ThreadFilter, tags: &crate::queries::TagIds, m: &str, bind: &mut dyn FnMut(Value) -> String) -> String {
    // Every field of the filter, named: an attribute added to `ThreadFilter`
    // for the mail list stops the build here until this screen applies it
    // too — the list and Files take the same filter (`fichiers.md`,
    // section 9), and a criterion silently ignored would list files the
    // mail list does not show.
    //
    // Rust note: a struct pattern without `..` must name every field;
    // `field: _` names it without binding it.
    let ThreadFilter {
        seen: _,
        flagged: _,
        attachments: _,
        answered: _,
        conversation: _,
        from: _,
        not_from: _,
        to: _,
        not_to: _,
        with: _,
        not_with: _,
        contains: _,
        text: _,
        subject: _,
        after: _,
        before: _,
        mail_after: _,
        mail_before: _,
        tag: _,
        tags: _,
        not_tags: _, // resolved in `tags.excluded` (`Store::tag_ids`)
        no_tag: _,
        group_id: _,
        group_ids: _,
        not_group_ids: _,
        no_group: _,
        address_id: _,
        human: _,
        last_word_mine: _,
        thread_ids: _,
    } = f;
    let mut sql = String::new();
    let member = |yes: bool, set: &str| format!(" AND {m}.id {} ({set})", if yes { "IN" } else { "NOT IN" });
    // Read, flagged, with attachments: columns of the message itself.
    if let Some(seen) = f.seen {
        sql.push_str(&format!(" AND {m}.is_seen = {}", if seen { 1 } else { 0 }));
    }
    if let Some(yes) = f.flagged {
        sql.push_str(&format!(" AND {m}.is_flagged = {}", if yes { 1 } else { 0 }));
    }
    if let Some(yes) = f.attachments {
        sql.push_str(&format!(" AND {m}.has_attachments = {}", if yes { 1 } else { 0 }));
    }
    // From, and To / Cc: the address set, as in `filter_clause`, but on the
    // message. `coalesce(…, 0)` keeps a message without sender in a "not
    // from" (NULL NOT IN (…) would be unknown, and the row would leave).
    let address_set = |list: &[String], bind: &mut dyn FnMut(Value) -> String| -> Option<String> {
        let ors: Vec<String> =
            list.iter().filter(|v| !v.trim().is_empty()).map(|v| address_condition(v, bind)).collect();
        if ors.is_empty() {
            return None;
        }
        Some(format!("SELECT id FROM address WHERE {}", ors.join(" OR ")))
    };
    if let Some(ids) = address_set(&f.from, bind) {
        sql.push_str(&format!(" AND coalesce({m}.from_address_id, 0) IN ({ids})"));
    }
    if let Some(ids) = address_set(&f.not_from, bind) {
        sql.push_str(&format!(" AND coalesce({m}.from_address_id, 0) NOT IN ({ids})"));
    }
    let recipients = |ids: String| {
        format!(
            "SELECT ma.message_id FROM message_address ma WHERE ma.address_id IN ({ids}) AND ma.role IN ('to', 'cc')"
        )
    };
    if let Some(ids) = address_set(&f.to, bind) {
        sql.push_str(&member(true, &recipients(ids)));
    }
    if let Some(ids) = address_set(&f.not_to, bind) {
        sql.push_str(&member(false, &recipients(ids)));
    }
    // With (`ui.md`, "Avec…"): the message is from one of the values or to
    // one of them — the files received from a person and those sent to
    // them (section 3). The set of addresses is written once and read
    // twice: its numbered parameters may appear twice in the SQL.
    if let Some(ids) = address_set(&f.with, bind) {
        sql.push_str(&format!(" AND (coalesce({m}.from_address_id, 0) IN ({ids}) OR {m}.id IN ({}))", recipients(ids.clone())));
    }
    if let Some(ids) = address_set(&f.not_with, bind) {
        sql.push_str(&format!(
            " AND coalesce({m}.from_address_id, 0) NOT IN ({ids}) AND {m}.id NOT IN ({})",
            recipients(ids.clone())
        ));
    }
    // Text criteria (`/`, Text…, Subject…): the full-text index, at the
    // message: `m.id IN (SELECT message_fts.rowid …)`, like `text_clause`
    // but on the message id rather than the thread id.
    for (query, columns) in [(&f.contains, ""), (&f.text, "{subject body} : "), (&f.subject, "subject : ")] {
        if let Some(q) = query.as_deref() {
            let (wanted, excluded) = fts_words(q);
            if !wanted.is_empty() {
                let match_q = wanted.iter().map(|w| fts_phrase(w, columns)).collect::<Vec<_>>().join(" ");
                let p = bind(Value::Text(match_q));
                let mut set = format!("SELECT message_fts.rowid FROM message_fts WHERE message_fts MATCH {p}");
                for w in wanted.iter().filter(|w| is_literal(w)) {
                    set.push_str(&format!(" AND {}", literal_condition(w, columns, bind)));
                }
                // Or the private title of the mail's thread holds the words
                // (`ui.md`, "Titre privé d'une conversation"): the Files
                // screen keeps the perimeter of the list it comes from.
                match crate::queries::titled_threads(&wanted, true, bind) {
                    Some(titled) => sql.push_str(&format!(
                        " AND ({m}.id IN ({set}) OR coalesce({m}.thread_id, 0) IN ({titled}))"
                    )),
                    None => sql.push_str(&member(true, &set)),
                }
            }
            if let Some(titled) = crate::queries::titled_threads(&excluded, false, bind) {
                sql.push_str(&format!(" AND coalesce({m}.thread_id, 0) NOT IN ({titled})"));
            }
            let (literal, plain): (Vec<&String>, Vec<&String>) = excluded.iter().partition(|w| is_literal(w));
            if !plain.is_empty() {
                let match_q = plain.iter().map(|w| fts_phrase(w, columns)).collect::<Vec<_>>().join(" OR ");
                let p = bind(Value::Text(match_q));
                sql.push_str(&member(false, &format!("SELECT message_fts.rowid FROM message_fts WHERE message_fts MATCH {p}")));
            }
            for w in literal {
                let match_q = fts_phrase(w, columns);
                let p = bind(Value::Text(match_q));
                let set = format!(
                    "SELECT message_fts.rowid FROM message_fts WHERE message_fts MATCH {p} AND {}",
                    literal_condition(w, columns, bind)
                );
                sql.push_str(&member(false, &set));
            }
        }
    }
    // Mail date…: on the message, the column the index holds.
    if let Some(after) = f.mail_after {
        let p = bind(Value::Integer(after));
        sql.push_str(&format!(" AND {m}.date_received >= {p}"));
    }
    if let Some(before) = f.mail_before {
        let p = bind(Value::Integer(before));
        sql.push_str(&format!(" AND {m}.date_received < {p}"));
    }
    // Tags: a message carries the keyword of one of the tags named (`tag_ids`
    // resolved them, in every account).
    let tagged = |ids: &[i64]| {
        let ids = ids.iter().map(i64::to_string).collect::<Vec<_>>().join(",");
        format!(
            "SELECT mk.message_id FROM tag tg
               JOIN message_keyword mk ON mk.keyword = tg.keyword
               JOIN message mm ON mm.id = mk.message_id AND mm.account_id = tg.account_id
              WHERE tg.id IN ({ids})"
        )
    };
    for (asked, ids) in [(f.tag.is_some(), &tags.tag), (!f.tags.is_empty(), &tags.wanted)] {
        if !asked {
            continue;
        }
        if ids.is_empty() {
            sql.push_str(" AND 0");
        } else {
            sql.push_str(&member(true, &tagged(ids)));
        }
    }
    if !tags.excluded.is_empty() {
        sql.push_str(&member(false, &tagged(&tags.excluded)));
    }
    if f.no_tag {
        sql.push_str(&member(
            false,
            "SELECT mk.message_id FROM tag tg
               CROSS JOIN message_keyword mk ON mk.keyword = tg.keyword
               JOIN message mm ON mm.id = mk.message_id AND mm.account_id = tg.account_id
              WHERE tg.date_deleted IS NULL",
        ));
    }
    // A group or a contact: the message is from one of the addresses or to
    // them (To, Cc) — the union of `filter_clause`, on the message.
    let people = |ids: &str| {
        format!(
            "SELECT m2.id FROM message m2 WHERE coalesce(m2.from_address_id, 0) IN ({ids})
             UNION ALL
             SELECT ma.message_id FROM message_address ma WHERE ma.address_id IN ({ids}) AND ma.role IN ('to', 'cc')"
        )
    };
    let mut members = |group: i64| {
        let g = bind(Value::Integer(group));
        format!("SELECT address_id FROM contact_group_member WHERE group_id = {g} AND date_removed IS NULL")
    };
    if let Some(group) = f.group_id {
        sql.push_str(&member(true, &people(&members(group))));
    }
    for (wanted, ids) in [(true, &f.group_ids), (false, &f.not_group_ids)] {
        if ids.is_empty() {
            continue;
        }
        let list = ids.iter().map(|g| bind(Value::Integer(*g))).collect::<Vec<_>>().join(", ");
        let set = format!("SELECT address_id FROM contact_group_member WHERE group_id IN ({list}) AND date_removed IS NULL");
        sql.push_str(&member(wanted, &people(&set)));
    }
    if f.no_group {
        let all = "SELECT gm.address_id FROM contact_group_member gm
                     JOIN contact_group g ON g.id = gm.group_id AND g.date_deleted IS NULL
                    WHERE gm.date_removed IS NULL";
        sql.push_str(&member(false, &people(all)));
    }
    if let Some(address) = f.address_id {
        let a = bind(Value::Integer(address));
        sql.push_str(&member(true, &people(&a)));
    }
    // The criteria that only apply to the conversation: every message of a
    // retained thread qualifies (`fichiers.md`, section 3).
    if let Some(yes) = f.conversation {
        let op = if yes { ">" } else { "=" };
        sql.push_str(&format!(
            " AND EXISTS (SELECT 1 FROM thread t WHERE t.id = {m}.thread_id AND t.message_count {op} 1)"
        ));
    }
    if let Some(after) = f.after {
        let p = bind(Value::Integer(after));
        sql.push_str(&format!(" AND EXISTS (SELECT 1 FROM thread t WHERE t.id = {m}.thread_id AND t.date_last_received >= {p})"));
    }
    if let Some(before) = f.before {
        let p = bind(Value::Integer(before));
        sql.push_str(&format!(" AND EXISTS (SELECT 1 FROM thread t WHERE t.id = {m}.thread_id AND t.date_last_received < {p})"));
    }
    if let Some(yes) = f.answered {
        let set = "SELECT thread_id FROM message WHERE is_answered = 1 AND thread_id IS NOT NULL
                   UNION ALL
                   SELECT sm.thread_id FROM folder sf CROSS JOIN message sm ON sm.folder_id = sf.id
                    WHERE sf.role = 'sent' AND sm.in_reply_to IS NOT NULL AND sm.thread_id IS NOT NULL";
        sql.push_str(&format!(" AND coalesce({m}.thread_id, 0) {}IN ({set})", if yes { "" } else { "NOT " }));
    }
    if let Some(yes) = f.human {
        sql.push_str(&format!(
            " AND EXISTS (SELECT 1 FROM thread t WHERE t.id = {m}.thread_id AND t.has_person = {})",
            if yes { 1 } else { 0 }
        ));
    }
    // Last word: a criterion of the conversation (`fichiers.md`, section
    // 3), every file of a retained conversation listed.
    if let Some(mine) = f.last_word_mine {
        sql.push_str(&format!(
            " AND EXISTS (SELECT 1 FROM thread t WHERE t.id = {m}.thread_id AND t.last_is_mine = {})",
            if mine { 1 } else { 0 }
        ));
    }
    if !f.thread_ids.is_empty() {
        let ids = f.thread_ids.iter().map(i64::to_string).collect::<Vec<_>>().join(",");
        sql.push_str(&format!(" AND {m}.thread_id IN ({ids})"));
    }
    sql
}

/// The first recipient of the message `message_id` (To before Cc, then
/// Bcc, in their order): the person a sent file went to, as the mail list
/// names it (`queries.rs`, `FIRST_RECIPIENT`). `column` is what to read of
/// them: `ra.name`, `ra.addr`, or the name shown.
///
/// One lookup per role, To first, each a seek in the primary key of
/// `message_address` (`message_id, role, position`) that stops at its first
/// row; a sent mail nearly always has a To, so one lookup. Not one query
/// ordered by `role = 'to' DESC`: that sorts the recipients of each mail,
/// and the sort by From / To runs it for every sent file of the perimeter
/// (200 ms more on the generated base).
fn first_recipient_sql(message_id: &str, column: &str) -> String {
    let of = |role: &str| {
        format!(
            "(SELECT {column} FROM message_address rma JOIN address ra ON ra.id = rma.address_id
               WHERE rma.message_id = {message_id} AND rma.role = '{role}' ORDER BY rma.position LIMIT 1)"
        )
    };
    format!("coalesce({}, {}, {})", of("to"), of("cc"), of("bcc"))
}

/// The sort: the ORDER BY expression, and the letter that tags the cursor.
fn sort_sql(sort: AttachmentSort, mine: &Mine) -> (String, char) {
    match sort {
        // The reception date of the message: the walk goes through
        // `idx_message_received` and stops after the page.
        AttachmentSort::Date => ("m.date_received".into(), 'd'),
        AttachmentSort::Name => ("a.name_norm".into(), 'n'),
        // The name the From / To column shows, without its arrow
        // (`fichiers.md`, section 5): a file sent to Helen sorts with the
        // files received from her. `''` last: a mail without any sender
        // still has a key, and the row comparison of the cursor never
        // meets a NULL.
        AttachmentSort::Sender => (
            format!(
                "lower(CASE WHEN {} THEN coalesce({}, '')
                            ELSE coalesce(nullif(trim(ad.name), ''), nullif(trim(m.from_name), ''), m.from_addr, '') END)",
                mine.sql("m"),
                first_recipient_sql("m.id", "coalesce(nullif(trim(ra.name), ''), ra.addr)")
            ),
            's',
        ),
        // `a.size` itself, not `coalesce(a.size, 0)`: an expression would
        // keep SQLite from walking `idx_attachment_size`, and it would sort
        // the whole table. Ingestion always writes the size, and the
        // version 17 migration set the old NULLs to 0.
        AttachmentSort::Size => ("a.size".into(), 'z'),
        AttachmentSort::Kind => ("a.kind".into(), 'k'),
    }
}

/// The letter that tags the cursor of a sort (`sort_sql`).
fn sort_letter(sort: AttachmentSort) -> char {
    match sort {
        AttachmentSort::Date => 'd',
        AttachmentSort::Name => 'n',
        AttachmentSort::Sender => 's',
        AttachmentSort::Size => 'z',
        AttachmentSort::Kind => 'k',
    }
}

/// Parses an opaque cursor: `<sort letter>:<key>:<attachment id>`, the key
/// being an integer for the date and the size, a text for the others. A
/// cursor made by another sort is refused (`fichiers.md`, section 12).
fn parse_cursor(cursor: &str, sort: AttachmentSort) -> Result<(Value, i64)> {
    let err = || StoreError::InvalidParams(format!("invalid cursor: {cursor}"));
    let (letter, rest) = cursor.split_once(':').ok_or_else(err)?;
    let expected = sort_letter(sort);
    if letter.len() != 1 || !letter.starts_with(expected) {
        return Err(StoreError::InvalidParams(format!("cursor of another sort: {cursor}")));
    }
    let (key, id) = rest.rsplit_once(':').ok_or_else(err)?;
    let id: i64 = id.parse().map_err(|_| err())?;
    let key = match sort {
        AttachmentSort::Date | AttachmentSort::Size => Value::Integer(key.parse().map_err(|_| err())?),
        _ => Value::Text(key.to_string()),
    };
    Ok((key, id))
}

impl Store {
    /// The perimeter as a test on the message (`MessageScope`): the
    /// virtual folders become the ids of their folders, read here once per
    /// request — a few rows of `folder`.
    ///
    /// `folder.role` holds the role's name (`FolderRole::as_str`: 'inbox',
    /// 'deleted'…), not the one-letter code of `thread.folder`
    /// (`FolderRole::code`). A regression: the codes were written in the
    /// query, so Work matched no folder and All Mail kept Deleted, Junk and
    /// Banned. The names are taken from `FolderRole`, never typed. All
    /// Mail keeps the folders without a role, as `list_all_mail` does: it
    /// leaves out only the folders of its three roles.
    fn resolve_scope(&self, scope: &AttachmentScope) -> Result<MessageScope> {
        // The folders of three roles, of one account or of all.
        let folders = |roles: &[FolderRole; 3], account: Option<i64>| -> Result<Vec<i64>> {
            let names: Vec<&str> = roles.iter().map(|r| r.as_str()).collect();
            let mut stmt = self.conn.prepare_cached(
                "SELECT id FROM folder WHERE (?1 IS NULL OR account_id = ?1) AND role IN (?2, ?3, ?4) ORDER BY id",
            )?;
            let ids = stmt
                .query_map(rusqlite::params![account, names[0], names[1], names[2]], |r| r.get(0))?
                .collect::<std::result::Result<Vec<i64>, _>>()?;
            Ok(ids)
        };
        Ok(match scope {
            AttachmentScope::Folders(ids) => MessageScope::Folders(ids.clone()),
            AttachmentScope::Everything(account) => MessageScope::Account(*account),
            // Every account's: the account, if any, is tested on the
            // message.
            AttachmentScope::AllMail(account) => {
                MessageScope::AllBut(folders(&FolderRole::OUT_OF_ALL_MAIL, None)?, *account)
            }
            AttachmentScope::Work(account) => MessageScope::Folders(folders(&FolderRole::WORK, *account)?),
        })
    }

    /// What makes a mail the user's (`Mine`): the folders of Sent and
    /// Drafts, and the mailbox's addresses (`own`, those of
    /// `accounts.toml` the caller gives, with the archive accounts').
    fn mine(&self, own: &[String]) -> Result<Mine> {
        let folders = self
            .conn
            .prepare_cached("SELECT id FROM folder WHERE role IN (?1, ?2) ORDER BY id")?
            .query_map(rusqlite::params![FolderRole::Sent.as_str(), FolderRole::Drafts.as_str()], |r| r.get(0))?
            .collect::<std::result::Result<Vec<i64>, _>>()?;
        // `address.addr` is stored trimmed and lowercase (`insert.rs`), and
        // `own_addresses` returns lowercase trimmed strings, so direct equality
        // uses the unique index on `address(addr)`.
        let own: Vec<String> = self.own_addresses(own)?.into_iter().collect();
        let addresses = if own.is_empty() {
            Vec::new()
        } else {
            let marks = (1..=own.len()).map(|i| format!("?{i}")).collect::<Vec<_>>().join(",");
            self.conn
                .prepare(&format!("SELECT id FROM address WHERE addr IN ({marks})"))?
                .query_map(rusqlite::params_from_iter(own.iter()), |r| r.get(0))?
                .collect::<std::result::Result<Vec<i64>, _>>()?
        };
        Ok(Mine { folders, addresses })
    }

    /// Whether a perimeter of folders holds 5 % of the mailbox's messages
    /// or more, by the counters of `folder` (`total_count`): a few rows,
    /// read once per request.
    ///
    /// It decides how the date sort reads the messages. A large perimeter
    /// (a busy Work, several big folders) is best read by walking
    /// `idx_message_received`, which stops after the page; read through
    /// the folders' index, all its attachments would be sorted, each with
    /// the duplicates' check (half a second on the generated base). A small
    /// one (a Work of a few mails, an empty Inbox) is best read through the
    /// folders: walking the dates would read the whole mailbox to find a
    /// few rows (over 200 ms on a real mailbox of 400,000 messages,
    /// against 40). SQLite cannot tell the two apart from the query alone.
    /// The threshold sits between the two cases measured: a Work of 15 %
    /// of the messages (the generated base) walks the dates and finds a
    /// page within a few hundred messages; a Work of 29 messages out of
    /// 400,000 (a real mailbox) reads its folders. A stale counter only
    /// costs speed, never a wrong row.
    fn is_large(&self, scope: &MessageScope) -> Result<bool> {
        let MessageScope::Folders(ids) = scope else { return Ok(false) };
        if ids.is_empty() {
            return Ok(false);
        }
        let set = ids.iter().map(i64::to_string).collect::<Vec<_>>().join(",");
        let (inside, all): (i64, i64) = self.conn.query_row(
            &format!(
                "SELECT coalesce(sum(CASE WHEN id IN ({set}) THEN total_count END), 0), coalesce(sum(total_count), 0)
                   FROM folder"
            ),
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        Ok(inside > 0 && inside * 20 >= all)
    }

    /// One page of the Files screen (`fichiers.md`, section 9): the
    /// attachments of the messages of `scope` that satisfy `filter` themselves,
    /// without the images shown in the HTML body, the duplicates and (unless
    /// `small_images`) the small images. Returns the rows, the cursor of the
    /// next page, and how many small images the scope holds hidden (counted
    /// up to 1 000; `None` on the pages after the first, which have the same
    /// count).
    ///
    /// `direction`: only the files received, or only those sent (section
    /// 2). `own`: the mailbox's addresses `accounts.toml` holds, which only
    /// the caller knows (the daemon), for what makes a mail the user's
    /// (`Mine`), as for `get_thread`.
    #[allow(clippy::too_many_arguments)]
    pub fn list_attachments(
        &self,
        scope: &AttachmentScope,
        filter: &ThreadFilter,
        name: Option<&str>,
        kinds: &[AttachmentKind],
        not_kinds: &[AttachmentKind],
        small_images: bool,
        direction: Option<AttachmentDirection>,
        sort: AttachmentSort,
        ascending: bool,
        cursor: Option<&str>,
        limit: u32,
        own: &[String],
    ) -> Result<(Vec<AttachmentRow>, Option<String>, Option<u32>)> {
        let tags = self.tag_ids(filter)?;
        let scope = &self.resolve_scope(scope)?;
        let mine = self.mine(own)?;
        let listing = Listing { scope, filter, tags: &tags, mine: &mine, direction };
        // The WHERE shared by the page query and the count of the hidden
        // small images: everything but the sort, the cursor and the limit.
        // `small`: `Some(false)` leaves the small images out, `Some(true)`
        // keeps only them (the count), `None` takes both.
        let where_for = |small: Option<bool>, walk_dates: bool, bind: &mut dyn FnMut(Value) -> String| -> String {
            let mut sql = listed_sql(&listing, ("a", "m"), walk_dates, bind);
            sql.push_str(&format!(" AND {}", first_occurrence_sql(&listing, bind)));
            match small {
                Some(false) => sql.push_str(&format!(" AND NOT ({})", small_image_sql())),
                Some(true) => sql.push_str(&format!(" AND ({})", small_image_sql())),
                None => {}
            }
            if let Some(n) = name.map(str::trim).filter(|n| !n.is_empty()) {
                // The name filter matches the folded name: fold the typed
                // text the same way (`fold_name`), so case and accents do not
                // matter. `%` and `_` are LIKE wildcards: escaped.
                let folded = fold_name(n);
                let pattern = format!("%{}%", folded.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"));
                let p = bind(Value::Text(pattern));
                sql.push_str(&format!(" AND a.name_norm LIKE {p} ESCAPE '\\'"));
            }
            // The categories are the enum's own strings, not client text.
            if !kinds.is_empty() {
                let list = kinds.iter().map(|k| format!("'{}'", k.as_str())).collect::<Vec<_>>().join(",");
                sql.push_str(&format!(" AND a.kind IN ({list})"));
            }
            if !not_kinds.is_empty() {
                let list = not_kinds.iter().map(|k| format!("'{}'", k.as_str())).collect::<Vec<_>>().join(",");
                sql.push_str(&format!(" AND a.kind NOT IN ({list})"));
            }
            sql
        };
        // Rust note: each query numbers its own parameters from ?1, so each
        // has its own `values` and its own `bind` closure pushing into it.
        let mut values: Vec<Value> = Vec::new();
        let large = self.is_large(scope)?;
        let small_folders = matches!(scope, MessageScope::Folders(_)) && !large;
        let walk_dates = sort == AttachmentSort::Date && large;
        let where_sql = where_for(if small_images { None } else { Some(false) }, walk_dates, &mut |v: Value| -> String {
            values.push(v);
            format!("?{}", values.len())
        });
        // The count of the hidden small images, over the same scope and
        // filters, capped at 1 000 (`fichiers.md`, section 3). Only with the
        // first page: the next pages have the same scope and filters, so the
        // same count, and a long scroll would otherwise run it once per page.
        // For a small folder perimeter, drive from `message` so a tiny folder
        // does not scan the global `attachment` index.
        let hidden: Option<i64> = if cursor.is_some() {
            None
        } else {
            let mut count_values: Vec<Value> = Vec::new();
            let count_where = where_for(Some(true), false, &mut |v: Value| -> String {
                count_values.push(v);
                format!("?{}", count_values.len())
            });
            let count_from = if small_folders {
                "FROM message m CROSS JOIN attachment a ON a.message_id = m.id"
            } else {
                "FROM attachment a JOIN message m ON m.id = a.message_id"
            };
            Some(self.conn.query_row(
                &format!(
                    "SELECT count(*) FROM (
                       SELECT 1 {count_from}
                        WHERE {count_where}
                        LIMIT 1000
                     )"
                ),
                rusqlite::params_from_iter(count_values),
                |r| r.get(0),
            )?)
        };
        if limit == 0 {
            return Ok((Vec::new(), None, hidden.map(|h| h.min(1000) as u32)));
        }
        // The page. The sender's name is the contact's (`address.name`), else
        // the display name of the header; the address is the fallback the
        // client shows.
        let (sort_expr, sort_letter) = sort_sql(sort, &mine);
        let dir = if ascending { "ASC" } else { "DESC" };
        // The sort by date (or a small folder perimeter under any sort) walks
        // `message` first and joins each message's attachments through
        // `idx_attachment_cid`. Large scopes under non-Date sorts start from
        // `attachment` to walk the sort-key index (`idx_attachment_size`,
        // `idx_attachment_name`…) and stop after one page.
        let from = if sort == AttachmentSort::Date || small_folders {
            "FROM message m
               CROSS JOIN attachment a ON a.message_id = m.id
               LEFT JOIN address ad ON ad.id = m.from_address_id"
        } else {
            "FROM attachment a
               CROSS JOIN message m ON m.id = a.message_id
               LEFT JOIN address ad ON ad.id = m.from_address_id"
        };
        // A sent file: the user's mail (`fichiers.md`, section 4).
        let mine_sql = mine.sql("m");
        let mut sql = format!(
            "SELECT a.id AS aid, a.message_id AS mid, m.thread_id, m.folder_id, m.account_id, m.date_received,
                    a.filename, a.mime_type, a.kind, coalesce(a.size, 0),
                    coalesce(ad.name, m.from_name), m.from_addr, m.subject, m.link_key,
                    {sort_expr} AS sort_key, {mine_sql} AS sent
               {from}
              WHERE {where_sql}"
        );
        if let Some(c) = cursor {
            let (key, id) = parse_cursor(c, sort)?;
            values.push(key);
            let kp = format!("?{}", values.len());
            values.push(Value::Integer(id));
            let ip = format!("?{}", values.len());
            // Row comparison: continue after the last row of the previous
            // page, in the sort's direction (`fichiers.md`, section 5).
            let op = if ascending { ">" } else { "<" };
            sql.push_str(&format!(" AND ({sort_expr}, a.id) {op} ({kp}, {ip})"));
        }
        values.push(Value::Integer(i64::from(limit) + 1));
        let lp = format!("?{}", values.len());
        sql.push_str(&format!(" ORDER BY {sort_expr} {dir}, a.id {dir} LIMIT {lp}"));
        // The first recipient of a sent file, read for the rows of the page
        // only: a sort that is not a walk of an index (From / To) computes
        // every column of every row of the perimeter before sorting, and
        // these two lookups on each of the user's mails cost more than the
        // sort. `MATERIALIZED` keeps SQLite from merging the page into the
        // outer query, which would bring them back inside. The private title
        // of the thread (`ui.md`, "Titre privé d'une conversation") is read
        // the same way: one primary-key lookup per row of the page.
        let sql = format!(
            "WITH page AS MATERIALIZED ({sql})
             SELECT page.*,
                    CASE WHEN page.sent THEN {} END,
                    CASE WHEN page.sent THEN {} END,
                    (SELECT custom_subject FROM thread WHERE id = page.thread_id)
               FROM page ORDER BY page.sort_key {dir}, page.aid {dir}",
            first_recipient_sql("page.mid", "nullif(trim(ra.name), '')"),
            first_recipient_sql("page.mid", "ra.addr"),
        );
        // Prepared fresh rather than cached: the SQL embeds dynamic folder,
        // kind and address `IN (...)` lists that would otherwise thrash the
        // connection's statement cache.
        let mut stmt = self.conn.prepare(&sql)?;
        // Each row comes with its sort key as SQLite computed it (the last
        // column): the cursor is made from it, never computed again in Rust,
        // whose `to_lowercase` folds every letter while SQLite's `lower`
        // folds only ASCII — "Élodie" would not compare equal to itself, and
        // the next page would skip rows.
        let rows = stmt.query_map(rusqlite::params_from_iter(values), |r| {
            let key: Value = r.get(14)?;
            let row = AttachmentRow {
                attachment_id: r.get(0)?,
                message_id: r.get(1)?,
                thread_id: r.get(2)?,
                folder_id: r.get(3)?,
                account_id: r.get(4)?,
                date: r.get(5)?,
                filename: r.get(6)?,
                mime_type: r.get(7)?,
                kind: AttachmentKind::parse(&r.get::<_, String>(8)?),
                size: r.get(9)?,
                sender_name: r.get(10)?,
                sender_address: r.get(11)?,
                sent: r.get::<_, i64>(15)? != 0,
                recipient_name: r.get(16)?,
                recipient_address: r.get(17)?,
                subject: r.get(12)?,
                custom_subject: r.get(18)?,
                link_key: r.get(13)?,
            };
            Ok((row, key))
        })?;
        let read: Vec<(AttachmentRow, Value)> = rows.collect::<std::result::Result<_, _>>()?;
        let has_more = read.len() as i64 > i64::from(limit);
        let last_key = if has_more { read.get(limit as usize - 1).map(|(_, k)| k.clone()) } else { None };
        let mut items: Vec<AttachmentRow> = read.into_iter().map(|(row, _)| row).collect();
        let next_cursor = if has_more {
            items.truncate(limit as usize);
            items.last().map(|last| {
                let key = match last_key {
                    Some(Value::Integer(i)) => i.to_string(),
                    Some(Value::Text(t)) => t,
                    // The sort expressions give integers or texts, never NULL.
                    _ => String::new(),
                };
                format!("{sort_letter}:{key}:{}", last.attachment_id)
            })
        } else {
            None
        };
        Ok((items, next_cursor, hidden.map(|h| h.min(1000) as u32)))
    }
}
