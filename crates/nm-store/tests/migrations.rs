//! Integration tests of the schema migrations (`migrations.rs`).
//!
//! `fixtures/schema_v1.sql` is the schema of version 1, as released before
//! version 2. A database created with it and filled with a few rows must,
//! once opened by the current code, have exactly the schema of a fresh
//! database (`specifications/schema.sql`) and repaired data.

use std::collections::BTreeMap;
use std::path::Path;

use nm_store::rusqlite::Connection;
use nm_store::{SCHEMA_VERSION, Store, StoreError};

const SCHEMA_V1: &str = include_str!("fixtures/schema_v1.sql");

/// What version 32 adds, removed from a database at the latest version (the
/// first thing taken away). All the triggers of the configuration sync go:
/// this version made them again, and a trigger that names a missing table
/// stops every later `ALTER TABLE`.
const UNDO_32: &str = "DROP TRIGGER config_sync_address_screening; DROP TRIGGER config_sync_address_correspondent;
     DROP TRIGGER config_sync_address_auth_policy; DROP TRIGGER config_sync_address_sender_kind;
     DROP TRIGGER config_sync_domain_screening; DROP TRIGGER config_sync_seen_sender;
     DROP TRIGGER config_sync_seen_recipient; DROP TRIGGER config_sync_first_seen;
     DROP TRIGGER config_sync_folder_role; DROP TRIGGER config_sync_tag_insert; DROP TRIGGER config_sync_tag_update;
     DROP TRIGGER config_sync_group_update; DROP TRIGGER config_sync_member_insert;
     DROP TRIGGER config_sync_member_update; DROP TRIGGER config_sync_thread_title;
     DROP TABLE config_sync_seen;
     PRAGMA user_version = 31;";

/// What version 31 adds, removed after `UNDO_32` (before `UNDO_30`). The index goes before the
/// column it reads.
const UNDO_31: &str = "DROP INDEX idx_message_list_pending; ALTER TABLE message DROP COLUMN list_addr;
     PRAGMA user_version = 30;";

/// What version 30 adds, removed after `UNDO_31` (before `UNDO_26` and the
/// rest).
const UNDO_30: &str = "ALTER TABLE message DROP COLUMN delivered_to; ALTER TABLE own_address DROP COLUMN is_identity;
     PRAGMA user_version = 29;";

/// What version 26 adds, removed from a database at the latest version:
/// the tests below build an older version by taking things away, newest
/// first. Its triggers went with `UNDO_32`, which made them again.
const UNDO_26: &str = "DROP INDEX idx_thread_custom_subject_key; DROP TABLE config_sync_state; DROP TABLE config_sync_outbox; DROP TABLE config_sync_pending; DROP TABLE sync_author;
     ALTER TABLE thread DROP COLUMN custom_subject_by; ALTER TABLE audit_log DROP COLUMN author;
     PRAGMA user_version = 25;";

/// A version 1 database at `path`, with one account, two folders (Inbox
/// and Sent), and one thread of two mails across them:
/// - mail 1, received, Message-ID `abc@x.org`, from "Albin Merc=?ISO-8859-1?B?6A==?=r" (an
///   encoded word glued inside a word), subject "2=?ISO-8859-1?B?6A==?=me
///   rappel", modified at 500;
/// - mail 2, sent later, without Message-ID nor raw file, to an address
///   without a name, modified at 900.
///
/// The address of mail 1's sender has no name either.
fn version_1(path: &Path) {
    let conn = Connection::open(path).unwrap();
    conn.execute_batch(SCHEMA_V1).unwrap();
    conn.execute_batch(
        "INSERT INTO account (id, config_key, kind, address, created_by, modified_by)
              VALUES (1, 'perso', 'archive', 'me@example.org', 'cli', 'cli');
         INSERT INTO folder (id, account_id, path, role, created_by, modified_by) VALUES
              (1, 1, 'Inbox', 'inbox', 'core', 'core'), (2, 1, 'Sent', 'sent', 'core', 'core');
         INSERT INTO address (id, addr, name, created_by, modified_by) VALUES
              (1, 'albin@example.org', NULL, 'core', 'core'),
              (2, 'bob@example.org', '', 'core', 'core'),
              (3, 'carol@example.org', 'Am=?ISO-8859-1?B?6Q==?=lie', 'core', 'core');
         INSERT INTO thread (id, account_id, subject, date_last_received, message_count, unread_count)
              VALUES (1, 1, '2=?ISO-8859-1?B?6A==?=me rappel', 200, 2, 1);
         INSERT INTO message (id, account_id, folder_id, thread_id, message_id_hdr, subject, from_address_id, from_name, from_addr,
                              date_received, is_seen, date_modified, created_by, modified_by) VALUES
              (1, 1, 1, 1, 'abc@x.org', '2=?ISO-8859-1?B?6A==?=me rappel', 1, 'Albin Merc=?ISO-8859-1?B?6A==?=r', 'albin@example.org',
               100, 0, 500, 'core', 'core'),
              (2, 1, 2, 1, NULL, 'Re: 2ème rappel', NULL, 'Me', 'me@example.org', 200, 1, 900, 'core', 'core');
         INSERT INTO message_address (message_id, role, position, address_id) VALUES (2, 'to', 0, 2);
         INSERT INTO thread_folder (thread_id, folder_id, date_last_received, date_last_modified, message_count, unread_count)
              VALUES (1, 1, 100, 500, 1, 1), (1, 2, 200, 900, 1, 0);
         INSERT INTO message_fts (rowid, subject, sender, recipients, body) VALUES
              (1, '2=?ISO-8859-1?B?6A==?=me rappel', 'Albin Merc=?ISO-8859-1?B?6A==?=r albin@example.org', 'Me me@example.org', 'Bonjour'),
              (2, 'Re: 2ème rappel', 'Me me@example.org', 'Henri=?ISO-8859-1?B?6SA=?=Lemaire bob@example.org', 'Merci');",
    )
    .unwrap();
}

