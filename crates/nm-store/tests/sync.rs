//! The database side of the IMAP synchronization (`sync.rs`), without a
//! server: folder listing and roles, arrivals and moves made elsewhere,
//! flags, deletions, purge after a UIDVALIDITY change, and the refusal of
//! commands on IMAP accounts until phase 5.

use std::collections::{BTreeMap, BTreeSet};

use nm_core::Source;
use nm_store::ingest::{parse, parse_headers};
use nm_store::insert::{Body, Completed, Inserter};
use nm_store::raw::RawStore;
use nm_store::ChangeSet;
use nm_store::sync::{Arrival, FlagUpdate, FolderState, ListedFolder, ServerFlags};
use nm_store::Store;
use nm_store::reception::Reception;

fn store() -> (Store, i64) {
    let store = Store::open_in_memory().unwrap();
    store
        .conn()
        .execute("INSERT INTO account (config_key, kind, created_by, modified_by) VALUES ('perso', 'imap', 'core', 'core')", [])
        .unwrap();
    let id = store.conn().last_insert_rowid();
    (store, id)
}

fn listed(path: &str, role: Option<&'static str>, uidvalidity: u32) -> ListedFolder {
    ListedFolder { path: path.into(), delimiter: Some("/".into()), proposed_role: role, uidvalidity: Some(uidvalidity) }
}

fn standard() -> Vec<ListedFolder> {
    vec![
        listed("INBOX", Some("inbox"), 1),
        listed("Archive", Some("archive"), 2),
        listed("Sent", Some("sent"), 3),
        listed("Clients", None, 4),
    ]
}

fn count(s: &Store, sql: &str) -> i64 {
    s.conn().query_row(sql, [], |r| r.get(0)).unwrap()
}

fn arrival(uid: u32, msgid: &str, size: u64, flags: &[&str]) -> Arrival {
    let header = format!("Message-ID: <{msgid}>\r\nFrom: alice@a.example\r\nSubject: Devis {msgid}\r\n\r\n");
    Arrival {
        uid,
        flags: ServerFlags::parse(flags),
        date_received: 1_700_000_000 + uid as i64,
        size: Some(size),
        modseq: Some(uid as u64),
        headers: parse_headers(header.as_bytes()),
    }
}

fn folder_id(s: &Store, path: &str) -> i64 {
    s.conn().query_row("SELECT id FROM folder WHERE path = ?1", [path], |r| r.get(0)).unwrap()
}

#[test]
fn the_first_listing_gives_the_proposed_roles_and_later_ones_do_not() {
    let (mut s, acc) = store();
    let (folders, change, _) = s.sync_folder_list(acc, &standard()).unwrap();
    assert_eq!(folders.iter().map(|f| f.role.as_str()).collect::<Vec<_>>(), ["inbox", "sent", "archive"], "Inbox first");
    assert_eq!(change.created.len(), 4);
    assert_eq!(change.roles_given.len(), 3);
    assert_eq!(count(&s, "SELECT count(*) FROM folder WHERE role IS NULL"), 1, "Clients: no role, not synchronized");
    assert_eq!(count(&s, "SELECT count(*) FROM audit_log WHERE action = 'role'"), 3);

    // A folder created later on the server, even with a known name, gets
    // no role: the user chose the roles once (phase 7 will ask).
    let mut more = standard();
    more.push(listed("Junk", Some("junk"), 5));
    let (folders, change, _) = s.sync_folder_list(acc, &more).unwrap();
    assert_eq!(folders.len(), 3);
    assert_eq!(change.created, ["Junk"]);
    assert!(change.roles_given.is_empty());
}

