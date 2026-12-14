//! The database side of the configuration sync between Macs
//! (`synchronisation-configuration.md`): what to publish, and how received
//! entries are applied. No network here: the engine (`nm-engine`) reads and
//! writes the `nicemailer-sync` folder, and the format, merge and checks
//! live in `nm-sync`.
//!
//! - **Activation.** A row of `config_sync_state` exists for each synced
//!   account ([`Store::config_sync_enable`]). The triggers `config_sync_*`
//!   of `schema.sql` read it to know where to publish.
//! - **Outbox.** Those triggers fill `config_sync_outbox` in the very
//!   transaction of each local change. [`Store::config_sync_outgoing`]
//!   reads the current values of its entries, in the format of the
//!   messages; [`Store::config_sync_sent`] removes what was sent.
//! - **Privacy.** An address is published in a mailbox only once seen there
//!   (section 6): `config_sync_seen` holds the addresses seen, filled by
//!   [`mark_seen`] at the activation, then by triggers as mail arrives. The
//!   first mail of an address publishes what was decided on it before.
//! - **Automatic acceptances** (someone the user wrote to) travel as the
//!   attribute `correspondent`, and never beat a decision
//!   ([`apply_correspondent`]).
//! - **Application.** [`Store::apply_config_sync`] applies a checked
//!   document: entry by entry, the received version replaces the local one
//!   if it is newer (section 5). It writes with the source `config_sync`,
//!   which the triggers skip: applying never publishes.
//! - **Authors.** Listed, refused, accepted again, reverted (section 8).

use std::collections::BTreeSet;

use nm_core::{AuthPolicy, FolderRole, ScreeningTarget, SenderKind, Source};
use nm_sync::document::{Document, EntryPath, attribute, section};
use nm_sync::{merge, normalize};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::{Map, Value, json};

use crate::{ChangeSet, Result, Store, StoreError};

/// One row of the outbox, as read for a send: the send removes it after,
/// if nothing changed it since (section 7, "Écriture des updates", step 4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutboxRow {
    pub section: String,
    pub key: String,
    pub attribute: String,
    pub date: i64,
}

/// What an account has to publish.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Outgoing {
    /// The entries, without authors (an update carries its author in its
    /// subject), keys normalized.
    pub document: Document,
    pub rows: Vec<OutboxRow>,
}

/// What the application of a document did.
#[derive(Debug, Default)]
pub struct Applied {
    /// Threads, folders and accounts to announce.
    pub changes: ChangeSet,
    /// Entries (or attributes) written.
    pub applied: usize,
    /// Entries of a refused author, skipped.
    pub refused: usize,
    /// Entries kept for later: their conversation, folder or group is not
    /// here yet.
    pub pending: usize,
    /// Authors never seen on this account before (section 8, "Nouvel
    /// auteur"); the engine alerts the user.
    pub new_authors: Vec<String>,
    /// Addresses, domains, groups or members changed: the clients reload
    /// their contacts and senders.
    pub contacts: bool,
}

/// What `config_sync_compare` found.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Compared {
    /// Entries (or attributes) of the server's document this version
    /// applies, and this Mac's own choices.
    pub server_entries: usize,
    pub local_entries: usize,
    /// The unexplained first (`not_applied`, `not_sent`), then by entry.
    pub differences: Vec<nm_api::ConfigSyncDifference>,
}

/// An author seen in the sync messages of an account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncAuthor {
    pub name: String,
    pub date_first_seen: i64,
    /// When the user refused this author's changes; `None`: accepted.
    pub date_refused: Option<i64>,
}

/// The outbox of an account, for the timers of the send (section 7,
/// "Écriture des updates").
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct OutboxStatus {
    pub count: usize,
    /// Date of the oldest change waiting: the send leaves at the latest
    /// `push_max_delay_secs` after it.
    pub first: Option<i64>,
    /// Date of the newest: the send leaves `push_delay_secs` after it.
    pub last: Option<i64>,
}

/// What the engine remembers of the folder of an account between two
/// reads (`config_sync_state`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SyncState {
    /// The folder's UIDVALIDITY at the last read; `None`: never read, the
    /// activation is not finished.
    pub uidvalidity: Option<u32>,
    /// The UIDs already applied, still in the folder.
    pub applied: Vec<u32>,
    /// The last `STATUS` seen, and what the engine learnt from the listing
    /// (count of updates, date of the oldest), as JSON: a read is skipped
    /// while it does not change.
    pub status: Option<Value>,
    /// Why the sync of this account is stopped or limited, for the app:
    /// `folder_gone`, `clock_ahead`, `format_newer`, `stock_too_big`.
    pub problem: Option<String>,
}

/// One change to apply: one entry, or one attribute of an address or a
/// domain.
#[derive(Debug, Clone, PartialEq)]
struct Change {
    path: EntryPath,
    /// `screening`, `correspondent`, `auth_policy`, `sender_kind`; `""` for
    /// a block.
    attribute: String,
    value: Value,
    at: i64,
    by: String,
    author: Option<String>,
}

impl Change {
    /// As kept in `config_sync_pending.entry`.
    fn to_json(&self) -> Value {
        json!({"section": self.path.section, "group": self.path.group, "key": self.path.key,
               "attribute": self.attribute, "value": self.value, "at": self.at, "by": self.by, "author": self.author})
    }

    fn from_json(v: &Value) -> Option<Change> {
        Some(Change {
            path: EntryPath {
                section: v["section"].as_str()?.to_string(),
                group: v["group"].as_str().map(str::to_string),
                key: v["key"].as_str()?.to_string(),
            },
            attribute: v["attribute"].as_str()?.to_string(),
            value: v["value"].clone(),
            at: v["at"].as_i64()?,
            by: v["by"].as_str()?.to_string(),
            author: v["author"].as_str().map(str::to_string),
        })
    }
}

/// The value and date of an entry here. `at` is `None` for an entry never
/// set: anything received beats it.
#[derive(Debug, Clone, PartialEq)]
struct Local {
    at: Option<i64>,
    value: Value,
}

/// When a write goes ahead.
enum When<'a> {
    /// Application: the received version must beat the local one; it is
    /// written with its own date.
    Newer,
    /// Revert: the entry must still hold what the author wrote (`at`,
    /// `value`); the old value is written as a local change, dated now.
    Unchanged { at: i64, value: &'a Value },
}

/// What a write did.
#[derive(Debug, PartialEq, Eq)]
enum Written {
    Done,
    /// Nothing to do: the local version wins, or the entry changed since.
    Skipped,
    /// The conversation, folder or group is not here yet.
    Pending,
}

/// The sections in the order they are applied: a group before its members.
const ORDER: [&str; 7] = [
    section::ADDRESSES,
    section::DOMAINS,
    section::FOLDER_ROLES,
    section::TAGS,
    section::GROUPS,
    section::GROUP_MEMBERS,
    section::THREAD_TITLES,
];

/// The attributes this version applies, per attribute section.
fn known_attributes(sect: &str) -> &'static [&'static str] {
    match sect {
        section::ADDRESSES => &[attribute::SCREENING, attribute::CORRESPONDENT, attribute::AUTH_POLICY, attribute::SENDER_KIND],
        section::DOMAINS => &[attribute::SCREENING],
        _ => &[],
    }
}

/// The changes a checked document holds, in application order. Unknown
/// sections and attributes are left out: this version cannot apply them
/// (they still travel in the stock, `nm-sync`).
fn changes_of(doc: &Document) -> Vec<Change> {
    let mut out = Vec::new();
    for (path, entry) in doc.entries() {
        let Some(map) = entry.as_object() else { continue };
        let attrs = known_attributes(&path.section);
        if !attrs.is_empty() {
            for a in attrs {
                let Some(at) = map.get(&format!("{a}_at")).and_then(Value::as_i64) else { continue };
                out.push(Change {
                    path: path.clone(),
                    attribute: a.to_string(),
                    value: map.get(*a).cloned().unwrap_or(Value::Null),
                    at,
                    by: map.get(&format!("{a}_by")).and_then(Value::as_str).unwrap_or("app").to_string(),
                    author: map.get(&format!("{a}_author")).and_then(Value::as_str).map(str::to_string),
                });
            }
        } else if ORDER.contains(&path.section.as_str()) {
            let Some(at) = map.get("at").and_then(Value::as_i64) else { continue };
            out.push(Change {
                path: path.clone(),
                attribute: String::new(),
                value: map.get("value").cloned().unwrap_or(Value::Null),
                at,
                by: map.get("by").and_then(Value::as_str).unwrap_or("app").to_string(),
                author: map.get("author").and_then(Value::as_str).map(str::to_string),
            });
        }
    }
    out.sort_by_key(|c| ORDER.iter().position(|s| *s == c.path.section));
    out
}

/// One line of `config_sync_compare`.
fn difference(path: &EntryPath, attr: &str, local: Option<(Value, Option<i64>)>, server: Option<&Change>, why: &str) -> nm_api::ConfigSyncDifference {
    let (local, local_at) = match local {
        Some((v, at)) if at.is_some() || !v.is_null() => (Some(v), at),
        _ => (None, None),
    };
    nm_api::ConfigSyncDifference {
        section: path.section.clone(),
        key: match &path.group {
            Some(g) => format!("{g} {}", path.key),
            None => path.key.clone(),
        },
        attribute: attr.to_string(),
        local,
        local_at,
        server: server.map(|c| c.value.clone()),
        server_at: server.map(|c| c.at),
        server_author: server.and_then(|c| c.author.clone()),
        why: why.to_string(),
    }
}