/// Tables with their columns, and indexes with their definition, of the
/// database at `path`, comparable between two databases. Columns are read
/// with `table_xinfo` (name, type, not null, default, primary key): the
/// text of `CREATE TABLE` differs after `ALTER TABLE ADD COLUMN` even when
/// the columns are the same. Index definitions are compared with their
/// whitespace collapsed.
fn schema_of(path: &Path) -> BTreeMap<String, String> {
    let conn = Connection::open(path).unwrap();
    let mut out = BTreeMap::new();
    let objects: Vec<(String, String, Option<String>)> = conn
        .prepare("SELECT type, name, sql FROM sqlite_master WHERE name NOT LIKE 'sqlite_%'")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    for (kind, name, sql) in objects {
        let description = if kind == "table" {
            conn.prepare(&format!("PRAGMA table_xinfo(\"{name}\")"))
                .unwrap()
                .query_map([], |r| {
                    Ok(format!(
                        "{} {} {} {:?} {}",
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, i64>(3)?,
                        r.get::<_, Option<String>>(4)?,
                        r.get::<_, i64>(5)?
                    ))
                })
                .unwrap()
                .collect::<Result<Vec<_>, _>>()
                .unwrap()
                .join(", ")
        } else {
            sql.unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
        };
        out.insert(format!("{kind} {name}"), description);
    }
    out
}

#[test]
fn migrating_version_1_gives_the_latest_schema() {
    let dir = tempfile::tempdir().unwrap();
    let old = dir.path().join("old.db");
    version_1(&old);
    drop(Store::open(&old).unwrap());
    let fresh = dir.path().join("fresh.db");
    drop(Store::open(&fresh).unwrap());
    let (migrated, created) = (schema_of(&old), schema_of(&fresh));
    // Compared one object at a time, for a readable failure.
    for (name, def) in &created {
        assert_eq!(migrated.get(name), Some(def), "{name}");
    }
    assert_eq!(migrated.keys().collect::<Vec<_>>(), created.keys().collect::<Vec<_>>());
    let version: i64 = Connection::open(&old).unwrap().query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
    assert_eq!(version, SCHEMA_VERSION);
}

#[test]
fn migration_repairs_names_and_subjects_and_fills_thread_dates() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("old.db");
    version_1(&path);
    let store = Store::open(&path).unwrap();
    let conn = store.conn();
    let text = |sql: &str| -> Option<String> { conn.query_row(sql, [], |r| r.get(0)).unwrap() };
    let int = |sql: &str| -> i64 { conn.query_row(sql, [], |r| r.get(0)).unwrap() };
    // Version 4: existing accounts are active, in their creation order.
    assert_eq!(int("SELECT position FROM account WHERE id = 1"), 1);
    assert_eq!(int("SELECT count(*) FROM account WHERE disabled_at IS NOT NULL"), 0);
    // Encoded words glued inside words are decoded everywhere.
    assert_eq!(text("SELECT from_name FROM message WHERE id = 1").as_deref(), Some("Albin Mercèr"));
    assert_eq!(text("SELECT subject FROM message WHERE id = 1").as_deref(), Some("2ème rappel"));
    assert_eq!(text("SELECT subject FROM thread WHERE id = 1").as_deref(), Some("2ème rappel"));
    assert_eq!(text("SELECT name FROM address WHERE id = 3").as_deref(), Some("Amélie"));
    assert_eq!(text("SELECT sender FROM message_fts WHERE rowid = 1").as_deref(), Some("Albin Mercèr albin@example.org"));
    assert_eq!(text("SELECT subject FROM message_fts WHERE rowid = 1").as_deref(), Some("2ème rappel"));
    assert_eq!(text("SELECT recipients FROM message_fts WHERE rowid = 2").as_deref(), Some("Henrié Lemaire bob@example.org"));
    // The search index finds the decoded words.
    assert_eq!(int("SELECT count(*) FROM message_fts WHERE message_fts MATCH 'mercer'"), 1);
    assert_eq!(int("SELECT count(*) FROM message_fts WHERE message_fts MATCH 'lemaire'"), 1);
    // An address without a name gets the one of the mail it sent; one that
    // never sent a mail with a name keeps none.
    assert_eq!(text("SELECT name FROM address WHERE id = 1").as_deref(), Some("Albin Mercèr"));
    assert_eq!(text("SELECT modified_by FROM address WHERE id = 1").as_deref(), Some("core"));
    assert_eq!(text("SELECT name FROM address WHERE id = 2").as_deref(), Some(""));
    // The thread's last modification spans its folders.
    assert_eq!(int("SELECT date_last_modified FROM thread WHERE id = 1"), 900);
    drop(store);
    // Opening it again (now at version 2) changes nothing.
    let store = Store::open(&path).unwrap();
    let name: String = store.conn().query_row("SELECT from_name FROM message WHERE id = 1", [], |r| r.get(0)).unwrap();
    assert_eq!(name, "Albin Mercèr");
}

#[test]
fn a_migrated_database_lists_everything() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("old.db");
    version_1(&path);
    let store = Store::open(&path).unwrap();
    let (items, _) = store
        .list_everything(None, None, 10, nm_api::ThreadSort::Modified, &nm_api::ThreadFilter::default(), &[])
        .unwrap();
    assert_eq!(items.len(), 1);
    // Version 9: shown in its folder, the Inbox, not Sent where its latest
    // mail (the user's reply) is; with the counters of the whole thread.
    assert_eq!(
        (items[0].folder_id, items[0].subject.as_str(), items[0].message_count, items[0].unread_count),
        (1, "2ème rappel", 2, 1)
    );
    let row: (String, i64, i64) = store
        .conn()
        .query_row("SELECT folder, has_sent, has_deleted FROM thread WHERE id = 1", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap();
    assert_eq!(row, ("i".to_string(), 1, 0));
    // Listed in the Inbox and in Sent.
    for folder in [1, 2] {
        let (items, _) = store.list_threads(folder, None, 10, nm_api::ThreadSort::Received).unwrap();
        assert_eq!(items.iter().map(|t| (t.id, t.folder_id)).collect::<Vec<_>>(), [(1, folder)]);
    }
    // Version 10: the search index was moved to the body file as it was
    // (its shadow tables copied), and answers there.
    assert!(nm_store::body_path(&path).exists());
    assert_eq!(store.search("lemaire", 10).unwrap().len(), 1);
    assert_eq!(store.search("mercer", 10).unwrap().len(), 1);
    store.conn().execute_batch("INSERT INTO message_fts (message_fts, rank) VALUES ('integrity-check', 1);").unwrap();
    let main_tables: i64 = store
        .conn()
        .query_row("SELECT count(*) FROM main.sqlite_master WHERE name LIKE 'message_fts%' OR name = 'message_body'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(main_tables, 0);
    // The From filter goes through the address, whose name was filled in.
    let from = nm_api::ThreadFilter { from: vec!["mercèr".into()], ..Default::default() };
    let (items, _) = store.list_everything(None, None, 10, nm_api::ThreadSort::Received, &from, &[]).unwrap();
    assert_eq!(items.len(), 1);
    // Version 15: the link key of mail 1, from its Message-ID (the start of
    // `printf %s abc@x.org | shasum -a 256`); mail 2 has neither a
    // Message-ID nor a raw file, so no key, and its link is its id.
    assert_eq!(store.message_link(1).unwrap(), "nicemailer://m/07bcf99aef4d");
    assert_eq!(store.message_link(2).unwrap(), "nicemailer://m/2");
    assert_eq!(store.locate_link(0x07bcf99aef4d).unwrap().message_id, 1);
}

#[test]
fn an_incomplete_version_1_is_refused_not_migrated() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("old.db");
    version_1(&path);
    Connection::open(&path).unwrap().execute_batch("DROP TABLE message_unsubscribe;").unwrap();
    assert!(matches!(Store::open(&path), Err(StoreError::OutdatedSchema("message_unsubscribe"))));
    let version: i64 = Connection::open(&path).unwrap().query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
    assert_eq!(version, 1);
}