/// The listing runs with the store's write lock held: it leaves the counts,
/// which read every message of the folder, to a reading connection.
#[test]
fn the_messages_of_the_folders_are_counted_apart_from_the_listing() {
    let (mut s, acc) = store();
    s.sync_folder_list(acc, &standard()).unwrap();
    let inbox = folder_id(&s, "INBOX");
    let mut ins = Inserter::new(Source::Imap, None);
    let mails = [arrival(1, "a@x", 1, &[]), arrival(5, "b@x", 1, &[])];
    s.insert_arrivals(&mut ins, acc, inbox, &mails, &mut BTreeMap::new(), &Reception::plain(false)).unwrap();

    let (mut folders, _, _) = s.sync_folder_list(acc, &standard()).unwrap();
    assert!(folders.iter().all(|f| f.messages == 0), "not counted by the listing");

    s.fill_message_counts(&mut folders).unwrap();
    let counts: BTreeMap<&str, u32> = folders.iter().map(|f| (f.path.as_str(), f.messages)).collect();
    assert_eq!(counts, BTreeMap::from([("INBOX", 2), ("Sent", 0), ("Archive", 0)]));
}

#[test]
fn a_folder_renamed_on_the_server_keeps_its_row_and_its_mail() {
    let (mut s, acc) = store();
    s.sync_folder_list(acc, &standard()).unwrap();
    let archive = folder_id(&s, "Archive");
    s.conn().execute("UPDATE folder SET uidvalidity = 2 WHERE id = ?1", [archive]).unwrap();
    let mut ins = Inserter::new(Source::Imap, None);
    s.insert_arrivals(&mut ins, acc, archive, &[arrival(1, "a@x", 100, &[])], &mut BTreeMap::new(), &Reception::plain(false)).unwrap();

    let mut renamed = standard();
    renamed[1] = listed("Archives 2026", Some("archive"), 2);
    let (folders, change, _) = s.sync_folder_list(acc, &renamed).unwrap();
    assert_eq!(change.renamed, [("Archive".to_string(), "Archives 2026".to_string())]);
    assert_eq!(folder_id(&s, "Archives 2026"), archive);
    assert!(folders.iter().any(|f| f.id == archive && f.role == "archive"));
    assert_eq!(count(&s, "SELECT count(*) FROM message"), 1);
}

#[test]
fn a_role_folder_gone_is_kept_and_a_folder_without_role_is_dropped() {
    let (mut s, acc) = store();
    s.sync_folder_list(acc, &standard()).unwrap();
    // Sent and Clients disappear, nothing has their UIDVALIDITY.
    let fewer = vec![listed("INBOX", Some("inbox"), 1), listed("Archive", Some("archive"), 2)];
    let (folders, change, _) = s.sync_folder_list(acc, &fewer).unwrap();
    assert_eq!(change.missing, ["Sent"]);
    assert_eq!(folders.len(), 2, "Sent is not synchronized while it is missing");
    assert_eq!(count(&s, "SELECT count(*) FROM folder WHERE path = 'Sent'"), 1);
    assert_eq!(count(&s, "SELECT count(*) FROM folder WHERE path = 'Clients'"), 0);
}

#[test]
fn flags_and_keywords_are_read_without_case() {
    let f = ServerFlags::parse(&["\\Seen", "\\FLAGGED", "$Forwarded", "$forwarded", "\\Recent", "\\Something", "Projet"]);
    assert!(f.flags.seen && f.flags.flagged && !f.flags.answered);
    assert_eq!(f.keywords, ["$Forwarded", "Projet"]);
}

/// Inbox and Archive, synchronized once, with one message in the Inbox.
fn with_one_mail() -> (Store, i64, i64, i64, Inserter) {
    let (mut s, acc) = store();
    s.sync_folder_list(acc, &standard()).unwrap();
    let (inbox, archive) = (folder_id(&s, "INBOX"), folder_id(&s, "Archive"));
    let mut ins = Inserter::new(Source::Imap, None);
    let (got, _) = s.insert_arrivals(&mut ins, acc, inbox, &[arrival(7, "m1@x", 1000, &["$Projet"])], &mut BTreeMap::new(), &Reception::plain(false)).unwrap();
    assert_eq!(got.inserted, 1);
    (s, acc, inbox, archive, ins)
}

