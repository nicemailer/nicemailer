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
use nm_api::{AttachmentKind, AttachmentRow, AttachmentSort, ThreadFilter, fold_name};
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

/// The SQL condition of the perimeter, on the message alias `m` and the
/// folder alias `f` (those of the listed row, or of an older occurrence of
/// its file, `first_occurrence_sql`). The folder ids and the account id are
/// bound parameters or integers from the store: no client text is written
/// into the SQL.
fn scope_sql(scope: &AttachmentScope, m: &str, f: &str, bind: &mut dyn FnMut(Value) -> String) -> String {
    match scope {
        AttachmentScope::Folders(ids) => {
            let set = ids.iter().map(i64::to_string).collect::<Vec<_>>().join(",");
            format!("{m}.folder_id IN ({set})")
        }
        AttachmentScope::Everything(account) => {
            let a = bind(account.map(Value::Integer).unwrap_or(Value::Null));
            format!("({a} IS NULL OR {m}.account_id = {a})")
        }
        // `folder.role` holds the role's name (`FolderRole::as_str`:
        // 'inbox', 'deleted'…), not the one-letter code of `thread.folder`
        // (`FolderRole::code`). A regression: the codes were written here,
        // so Work matched no folder and All Mail kept Deleted, Junk and
        // Banned. The names are taken from `FolderRole`, never typed.
        AttachmentScope::AllMail(account) => {
            let a = bind(account.map(Value::Integer).unwrap_or(Value::Null));
            let out = roles_sql(&FolderRole::OUT_OF_ALL_MAIL, bind);
            format!("coalesce({f}.role, '') NOT IN ({out}) AND ({a} IS NULL OR {m}.account_id = {a})")
        }
        AttachmentScope::Work(account) => {
            let a = bind(account.map(Value::Integer).unwrap_or(Value::Null));
            let work = roles_sql(&FolderRole::WORK, bind);
            format!("{f}.role IN ({work}) AND ({a} IS NULL OR {m}.account_id = {a})")
        }
    }
}

/// The names of `roles`, as bound parameters separated by commas, for an
/// `IN (…)`.
fn roles_sql(roles: &[FolderRole], bind: &mut dyn FnMut(Value) -> String) -> String {
    roles.iter().map(|r| bind(Value::Text(r.as_str().to_string()))).collect::<Vec<_>>().join(",")
}