/// Two branches once took the same version number: on its branch, the
/// private replies to a list were version 30, which master gave to the
/// aliases. A database a development build of that branch migrated is at
/// 30 with `list_addr` and without `delivered_to`. Migrated, it would reach
/// the latest version without the aliases' columns, and every insertion of
/// a mail would fail. It is refused, and left as it was; `check` says so.
/// The same for a database at 31 without `list_addr`, and at 28 without
/// `send_request` (the aliases' own 28).
#[test]
fn a_version_from_another_branch_is_refused_not_migrated() {
    let dir = tempfile::tempdir().unwrap();
    // A fresh database at the latest version, changed by `sql`.
    // Rust note: the closure borrows `dir`, so the temporary folder lives
    // as long as the closure is used.
    let database = |name: &str, sql: &str| {
        let path = dir.path().join(name);
        drop(Store::open(&path).unwrap());
        Connection::open(&path).unwrap().execute_batch(sql).unwrap();
        path
    };
    let cases = [
        // The private replies' version 30: `list_addr` kept, the aliases' columns removed.
        ("v30.db", format!("{UNDO_30} PRAGMA user_version = 30;"), "message.delivered_to", 30),
        // A 31 without its column.
        ("v31.db", UNDO_31.replace("PRAGMA user_version = 30;", "PRAGMA user_version = 31;"), "message.list_addr", 31),
        // The aliases' version 28: their columns, no confirmed sending.
        (
            "v28.db",
            format!("{UNDO_31} DROP TABLE send_request; PRAGMA user_version = 28;"),
            "send_request",
            28,
        ),
    ];
    for (name, sql, missing, version) in cases {
        let path = database(name, &sql);
        match Store::open(&path) {
            Err(StoreError::OutdatedSchema(what)) => assert_eq!(what, missing, "{name}"),
            other => panic!("{name}: {:?}", other.map(|_| ())),
        }
        let found: i64 = Connection::open(&path).unwrap().query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
        assert_eq!(found, version, "{name}");
        assert!(
            matches!(nm_store::inspect::inspect(&path), nm_store::inspect::DatabaseState::Outdated { .. }),
            "{name}"
        );
    }
}

#[test]
fn a_newer_database_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("new.db");
    drop(Store::open(&path).unwrap());
    Connection::open(&path).unwrap().execute_batch(&format!("PRAGMA user_version = {};", SCHEMA_VERSION + 1)).unwrap();
    assert!(matches!(Store::open(&path), Err(StoreError::SchemaTooNew { .. })));
}

/// Version 5 makes `draft` again: its rows, their attachments and their
/// index survive, and `after_send` accepts `stay`.
#[test]
fn version_5_keeps_the_drafts_and_accepts_stay() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("old.db");
    version_1(&path);
    Connection::open(&path)
        .unwrap()
        .execute_batch(
            "INSERT INTO draft (id, account_id, from_addr, subject, body, reply_to_message_id, after_send, message_id_hdr,
                                message_id, revision, created_by, modified_by)
                  VALUES (7, 1, 'me@x.org', 'Re: 2ème rappel', 'Merci', 1, 'waiting', '<d7@x.org>', 2, 3, 'app', 'app');
             INSERT INTO outgoing_blob (hash, size) VALUES (x'00', 4);
             INSERT INTO draft_attachment (id, draft_id, hash, filename, mime_type, position)
                  VALUES (1, 7, x'00', 'a.pdf', 'application/pdf', 0);",
        )
        .unwrap();
    let store = Store::open(&path).unwrap();
    let conn = store.conn();
    let row: (String, String, i64, i64) = conn
        .query_row("SELECT body, after_send, revision, message_id FROM draft WHERE id = 7", [], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })
        .unwrap();
    assert_eq!(row, ("Merci".into(), "waiting".into(), 3, 2));
    let attachments: i64 = conn.query_row("SELECT count(*) FROM draft_attachment WHERE draft_id = 7", [], |r| r.get(0)).unwrap();
    assert_eq!(attachments, 1);
    conn.execute("UPDATE draft SET after_send = 'stay' WHERE id = 7", []).unwrap();
    assert!(conn.execute("UPDATE draft SET after_send = 'inbox' WHERE id = 7", []).is_err());
    // The attachments still follow their draft.
    conn.execute("DELETE FROM draft WHERE id = 7", []).unwrap();
    let attachments: i64 = conn.query_row("SELECT count(*) FROM draft_attachment", [], |r| r.get(0)).unwrap();
    assert_eq!(attachments, 0);
    let integrity: String = conn.query_row("PRAGMA foreign_key_check", [], |r| r.get(0)).unwrap_or_else(|_| "ok".into());
    assert_eq!(integrity, "ok");
}