#[test]
fn a_move_made_elsewhere_keeps_the_message() {
    let (mut s, acc, inbox, archive, mut ins) = with_one_mail();
    let id: i64 = s.conn().query_row("SELECT id FROM message", [], |r| r.get(0)).unwrap();
    // The phone moved it: UID 7 vanished from the Inbox, UID 3 appeared in
    // Archive, in the same pass.
    let mut deletions = BTreeMap::from([(inbox, BTreeSet::from([7]))]);
    let (got, changes) = s.insert_arrivals(&mut ins, acc, archive, &[arrival(3, "m1@x", 1000, &["\\Seen"])], &mut deletions, &Reception::plain(true)).unwrap();
    assert_eq!((got.moved, got.inserted), (1, 0));
    assert!(deletions[&inbox].is_empty(), "no longer a deletion");
    assert!(changes.arrived.is_empty(), "a move is not new mail");
    let (fid, uid, seen): (i64, u32, bool) =
        s.conn().query_row("SELECT folder_id, uid, is_seen FROM message WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap();
    assert_eq!((fid, uid, seen), (archive, 3, true), "same id, new place and flags");
    assert_eq!(count(&s, "SELECT count(*) FROM message_keyword"), 0, "the keywords are the server's");
    // Changes seen on the server are not journaled (`tracabilite.md`).
    assert_eq!(count(&s, "SELECT count(*) FROM audit_log WHERE action = 'move'"), 0);
    assert_eq!(count(&s, "SELECT count(*) FROM message WHERE modified_by = 'imap'"), 1);
    // The end of the Inbox deletes nothing more.
    s.finish_folder(inbox, &[], &deletions[&inbox], FolderState { uidvalidity: 1, uidnext: Some(8), highestmodseq: None }, false).unwrap();
    assert_eq!(count(&s, "SELECT count(*) FROM message"), 1);
    assert_eq!(count(&s, "SELECT total_count FROM folder WHERE path = 'Archive'"), 1);
    assert_eq!(count(&s, "SELECT total_count FROM folder WHERE path = 'INBOX'"), 0);
}

#[test]
fn a_copy_or_an_uncertain_move_is_a_new_message() {
    // The original stayed (no deletion): a copy.
    let (mut s, acc, inbox, archive, mut ins) = with_one_mail();
    let (got, changes) = s.insert_arrivals(&mut ins, acc, archive, &[arrival(3, "m1@x", 1000, &[])], &mut BTreeMap::new(), &Reception::plain(true)).unwrap();
    assert_eq!((got.moved, got.inserted), (0, 1));
    assert_eq!(changes.arrived.len(), 1);
    let threads = count(&s, "SELECT count(DISTINCT thread_id) FROM message");
    assert_eq!(threads, 1, "two copies of a mail are one conversation");

    // Another size: not the same message, whatever its Message-ID says.
    let (mut s, acc, inbox2, archive, mut ins) = with_one_mail();
    let mut deletions = BTreeMap::from([(inbox2, BTreeSet::from([7]))]);
    let (got, _) = s.insert_arrivals(&mut ins, acc, archive, &[arrival(3, "m1@x", 999, &[])], &mut deletions, &Reception::plain(true)).unwrap();
    assert_eq!((got.moved, got.inserted), (0, 1));
    assert_eq!(deletions[&inbox2].len(), 1, "still to delete");
    let _ = inbox;
}

/// The mail of `with_one_mail` with its body: `raw`, whose size the row
/// then holds (the bytes stored), whatever RFC822.SIZE said.
fn give_body(s: &mut Store, ins: &mut Inserter, raw: &[u8]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let store = RawStore::open(dir.path()).unwrap();
    let mut w = store.writer(true).unwrap();
    w.write(raw).unwrap();
    let f = w.finish(None).unwrap();
    let parsed = parse(&f.plain.unwrap());
    let id: i64 = s.conn().query_row("SELECT id FROM message", [], |r| r.get(0)).unwrap();
    let mut changes = ChangeSet::default();
    let tx = s.transaction().unwrap();
    assert_eq!(ins.complete(&tx, id, Body { written: &f.written, parsed: &parsed }, &mut changes).unwrap(), Completed::Done);
    ins.commit(tx, &mut changes).unwrap();
    dir
}

/// Exchange Online announces an RFC822.SIZE other than the bytes it sends
/// (`docs/sync.md`, "Bodies"): once the body is stored, the size of the row
/// no longer matches what the server announces for the moved mail. The
/// Subject and the Date then decide (`docs/sync.md`, "Moves made
/// elsewhere").
#[test]
fn a_move_on_exchange_keeps_the_message_once_its_body_is_stored() {
    let (mut s, acc, inbox, archive, mut ins) = with_one_mail();
    let raw = b"Message-ID: <m1@x>\r\nFrom: alice@a.example\r\nSubject: Devis m1@x\r\n\r\nLe devis.\r\n";
    let _raw = give_body(&mut s, &mut ins, raw);
    let id: i64 = s.conn().query_row("SELECT id FROM message", [], |r| r.get(0)).unwrap();
    assert_eq!(count(&s, "SELECT size FROM message"), raw.len() as i64, "the bytes stored");

    // Moved by the phone: announced with the size Exchange gives, 1000.
    let mut deletions = BTreeMap::from([(inbox, BTreeSet::from([7]))]);
    let (got, _) = s.insert_arrivals(&mut ins, acc, archive, &[arrival(3, "m1@x", 1000, &[])], &mut deletions, &Reception::plain(true)).unwrap();
    assert_eq!((got.moved, got.inserted), (1, 0));
    assert!(deletions[&inbox].is_empty());
    assert_eq!(count(&s, "SELECT count(*) FROM message"), 1);
    let (fid, state): (i64, i64) = s.conn().query_row("SELECT folder_id, body_state FROM message WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    assert_eq!((fid, state), (archive, 1), "same id, its body kept");
}

/// The guard the size gave stays, with the headers: a different mail with
/// the same Message-ID (a list's copy, its subject prefixed) is a new row,
/// and so is one whose Date differs.
#[test]
fn another_subject_or_date_with_another_size_is_a_new_message() {
    for header in [
        "Message-ID: <m1@x>\r\nFrom: alice@a.example\r\nSubject: [liste] Devis m1@x\r\n\r\n",
        "Message-ID: <m1@x>\r\nFrom: alice@a.example\r\nSubject: Devis m1@x\r\nDate: Thu, 05 Nov 2026 10:00:00 +0000\r\n\r\n",
    ] {
        let (mut s, acc, inbox, archive, mut ins) = with_one_mail();
        let _raw = give_body(&mut s, &mut ins, b"Message-ID: <m1@x>\r\nFrom: alice@a.example\r\nSubject: Devis m1@x\r\n\r\nLe devis.\r\n");
        let mut a = arrival(3, "m1@x", 1000, &[]);
        a.headers = parse_headers(header.as_bytes());
        let mut deletions = BTreeMap::from([(inbox, BTreeSet::from([7]))]);
        let (got, _) = s.insert_arrivals(&mut ins, acc, archive, &[a], &mut deletions, &Reception::plain(true)).unwrap();
        assert_eq!((got.moved, got.inserted), (0, 1), "{header}");
        assert_eq!(deletions[&inbox].len(), 1, "still to delete");
    }
}

#[test]
fn flags_deletions_and_state_in_one_transaction() {
    let (mut s, acc, inbox, _, mut ins) = with_one_mail();
    s.insert_arrivals(&mut ins, acc, inbox, &[arrival(8, "m2@x", 10, &[])], &mut BTreeMap::new(), &Reception::plain(true)).unwrap();
    assert_eq!(count(&s, "SELECT unread_count FROM folder WHERE path = 'INBOX'"), 2);
    let flags = [FlagUpdate { uid: 8, flags: ServerFlags::parse(&["\\Seen", "\\Flagged", "Urgent"]), modseq: Some(40) }];
    let changes = s
        .finish_folder(inbox, &flags, &BTreeSet::from([7, 99]), FolderState { uidvalidity: 1, uidnext: Some(9), highestmodseq: Some(40) }, false)
        .unwrap();
    assert_eq!(changes.messages.len(), 2, "one changed, one deleted");
    assert_eq!(count(&s, "SELECT count(*) FROM message"), 1);
    assert_eq!(count(&s, "SELECT is_seen + is_flagged FROM message"), 2);
    assert_eq!(count(&s, "SELECT count(*) FROM message WHERE modified_by = 'imap' AND modseq = 40"), 1);
    assert_eq!(count(&s, "SELECT count(*) FROM message_keyword WHERE keyword = 'Urgent'"), 1);
    assert_eq!(count(&s, "SELECT unread_count FROM folder WHERE path = 'INBOX'"), 0);
    assert_eq!(count(&s, "SELECT highestmodseq FROM folder WHERE path = 'INBOX'"), 40);
    assert_eq!(count(&s, "SELECT uidnext FROM folder WHERE path = 'INBOX'"), 9);
    assert_eq!(count(&s, "SELECT count(*) FROM thread"), 1, "the thread of the deleted mail is gone");
    // Applied twice (a crash before the next pass): nothing more changes.
    let again = s
        .finish_folder(inbox, &flags, &BTreeSet::from([7]), FolderState { uidvalidity: 1, uidnext: Some(9), highestmodseq: Some(40) }, false)
        .unwrap();
    assert!(again.messages.is_empty());
}

#[test]
fn arrivals_advance_uidnext_and_announce_only_after_the_first_sync() {
    let (mut s, acc) = store();
    s.sync_folder_list(acc, &standard()).unwrap();
    let inbox = folder_id(&s, "INBOX");
    let mut ins = Inserter::new(Source::Imap, None);
    let (_, first) = s.insert_arrivals(&mut ins, acc, inbox, &[arrival(1, "a@x", 1, &[]), arrival(5, "b@x", 1, &[])], &mut BTreeMap::new(), &Reception::plain(false)).unwrap();
    assert!(first.arrived.is_empty());
    assert_eq!(count(&s, "SELECT uidnext FROM folder WHERE id = (SELECT id FROM folder WHERE path = 'INBOX')"), 6);
    let (_, later) = s.insert_arrivals(&mut ins, acc, inbox, &[arrival(6, "c@x", 1, &[])], &mut BTreeMap::new(), &Reception::plain(true)).unwrap();
    assert_eq!(later.arrived.len(), 1);
    // The same UID again (a pass after a crash, or a message the spool
    // moved here with its UID): nothing new, never two rows.
    let (again, changes) = s.insert_arrivals(&mut ins, acc, inbox, &[arrival(6, "c@x", 1, &[])], &mut BTreeMap::new(), &Reception::plain(true)).unwrap();
    assert_eq!(again.inserted, 0);
    assert!(changes.arrived.is_empty());
    assert_eq!(count(&s, "SELECT count(*) FROM message"), 3);
    let known = s.known_messages(inbox).unwrap();
    assert_eq!(known.iter().map(|k| k.uid).collect::<Vec<_>>(), [1, 5, 6]);
}

/// `list_folders` says which folders of an IMAP account wait for their
/// first complete synchronization, so that the app says so rather than
/// "No mail": every role folder of a new account, until its first pass
/// ends; again after its `UIDVALIDITY` changed. Never a folder without
/// role (never synchronized), nor an archive account's (no server).
#[test]
fn list_folders_says_which_folders_wait_for_their_first_synchronization() {
    let (mut s, acc) = store();
    s.sync_folder_list(acc, &standard()).unwrap();
    let pending = |s: &Store| -> Vec<(String, bool)> {
        let mut v: Vec<(String, bool)> = s
            .list_folders()
            .unwrap()
            .into_iter()
            .filter(|f| f.account_id == acc)
            .map(|f| (f.name, f.first_sync_pending))
            .collect();
        v.sort();
        v
    };
    let before = pending(&s);
    assert!(before.iter().filter(|(n, _)| n != "Clients").all(|(_, p)| *p), "{before:?}");
    assert!(before.iter().any(|(n, p)| n == "Clients" && !p), "no role, never synchronized: {before:?}");

    let inbox = folder_id(&s, "INBOX");
    let state = FolderState { uidvalidity: 1, uidnext: Some(1), highestmodseq: None };
    s.finish_folder(inbox, &[], &BTreeSet::new(), state, false).unwrap();
    let inbox_name = s.list_folders().unwrap().into_iter().find(|f| f.id == inbox).unwrap().name;
    assert!(pending(&s).iter().any(|(n, p)| *n == inbox_name && !p), "the Inbox synchronized");
    assert!(pending(&s).iter().filter(|(n, _)| *n != inbox_name && n != "Clients").all(|(_, p)| *p));

    // Its UIDVALIDITY changed: fetched again from the start.
    s.purge_folder(inbox, 7).unwrap();
    assert!(pending(&s).iter().any(|(n, p)| *n == inbox_name && *p));

    // An archive account is never synchronized.
    s.conn()
        .execute("INSERT INTO account (config_key, kind, created_by, modified_by) VALUES ('old', 'archive', 'core', 'core')", [])
        .unwrap();
    let old = s.conn().last_insert_rowid();
    s.conn()
        .execute("INSERT INTO folder (account_id, path, role, created_by, modified_by) VALUES (?1, 'Inbox', 'inbox', 'core', 'core')", [old])
        .unwrap();
    let archive = s.list_folders().unwrap().into_iter().filter(|f| f.account_id == old).collect::<Vec<_>>();
    assert_eq!(archive.len(), 1);
    assert!(!archive[0].first_sync_pending);
}

#[test]
fn a_new_uidvalidity_purges_the_folder() {
    let (mut s, _, inbox, _, _) = with_one_mail();
    // A screening boundary set (account created): a new UIDVALIDITY during
    // the import makes everything there count as imported, the pass sets
    // the boundary again to the new UIDNEXT (`import-initial.md`, section 5).
    s.set_screening_start(inbox, 5).unwrap();
    let (n, changes) = s.purge_folder(inbox, 77).unwrap();
    assert_eq!(count(&s, "SELECT uid_screening_start IS NULL FROM folder WHERE path = 'INBOX'"), 1);
    assert_eq!(n, 1);
    assert!(changes.folders.contains(&inbox));
    assert_eq!(count(&s, "SELECT count(*) FROM message") + count(&s, "SELECT count(*) FROM thread"), 0);
    assert_eq!(count(&s, "SELECT uidvalidity FROM folder WHERE path = 'INBOX'"), 77);
    assert_eq!(count(&s, "SELECT uidnext IS NULL FROM folder WHERE path = 'INBOX'"), 1);
    assert_eq!(count(&s, "SELECT count(*) FROM audit_log WHERE created_by = 'imap' AND action <> 'role'"), 0, "not journaled");
}

#[test]
fn bodies_are_fetched_inbox_first_then_newest_first() {
    let (mut s, acc, inbox, archive, mut ins) = with_one_mail();
    s.insert_arrivals(&mut ins, acc, archive, &[arrival(1, "old@x", 1, &[]), arrival(2, "new@x", 1, &[])], &mut BTreeMap::new(), &Reception::plain(false))
        .unwrap();
    let order: Vec<(i64, u32)> = s.bodies_missing(acc).unwrap().iter().map(|b| (b.folder_id, b.uid)).collect();
    assert_eq!(order, [(inbox, 7), (archive, 2), (archive, 1)]);
}


#[test]
fn the_pace_learnt_from_a_server_is_kept_and_can_be_forgotten() {
    // `docs/sync.md`, "Pace of the connections": nothing known at first.
    let (mut s, account) = store();
    assert_eq!(s.account_login_pace(account).unwrap(), nm_store::sync::LoginPaceRow::default());
    s.set_account_login_ok(account, Some(1_000)).unwrap();
    s.set_account_login_block(account, Some(3), Some(2_000), Some(2_900)).unwrap();
    let row = s.account_login_pace(account).unwrap();
    assert_eq!((row.limit, row.blocked_at, row.pause_until, row.ok_at), (Some(3), Some(2_000), Some(2_900), Some(1_000)));
    // A new password: not known to work, no pause; the limit stays.
    s.login_password_changed(account).unwrap();
    let row = s.account_login_pace(account).unwrap();
    assert_eq!((row.limit, row.blocked_at, row.pause_until, row.ok_at), (Some(3), Some(2_000), None, None));
    // Forgotten (30 days without a block), and the password changed.
    s.set_account_login_block(account, None, None, None).unwrap();
    s.set_account_login_ok(account, None).unwrap();
    assert_eq!(s.account_login_pace(account).unwrap(), nm_store::sync::LoginPaceRow::default());
    // An unknown account: nothing, not an error.
    assert_eq!(s.account_login_pace(9_999).unwrap(), nm_store::sync::LoginPaceRow::default());
}

#[test]
fn account_disk_usage_sums_stored_size_per_folder_and_deduplicates_shared_blobs() {
    let (mut s, acc, inbox, archive, mut ins) = with_one_mail();
    // Insert two messages in Archive; one shares the same raw_blob hash as Inbox's message.
    s.insert_arrivals(&mut ins, acc, archive, &[arrival(1, "a@x", 1, &[]), arrival(2, "b@x", 1, &[])], &mut BTreeMap::new(), &Reception::plain(false))
        .unwrap();
    // Before any raw_blob is linked, disk usage is 0.
    let (total, by_folder) = s.account_disk_usage(acc).unwrap();
    assert_eq!(total, 0);
    assert!(by_folder.is_empty());

    // Link two raw blobs: shared_hash (1000 bytes stored) in both Inbox (uid 7) and Archive (uid 1),
    // and unique_hash (2500 bytes stored) in Archive (uid 2).
    let shared_hash = vec![1u8; 32];
    let unique_hash = vec![2u8; 32];
    s.conn()
        .execute("INSERT INTO raw_blob (hash, size, stored_size) VALUES (?1, 2000, 1000), (?2, 4000, 2500)", rusqlite::params![shared_hash, unique_hash])
        .unwrap();
    s.conn()
        .execute("UPDATE message SET raw_hash = ?1, body_state = 1 WHERE folder_id = ?2 AND uid = 7", rusqlite::params![shared_hash, inbox])
        .unwrap();
    s.conn()
        .execute("UPDATE message SET raw_hash = ?1, body_state = 1 WHERE folder_id = ?2 AND uid = 1", rusqlite::params![shared_hash, archive])
        .unwrap();
    s.conn()
        .execute("UPDATE message SET raw_hash = ?1, body_state = 1 WHERE folder_id = ?2 AND uid = 2", rusqlite::params![unique_hash, archive])
        .unwrap();

    let (total, by_folder) = s.account_disk_usage(acc).unwrap();
    assert_eq!(by_folder.get(&inbox).copied(), Some(1000));
    assert_eq!(by_folder.get(&archive).copied(), Some(3500));
    // Account total deduplicates `shared_hash` across Inbox and Archive: 1000 + 2500 = 3500.
    assert_eq!(total, 3500);
}