/// The entry an outbox row names: its key is the database's (an address
/// as the headers held it, a member as `<group> <address>`), the path the
/// messages' (normalized).
fn path_of(sect: &str, key: &str) -> EntryPath {
    match sect {
        section::ADDRESSES => EntryPath::new(sect, &normalize::address(key)),
        section::DOMAINS => EntryPath::new(sect, &normalize::domain(key)),
        section::GROUP_MEMBERS => match key.split_once(' ') {
            Some((g, a)) => EntryPath::member(g, &normalize::address(a)),
            None => EntryPath::new(sect, key),
        },
        _ => EntryPath::new(sect, key),
    }
}

/// The source written in a published entry: those a message may carry
/// (`nm-sync`, `check.rs`). A change from IMAP (another mail client), or an
/// acceptance of the core (`correspondent`), is published as the app's.
fn published_by(by: &str) -> &str {
    match by {
        "app" | "cli" | "tui" | "web" | "mcp" => by,
        _ => "app",
    }
}

// --------------------------------------------------------------------
// Lookups
// --------------------------------------------------------------------

/// An address by its key, in its Unicode or punycode form: the ingestion
/// stored what the headers held.
fn find_address(tx: &Transaction, key: &str) -> Result<Option<(i64, String)>> {
    let ascii = normalize::address_ascii(key);
    Ok(tx
        .prepare_cached("SELECT id, addr FROM address WHERE addr = ?1 OR addr = ?2 ORDER BY addr = ?1 DESC LIMIT 1")?
        .query_row(params![key, ascii], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?)
}

fn find_domain(tx: &Transaction, key: &str) -> Result<Option<(i64, String)>> {
    let ascii = normalize::domain_ascii(key);
    Ok(tx
        .prepare_cached("SELECT id, domain FROM domain WHERE domain = ?1 OR domain = ?2 ORDER BY domain = ?1 DESC LIMIT 1")?
        .query_row(params![key, ascii], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?)
}

/// The address, created if unknown (in its ASCII form, the one the next
/// mails will most likely carry).
fn address_id(tx: &Transaction, key: &str, source: Source) -> Result<i64> {
    if let Some((id, _)) = find_address(tx, key)? {
        return Ok(id);
    }
    tx.prepare_cached("INSERT INTO address (addr, created_by, modified_by) VALUES (?1, ?2, ?2)")?
        .execute(params![normalize::address_ascii(key), source.as_str()])?;
    Ok(tx.last_insert_rowid())
}

fn group_id(tx: &Transaction, sync_key: &str) -> Result<Option<i64>> {
    Ok(tx.prepare_cached("SELECT id FROM contact_group WHERE sync_key = ?1")?.query_row([sync_key], |r| r.get(0)).optional()?)
}

/// The conversation of a title's key: the mail with that Message-ID, else a
/// mail that cites it (`References`), so a title still finds its
/// conversation after the keyed mail was deleted (section 7, "Titres de
/// conversation").
fn thread_of_key(tx: &Transaction, account: i64, key: &str) -> Result<Option<i64>> {
    let by_id: Option<Option<i64>> = tx
        .prepare_cached("SELECT thread_id FROM message WHERE account_id = ?1 AND message_id_hdr = ?2 AND thread_id IS NOT NULL LIMIT 1")?
        .query_row(params![account, key], |r| r.get(0))
        .optional()?;
    if let Some(Some(t)) = by_id {
        return Ok(Some(t));
    }
    Ok(tx
        .prepare_cached(
            "SELECT m.thread_id FROM message_reference r JOIN message m ON m.id = r.message_id
              WHERE r.ref_msgid = ?2 AND m.account_id = ?1 AND m.thread_id IS NOT NULL LIMIT 1",
        )?
        .query_row(params![account, key], |r| r.get(0))
        .optional()?)
}

/// `{"name", "color"}` (and `position`), the color only when set.
fn label_value(name: String, color: Option<String>, position: Option<i64>) -> Value {
    let mut m = Map::new();
    m.insert("name".into(), Value::from(name));
    if let Some(c) = color {
        m.insert("color".into(), Value::from(c));
    }
    if let Some(p) = position {
        m.insert("position".into(), Value::from(p));
    }
    Value::Object(m)
}

fn text(v: &Value, field: &str) -> Option<String> {
    v.get(field).and_then(Value::as_str).map(str::to_string)
}

/// A name not taken by another active tag or group: `name`, else
/// `name (2)`, `name (3)`… (`groupes.md`, section 4: two groups of the same
/// name made on two Macs are not merged).
fn free_name(tx: &Transaction, sql: &str, account: i64, name: &str, me: Option<i64>) -> Result<String> {
    let taken = |candidate: &str| -> Result<bool> {
        Ok(tx.prepare_cached(sql)?.query_row(params![account, candidate, me.unwrap_or(-1)], |r| r.get(0))?)
    };
    if !taken(name)? {
        return Ok(name.to_string());
    }
    let mut n = 2;
    loop {
        let candidate = format!("{name} ({n})");
        if !taken(&candidate)? {
            return Ok(candidate);
        }
        n += 1;
    }
}

const TAG_NAME_TAKEN: &str =
    "SELECT EXISTS (SELECT 1 FROM tag WHERE account_id = ?1 AND lower(name) = lower(?2) AND id <> ?3 AND date_deleted IS NULL)";
const GROUP_NAME_TAKEN: &str = "SELECT ?1 IS NOT NULL AND EXISTS (SELECT 1 FROM contact_group
     WHERE lower(name) = lower(?2) AND id <> ?3 AND date_deleted IS NULL)";

// --------------------------------------------------------------------
// The local version of an entry
// --------------------------------------------------------------------

/// Canonicalizes a received or audit value to match what the database
/// stores (`auth_policy: null` is `"auto"`, `color: null` is omitted,
/// omitted group `position` is `0`). Keeps `merge::newer`,
/// `config_sync_compare`, and `revert_sync_author` in agreement.
fn normalize_value(sect: &str, attr: &str, value: &Value) -> Value {
    match (sect, attr) {
        (section::ADDRESSES, attribute::AUTH_POLICY) if value.is_null() => Value::from(AuthPolicy::Auto.as_str()),
        (section::TAGS, _) if value.is_object() => {
            label_value(text(value, "name").unwrap_or_default(), text(value, "color"), None)
        }
        (section::GROUPS, _) if value.is_object() => label_value(
            text(value, "name").unwrap_or_default(),
            text(value, "color"),
            Some(value.get("position").and_then(Value::as_i64).unwrap_or(0)),
        ),
        _ => value.clone(),
    }
}

/// Whether `existing` is the same tag or group as `incoming`, only renamed
/// by [`free_name`] (`"Name (2)"`, `"Name (3)"`…) to avoid a collision with
/// another local entry. Checked at equal dates so re-reading a message does
/// not re-apply the entry in a loop.
fn disambiguated_same(sect: &str, incoming: &Value, existing: &Value) -> bool {
    if !matches!(sect, section::TAGS | section::GROUPS) {
        return false;
    }
    let (Some(inc_name), Some(ex_name)) = (text(incoming, "name"), text(existing, "name")) else {
        return false;
    };
    if text(incoming, "color") != text(existing, "color") || incoming.get("position") != existing.get("position") {
        return false;
    }
    ex_name
        .strip_prefix(&inc_name)
        .and_then(|s| s.strip_prefix(" ("))
        .and_then(|s| s.strip_suffix(')'))
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// Moves any soft-deleted tag that still occupies `name` out of the way:
/// `tag` has `UNIQUE (account_id, name)` across deleted rows too
/// (`library.rs`, `rename_tag`).
fn clear_deleted_tag_name(tx: &Transaction, account: i64, name: &str) -> Result<()> {
    tx.prepare_cached("UPDATE tag SET name = name || ' #' || id WHERE account_id = ?1 AND date_deleted IS NOT NULL AND name = ?2")?
        .execute(params![account, name])?;
    Ok(())
}

/// The value and date of `path` (and `attr`) in the database, in the
/// format of the messages; `None` when the thing does not exist here.
///
/// When `exact_thread_key` is `false` (application and comparison), a
/// conversation title whose key is not the thread's current
/// `custom_subject_key` still reads the target thread's actual title and
/// date, so an older title under another key never overwrites a newer one.
/// When `true` (outbox send), only an exact `custom_subject_key` match
/// counts, so a key superseded by a thread merge is dropped instead of
/// publishing a spurious tombstone.
fn local(tx: &Transaction, account: i64, path: &EntryPath, attr: &str, exact_thread_key: bool) -> Result<Option<Local>> {
    let key = path.key.as_str();
    Ok(match path.section.as_str() {
        section::ADDRESSES => {
            let Some((id, _)) = find_address(tx, key)? else { return Ok(None) };
            if attr == attribute::CORRESPONDENT {
                // No date of its own in the database: the one published is
                // that of the outbox row. Nothing to say any more once the
                // user decided on the address.
                return Ok(match decision_of(tx, id)? {
                    (Some(t), Some(0)) if t == ScreeningTarget::Inbox.as_str() => Some(Local { at: None, value: Value::Bool(true) }),
                    _ => None,
                });
            }
            let (col, date) = address_columns(attr)?;
            let sql = format!("SELECT {col}, {date} FROM address WHERE id = ?1");
            let (v, at): (Option<String>, Option<i64>) = tx.prepare_cached(&sql)?.query_row([id], |r| Ok((r.get(0)?, r.get(1)?)))?;
            Some(Local { at, value: v.map_or(Value::Null, Value::from) })
        }
        section::DOMAINS => {
            let Some((id, _)) = find_domain(tx, key)? else { return Ok(None) };
            let (v, at): (Option<String>, Option<i64>) = tx
                .prepare_cached("SELECT screening_target, date_screening_modified FROM domain WHERE id = ?1")?
                .query_row([id], |r| Ok((r.get(0)?, r.get(1)?)))?;
            Some(Local { at, value: v.map_or(Value::Null, Value::from) })
        }
        section::FOLDER_ROLES => {
            let row: Option<(String, Option<i64>)> = tx
                .prepare_cached("SELECT path, date_role_modified FROM folder WHERE account_id = ?1 AND role = ?2")?
                .query_row(params![account, key], |r| Ok((r.get(0)?, r.get(1)?)))
                .optional()?;
            Some(match row {
                Some((p, at)) => Local { at, value: json!({"path": p}) },
                None => {
                    // Check whether this role has a recorded tombstone date so
                    // older updates cannot resurrect it and revert/verify match.
                    let cleared: Option<i64> = tx
                        .prepare_cached("SELECT json_extract(cleared_roles, '$.' || ?2) FROM config_sync_state WHERE account_id = ?1")?
                        .query_row(params![account, key], |r| r.get(0))
                        .optional()?
                        .flatten();
                    Local { at: cleared, value: Value::Null }
                }
            })
        }
        section::TAGS => {
            let row: Option<(String, Option<String>, Option<i64>, i64)> = tx
                .prepare_cached("SELECT name, color, date_deleted, date_modified FROM tag WHERE account_id = ?1 AND keyword = ?2")?
                .query_row(params![account, key], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
                .optional()?;
            row.map(|(name, color, deleted, at)| Local {
                at: Some(at),
                value: if deleted.is_some() { Value::Null } else { label_value(name, color, None) },
            })
        }
        section::GROUPS => {
            // Rust note: a type alias names a long tuple type once.
            type GroupRow = (String, Option<String>, i64, Option<i64>, i64);
            let row: Option<GroupRow> = tx
                .prepare_cached("SELECT name, color, position, date_deleted, date_modified FROM contact_group WHERE sync_key = ?1")?
                .query_row([key], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))
                .optional()?;
            row.map(|(name, color, position, deleted, at)| Local {
                at: Some(at),
                value: if deleted.is_some() { Value::Null } else { label_value(name, color, Some(position)) },
            })
        }
        section::GROUP_MEMBERS => {
            let Some(group) = path.group.as_deref() else { return Ok(None) };
            let (Some(g), Some((a, _))) = (group_id(tx, group)?, find_address(tx, key)?) else { return Ok(None) };
            let row: Option<(Option<i64>, i64)> = tx
                .prepare_cached("SELECT date_removed, date_modified FROM contact_group_member WHERE group_id = ?1 AND address_id = ?2")?
                .query_row(params![g, a], |r| Ok((r.get(0)?, r.get(1)?)))
                .optional()?;
            Some(match row {
                Some((removed, at)) => Local { at: Some(at), value: if removed.is_some() { Value::Null } else { json!({"member": true}) } },
                None => Local { at: None, value: Value::Null },
            })
        }
        section::THREAD_TITLES => {
            let row: Option<(Option<String>, Option<i64>)> = tx
                .prepare_cached(
                    "SELECT custom_subject, date_custom_subject_modified FROM thread WHERE account_id = ?1 AND custom_subject_key = ?2",
                )?
                .query_row(params![account, key], |r| Ok((r.get(0)?, r.get(1)?)))
                .optional()?;
            match row {
                Some((title, at)) => Some(Local { at, value: title.map_or(Value::Null, |t| json!({"title": t})) }),
                None if exact_thread_key => None,
                None => match thread_of_key(tx, account, key)? {
                    Some(tid) => {
                        let (title, at): (Option<String>, Option<i64>) = tx
                            .prepare_cached("SELECT custom_subject, date_custom_subject_modified FROM thread WHERE id = ?1")?
                            .query_row([tid], |r| Ok((r.get(0)?, r.get(1)?)))?;
                        Some(Local { at, value: title.map_or(Value::Null, |t| json!({"title": t})) })
                    }
                    None => None,
                },
            }
        }
        _ => None,
    })
}

/// The decision on an address and its date: `(None, None)`, never decided;
/// a date of 0, accepted automatically; `(None, Some(date))`, removed.
fn decision_of(tx: &Transaction, address: i64) -> Result<(Option<String>, Option<i64>)> {
    Ok(tx
        .prepare_cached("SELECT screening_target, date_screening_modified FROM address WHERE id = ?1")?
        .query_row([address], |r| Ok((r.get(0)?, r.get(1)?)))?)
}

/// Whether the received `correspondent` changes nothing here: the address
/// has a decision, the user's or an automatic one, or the user removed it.
fn already_decided(tx: &Transaction, key: &str) -> Result<bool> {
    Ok(match find_address(tx, key)? {
        Some((id, _)) => decision_of(tx, id)? != (None, None),
        None => false,
    })
}

/// The value and date columns of an address attribute.
fn address_columns(attr: &str) -> Result<(&'static str, &'static str)> {
    Ok(match attr {
        attribute::SCREENING => ("screening_target", "date_screening_modified"),
        attribute::AUTH_POLICY => ("auth_policy", "date_auth_policy_modified"),
        attribute::SENDER_KIND => ("sender_kind_user", "date_sender_kind_modified"),
        other => return Err(StoreError::InvalidParams(format!("unknown attribute {other}"))),
    })
}

// --------------------------------------------------------------------
// Writing an entry
// --------------------------------------------------------------------

/// Writes `value` for `path` if `when` allows it, with its audit row.
/// `author` and `by` are those of a received change; `source` is
/// `config_sync` for an application, the user's source for a revert.
#[allow(clippy::too_many_arguments)]
fn write(
    tx: &Transaction,
    account: i64,
    c: &Change,
    when: When,
    source: Source,
    author: Option<&str>,
    changes: &mut ChangeSet,
    contacts: &mut bool,
) -> Result<Written> {
    let current = local(tx, account, &c.path, &c.attribute, false)?;
    let before = current.clone().unwrap_or(Local { at: None, value: Value::Null });
    let norm_value = normalize_value(&c.path.section, &c.attribute, &c.value);
    // The date written: the received one, or for a revert a new local
    // change, `max(now, previous + 1)` (section 5, "Dates").
    let at = match when {
        When::Newer => {
            if before.at == Some(c.at) && disambiguated_same(&c.path.section, &norm_value, &before.value) {
                return Ok(Written::Skipped);
            }
            if !merge::newer(c.at, &norm_value, before.at, &before.value) {
                return Ok(Written::Skipped);
            }
            c.at
        }
        When::Unchanged { at, value } => {
            let expected = normalize_value(&c.path.section, &c.attribute, value);
            let same = before.at == Some(at) && nm_sync::canonical::to_string(&before.value) == nm_sync::canonical::to_string(&expected);
            if !same {
                return Ok(Written::Skipped);
            }
            now(tx)?.max(at + 1)
        }
    };
    let src = source.as_str();
    let sync_json = |after: &Value| {
        json!({"account": account, "section": c.path.section, "group": c.path.group, "key": c.path.key,
               "attribute": c.attribute, "at": at, "by": c.by, "before": before.value, "after": after})
    };
    let sync = sync_json(&norm_value);
    let key = c.path.key.as_str();
    match c.path.section.as_str() {
        section::ADDRESSES => {
            let id = address_id(tx, key, source)?;
            let (col, date) = address_columns(&c.attribute)?;
            // `auth_policy` is never NULL: `norm_value` already maps null -> "auto".
            let stored = norm_value.as_str().map(str::to_string);
            let sql = format!("UPDATE address SET {col} = ?2, {date} = ?3, date_modified = unixepoch(), modified_by = ?4 WHERE id = ?1");
            tx.prepare_cached(&sql)?.execute(params![id, stored, at, src])?;
            if c.attribute == attribute::SENDER_KIND {
                crate::senders::rewrite_messages(tx, id, stored.as_deref().and_then(SenderKind::parse))?;
            }
            audit(tx, source, author, "address", id, &c.attribute, json!({"before": before.value, "after": norm_value, "sync": sync}))?;
            *contacts = true;
            forget_outbox(tx, source, None, &c.path.section, &find_address(tx, key)?.map(|a| a.1).unwrap_or_default(), &c.attribute)?;
        }
        section::DOMAINS => {
            let id = match find_domain(tx, key)? {
                Some((id, _)) => id,
                None => {
                    tx.prepare_cached("INSERT INTO domain (domain, created_by, modified_by) VALUES (?1, ?2, ?2)")?
                        .execute(params![normalize::domain_ascii(key), src])?;
                    tx.last_insert_rowid()
                }
            };
            tx.prepare_cached(
                "UPDATE domain SET screening_target = ?2, date_screening_modified = ?3, date_modified = unixepoch(), modified_by = ?4 WHERE id = ?1",
            )?
            .execute(params![id, norm_value.as_str(), at, src])?;
            audit(tx, source, author, "domain", id, "screening", json!({"before": before.value, "after": norm_value, "sync": sync}))?;
            *contacts = true;
            let stored: String = tx.query_row("SELECT domain FROM domain WHERE id = ?1", [id], |r| r.get(0))?;
            forget_outbox(tx, source, None, &c.path.section, &stored, &c.attribute)?;
        }
        section::FOLDER_ROLES => {
            let holder: Option<i64> = tx
                .prepare_cached("SELECT id FROM folder WHERE account_id = ?1 AND role = ?2")?
                .query_row(params![account, key], |r| r.get(0))
                .optional()?;
            let target: Option<i64> = match text(&norm_value, "path") {
                Some(p) => {
                    let found = tx
                        .prepare_cached("SELECT id FROM folder WHERE account_id = ?1 AND path = ?2")?
                        .query_row(params![account, p], |r| r.get(0))
                        .optional()?;
                    if found.is_none() {
                        return Ok(Written::Pending);
                    }
                    found
                }
                None => None,
            };
            if let Some(t) = target {
                // Never overwrite the sync folder (`role = 'config'`) or strip
                // a strictly newer role already on the target folder.
                let (had, had_at): (Option<String>, Option<i64>) = tx
                    .prepare_cached("SELECT role, date_role_modified FROM folder WHERE id = ?1")?
                    .query_row([t], |r| Ok((r.get(0)?, r.get(1)?)))?;
                if had.as_deref() == Some("config") {
                    return Ok(Written::Skipped);
                }
                if had.is_some() && had.as_deref() != Some(key) && had_at.is_some_and(|d| d > at) {
                    return Ok(Written::Skipped);
                }
            }
            let set = |folder: i64, role: Option<&str>| -> Result<()> {
                tx.prepare_cached(
                    "UPDATE folder SET role = ?2, date_role_modified = ?3, date_modified = unixepoch(), modified_by = ?4 WHERE id = ?1",
                )?
                .execute(params![folder, role, at, src])?;
                crate::setup::refresh_folder_threads(tx, folder)?;
                Ok(())
            };
            if let Some(h) = holder
                && Some(h) != target
            {
                set(h, None)?;
                audit(tx, source, author, "folder", h, "role", json!({"before": key, "after": null, "sync": sync}))?;
                changes.folders.insert(h);
            }
            if let Some(t) = target {
                let had: Option<String> = tx.query_row("SELECT role FROM folder WHERE id = ?1", [t], |r| r.get(0))?;
                set(t, Some(key))?;
                audit(tx, source, author, "folder", t, "role", json!({"before": had, "after": key, "sync": sync}))?;
                changes.folders.insert(t);
                tx.prepare_cached("UPDATE config_sync_state SET cleared_roles = json_remove(cleared_roles, '$.' || ?2) WHERE account_id = ?1")?
                    .execute(params![account, key])?;
            } else {
                // Record the tombstone date and clear any older pending assignment
                // so a later folder-list sync cannot resurrect this cleared role.
                tx.prepare_cached("UPDATE config_sync_state SET cleared_roles = json_set(cleared_roles, '$.' || ?2, ?3) WHERE account_id = ?1")?
                    .execute(params![account, key, at])?;
                tx.prepare_cached("DELETE FROM config_sync_pending WHERE account_id = ?1 AND section = ?2 AND entry_key = ?3")?
                    .execute(params![account, section::FOLDER_ROLES, c.path.to_string()])?;
            }
            changes.accounts.insert(account);
            forget_outbox(tx, source, Some(account), &c.path.section, key, "")?;
        }
        section::TAGS => {
            let row: Option<(i64, String, String)> = tx
                .prepare_cached("SELECT id, name, keyword FROM tag WHERE account_id = ?1 AND keyword = ?2")?
                .query_row(params![account, key], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
                .optional()?;
            let stored_keyword = row.as_ref().map(|r| r.2.clone()).unwrap_or_else(|| key.to_string());
            let (id, stored_after) = match (&row, text(&norm_value, "name")) {
                (Some((id, _, _)), None) => {
                    tx.prepare_cached(
                        "UPDATE tag SET date_deleted = coalesce(date_deleted, unixepoch()), date_modified = ?2, modified_by = ?3 WHERE id = ?1",
                    )?
                    .execute(params![id, at, src])?;
                    (Some(*id), Value::Null)
                }
                (Some((id, _, _)), Some(name)) => {
                    let name = free_name(tx, TAG_NAME_TAKEN, account, &name, Some(*id))?;
                    clear_deleted_tag_name(tx, account, &name)?;
                    let color = text(&norm_value, "color");
                    tx.prepare_cached(
                        "UPDATE tag SET name = ?2, color = ?3, date_deleted = NULL, date_modified = ?4, modified_by = ?5 WHERE id = ?1",
                    )?
                    .execute(params![id, name, color, at, src])?;
                    (Some(*id), label_value(name, color, None))
                }
                (None, Some(name)) => {
                    let name = free_name(tx, TAG_NAME_TAKEN, account, &name, None)?;
                    clear_deleted_tag_name(tx, account, &name)?;
                    let color = text(&norm_value, "color");
                    tx.prepare_cached(
                        "INSERT INTO tag (account_id, name, keyword, color, date_modified, created_by, modified_by)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)",
                    )?
                    .execute(params![account, name, key, color, at, src])?;
                    (Some(tx.last_insert_rowid()), label_value(name, color, None))
                }
                // A tag removed elsewhere that never existed here: store a
                // deleted tombstone row so older updates cannot resurrect it
                // and `config_sync_compare` matches.
                (None, None) => {
                    let placeholder = format!("{key} (deleted)");
                    clear_deleted_tag_name(tx, account, &placeholder)?;
                    let placeholder = free_name(tx, TAG_NAME_TAKEN, account, &placeholder, None)?;
                    tx.prepare_cached(
                        "INSERT INTO tag (account_id, name, keyword, date_deleted, date_modified, created_by, modified_by)
                         VALUES (?1, ?2, ?3, ?4, ?4, ?5, ?5)",
                    )?
                    .execute(params![account, placeholder, key, at, src])?;
                    (Some(tx.last_insert_rowid()), Value::Null)
                }
            };
            if let Some(id) = id {
                let sync = sync_json(&stored_after);
                audit(tx, source, author, "tag", id, "update", json!({"before": before.value, "after": stored_after, "sync": sync}))?;
            }
            changes.accounts.insert(account);
            forget_outbox(tx, source, Some(account), &c.path.section, &stored_keyword, "")?;
        }
        section::GROUPS => {
            let id = group_id(tx, key)?;
            let (id, stored_after) = match (id, text(&norm_value, "name")) {
                (Some(id), None) => {
                    tx.prepare_cached(
                        "UPDATE contact_group SET date_deleted = coalesce(date_deleted, unixepoch()), date_modified = ?2, modified_by = ?3 WHERE id = ?1",
                    )?
                    .execute(params![id, at, src])?;
                    (Some(id), Value::Null)
                }
                (Some(id), Some(name)) => {
                    let name = free_name(tx, GROUP_NAME_TAKEN, account, &name, Some(id))?;
                    let color = text(&norm_value, "color");
                    let pos = norm_value["position"].as_i64().unwrap_or(0);
                    tx.prepare_cached(
                        "UPDATE contact_group SET name = ?2, color = ?3, position = ?4, date_deleted = NULL, date_modified = ?5, modified_by = ?6
                          WHERE id = ?1",
                    )?
                    .execute(params![id, name, color, pos, at, src])?;
                    (Some(id), label_value(name, color, Some(pos)))
                }
                (None, Some(name)) => {
                    let name = free_name(tx, GROUP_NAME_TAKEN, account, &name, None)?;
                    let color = text(&norm_value, "color");
                    let pos = norm_value["position"].as_i64().unwrap_or(0);
                    tx.prepare_cached(
                        "INSERT INTO contact_group (sync_key, name, color, position, date_modified, created_by, modified_by)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)",
                    )?
                    .execute(params![key, name, color, pos, at, src])?;
                    (Some(tx.last_insert_rowid()), label_value(name, color, Some(pos)))
                }
                // A group removed elsewhere that never existed here: store a
                // deleted tombstone row so older updates cannot resurrect it
                // and member tombstones do not stay stuck in pending.
                (None, None) => {
                    tx.prepare_cached(
                        "INSERT INTO contact_group (sync_key, name, position, date_deleted, date_modified, created_by, modified_by)
                         VALUES (?1, ?1, 0, ?2, ?2, ?3, ?3)",
                    )?
                    .execute(params![key, at, src])?;
                    (Some(tx.last_insert_rowid()), Value::Null)
                }
            };
            if let Some(id) = id {
                let sync = sync_json(&stored_after);
                audit(tx, source, author, "contact_group", id, "update", json!({"before": before.value, "after": stored_after, "sync": sync}))?;
            }
            *contacts = true;
            forget_outbox(tx, source, None, &c.path.section, key, "")?;
        }
        section::GROUP_MEMBERS => {
            let Some(group) = c.path.group.as_deref() else { return Ok(Written::Skipped) };
            let Some(g) = group_id(tx, group)? else { return Ok(Written::Pending) };
            let a = address_id(tx, key, source)?;
            let member = !c.value.is_null();
            tx.prepare_cached(
                "INSERT INTO contact_group_member (group_id, address_id, date_removed, date_modified, created_by, modified_by)
                 VALUES (?1, ?2, CASE WHEN ?3 THEN NULL ELSE unixepoch() END, ?4, ?5, ?5)
                 ON CONFLICT (group_id, address_id) DO UPDATE SET
                     date_removed = CASE WHEN ?3 THEN NULL ELSE coalesce(date_removed, unixepoch()) END,
                     date_modified = ?4, modified_by = ?5",
            )?
            .execute(params![g, a, member, at, src])?;
            let addr: String = tx.query_row("SELECT addr FROM address WHERE id = ?1", [a], |r| r.get(0))?;
            let action = if member { "add_member" } else { "remove_member" };
            audit(tx, source, author, "contact_group", g, action, json!({"addr": addr, "sync": sync}))?;
            *contacts = true;
            forget_outbox(tx, source, None, &c.path.section, &format!("{group} {addr}"), "")?;
        }
        section::THREAD_TITLES => {
            let thread: Option<i64> = tx
                .prepare_cached("SELECT id FROM thread WHERE account_id = ?1 AND custom_subject_key = ?2")?
                .query_row(params![account, key], |r| r.get(0))
                .optional()?;
            let Some(thread) = thread.map_or_else(|| thread_of_key(tx, account, key), |t| Ok(Some(t)))? else {
                return Ok(Written::Pending);
            };
            let title = text(&c.value, "title");
            let before_title: Option<String> = tx.query_row("SELECT custom_subject FROM thread WHERE id = ?1", [thread], |r| r.get(0))?;
            tx.prepare_cached(
                "UPDATE thread SET custom_subject = ?2, custom_subject_norm = ?3, custom_subject_key = ?4,
                        date_custom_subject_modified = ?5, custom_subject_by = ?6 WHERE id = ?1",
            )?
            .execute(params![thread, title, title.as_deref().map(nm_api::fold_name), key, at, src])?;
            let first: Option<i64> = tx
                .prepare_cached("SELECT id FROM message WHERE thread_id = ?1 ORDER BY date_received, id LIMIT 1")?
                .query_row([thread], |r| r.get(0))
                .optional()?;
            if let Some(m) = first {
                audit(
                    tx,
                    source,
                    author,
                    "message",
                    m,
                    "rename_thread",
                    json!({"thread_id": thread, "before": before_title, "after": title, "sync": sync}),
                )?;
            }
            crate::thread_title::announce(tx, thread, changes)?;
            forget_outbox(tx, source, Some(account), &c.path.section, key, "")?;
        }
        _ => return Ok(Written::Skipped),
    }
    Ok(Written::Done)
}

fn now(tx: &Transaction) -> Result<i64> {
    Ok(tx.query_row("SELECT unixepoch()", [], |r| r.get(0))?)
}

/// An audit row, with the author of a received change.
#[allow(clippy::too_many_arguments)]
fn audit(tx: &Transaction, source: Source, author: Option<&str>, entity: &str, id: i64, action: &str, detail: Value) -> Result<()> {
    tx.prepare_cached("INSERT INTO audit_log (created_by, entity, entity_id, action, detail, author) VALUES (?1, ?2, ?3, ?4, ?5, ?6)")?
        .execute(params![source.as_str(), entity, id, action, detail.to_string(), author])?;
    Ok(())
}

/// A received change won: a local change of the same entry waiting in the
/// outbox is superseded and must not be published (it would publish the
/// other author's value under this Mac's name). `account`: `None` for the
/// entries common to all accounts.
///
/// A revert (any other `source`) is the opposite: a local change, which the
/// triggers just queued, and which must stay queued.
fn forget_outbox(tx: &Transaction, source: Source, account: Option<i64>, sect: &str, key: &str, attr: &str) -> Result<()> {
    if source != Source::ConfigSync {
        return Ok(());
    }
    tx.prepare_cached(
        "DELETE FROM config_sync_outbox WHERE section = ?2 AND entry_key = ?3 AND attribute = ?4 AND (?1 IS NULL OR account_id = ?1)",
    )?
    .execute(params![account, sect, key, attr])?;
    Ok(())
}

// --------------------------------------------------------------------
// The store's methods
// --------------------------------------------------------------------

impl Store {
    /// Turns the sync on for `account`: its state row, then every local
    /// choice of the user, filtered (section 6), put in the outbox for the
    /// first stock (section 7, "Activation"), with the automatic
    /// acceptances. Changes received from another Mac stay out.
    pub fn config_sync_enable(&mut self, account: i64) -> Result<()> {
        let tx = self.transaction()?;
        tx.execute("INSERT OR IGNORE INTO config_sync_state (account_id) VALUES (?1)", [account])?;
        mark_seen(&tx, account)?;
        queue_own(&tx, account)?;
        tx.commit()?;
        Ok(())
    }

    /// Turns the sync off for `account` (section 7, "Désactivation"): its
    /// state, outbox and pending entries go; what was applied stays, and so
    /// do the authors seen and refused.
    pub fn config_sync_disable(&mut self, account: i64) -> Result<()> {
        let tx = self.transaction()?;
        for table in ["config_sync_state", "config_sync_outbox", "config_sync_pending", "config_sync_seen"] {
            tx.execute(&format!("DELETE FROM {table} WHERE account_id = ?1"), [account])?;
        }
        tx.commit()?;
        Ok(())
    }

    /// The accounts whose sync is on.
    pub fn config_sync_accounts(&self) -> Result<Vec<i64>> {
        Ok(self
            .conn
            .prepare_cached("SELECT account_id FROM config_sync_state ORDER BY account_id")?
            .query_map([], |r| r.get(0))?
            .collect::<std::result::Result<_, _>>()?)
    }

    /// How many entries wait in the outbox of `account`, and the dates of
    /// the oldest and the newest: the engine sends after a quiet delay, or
    /// at the latest a while after the first change (section 7, "Écriture
    /// des updates").
    pub fn config_sync_outbox_status(&self, account: i64) -> Result<OutboxStatus> {
        Ok(self
            .conn
            .prepare_cached("SELECT count(*), min(date_modified), max(date_modified) FROM config_sync_outbox WHERE account_id = ?1")?
            .query_row([account], |r| Ok(OutboxStatus { count: r.get::<_, i64>(0)? as usize, first: r.get(1)?, last: r.get(2)? }))?)
    }

    /// The state of the sync of `account`; `None` when its sync is off.
    pub fn config_sync_state(&self, account: i64) -> Result<Option<SyncState>> {
        type Row = (Option<i64>, String, Option<String>, Option<String>);
        let row: Option<Row> = self
            .conn
            .prepare_cached("SELECT uidvalidity, applied, status, problem FROM config_sync_state WHERE account_id = ?1")?
            .query_row([account], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .optional()?;
        Ok(row.map(|(uidvalidity, applied, status, problem)| SyncState {
            uidvalidity: uidvalidity.and_then(|u| u32::try_from(u).ok()),
            // A damaged list is an empty one: the folder is read again,
            // which is harmless (section 5).
            applied: serde_json::from_str(&applied).unwrap_or_default(),
            status: status.and_then(|s| serde_json::from_str(&s).ok()),
            problem,
        }))
    }

    /// Records a read of the folder of `account`: its UIDVALIDITY, the UIDs
    /// applied (only those still present) and the status seen. Does
    /// nothing when the sync of the account is off.
    pub fn config_sync_save_read(&mut self, account: i64, uidvalidity: u32, applied: &[u32], status: &Value) -> Result<()> {
        let mut applied = applied.to_vec();
        applied.sort_unstable();
        applied.dedup();
        // A list of numbers: written by hand, it cannot fail.
        let applied = format!("[{}]", applied.iter().map(u32::to_string).collect::<Vec<_>>().join(","));
        self.conn
            .prepare_cached("UPDATE config_sync_state SET uidvalidity = ?2, applied = ?3, status = ?4 WHERE account_id = ?1")?
            .execute(params![account, uidvalidity, applied, status.to_string()])?;
        Ok(())
    }

    /// Records why the sync of `account` is stopped or limited (`None`:
    /// all is well). Returns whether it changed, so that the engine
    /// announces the account only then.
    pub fn config_sync_set_problem(&mut self, account: i64, problem: Option<&str>) -> Result<bool> {
        Ok(self
            .conn
            .prepare_cached("UPDATE config_sync_state SET problem = ?2 WHERE account_id = ?1 AND problem IS NOT ?2")?
            .execute(params![account, problem])?
            > 0)
    }

    /// Gives the role `config` to the folder `path` of `account`, created
    /// if the folder list does not have it yet: the folder then stays out
    /// of the lists, of the passes and of the screening (section 4, "Le
    /// dossier"). A role `config` elsewhere in the account is removed.
    /// Dated 0, by the core: a role nobody publishes.
    pub fn config_sync_folder(&mut self, account: i64, path: &str, delimiter: Option<&str>) -> Result<ChangeSet> {
        let tx = self.transaction()?;
        let mut changes = ChangeSet::default();
        let old: Vec<i64> = tx
            .prepare_cached("SELECT id FROM folder WHERE account_id = ?1 AND role = 'config' AND path <> ?2")?
            .query_map(params![account, path], |r| r.get(0))?
            .collect::<std::result::Result<_, _>>()?;
        for id in old {
            tx.execute("UPDATE folder SET role = NULL, modified_by = 'core', date_modified = unixepoch() WHERE id = ?1", [id])?;
            changes.folders.insert(id);
        }
        let id: Option<(i64, Option<String>)> =
            tx.query_row("SELECT id, role FROM folder WHERE account_id = ?1 AND path = ?2", params![account, path], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
        match id {
            Some((_, Some(role))) if role == "config" => {}
            Some((id, _)) => {
                tx.execute("UPDATE folder SET role = 'config', date_role_modified = 0, modified_by = 'core', date_modified = unixepoch() WHERE id = ?1", [id])?;
                changes.folders.insert(id);
            }
            None => {
                tx.execute(
                    "INSERT INTO folder (account_id, path, delimiter, role, date_role_modified, subscribed, created_by, modified_by)
                     VALUES (?1, ?2, ?3, 'config', 0, 0, 'core', 'core')",
                    params![account, path, delimiter],
                )?;
                changes.folders.insert(tx.last_insert_rowid());
            }
        }
        tx.commit()?;
        Ok(changes)
    }

    /// The path of the folder with the role `config` in `account`.
    pub fn config_sync_folder_path(&self, account: i64) -> Result<Option<String>> {
        Ok(self
            .conn
            .prepare_cached("SELECT path FROM folder WHERE account_id = ?1 AND role = 'config' LIMIT 1")?
            .query_row([account], |r| r.get(0))
            .optional()?)
    }

    /// The path of the trash of `account` (role `deleted`): on Gmail, the
    /// compaction moves its old messages there (section 7, "Compaction").
    pub fn trash_path(&self, account: i64) -> Result<Option<String>> {
        Ok(self
            .conn
            .prepare_cached("SELECT path FROM folder WHERE account_id = ?1 AND role = 'deleted' LIMIT 1")?
            .query_row([account], |r| r.get(0))
            .optional()?)
    }

    /// What `account` has to publish: the **current** value of each entry
    /// of its outbox, so that an entry changed three times leaves once
    /// (section 7, step 1). Entries whose thing is gone, or that became an
    /// automatic decision again (date 0), leave the outbox.
    pub fn config_sync_outgoing(&mut self, account: i64) -> Result<Outgoing> {
        let tx = self.transaction()?;
        let rows: Vec<(String, String, String, i64, String)> = tx
            .prepare_cached(
                "SELECT section, entry_key, attribute, date_modified, modified_by FROM config_sync_outbox
                  WHERE account_id = ?1 ORDER BY section, entry_key, attribute",
            )?
            .query_map([account], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?
            .collect::<std::result::Result<_, _>>()?;
        let mut out = Outgoing::default();
        for (sect, key, attr, date, by) in rows {
            let path = path_of(&sect, &key);
            let current = local(&tx, account, &path, &attr, true)?;
            // A first decision undone has no date: its tombstone takes the
            // date of the undo, recorded in the outbox.
            let at = current.as_ref().map(|l| l.at.unwrap_or(date));
            match (current, at) {
                (Some(l), Some(at)) if at > 0 => {
                    let by = published_by(&by);
                    if attr.is_empty() {
                        out.document.set_block(&path, (!l.value.is_null()).then_some(l.value), at, by, None);
                    } else {
                        out.document.set_attribute(&sect, &path.key, &attr, l.value, at, by, None);
                    }
                    out.rows.push(OutboxRow { section: sect, key, attribute: attr, date });
                }
                _ => {
                    tx.execute(
                        "DELETE FROM config_sync_outbox WHERE account_id = ?1 AND section = ?2 AND entry_key = ?3 AND attribute = ?4",
                        params![account, sect, key, attr],
                    )?;
                }
            }
        }
        tx.commit()?;
        Ok(out)
    }

    /// After a send: removes the rows sent, unless they changed since they
    /// were read (section 7, step 4). Returns how many left.
    pub fn config_sync_sent(&mut self, account: i64, rows: &[OutboxRow]) -> Result<usize> {
        let tx = self.transaction()?;
        let mut n = 0;
        for r in rows {
            n += tx
                .prepare_cached(
                    "DELETE FROM config_sync_outbox
                      WHERE account_id = ?1 AND section = ?2 AND entry_key = ?3 AND attribute = ?4 AND date_modified = ?5",
                )?
                .execute(params![account, r.section, r.key, r.attribute, r.date])?;
        }
        tx.commit()?;
        Ok(n)
    }

    /// Applies a document received on `account`, already checked
    /// (`nm_sync::check::check` then `refuse`) and with its authors stamped.
    /// `own_author` is this Mac's name: it is never "new". One transaction.
    pub fn apply_config_sync(&mut self, account: i64, doc: &Document, own_author: &str) -> Result<Applied> {
        let tx = self.transaction()?;
        let mut out = Applied::default();
        let changes = changes_of(doc);
        let authors: BTreeSet<&str> = changes.iter().filter_map(|c| c.author.as_deref()).collect();
        for name in authors {
            if name == own_author {
                continue;
            }
            let added = tx
                .prepare_cached("INSERT OR IGNORE INTO sync_author (account_id, name, date_first_seen) VALUES (?1, ?2, unixepoch())")?
                .execute(params![account, name])?;
            if added > 0 {
                out.new_authors.push(name.to_string());
            }
        }
        let refused: BTreeSet<String> = tx
            .prepare_cached("SELECT name FROM sync_author WHERE account_id = ?1 AND date_refused IS NOT NULL")?
            .query_map([account], |r| r.get(0))?
            .collect::<std::result::Result<_, _>>()?;
        for c in changes {
            if c.author.as_ref().is_some_and(|a| refused.contains(a)) {
                out.refused += 1;
                continue;
            }
            apply_one(&tx, account, &c, &mut out)?;
        }
        tx.commit()?;
        Ok(out)
    }

    /// Tries again the entries kept for later on `account`: after a sync of
    /// its folder list (a role's folder appeared) or of its mail (a title's
    /// conversation arrived). The table is tiny; each entry is one lookup.
    pub fn apply_config_sync_pending(&mut self, account: i64) -> Result<Applied> {
        let tx = self.transaction()?;
        let refused: BTreeSet<String> = tx
            .prepare_cached("SELECT name FROM sync_author WHERE account_id = ?1 AND date_refused IS NOT NULL")?
            .query_map([account], |r| r.get(0))?
            .collect::<std::result::Result<_, _>>()?;
        let rows: Vec<(String, String, String)> = tx
            .prepare_cached("SELECT section, entry_key, entry FROM config_sync_pending WHERE account_id = ?1")?
            .query_map([account], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<std::result::Result<_, _>>()?;
        let mut out = Applied::default();
        for (sect, key, entry) in rows {
            tx.execute("DELETE FROM config_sync_pending WHERE account_id = ?1 AND section = ?2 AND entry_key = ?3", params![account, sect, key])?;
            let Some(c) = serde_json::from_str(&entry).ok().as_ref().and_then(Change::from_json) else { continue };
            if c.author.as_ref().is_some_and(|a| refused.contains(a)) {
                out.refused += 1;
                continue;
            }
            apply_one(&tx, account, &c, &mut out)?;
        }
        tx.commit()?;
        Ok(out)
    }

    /// Entries received on `account`, waiting for their conversation,
    /// folder or group.
    pub fn config_sync_pending_count(&self, account: i64) -> Result<usize> {
        Ok(self
            .conn
            .prepare_cached("SELECT count(*) FROM config_sync_pending WHERE account_id = ?1")?
            .query_row([account], |r| r.get::<_, i64>(0))? as usize)
    }

    /// Compares `server`, the folder of `account` read, checked and merged
    /// as a reception does, with the database, both ways (`nicemailer
    /// config-sync verify`). Each entry of the server must have its value
    /// and date here, unless it waits for its target or its author is
    /// refused; each choice of this Mac must be on the server, unless it
    /// waits in the outbox. Changes nothing: the outbox is filled as an
    /// activation would, to list this Mac's choices, then the transaction
    /// is rolled back.
    pub fn config_sync_compare(&mut self, account: i64, server: &Document) -> Result<Compared> {
        let tx = self.transaction()?;
        let refused: BTreeSet<String> = tx
            .prepare_cached("SELECT name FROM sync_author WHERE account_id = ?1 AND date_refused IS NOT NULL")?
            .query_map([account], |r| r.get(0))?
            .collect::<std::result::Result<_, _>>()?;
        let pending: BTreeSet<(String, String)> = tx
            .prepare_cached("SELECT section, entry_key FROM config_sync_pending WHERE account_id = ?1")?
            .query_map([account], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<std::result::Result<_, _>>()?;
        let outbox_rows = |tx: &Transaction| -> Result<Vec<(String, String, String, i64)>> {
            Ok(tx
                .prepare_cached("SELECT section, entry_key, attribute, date_modified FROM config_sync_outbox WHERE account_id = ?1")?
                .query_map([account], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
                .collect::<std::result::Result<_, _>>()?)
        };
        let waiting: BTreeSet<(EntryPath, String)> = outbox_rows(&tx)?.into_iter().map(|(sect, key, attr, _)| (path_of(&sect, &key), attr)).collect();

        let mut out = Compared::default();
        let mut on_server = BTreeSet::new();
        for c in changes_of(server) {
            // What a reception never applies is not expected here either.
            if c.by == "core" || c.at <= 0 || !valid_for_this_version(&c) {
                continue;
            }
            out.server_entries += 1;
            on_server.insert((c.path.clone(), c.attribute.clone()));
            // An acceptance is a fact without a date here: any decision on
            // the address, even removed, explains it.
            if c.attribute == attribute::CORRESPONDENT {
                if !already_decided(&tx, &c.path.key)? {
                    let why = if c.author.as_ref().is_some_and(|a| refused.contains(a)) { "refused" } else { "not_applied" };
                    out.differences.push(difference(&c.path, &c.attribute, None, Some(&c), why));
                }
                continue;
            }
            let here = local(&tx, account, &c.path, &c.attribute, false)?;
            let (value, at) = here.map_or((Value::Null, None), |l| (l.value, l.at));
            let server_val = normalize_value(&c.path.section, &c.attribute, &c.value);
            if at == Some(c.at) && (value == server_val || disambiguated_same(&c.path.section, &server_val, &value)) {
                continue;
            }
            // A superseded thread-title key from a merged conversation stays in
            // the stock with no effect (`synchronisation-configuration.md`,
            // section 7, "Fusion de deux conversations titrées").
            if c.path.section == section::THREAD_TITLES
                && !merge::newer(c.at, &server_val, at, &value)
                && local(&tx, account, &c.path, &c.attribute, true)?.is_none()
            {
                continue;
            }
            let why = if merge::newer(c.at, &server_val, at, &value) {
                if c.author.as_ref().is_some_and(|a| refused.contains(a)) {
                    "refused"
                } else if pending.contains(&(c.path.section.clone(), c.path.to_string())) {
                    "pending"
                } else {
                    "not_applied"
                }
            } else if waiting.contains(&(c.path.clone(), c.attribute.clone())) {
                "outbox"
            } else {
                "not_sent"
            };
            out.differences.push(difference(&c.path, &c.attribute, Some((value, at)), Some(&c), why));
        }

        // This Mac's choices the server does not have at all.
        queue_own(&tx, account)?;
        for (sect, key, attr, date) in outbox_rows(&tx)? {
            let path = path_of(&sect, &key);
            let Some(l) = local(&tx, account, &path, &attr, true)? else { continue };
            // A first decision undone: its tombstone's date is the outbox's.
            let at = l.at.unwrap_or(date);
            if at <= 0 {
                continue;
            }
            out.local_entries += 1;
            if on_server.contains(&(path.clone(), attr.clone())) {
                continue;
            }
            let why = if waiting.contains(&(path.clone(), attr.clone())) { "outbox" } else { "not_sent" };
            out.differences.push(difference(&path, &attr, Some((l.value, Some(at))), None, why));
        }
        // Rust note: a `Transaction` dropped without `commit` rolls back:
        // the outbox is as it was.
        drop(tx);
        let rank = |why: &str| match why {
            "not_applied" | "not_sent" => 0,
            _ => 1,
        };
        out.differences.sort_by(|a, b| (rank(&a.why), &a.section, &a.key, &a.attribute).cmp(&(rank(&b.why), &b.section, &b.key, &b.attribute)));
        Ok(out)
    }

    /// The authors seen on `account`, by name.
    pub fn list_sync_authors(&self, account: i64) -> Result<Vec<SyncAuthor>> {
        Ok(self
            .conn
            .prepare_cached("SELECT name, date_first_seen, date_refused FROM sync_author WHERE account_id = ?1 ORDER BY name")?
            .query_map([account], |r| Ok(SyncAuthor { name: r.get(0)?, date_first_seen: r.get(1)?, date_refused: r.get(2)? }))?
            .collect::<std::result::Result<_, _>>()?)
    }

    /// Refuses (`true`) or accepts again (`false`) the changes of an
    /// author on `account` (section 8). Accepting again empties the applied
    /// UIDs: the next read goes over the whole folder, and the author's
    /// entries in the stock and the updates apply. Returns whether the
    /// author was known.
    pub fn set_sync_author_refused(&mut self, account: i64, name: &str, refused: bool) -> Result<bool> {
        let tx = self.transaction()?;
        let was_refused: Option<bool> = tx
            .prepare_cached("SELECT date_refused IS NOT NULL FROM sync_author WHERE account_id = ?1 AND name = ?2")?
            .query_row(params![account, name], |r| r.get(0))
            .optional()?;
        let Some(was_refused) = was_refused else {
            return Ok(false);
        };
        if was_refused != refused {
            tx.execute(
                "UPDATE sync_author SET date_refused = CASE WHEN ?3 THEN coalesce(date_refused, unixepoch()) END
                  WHERE account_id = ?1 AND name = ?2",
                params![account, name, refused],
            )?;
            if !refused {
                // Clear both `applied` and `status` so the next read goes over
                // the whole folder even if an immediate forced read fails.
                tx.execute("UPDATE config_sync_state SET applied = '[]', status = NULL WHERE account_id = ?1", [account])?;
            }
        }
        tx.commit()?;
        Ok(true)
    }

    /// "Annuler ses décisions" (section 8): for each entry the author last
    /// changed on this Mac through `account`, puts back the value it had
    /// before, if nobody changed it since. These are local changes, made by
    /// `source`, published like any other. Returns how many entries went
    /// back.
    pub fn revert_sync_author(&mut self, account: i64, name: &str, source: Source) -> Result<(usize, ChangeSet)> {
        let tx = self.transaction()?;
        let rows: Vec<String> = tx
            .prepare_cached(
                "SELECT detail FROM audit_log
                  WHERE created_by = 'config_sync' AND author = ?2 AND json_extract(detail, '$.sync.account') = ?1
                  ORDER BY id DESC",
            )?
            .query_map(params![account, name], |r| r.get(0))?
            .collect::<std::result::Result<_, _>>()?;
        let mut done = BTreeSet::new();
        let mut changes = ChangeSet::default();
        let mut contacts = false;
        let mut count = 0;
        for detail in rows {
            let Ok(detail) = serde_json::from_str::<Value>(&detail) else { continue };
            let s = &detail["sync"];
            let (Some(sect), Some(key), Some(at)) = (s["section"].as_str(), s["key"].as_str(), s["at"].as_i64()) else { continue };
            let path = EntryPath { section: sect.to_string(), group: s["group"].as_str().map(str::to_string), key: key.to_string() };
            let attr = s["attribute"].as_str().unwrap_or_default().to_string();
            // Only the author's last change of each entry: the earlier ones
            // were already overwritten by it.
            if !done.insert((path.clone(), attr.clone())) {
                continue;
            }
            let back = Change { path, attribute: attr, value: s["before"].clone(), at, by: source.as_str().to_string(), author: None };
            let when = When::Unchanged { at, value: &s["after"] };
            if write(&tx, account, &back, when, source, None, &mut changes, &mut contacts)? == Written::Done {
                count += 1;
            }
        }
        tx.commit()?;
        Ok((count, changes))
    }
}

/// Fills `config_sync_seen` with the addresses of the mails `account`
/// already holds, and the domains whose rule they let through: the triggers
/// only see the mails that arrive after. `at_activation` keeps these rows
/// from publishing one by one: [`queue_own`] follows.
///
/// Rust note: `&Connection` accepts a `&Transaction` too (`Transaction`
/// derefs to `Connection`), so the migration can call it.
pub(crate) fn mark_seen(conn: &Connection, account: i64) -> Result<()> {
    for addresses in [
        "SELECT DISTINCT from_address_id FROM message WHERE account_id = ?1 AND from_address_id IS NOT NULL",
        "SELECT DISTINCT ma.address_id FROM message_address ma JOIN message m ON m.id = ma.message_id WHERE m.account_id = ?1",
    ] {
        conn.execute(
            &format!("INSERT OR IGNORE INTO config_sync_seen (account_id, entity, entity_id, at_activation) SELECT ?1, 'address', x.*, 1 FROM ({addresses}) x"),
            [account],
        )?;
    }
    conn.execute(
        "INSERT OR IGNORE INTO config_sync_seen (account_id, entity, entity_id, at_activation)
         SELECT ?1, 'domain', d.id, 1 FROM domain d
          WHERE EXISTS (SELECT 1 FROM config_sync_seen v JOIN address a ON a.id = v.entity_id
                         WHERE v.account_id = ?1 AND v.entity = 'address'
                           AND (a.addr LIKE '%@' || d.domain OR a.addr LIKE '%@%.' || d.domain))",
        [account],
    )?;
    Ok(())
}

/// Puts in the outbox of `account` every local choice of the user, and the
/// automatic acceptances, filtered (section 6): the first stock of an
/// activation, and what `config_sync_compare` expects on the server. The
/// changes received from another Mac stay out. The addresses seen must be
/// known ([`mark_seen`]).
pub(crate) fn queue_own(tx: &Connection, account: i64) -> Result<()> {
    let seen = |x: &str| {
        format!("EXISTS (SELECT 1 FROM config_sync_seen v WHERE v.account_id = ?1 AND v.entity = 'address' AND v.entity_id = {x})")
    };
    let local = "NOT IN ('core','config_sync')";
    let insert = "INSERT OR REPLACE INTO config_sync_outbox (account_id, section, entry_key, attribute, date_modified, modified_by)";
    for (attr, col) in [
        (attribute::SCREENING, "date_screening_modified"),
        (attribute::AUTH_POLICY, "date_auth_policy_modified"),
        (attribute::SENDER_KIND, "date_sender_kind_modified"),
    ] {
        // `address.modified_by` is shared by three attributes plus `name`:
        // prefer the latest `audit_log` row of this specific attribute when
        // present, falling back to `a.modified_by` if the log was pruned.
        let origin = format!(
            "coalesce((SELECT al.created_by FROM audit_log al
                        WHERE al.entity = 'address' AND al.entity_id = a.id AND al.action = '{attr}'
                        ORDER BY al.id DESC LIMIT 1), a.modified_by)"
        );
        tx.execute(
            &format!(
                "{insert} SELECT ?1, 'addresses', a.addr, '{attr}', a.{col}, {origin} FROM address a
                  WHERE a.{col} > 0 AND {origin} {local} AND {}",
                seen("a.id")
            ),
            [account],
        )?;
    }
    // The automatic acceptances (date 0), dated now: the date only has to be
    // a valid one, since it never competes with a decision.
    tx.execute(
        &format!(
            "{insert} SELECT ?1, 'addresses', x.addr, '{}', unixepoch(), x.origin
               FROM (SELECT a.id, a.addr, coalesce((SELECT al.created_by FROM audit_log al
                                 WHERE al.entity = 'address' AND al.entity_id = a.id AND al.action = 'screening'
                                 ORDER BY al.id DESC LIMIT 1), a.modified_by) AS origin
                       FROM address a WHERE a.date_screening_modified = 0 AND a.screening_target = 'inbox') x
              WHERE x.origin <> 'config_sync' AND {}",
            attribute::CORRESPONDENT,
            seen("x.id")
        ),
        [account],
    )?;
    tx.execute(
        &format!(
            "{insert} SELECT ?1, 'domains', d.domain, 'screening', d.date_screening_modified, d.modified_by FROM domain d
              WHERE d.date_screening_modified > 0 AND d.modified_by {local}
                AND EXISTS (SELECT 1 FROM address a WHERE (a.addr LIKE '%@' || d.domain OR a.addr LIKE '%@%.' || d.domain) AND {})",
            seen("a.id")
        ),
        [account],
    )?;
    tx.execute(
        &format!(
            "{insert} SELECT ?1, 'folder_roles', role, '', date_role_modified, modified_by FROM folder
              WHERE account_id = ?1 AND role IS NOT NULL AND role <> 'config' AND date_role_modified > 0 AND modified_by {local}"
        ),
        [account],
    )?;
    tx.execute(
        &format!("{insert} SELECT ?1, 'tags', keyword, '', date_modified, modified_by FROM tag WHERE account_id = ?1 AND modified_by {local}"),
        [account],
    )?;
    tx.execute(
        &format!(
            "{insert} SELECT ?1, 'groups', g.sync_key, '', g.date_modified, g.modified_by FROM contact_group g
              WHERE g.modified_by {local}
                AND EXISTS (SELECT 1 FROM contact_group_member gm WHERE gm.group_id = g.id AND {})",
            seen("gm.address_id")
        ),
        [account],
    )?;
    tx.execute(
        &format!(
            "{insert} SELECT ?1, 'group_members', g.sync_key || ' ' || a.addr, '', gm.date_modified, gm.modified_by
               FROM contact_group_member gm JOIN contact_group g ON g.id = gm.group_id JOIN address a ON a.id = gm.address_id
              WHERE gm.modified_by {local} AND {}",
            seen("gm.address_id")
        ),
        [account],
    )?;
    tx.execute(
        &format!(
            "{insert} SELECT ?1, 'thread_titles', custom_subject_key, '', date_custom_subject_modified, coalesce(custom_subject_by, 'app') FROM thread
              WHERE account_id = ?1 AND custom_subject_key IS NOT NULL AND date_custom_subject_modified > 0
                AND coalesce(custom_subject_by, 'app') {local}"
        ),
        [account],
    )?;
    Ok(())
}

/// Applies one change, keeping it for later when its target is missing.
fn apply_one(tx: &Transaction, account: i64, c: &Change, out: &mut Applied) -> Result<()> {
    // The checks of `nm-sync` already refused these; a pending entry kept
    // from an older version goes through the same door.
    if c.by == "core" || c.at <= 0 {
        return Ok(());
    }
    if !valid_for_this_version(c) {
        return Ok(());
    }
    if c.attribute == attribute::CORRESPONDENT {
        return apply_correspondent(tx, account, c, out);
    }
    match write(tx, account, c, When::Newer, Source::ConfigSync, c.author.as_deref(), &mut out.changes, &mut out.contacts)? {
        Written::Done => out.applied += 1,
        Written::Skipped => {}
        Written::Pending => {
            // A newer entry of the same key replaces the one waiting, never
            // an older one (section 7, "Titres de conversation").
            let waiting: Option<String> = tx
                .prepare_cached("SELECT entry FROM config_sync_pending WHERE account_id = ?1 AND section = ?2 AND entry_key = ?3")?
                .query_row(params![account, c.path.section, c.path.to_string()], |r| r.get(0))
                .optional()?;
            let older = waiting
                .and_then(|w| serde_json::from_str::<Value>(&w).ok())
                .and_then(|w| Change::from_json(&w))
                .is_some_and(|w| !merge::newer(c.at, &c.value, Some(w.at), &w.value));
            if !older {
                tx.prepare_cached("INSERT OR REPLACE INTO config_sync_pending (account_id, section, entry_key, entry) VALUES (?1, ?2, ?3, ?4)")?
                    .execute(params![account, c.path.section, c.path.to_string(), c.to_json().to_string()])?;
                out.pending += 1;
            }
        }
    }
    Ok(())
}

/// Applies an acceptance made by the core of another Mac: the same one is
/// made here, `inbox` dated 0, only on an address without any decision, even
/// removed (section 5, "Décisions automatiques"). So any decision of a user,
/// here or received later, wins over it, however old.
///
/// The audit row says `screening`, dated 0, as the change really made: the
/// undoing of an author (`revert_sync_author`) reads it like any other.
fn apply_correspondent(tx: &Transaction, account: i64, c: &Change, out: &mut Applied) -> Result<()> {
    let key = c.path.key.as_str();
    if !already_decided(tx, key)? {
        // Rust note: `..c.clone()` fills the fields not named from a copy.
        let accepted = Change {
            attribute: attribute::SCREENING.to_string(),
            value: Value::from(ScreeningTarget::Inbox.as_str()),
            at: 0,
            ..c.clone()
        };
        let author = c.author.as_deref();
        if write(tx, account, &accepted, When::Newer, Source::ConfigSync, author, &mut out.changes, &mut out.contacts)? == Written::Done {
            out.applied += 1;
        }
    }
    // The mailbox has it now: the same acceptance waiting here to leave
    // (both Macs saw the same mail in Sent) would say nothing more.
    if let Some((_, addr)) = find_address(tx, key)? {
        forget_outbox(tx, Source::ConfigSync, Some(account), section::ADDRESSES, &addr, attribute::CORRESPONDENT)?;
    }
    Ok(())
}

/// What the database accepts, checked once more here: the CHECK
/// constraints of `schema.sql` would otherwise fail the whole transaction
/// for one bad value.
fn valid_for_this_version(c: &Change) -> bool {
    let s = c.value.as_str();
    match (c.path.section.as_str(), c.attribute.as_str()) {
        (section::ADDRESSES | section::DOMAINS, attribute::SCREENING) => c.value.is_null() || s.and_then(ScreeningTarget::parse).is_some(),
        (section::ADDRESSES, attribute::AUTH_POLICY) => c.value.is_null() || s.and_then(AuthPolicy::parse).is_some(),
        (section::ADDRESSES, attribute::SENDER_KIND) => c.value.is_null() || s.and_then(SenderKind::parse).is_some(),
        (section::ADDRESSES, attribute::CORRESPONDENT) => c.value == Value::Bool(true),
        (section::FOLDER_ROLES, _) => FolderRole::parse(&c.path.key).is_some(),
        _ => true,
    }
}