/// Version 24 makes `draft.id` `AUTOINCREMENT`: the drafts keep their ids
/// and attachments, and a new draft takes an id above every one a draft
/// had, here or in an action of the spool that still names it. Before, the
/// next id was the largest one present plus one: the id of the latest
/// draft that left came back.
#[test]
fn version_24_never_gives_a_draft_id_twice() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("old.db");
    version_1(&path);
    Connection::open(&path)
        .unwrap()
        .execute_batch(
            "INSERT INTO draft (id, account_id, from_addr, message_id_hdr, created_by, modified_by)
                  VALUES (3, 1, 'me@example.org', 'd3@example.org', 'app', 'app'),
                         (5, 1, 'me@example.org', 'd5@example.org', 'app', 'app');
             INSERT INTO outgoing_blob (hash, size) VALUES (x'00', 4);
             INSERT INTO draft_attachment (id, draft_id, hash, filename, mime_type, position)
                  VALUES (1, 5, x'00', 'a.pdf', 'application/pdf', 0);
             -- Draft 9 was sent and its row is gone; the removal of its copy
             -- from the server still names it.
             INSERT INTO pending_action (account_id, kind, payload, state, created_by)
                  VALUES (1, 'delete', '{\"draft_id\":9,\"folder_id\":2,\"message_id_hdr\":\"d9@example.org\"}', 'running', 'app');",
        )
        .unwrap();
    let store = Store::open(&path).unwrap();
    let conn = store.conn();
    let int = |sql: &str| -> i64 { conn.query_row(sql, [], |r| r.get(0)).unwrap() };
    let sql: String = conn.query_row("SELECT sql FROM sqlite_master WHERE name = 'draft'", [], |r| r.get(0)).unwrap();
    assert!(sql.contains("AUTOINCREMENT"), "{sql}");
    let ids: String = conn.query_row("SELECT group_concat(id, ',') FROM (SELECT id FROM draft ORDER BY id)", [], |r| r.get(0)).unwrap();
    assert_eq!(ids, "3,5");
    assert_eq!(int("SELECT count(*) FROM draft_attachment WHERE draft_id = 5"), 1);
    // Above the 9 of the action, not the 5 of the table.
    let insert = |hdr: &str| -> i64 {
        conn.execute(
            "INSERT INTO draft (account_id, from_addr, message_id_hdr, created_by, modified_by) VALUES (1, 'me@example.org', ?1, 'app', 'app')",
            [hdr],
        )
        .unwrap();
        conn.last_insert_rowid()
    };
    assert_eq!(insert("d10@example.org"), 10);
    // The latest draft leaves: its id does not come back.
    conn.execute("DELETE FROM draft WHERE id = 10", []).unwrap();
    assert_eq!(insert("d11@example.org"), 11);
    // The attachments still follow their draft.
    conn.execute("DELETE FROM draft WHERE id = 5", []).unwrap();
    assert_eq!(int("SELECT count(*) FROM draft_attachment"), 0);
}

/// A database created at the latest version never gives a draft id twice
/// either: `schema.sql` creates `draft` with `AUTOINCREMENT`.
#[test]
fn a_new_database_never_gives_a_draft_id_twice() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("new.db");
    let store = Store::open(&path).unwrap();
    let conn = store.conn();
    conn.execute_batch(
        "INSERT INTO account (id, config_key, kind, address, created_by, modified_by)
              VALUES (1, 'perso', 'archive', 'me@example.org', 'cli', 'cli');",
    )
    .unwrap();
    let insert = |hdr: &str| -> i64 {
        conn.execute(
            "INSERT INTO draft (account_id, from_addr, message_id_hdr, created_by, modified_by) VALUES (1, 'me@example.org', ?1, 'app', 'app')",
            [hdr],
        )
        .unwrap();
        conn.last_insert_rowid()
    };
    let first = insert("a@example.org");
    conn.execute("DELETE FROM draft WHERE id = ?1", [first]).unwrap();
    assert_ne!(insert("b@example.org"), first);
}

/// A migration that fails halfway (`mise-a-jour.md`, section 7): a version
/// 1 database that already holds a table `ai_run`, which version 13
/// creates. Versions 2 to 12 are committed, then 13 fails: without the
/// backup, the database would stay at 12, a version no released NiceMailer
/// wrote. With it (`nm_store::upgrade::migrate`), the database is back at
/// version 1, its rows intact, and no backup is left over.
#[test]
fn a_migration_failing_halfway_puts_the_database_back() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("nicemailer.db");
    version_1(&db);
    Connection::open(&db).unwrap().execute_batch("CREATE TABLE ai_run (x);").unwrap();
    let reached = std::cell::RefCell::new(Vec::new());
    let result = nm_store::upgrade::migrate(&db, 1, &|v| reached.borrow_mut().push(v));
    let Err(error) = result else { panic!("version 13 must fail on the table already there") };
    assert!(
        matches!(&error, nm_store::upgrade::MigrationError::Migration { restored: Ok(()), .. }),
        "{error}"
    );
    assert!(error.to_string().contains("restored to its pre-upgrade state"), "{error}");
    // Each step committed was announced, up to the one before the failure:
    // versions 2 to 12. The bound is the failing version 13, not
    // `SCHEMA_VERSION`, which grows with each new migration after it.
    assert_eq!(*reached.borrow(), (2..13).collect::<Vec<_>>());
    let conn = Connection::open(&db).unwrap();
    let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
    assert_eq!(version, 1);
    // A name version 2 would have decoded is still encoded: the data is
    // the one of version 1.
    let from: String = conn.query_row("SELECT from_name FROM message WHERE id = 1", [], |r| r.get(0)).unwrap();
    assert_eq!(from, "Albin Merc=?ISO-8859-1?B?6A==?=r");
    let left: Vec<String> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.contains(".bak-v"))
        .collect();
    assert!(left.is_empty(), "{left:?}");
}

/// A migration that succeeds keeps its backup (version 1 here), which
/// opens as a database of that version, and removes the backups of the
/// migrations before it.
#[test]
fn a_successful_migration_keeps_its_backup_until_the_next_one() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("nicemailer.db");
    version_1(&db);
    std::fs::write(dir.path().join("nicemailer.db.bak-v0"), "older").unwrap();
    let (store, _) = nm_store::upgrade::migrate(&db, 1, &|_| {}).unwrap();
    drop(store);
    assert!(!dir.path().join("nicemailer.db.bak-v0").exists());
    let backup = dir.path().join("nicemailer.db.bak-v1");
    let version: i64 =
        Connection::open(&backup).unwrap().query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
    assert_eq!(version, 1);
    let version: i64 = Connection::open(&db).unwrap().query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
    assert_eq!(version, SCHEMA_VERSION);
}