/// What makes an attachment a row of the list, before the duplicates and
/// the screen's own filters: not an image of the HTML body (`in_body_sql`),
/// in the perimeter, and on a message that satisfies the criteria itself
/// (`fichiers.md`, section 3). `a`, `m`, `f` are the aliases of the
/// attachment, its message and its folder.
fn listed_sql(
    scope: &AttachmentScope,
    filter: &ThreadFilter,
    tags: &crate::queries::TagIds,
    (a, m, f): (&str, &str, &str),
    bind: &mut dyn FnMut(Value) -> String,
) -> String {
    let mut sql = format!("NOT ({}) AND {}", in_body_sql(a), scope_sql(scope, m, f, bind));
    sql.push_str(&filter_sql(filter, tags, m, bind));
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
/// stored: the check reads the few rows of `idx_attachment_file` with the
/// same size, type and name — usually the row itself — and tests the
/// perimeter and the criteria on each.
///
/// The screen's own filters (`/`, Type…, small images) need not be tested on
/// the occurrence: the same name, type and size give the same folded name,
/// the same category and the same smallness.
fn first_occurrence_sql(
    scope: &AttachmentScope,
    filter: &ThreadFilter,
    tags: &crate::queries::TagIds,
    bind: &mut dyn FnMut(Value) -> String,
) -> String {
    // `IS` rather than `=`: a file without name (NULL) is the same file as
    // another without name, and SQLite uses the index for `IS` too.
    format!(
        "NOT EXISTS (SELECT 1 FROM attachment pa
               JOIN message pm ON pm.id = pa.message_id
               JOIN folder pf ON pf.id = pm.folder_id
              WHERE pa.size IS a.size AND pa.mime_type = a.mime_type AND pa.filename IS a.filename
                AND pa.id <> a.id
                AND (pm.id = m.id OR pm.thread_id = m.thread_id OR pm.link_key = m.link_key)
                AND (pm.date_received, pm.id, pa.id) < (m.date_received, m.id, a.id)
                AND {})",
        listed_sql(scope, filter, tags, ("pa", "pm", "pf"), bind)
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
                sql.push_str(&member(true, &set));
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
    if !f.thread_ids.is_empty() {
        let ids = f.thread_ids.iter().map(i64::to_string).collect::<Vec<_>>().join(",");
        sql.push_str(&format!(" AND {m}.thread_id IN ({ids})"));
    }
    sql
}

/// The sort: the ORDER BY expression, and the letter that tags the cursor.
fn sort_sql(sort: AttachmentSort) -> (&'static str, char) {
    match sort {
        // The reception date of the message: the walk goes through
        // `idx_message_received` and stops after the page.
        AttachmentSort::Date => ("m.date_received", 'd'),
        AttachmentSort::Name => ("a.name_norm", 'n'),
        // `''` last: a mail without any sender still has a key, and the
        // row comparison of the cursor never meets a NULL.
        AttachmentSort::Sender => ("lower(coalesce(ad.name, m.from_name, m.from_addr, ''))", 's'),
        // `a.size` itself, not `coalesce(a.size, 0)`: an expression would
        // keep SQLite from walking `idx_attachment_size`, and it would sort
        // the whole table. Ingestion always writes the size, and the
        // version 17 migration set the old NULLs to 0.
        AttachmentSort::Size => ("a.size", 'z'),
        AttachmentSort::Kind => ("a.kind", 'k'),
    }
}

/// Parses an opaque cursor: `<sort letter>:<key>:<attachment id>`, the key
/// being an integer for the date and the size, a text for the others. A
/// cursor made by another sort is refused (`fichiers.md`, section 12).
fn parse_cursor(cursor: &str, sort: AttachmentSort) -> Result<(Value, i64)> {
    let err = || StoreError::InvalidParams(format!("invalid cursor: {cursor}"));
    let (letter, rest) = cursor.split_once(':').ok_or_else(err)?;
    let expected = sort_sql(sort).1;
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
    /// One page of the Files screen (`fichiers.md`, section 9): the
    /// attachments of the messages of `scope` that satisfy `filter` themselves,
    /// without the images shown in the HTML body, the duplicates and (unless
    /// `small_images`) the small images. Returns the rows, the cursor of the
    /// next page, and how many small images the scope holds hidden (counted
    /// up to 1 000; `None` on the pages after the first, which have the same
    /// count).
    #[allow(clippy::too_many_arguments)]
    pub fn list_attachments(
        &self,
        scope: &AttachmentScope,
        filter: &ThreadFilter,
        name: Option<&str>,
        kinds: &[AttachmentKind],
        not_kinds: &[AttachmentKind],
        small_images: bool,
        sort: AttachmentSort,
        ascending: bool,
        cursor: Option<&str>,
        limit: u32,
    ) -> Result<(Vec<AttachmentRow>, Option<String>, Option<u32>)> {
        let tags = self.tag_ids(filter)?;
        // The WHERE shared by the page query and the count of the hidden
        // small images: everything but the sort, the cursor and the limit.
        // `small`: `Some(false)` leaves the small images out, `Some(true)`
        // keeps only them (the count), `None` takes both.
        let where_for = |small: Option<bool>, bind: &mut dyn FnMut(Value) -> String| -> String {
            let mut sql = listed_sql(scope, filter, &tags, ("a", "m", "f"), bind);
            sql.push_str(&format!(" AND {}", first_occurrence_sql(scope, filter, &tags, bind)));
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
        let where_sql = where_for(if small_images { None } else { Some(false) }, &mut |v: Value| -> String {
            values.push(v);
            format!("?{}", values.len())
        });
        // The count of the hidden small images, over the same scope and
        // filters, capped at 1 000 (`fichiers.md`, section 3). Only with the
        // first page: the next pages have the same scope and filters, so the
        // same count, and a long scroll would otherwise run it once per page.
        let hidden: Option<i64> = if cursor.is_some() {
            None
        } else {
            let mut count_values: Vec<Value> = Vec::new();
            let count_where = where_for(Some(true), &mut |v: Value| -> String {
                count_values.push(v);
                format!("?{}", count_values.len())
            });
            Some(self.conn.query_row(
            &format!(
                "SELECT count(*) FROM (
                   SELECT 1 FROM attachment a
                     JOIN message m ON m.id = a.message_id
                     JOIN folder f ON f.id = m.folder_id
                    WHERE {count_where}
                    LIMIT 1000
                 )"
            ),
            rusqlite::params_from_iter(count_values),
            |r| r.get(0),
        )?)
        };
        // The page. The sender's name is the contact's (`address.name`), else
        // the display name of the header; the address is the fallback the
        // client shows.
        let (sort_expr, sort_letter) = sort_sql(sort);
        let dir = if ascending { "ASC" } else { "DESC" };
        // The sort by date walks the messages in the order of
        // `idx_message_received` and, for each, its attachments through
        // `idx_attachment_cid` (whose first column is the message), stopping
        // after the page. `CROSS JOIN` keeps that order: left free, the
        // planner may start from an index of `attachment` and sort the whole
        // table. The other sorts start from `attachment` and walk
        // the index of their sort key.
        let from = if sort == AttachmentSort::Date {
            "FROM message m
               CROSS JOIN attachment a ON a.message_id = m.id
               JOIN folder f ON f.id = m.folder_id
               LEFT JOIN address ad ON ad.id = m.from_address_id"
        } else {
            // Attachment first, so that the sort walks the index of the
            // sort key (`idx_attachment_size`, `idx_attachment_name`…)
            // and stops after the page, instead of sorting the whole table.
            // `CROSS JOIN` keeps that order, as for the date sort above.
            "FROM attachment a
               CROSS JOIN message m ON m.id = a.message_id
               CROSS JOIN folder f ON f.id = m.folder_id
               LEFT JOIN address ad ON ad.id = m.from_address_id"
        };
        let mut sql = format!(
            "SELECT a.id, a.message_id, m.thread_id, m.folder_id, m.account_id, m.date_received,
                    a.filename, a.mime_type, a.kind, coalesce(a.size, 0),
                    coalesce(ad.name, m.from_name), m.from_addr, m.subject, m.link_key,
                    {sort_expr}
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
        sql.push_str(&format!(" ORDER BY {sort_expr} {dir}, a.id {dir} LIMIT {}", i64::from(limit) + 1));
        let mut stmt = self.conn.prepare_cached(&sql)?;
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
                subject: r.get(12)?,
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
            let last = items.last().expect("a full page has a last row");
            let key = match last_key {
                Some(Value::Integer(i)) => i.to_string(),
                Some(Value::Text(t)) => t,
                // The sort expressions give integers or texts, never NULL.
                _ => String::new(),
            };
            Some(format!("{sort_letter}:{key}:{}", last.attachment_id))
        } else {
            None
        };
        Ok((items, next_cursor, hidden.map(|h| h.min(1000) as u32)))
    }
}