/// Version 21 computes the categories again: a `.docx` sent as
/// `application/octet-stream` was a plain file, which the Type… filter of
/// the Files screen did not find; an HTML file was code. A category that
/// stays is not written again.
#[test]
fn version_21_computes_the_categories_again() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v20.db");
    version_1(&path);
    drop(Store::open(&path).unwrap());
    {
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(UNDO_32).unwrap();
        conn.execute_batch(UNDO_31).unwrap();
        conn.execute_batch(UNDO_30).unwrap();
        conn.execute_batch(UNDO_26).unwrap();
        // As version 20 left them.
        conn.execute_batch(
            "INSERT INTO attachment (id, message_id, part_id, filename, mime_type, size, kind, name_norm) VALUES
                 (1, 1, '2', 'rapport.docx', 'application/octet-stream', 10, 'file', 'rapport.docx'),
                 (2, 1, '3', 'photo.heic', 'application/octet-stream', 20, 'file', 'photo.heic'),
                 (3, 1, '4', 'recu.html', 'text/html', 30, 'code', 'recu.html'),
                 (4, 1, '5', 'devis.pdf', 'application/pdf', 40, 'pdf', 'devis.pdf'),
                 (5, 1, '6', 'data.bin', 'application/octet-stream', 50, 'file', 'data.bin');
             ALTER TABLE thread DROP COLUMN custom_subject_key; ALTER TABLE thread DROP COLUMN date_custom_subject_modified;
             ALTER TABLE account DROP COLUMN correspondents_accepted;
             PRAGMA user_version = 20;",
        )
        .unwrap();
    }
    drop(Store::open(&path).unwrap());
    let conn = Connection::open(&path).unwrap();
    let kinds: Vec<String> = conn
        .prepare("SELECT kind FROM attachment ORDER BY id")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(|r| r.unwrap())
        .collect();
    assert_eq!(kinds, ["text", "image", "text", "pdf", "file"]);
    let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
    assert_eq!(version, SCHEMA_VERSION);
}

/// Version 18 folds again the names of files whose accents are decomposed
/// (NFD): version 17 had stored them with the combining accent, which the
/// `/` filter of the Files screen could not find.
#[test]
fn version_18_folds_again_the_decomposed_names() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v17.db");
    // A mailbox brought to the latest version, then put back to version
    // 17 with the folded names that version stored.
    version_1(&path);
    drop(Store::open(&path).unwrap());
    {
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(UNDO_32).unwrap();
        conn.execute_batch(UNDO_31).unwrap();
        conn.execute_batch(UNDO_30).unwrap();
        conn.execute_batch(UNDO_26).unwrap();
        // As version 17 left them: the decomposed name kept its combining
        // accent once folded; a precomposed one was right already.
        conn.execute(
            "INSERT INTO attachment (id, message_id, part_id, filename, mime_type, size, kind, name_norm)
             VALUES (1, 1, '2', ?1, 'application/pdf', 10, 'pdf', ?2),
                    (2, 1, '3', 'Dévis.pdf', 'application/pdf', 20, 'pdf', 'devis.pdf')",
            ["PV sign\u{65}\u{301}.pdf", "pv sign\u{65}\u{301}.pdf"],
        )
        .unwrap();
        // What versions 19, 20 and 22 added goes too: the database is version
        // 17's.
        conn.execute_batch(
            "ALTER TABLE thread DROP COLUMN custom_subject_key; ALTER TABLE thread DROP COLUMN date_custom_subject_modified;
             DROP TABLE own_address; ALTER TABLE thread DROP COLUMN last_is_mine;
             DROP INDEX idx_thread_custom_subject;
             ALTER TABLE thread DROP COLUMN custom_subject_norm; ALTER TABLE thread DROP COLUMN custom_subject;
             ALTER TABLE account DROP COLUMN correspondents_accepted;
             PRAGMA user_version = 17;",
        )
        .unwrap();
    }
    drop(Store::open(&path).unwrap());
    let conn = Connection::open(&path).unwrap();
    let norms: Vec<String> = conn
        .prepare("SELECT name_norm FROM attachment ORDER BY id")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(|r| r.unwrap())
        .collect();
    assert_eq!(norms, ["pv signe.pdf", "devis.pdf"]);
    let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
    assert_eq!(version, SCHEMA_VERSION);
}

/// Version 22 adds `account.correspondents_accepted` (default 0) so Settings
/// only offers the one-time correspondents action when it has not run yet.
#[test]
fn version_22_adds_correspondents_accepted_flag() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v21.db");
    version_1(&path);
    drop(Store::open(&path).unwrap());
    {
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(UNDO_32).unwrap();
        conn.execute_batch(UNDO_31).unwrap();
        conn.execute_batch(UNDO_30).unwrap();
        conn.execute_batch(UNDO_26).unwrap();
        conn.execute_batch(
            "ALTER TABLE thread DROP COLUMN custom_subject_key; ALTER TABLE thread DROP COLUMN date_custom_subject_modified;
             ALTER TABLE account DROP COLUMN correspondents_accepted;
             PRAGMA user_version = 21;",
        )
        .unwrap();
    }
    let store = Store::open(&path).unwrap();
    let rows = store.list_account_rows().unwrap();
    assert_eq!(rows.len(), 1);
    assert!(!rows[0].correspondents_accepted, "existing accounts start at 0");
    let version: i64 = store.conn().query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
    assert_eq!(version, SCHEMA_VERSION);
}

/// Version 25 prepares the local data for the configuration sync between
/// Macs (`synchronisation-configuration.md`): a titled thread gets its key
/// and the date of its last rename; automatic decisions and proposed roles
/// are dated 0; what the user chose keeps its date.
#[test]
fn version_25_keys_the_titles_and_dates_the_automatic_choices_0() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v24.db");
    version_1(&path);
    drop(Store::open(&path).unwrap());
    {
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(UNDO_32).unwrap();
        conn.execute_batch(UNDO_31).unwrap();
        conn.execute_batch(UNDO_30).unwrap();
        conn.execute_batch(UNDO_26).unwrap();
        conn.execute_batch(
            "ALTER TABLE thread DROP COLUMN custom_subject_key; ALTER TABLE thread DROP COLUMN date_custom_subject_modified;
             UPDATE thread SET custom_subject = 'Titre', custom_subject_norm = 'titre' WHERE id = 1;
             INSERT INTO audit_log (date_created, created_by, entity, entity_id, action, detail) VALUES
                 (600, 'app', 'message', 1, 'rename_thread', '{\"after\": \"Avant\"}'),
                 (700, 'app', 'message', 1, 'rename_thread', '{\"after\": \"Titre\"}');
             -- Bob: chosen by the user, then removed, then given inbox as a
             -- correspondent: the latest is automatic.
             UPDATE address SET screening_target = 'inbox', date_screening_modified = 800 WHERE id = 2;
             INSERT INTO audit_log (date_created, created_by, entity, entity_id, action, detail) VALUES
                 (400, 'cli', 'address', 2, 'screening', '{\"after\": \"banned\"}'),
                 (800, 'core', 'address', 2, 'screening', '{\"after\": \"inbox\", \"reason\": \"sent_correspondent\"}');
             -- Carol: automatic first, then chosen by the user.
             UPDATE address SET screening_target = 'paperwork', date_screening_modified = 900 WHERE id = 3;
             INSERT INTO audit_log (date_created, created_by, entity, entity_id, action, detail) VALUES
                 (500, 'imap', 'address', 3, 'screening', '{\"after\": \"inbox\", \"reason\": \"sent_to\"}'),
                 (900, 'app', 'address', 3, 'screening', '{\"after\": \"paperwork\"}');
             -- The Inbox was proposed, Sent chosen.
             UPDATE folder SET date_role_modified = 50 WHERE id = 1;
             UPDATE folder SET date_role_modified = 60 WHERE id = 2;
             INSERT INTO audit_log (date_created, created_by, entity, entity_id, action, detail) VALUES
                 (50, 'imap', 'folder', 1, 'role', '{\"after\": \"inbox\", \"reason\": \"proposed\"}'),
                 (60, 'cli', 'folder', 2, 'role', '{\"after\": \"sent\"}');
             PRAGMA user_version = 24;",
        )
        .unwrap();
    }
    let store = Store::open(&path).unwrap();
    let c = store.conn();
    let (key, date): (Option<String>, Option<i64>) =
        c.query_row("SELECT custom_subject_key, date_custom_subject_modified FROM thread WHERE id = 1", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    assert_eq!(key.as_deref(), Some("abc@x.org"), "the first mail that has a Message-ID");
    assert_eq!(date, Some(700), "the last rename");
    let decision = |id: i64| -> Option<i64> {
        c.query_row("SELECT date_screening_modified FROM address WHERE id = ?1", [id], |r| r.get(0)).unwrap()
    };
    assert_eq!(decision(2), Some(0), "the latest decision is automatic");
    assert_eq!(decision(3), Some(900), "the latest decision is the user's");
    assert_eq!(decision(1), None, "no decision, nothing to date");
    let role = |id: i64| -> Option<i64> { c.query_row("SELECT date_role_modified FROM folder WHERE id = ?1", [id], |r| r.get(0)).unwrap() };
    assert_eq!((role(1), role(2)), (Some(0), Some(60)));
}

/// Version 23 turns `message_keyword.keyword` into `COLLATE NOCASE` (merging
/// case-differing duplicates) and adds the four performance indexes.
#[test]
fn version_23_deduplicates_case_differing_keywords() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v22.db");
    version_1(&path);
    drop(Store::open(&path).unwrap());
    {
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(UNDO_32).unwrap();
        conn.execute_batch(UNDO_31).unwrap();
        conn.execute_batch(UNDO_30).unwrap();
        conn.execute_batch(UNDO_26).unwrap();
        // Recreate v22's BINARY `message_keyword` with case-differing duplicates.
        conn.execute_batch(
            "DROP TABLE message_keyword;
             CREATE TABLE message_keyword (
                 message_id INTEGER NOT NULL REFERENCES message(id) ON DELETE CASCADE,
                 keyword    TEXT NOT NULL,
                 PRIMARY KEY (message_id, keyword)
             ) STRICT, WITHOUT ROWID;
             CREATE INDEX idx_message_keyword_kw ON message_keyword (keyword, message_id);
             INSERT INTO message_keyword (message_id, keyword) VALUES (1, 'Equipe'), (1, 'equipe');
             ALTER TABLE thread DROP COLUMN custom_subject_key; ALTER TABLE thread DROP COLUMN date_custom_subject_modified;
             PRAGMA user_version = 22;",
        )
        .unwrap();
    }
    let store = Store::open(&path).unwrap();
    let count: i64 = store.conn().query_row("SELECT count(*) FROM message_keyword WHERE message_id = 1", [], |r| r.get(0)).unwrap();
    assert_eq!(count, 1);
    let matched: i64 = store
        .conn()
        .query_row("SELECT count(*) FROM message_keyword WHERE keyword = 'EQUIPE'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(matched, 1);
    let version: i64 = store.conn().query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
    assert_eq!(version, SCHEMA_VERSION);
}

/// Version 27 lets `audit_log` hold the lines of the drafts of an AI agent
/// (entity `draft`): the table is made again, its lines kept with their
/// ids, which undo tokens name, and with the `author` column added in
/// version 26.
#[test]
fn version_27_lets_the_log_hold_drafts_and_keeps_its_lines() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v26.db");
    version_1(&path);
    drop(Store::open(&path).unwrap());
    {
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(UNDO_32).unwrap();
        conn.execute_batch(UNDO_31).unwrap();
        conn.execute_batch(UNDO_30).unwrap();
        // The table of version 26, with two lines (one synced, carrying an author).
        conn.execute_batch(
            "DROP TABLE audit_log;
             CREATE TABLE audit_log (
                 id           INTEGER PRIMARY KEY,
                 date_created INTEGER NOT NULL DEFAULT (unixepoch()),
                 created_by   TEXT NOT NULL CHECK (created_by IN ('core','app','cli','tui','web','mcp','config_sync','imap')),
                 entity       TEXT NOT NULL CHECK (entity IN
                              ('account','folder','address','domain','contact_group','tag','message','config')),
                 entity_id    INTEGER NOT NULL,
                 action       TEXT NOT NULL,
                 detail       TEXT,
                 author       TEXT
             ) STRICT;
             CREATE INDEX idx_audit_log_entity ON audit_log (entity, entity_id, date_created);
             CREATE INDEX idx_audit_log_date   ON audit_log (date_created);
             INSERT INTO audit_log (id, date_created, created_by, entity, entity_id, action, detail, author) VALUES
                 (7, 100, 'app', 'message', 1, 'move', '{}', NULL),
                 (9, 200, 'config_sync', 'contact_group', 3, 'create', '{}', 'mac-office');
             PRAGMA user_version = 26;",
        )
        .unwrap();
        assert!(conn.execute("INSERT INTO audit_log (created_by, entity, entity_id, action) VALUES ('mcp', 'draft', 1, 'create')", []).is_err());
    }
    let store = Store::open(&path).unwrap();
    let kept: Vec<(i64, i64, String, Option<String>)> = store
        .conn()
        .prepare("SELECT id, date_created, entity, author FROM audit_log ORDER BY id")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(
        kept,
        [(7, 100, "message".to_string(), None), (9, 200, "contact_group".to_string(), Some("mac-office".to_string()))]
    );
    store.conn().execute("INSERT INTO audit_log (created_by, entity, entity_id, action) VALUES ('mcp', 'draft', 1, 'create')", []).unwrap();
    let version: i64 = store.conn().query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
    assert_eq!(version, SCHEMA_VERSION);
}


/// Version 28 (`mcp.md`, section 17): `draft` made again for the state
/// `awaiting_confirmation`, its rows, attachments and id counter kept;
/// `draft_attachment.origin_path`; the table `send_request`.
#[test]
fn version_28_lets_a_draft_await_a_confirmation() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("old.db");
    version_1(&path);
    Connection::open(&path)
        .unwrap()
        .execute_batch(
            "INSERT INTO draft (id, account_id, from_addr, message_id_hdr, created_by, modified_by)
                  VALUES (4, 1, 'me@example.org', 'd4@example.org', 'mcp', 'mcp');
             INSERT INTO outgoing_blob (hash, size) VALUES (x'01', 4);
             INSERT INTO draft_attachment (id, draft_id, hash, filename, mime_type, position)
                  VALUES (2, 4, x'01', 'b.pdf', 'application/pdf', 0);",
        )
        .unwrap();
    let store = Store::open(&path).unwrap();
    let conn = store.conn();
    let int = |sql: &str| -> i64 { conn.query_row(sql, [], |r| r.get(0)).unwrap() };
    assert_eq!(int("SELECT count(*) FROM draft_attachment WHERE draft_id = 4 AND origin_path IS NULL"), 1);
    conn.execute("UPDATE draft SET state = 'awaiting_confirmation' WHERE id = 4", []).unwrap();
    assert!(conn.execute("UPDATE draft SET state = 'gone' WHERE id = 4", []).is_err());
    conn.execute("UPDATE draft_attachment SET origin_path = '/Users/someone/b.pdf' WHERE id = 2", []).unwrap();
    conn.execute(
        "INSERT INTO send_request (draft_id, revision, date_expires, created_by) VALUES (4, 1, 100, 'mcp')",
        [],
    )
    .unwrap();
    assert_eq!(int("SELECT count(*) FROM send_request WHERE state = 'pending'"), 1);
    // The counter is not set back: a new draft takes an id above 4.
    conn.execute(
        "INSERT INTO draft (account_id, from_addr, message_id_hdr, created_by, modified_by) VALUES (1, 'me@example.org', 'd5@example.org', 'app', 'app')",
        [],
    )
    .unwrap();
    assert_eq!(conn.last_insert_rowid(), 5);
    // The attachments still follow their draft.
    conn.execute("DELETE FROM draft WHERE id = 4", []).unwrap();
    assert_eq!(int("SELECT count(*) FROM draft_attachment"), 0);
}

/// Version 29: a database that went through the first `to_28` (development
/// builds) has `send_request` without `action_id` and without the states
/// `delivered` and `cancelled`. Every mail accepted by the SMTP server then
/// failed to be recorded (`send_accepted` updates the request by its
/// `action_id`), the draft stayed `sending`, and the core sent it again.
/// The table is made again: rows and id counter kept, the `send` action of
/// an accepted request found again, the schema that of a fresh database.
#[test]
fn version_29_gives_send_request_its_action_and_final_states() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v28.db");
    version_1(&path);
    drop(Store::open(&path).unwrap());
    {
        let conn = Connection::open(&path).unwrap();
        // The table as the first `to_28` created it, with an accepted
        // request (its draft sent by action 10, another draft's by action
        // 11), a refused one, and a counter above both (rows purged).
        conn.execute_batch(UNDO_32).unwrap();
        conn.execute_batch(UNDO_31).unwrap();
        conn.execute_batch(UNDO_30).unwrap();
        conn.execute_batch(
            "DROP TABLE send_request;
             CREATE TABLE send_request (
                 id              INTEGER PRIMARY KEY AUTOINCREMENT,
                 draft_id        INTEGER NOT NULL,
                 revision        INTEGER NOT NULL,
                 after_send      TEXT CHECK (after_send IN ('archive','waiting','todo','stay')),
                 state           TEXT NOT NULL DEFAULT 'pending'
                                 CHECK (state IN ('pending','accepted','refused','expired','failed')),
                 reason          TEXT,
                 date_created    INTEGER NOT NULL DEFAULT (unixepoch()),
                 date_expires    INTEGER NOT NULL,
                 date_decided    INTEGER,
                 created_by      TEXT NOT NULL CHECK (created_by IN ('core','app','cli','tui','web','mcp','config_sync','imap')),
                 decided_by      TEXT CHECK (decided_by IN ('core','app','cli','tui','web','mcp','config_sync','imap'))
             ) STRICT;
             CREATE INDEX idx_send_request_pending ON send_request (date_expires) WHERE state = 'pending';
             CREATE INDEX idx_send_request_draft   ON send_request (draft_id);
             INSERT INTO send_request (id, draft_id, revision, after_send, state, reason, date_created, date_expires,
                                       date_decided, created_by, decided_by) VALUES
                 (3, 27, 2, 'archive', 'accepted', NULL, 100, 200, 150, 'mcp', 'app'),
                 (5, 28, 1, NULL, 'refused', '{\"reason\":\"refused\"}', 300, 400, 350, 'mcp', 'app');
             UPDATE sqlite_sequence SET seq = 9 WHERE name = 'send_request';
             INSERT INTO pending_action (id, account_id, kind, payload, state, created_by) VALUES
                 (10, 1, 'send', '{\"draft_id\":27}', 'queued', 'app'),
                 (11, 1, 'send', '{\"draft_id\":30}', 'queued', 'app');
             PRAGMA user_version = 28;",
        )
        .unwrap();
        // The statement of `send_accepted` that failed on this table.
        assert!(conn.execute("UPDATE send_request SET state = 'delivered' WHERE action_id = 10", []).is_err());
    }
    let store = Store::open(&path).unwrap();
    let conn = store.conn();
    let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
    assert_eq!(version, SCHEMA_VERSION);
    // Rust note: a tuple type of 12 values is long; an alias keeps the
    // `Vec<…>` below readable.
    type Row = (i64, i64, i64, Option<String>, String, Option<i64>, Option<String>, i64, i64, Option<i64>, String, Option<String>);
    let rows: Vec<Row> = conn
        .prepare(
            "SELECT id, draft_id, revision, after_send, state, action_id, reason, date_created, date_expires,
                    date_decided, created_by, decided_by FROM send_request ORDER BY id",
        )
        .unwrap()
        .query_map([], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?, r.get(8)?, r.get(9)?, r.get(10)?, r.get(11)?))
        })
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(
        rows,
        [
            (3, 27, 2, Some("archive".into()), "accepted".into(), Some(10), None, 100, 200, Some(150), "mcp".into(), Some("app".into())),
            (5, 28, 1, None, "refused".into(), None, Some("{\"reason\":\"refused\"}".into()), 300, 400, Some(350), "mcp".into(), Some("app".into())),
        ]
    );
    // What `send_accepted` and `cancel_send` write now passes.
    assert_eq!(conn.execute("UPDATE send_request SET state = 'delivered' WHERE action_id = 10 AND state = 'accepted'", []).unwrap(), 1);
    conn.execute("UPDATE send_request SET state = 'cancelled' WHERE id = 5", []).unwrap();
    // The counter is not set back: a new request takes an id above 9.
    conn.execute("INSERT INTO send_request (draft_id, revision, date_expires, created_by) VALUES (31, 1, 500, 'mcp')", []).unwrap();
    assert_eq!(conn.last_insert_rowid(), 10);
    drop(store);
    // The same tables and indexes as a fresh database.
    let fresh = dir.path().join("fresh.db");
    drop(Store::open(&fresh).unwrap());
    let (migrated, created) = (schema_of(&path), schema_of(&fresh));
    for (name, def) in &created {
        assert_eq!(migrated.get(name), Some(def), "{name}");
    }
    assert_eq!(migrated.keys().collect::<Vec<_>>(), created.keys().collect::<Vec<_>>());
}

/// Version 30 adds the delivery addresses of a mail and the mark of the
/// identities: the rows kept, the mails stored before without delivery
/// addresses (NULL: never read for them), the addresses not marked until
/// the core writes them again.
#[test]
fn version_30_adds_the_delivery_addresses_and_the_identities() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v29.db");
    version_1(&path);
    drop(Store::open(&path).unwrap());
    {
        let conn = Connection::open(&path).unwrap();
        // The tables of version 29, with one own address.
        conn.execute_batch(UNDO_32).unwrap();
        conn.execute_batch(UNDO_31).unwrap();
        conn.execute_batch(UNDO_30).unwrap();
        conn.execute("INSERT INTO own_address (addr) VALUES ('billing@perso.example')", []).unwrap();
    }
    let mut store = Store::open(&path).unwrap();
    let rows: Vec<(String, bool)> = store
        .conn()
        .prepare("SELECT addr, is_identity FROM own_address")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert!(rows.contains(&("billing@perso.example".to_string(), false)), "{rows:?}");
    assert!(rows.iter().all(|(_, identity)| !identity), "{rows:?}");
    // The core marks it at its start.
    assert!(store.set_own_addresses(&["me@perso.example".into(), "billing@perso.example".into()], &["billing@perso.example".into()]).unwrap());
    let ids: Vec<String> =
        store.conn().prepare("SELECT addr FROM own_address WHERE is_identity = 1").unwrap().query_map([], |r| r.get(0)).unwrap().collect::<Result<_, _>>().unwrap();
    assert_eq!(ids, ["billing@perso.example"]);
    let column: i64 =
        store.conn().query_row("SELECT count(*) FROM pragma_table_info('message') WHERE name = 'delivered_to'", [], |r| r.get(0)).unwrap();
    assert_eq!(column, 1);
    let version: i64 = store.conn().query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
    assert_eq!(version, SCHEMA_VERSION);
}

/// Version 32, on a mailbox already synced: the acceptances of the core and
/// the choice made before the address was seen, which the older versions
/// never sent, are queued; a change received from another Mac is not. The
/// triggers are those of `schema.sql`.
#[test]
fn version_32_queues_what_was_never_sent() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("nicemailer.db");
    drop(Store::open(&path).unwrap());
    {
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(UNDO_32).unwrap();
        conn.execute_batch(
            "INSERT INTO account (id, config_key, kind, created_by, modified_by) VALUES
                 (1, 'work', 'imap', 'app', 'app'), (2, 'home', 'imap', 'app', 'app');
             INSERT INTO folder (id, account_id, path, role, created_by, modified_by) VALUES
                 (1, 1, 'INBOX', 'inbox', 'imap', 'imap'), (2, 2, 'INBOX', 'inbox', 'imap', 'imap');
             INSERT INTO address (id, addr, screening_target, date_screening_modified, created_by, modified_by) VALUES
                 (1, 'accepted@a.example', 'inbox', 0, 'core', 'core'),
                 (2, 'chosen@a.example', 'banned', 500, 'app', 'app'),
                 (3, 'received@a.example', 'inbox', 600, 'config_sync', 'config_sync'),
                 (4, 'private@a.example', 'inbox', 0, 'core', 'core');
             INSERT INTO thread (id, account_id, subject, date_last_received, message_count, unread_count) VALUES
                 (1, 1, 'Devis', 100, 3, 0), (2, 2, 'Autre', 100, 1, 0);
             INSERT INTO message (id, account_id, folder_id, uid, thread_id, subject, from_address_id, date_received, created_by, modified_by) VALUES
                 (1, 1, 1, 1, 1, 'Devis', 1, 100, 'imap', 'imap'), (2, 1, 1, 2, 1, 'Devis', 3, 100, 'imap', 'imap'),
                 (3, 2, 2, 1, 2, 'Autre', 4, 100, 'imap', 'imap');
             INSERT INTO message_address (message_id, role, position, address_id) VALUES (1, 'to', 0, 2);
             INSERT INTO config_sync_state (account_id) VALUES (1);",
        )
        .unwrap();
    }
    let store = Store::open(&path).unwrap();
    let conn = store.conn();
    let lines: Vec<String> = conn
        .prepare("SELECT account_id || ' ' || entry_key || ' ' || attribute FROM config_sync_outbox ORDER BY entry_key")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(lines, ["1 accepted@a.example correspondent", "1 chosen@a.example screening"]);
    // Only the synced mailbox is followed.
    let seen: i64 = conn.query_row("SELECT count(*) FROM config_sync_seen WHERE entity = 'address'", [], |r| r.get(0)).unwrap();
    assert_eq!(seen, 3);
    let triggers = |c: &Connection| -> Vec<(String, String)> {
        c.prepare("SELECT name, sql FROM sqlite_master WHERE type = 'trigger' ORDER BY name")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };
    let fresh = Store::open_in_memory().unwrap();
    assert_eq!(triggers(conn), triggers(fresh.conn()));
}
