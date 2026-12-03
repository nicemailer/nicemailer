//! Integration tests of the Files screen's list (`specifications/fichiers.md`):
//! `Store::list_attachments` (`attachment_list.rs`) — the perimeter of the
//! mail list, the criteria applied to the message itself, the exclusions
//! (images shown in the HTML, duplicates, small images), the `name` / `kinds`
//! filters, every sort in both directions, the cursor, and the performance
//! objective on a generated base (section 9).

use std::sync::Mutex;

use nm_api::{AttachmentKind, AttachmentSort, ThreadFilter};
use nm_core::Source;
use nm_store::attachment_list::AttachmentScope;
use nm_store::import::{ImportOptions, import_mbox};
use nm_store::raw::RawStore;
use nm_store::{Store, seed::{SeedOptions, seed}};

/// A mailbox shaped for the Files screen:
/// - a thread of Alice then Bob ("Fil"): Alice attaches `devis.pdf` (9 octets)
///   and a small `icon.png` (8 octets); Bob's reply attaches `devis.pdf` again
///   (same name, type and size: a duplicate) and `notes.txt`;
/// - a newsletter whose HTML shows its logo (`cid:`): the logo is part of the
///   body, not a file;
/// - Bob's "Photo" with a large JPEG (its size is set after the import);
/// - Carol's "Rapport" with `Dévis final.pdf` (accents, for the `/` filter).
const MBOX: &str = "From x Mon Nov  2 10:00:00 2026
From: Alice <alice@x.org>
To: me@x.org
Subject: Fil
Message-ID: <f1@x>
MIME-Version: 1.0
Content-Type: multipart/mixed; boundary=\"A\"

--A
Content-Type: text/plain

Le devis et l'icône.
--A
Content-Type: application/pdf; name=\"devis.pdf\"
Content-Disposition: attachment; filename=\"devis.pdf\"
Content-Transfer-Encoding: base64

JVBERi0xLjQK
--A
Content-Type: image/png; name=\"icon.png\"
Content-Disposition: attachment; filename=\"icon.png\"
Content-Transfer-Encoding: base64

iVBORw0KGgo=
--A--

From x Mon Nov  2 11:00:00 2026
From: Bob <bob@x.org>
To: me@x.org
Subject: Re: Fil
Message-ID: <f2@x>
In-Reply-To: <f1@x>
References: <f1@x>
MIME-Version: 1.0
Content-Type: multipart/mixed; boundary=\"B\"

--B
Content-Type: text/plain

Merci, voici mes notes.
--B
Content-Type: application/pdf; name=\"devis.pdf\"
Content-Disposition: attachment; filename=\"devis.pdf\"
Content-Transfer-Encoding: base64

JVBERi0xLjQK
--B
Content-Type: text/plain; name=\"notes.txt\"
Content-Disposition: attachment; filename=\"notes.txt\"
Content-Transfer-Encoding: base64

bm90ZXM=
--B--

From x Mon Nov  2 12:00:00 2026
From: Lettre <news@x.org>
To: me@x.org
Subject: Lettre
Message-ID: <l@x>
MIME-Version: 1.0
Content-Type: multipart/related; boundary=\"C\"

--C
Content-Type: text/html

<p>Bonjour <img src=\"cid:logo@x\"></p>
--C
Content-Type: image/png; name=\"logo.png\"
Content-Disposition: inline; filename=\"logo.png\"
Content-ID: <logo@x>
Content-Transfer-Encoding: base64

iVBORw0KGgo=
--C--

From x Mon Nov  2 13:00:00 2026
From: Bob <bob@x.org>
To: me@x.org
Subject: Photo
Message-ID: <p@x>
MIME-Version: 1.0
Content-Type: multipart/mixed; boundary=\"D\"

--D
Content-Type: text/plain

Regarde.
--D
Content-Type: image/jpeg; name=\"photo.jpg\"
Content-Disposition: attachment; filename=\"photo.jpg\"
Content-Transfer-Encoding: base64

/9j/4AAQ
--D--

From x Mon Nov  2 14:00:00 2026
From: Carol <carol@x.org>
To: me@x.org
Subject: Rapport
Message-ID: <r@x>
MIME-Version: 1.0
Content-Type: multipart/mixed; boundary=\"E\"

--E
Content-Type: text/plain

Le rapport.
--E
Content-Type: application/pdf; name=\"Dévis final.pdf\"
Content-Disposition: attachment; filename=\"Dévis final.pdf\"
Content-Transfer-Encoding: base64

JVBERi0xLjQK
--E--
";

fn imported(account: &str) -> (tempfile::TempDir, Store) {
    imported_from(MBOX, account)
}

/// `MBOX` with its mails in the reverse order: the newest is ingested first,
/// as the synchronization downloads the bodies (`bodies_missing`: the most
/// recent first).
fn reversed_mbox() -> String {
    let mut mails: Vec<String> = MBOX.split("\nFrom x ").map(str::to_string).collect();
    for m in mails.iter_mut().skip(1) {
        *m = format!("From x {m}");
    }
    mails.reverse();
    mails.join("\n")
}

fn imported_from(mbox: &str, account: &str) -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().unwrap();
    let raw = RawStore::open(dir.path()).unwrap();
    let path = dir.path().join("a.mbox");
    std::fs::write(&path, mbox).unwrap();
    let store = Mutex::new(Store::open_in_memory().unwrap());
    let opts = ImportOptions {
        path,
        account: account.into(),
        address: "me@x.org".into(),
        mark_correspondents: false,
        source: Source::Cli,
        batch_size: 10,
        lock_budget: nm_store::import::LOCK_BUDGET,
    };
    import_mbox(&store, &raw, &opts, &mut |_, _, _| {}).unwrap();
    (dir, store.into_inner().unwrap())
}

/// The fixture: one imported account, with the photo made large (30 Ko, so
/// it is not a "small image").
fn fixture() -> (tempfile::TempDir, Store) {
    let (dir, store) = imported("t");
    store
        .conn()
        .execute("UPDATE attachment SET size = 30000 WHERE filename = 'photo.jpg'", [])
        .unwrap();
    (dir, store)
}

fn folder_id(store: &Store, role: &str) -> i64 {
    store
        .conn()
        .query_row("SELECT id FROM folder WHERE role = ?1", [role], |r| r.get(0))
        .unwrap()
}

#[allow(clippy::too_many_arguments)]
fn list(
    store: &Store,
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
) -> (Vec<nm_api::AttachmentRow>, Option<String>, Option<u32>) {
    store
        .list_attachments(scope, filter, name, kinds, not_kinds, small_images, None, sort, ascending, cursor, limit, &[])
        .unwrap()
}

/// Every row of one direction (Received / Sent), in pages of `limit`, by
/// date or another sort.
fn direction_pages(
    store: &Store,
    scope: &AttachmentScope,
    filter: &ThreadFilter,
    direction: Option<nm_api::AttachmentDirection>,
    sort: AttachmentSort,
    limit: u32,
) -> Vec<nm_api::AttachmentRow> {
    let mut out = Vec::new();
    let mut cursor: Option<String> = None;
    loop {
        let (items, next, _) = store
            .list_attachments(scope, filter, None, &[], &[], false, direction, sort, true, cursor.as_deref(), limit, &[])
            .unwrap();
        out.extend(items);
        match next {
            Some(c) => cursor = Some(c),
            None => return out,
        }
    }
}

fn names(rows: &[nm_api::AttachmentRow]) -> Vec<String> {
    rows.iter().map(|r| r.filename.clone().unwrap_or_default()).collect()
}

/// Every page of a list, read `limit` rows at a time.
#[allow(clippy::too_many_arguments)]
fn all_pages(
    store: &Store,
    scope: &AttachmentScope,
    filter: &ThreadFilter,
    name: Option<&str>,
    kinds: &[AttachmentKind],
    not_kinds: &[AttachmentKind],
    small_images: bool,
    sort: AttachmentSort,
    ascending: bool,
    limit: u32,
) -> Vec<nm_api::AttachmentRow> {
    let mut out = Vec::new();
    let mut cursor: Option<String> = None;
    loop {
        let (items, next, _) =
            list(store, scope, filter, name, kinds, not_kinds, small_images, sort, ascending, cursor.as_deref(), limit);
        let more = next.is_some();
        out.extend(items);
        match next {
            Some(c) if more => cursor = Some(c),
            _ => return out,
        }
    }
}

#[test]
fn the_perimeter_is_that_of_the_mail_list() {
    let (_dir, mut store) = fixture();
    // An mbox import files its mails in the Archive folder.
    let archive = folder_id(&store, "archive");
    let default_filter = ThreadFilter::default();
    let everything = AttachmentScope::Everything(None);
    // The mailbox has only the Inbox: the virtual folders list the same files.
    let base = names(&all_pages(&store, &everything, &default_filter, None, &[], &[], false, AttachmentSort::Date, false, 50));
    assert_eq!(base, ["Dévis final.pdf", "photo.jpg", "notes.txt", "devis.pdf"]);
    let account: i64 = store.conn().query_row("SELECT id FROM account WHERE config_key = 't'", [], |r| r.get(0)).unwrap();
    for scope in [
        AttachmentScope::Folders(vec![archive]),
        AttachmentScope::AllMail(None),
        AttachmentScope::AllMail(Some(account)),
        AttachmentScope::Everything(Some(account)),
    ] {
        let got = names(&all_pages(&store, &scope, &default_filter, None, &[], &[], false, AttachmentSort::Date, false, 50));
        assert_eq!(got, base, "scope {scope:?}");
    }
    // Work holds Inbox, Todo and Waiting: the import filed everything in
    // Archive, so the Work list is empty.
    let (rows, cursor, _) =
        list(&store, &AttachmentScope::Work(None), &default_filter, None, &[], &[], false, AttachmentSort::Date, false, None, 200);
    assert!(rows.is_empty() && cursor.is_none());
    // Mails moved to Waiting and to Deleted. A regression: the scope looked
    // for the one-letter codes of `thread.folder` ('w') in `folder.role`,
    // which holds the names ('waiting'): Work listed nothing, All Mail
    // listed the Deleted folder too.
    let folder = |role: &str| -> i64 {
        store
            .conn()
            .execute(
                "INSERT INTO folder (account_id, path, role, created_by, modified_by) VALUES (?1, ?2, ?2, 'cli', 'cli')",
                rusqlite::params![account, role],
            )
            .unwrap();
        store.conn().last_insert_rowid()
    };
    let waiting = folder("waiting");
    let deleted = folder("deleted");
    let move_to = |subject: &str, to: i64| {
        store.conn().execute("UPDATE message SET folder_id = ?1 WHERE subject = ?2", rusqlite::params![to, subject]).unwrap();
    };
    move_to("Rapport", waiting);
    move_to("Photo", deleted);
    for scope in [AttachmentScope::Work(None), AttachmentScope::Work(Some(account))] {
        let got = names(&all_pages(&store, &scope, &default_filter, None, &[], &[], false, AttachmentSort::Date, false, 50));
        assert_eq!(got, ["Dévis final.pdf"], "scope {scope:?}: the file of Waiting");
    }
    let got = names(&all_pages(&store, &AttachmentScope::AllMail(None), &default_filter, None, &[], &[], false, AttachmentSort::Date, false, 50));
    assert!(!got.contains(&"photo.jpg".to_string()), "All Mail leaves Deleted out: {got:?}");
    assert_eq!(names(&all_pages(&store, &everything, &default_filter, None, &[], &[], false, AttachmentSort::Date, false, 50)), base, "Everything keeps it");
    move_to("Rapport", archive);
    move_to("Photo", archive);
    // An unknown account: nothing.
    let (rows, cursor, _) = list(&store, &AttachmentScope::Everything(Some(999)), &default_filter, None, &[], &[], false, AttachmentSort::Date, false, None, 200);
    assert!(rows.is_empty() && cursor.is_none());
    // A tag list, a group list and a contact list narrow the perimeter.
    let thread: i64 = store.conn().query_row("SELECT thread_id FROM message WHERE subject = 'Fil'", [], |r| r.get(0)).unwrap();
    store.tag_thread(thread, "Clients", false, Source::App).unwrap();
    let alice: i64 = store.conn().query_row("SELECT id FROM address WHERE addr = 'alice@x.org'", [], |r| r.get(0)).unwrap();
    store.set_group_member("Équipe", Some("alice@x.org"), None, false, &[], Source::App).unwrap();
    let tagged = ThreadFilter { tag: Some("clients".into()), ..Default::default() };
    let got = names(&all_pages(&store, &everything, &tagged, None, &[], &[], true, AttachmentSort::Date, false, 50));
    assert_eq!(got, ["notes.txt", "icon.png", "devis.pdf"], "the tag's list, small images shown");
    let group = ThreadFilter { group_id: Some(1), ..Default::default() };
    let got = names(&all_pages(&store, &everything, &group, None, &[], &[], true, AttachmentSort::Date, false, 50));
    assert_eq!(got, ["icon.png", "devis.pdf"], "the group's list: only Alice's mail is in it");
    let contact = ThreadFilter { address_id: Some(alice), ..Default::default() };
    let got = names(&all_pages(&store, &everything, &contact, None, &[], &[], true, AttachmentSort::Date, false, 50));
    assert_eq!(got, ["icon.png", "devis.pdf"], "the contact's list");
}

#[test]
fn a_criterion_on_the_message_applies_to_the_message() {
    let (_dir, store) = fixture();
    let everything = AttachmentScope::Everything(None);
    // In the thread of Alice then Bob, « De : alice » gives only Alice's
    // files: not Bob's notes.txt, nor his copy of devis.pdf.
    let from_alice = ThreadFilter { from: vec!["alice".into()], ..Default::default() };
    let got = names(&all_pages(&store, &everything, &from_alice, None, &[], &[], true, AttachmentSort::Date, false, 50));
    // Same date for both files of the mail: the higher attachment id first.
    assert_eq!(got, ["icon.png", "devis.pdf"]);
    // « De : bob » gives Bob's two mails' files, his copy of devis.pdf
    // included: Alice's older occurrence is not listed, so it does not hide
    // his (`fichiers.md`, section 3, the duplicates are relative to the
    // list).
    let from_bob = ThreadFilter { from: vec!["bob".into()], ..Default::default() };
    let got = names(&all_pages(&store, &everything, &from_bob, None, &[], &[], true, AttachmentSort::Date, false, 50));
    assert_eq!(got, ["photo.jpg", "notes.txt", "devis.pdf"]);
    // A thread-level criterion (conversation) lets every message of the
    // retained conversation qualify: « conversation » gives the two messages
    // of "Fil" (Alice's and Bob's files), not only the latest.
    let conversation = ThreadFilter { conversation: Some(true), ..Default::default() };
    let got = names(&all_pages(&store, &everything, &conversation, None, &[], &[], true, AttachmentSort::Date, false, 50));
    assert_eq!(got, ["notes.txt", "icon.png", "devis.pdf"], "conversation: every message of the thread");
    let single = ThreadFilter { conversation: Some(false), ..Default::default() };
    let got = names(&all_pages(&store, &everything, &single, None, &[], &[], true, AttachmentSort::Date, false, 50));
    assert_eq!(got, ["Dévis final.pdf", "photo.jpg"], "single mails only");
    // The conversation date criterion is a thread-level one too.
    let after = ThreadFilter { after: Some(1_800_000_000), ..Default::default() };
    let (rows, _, _) = list(&store, &everything, &after, None, &[], &[], false, AttachmentSort::Date, false, None, 200);
    assert!(rows.is_empty(), "no mail that recent");
}

#[test]
fn the_exclusions_are_the_images_of_the_html_the_duplicates_and_the_small_images() {
    let (_dir, store) = fixture();
    let everything = AttachmentScope::Everything(None);
    let f = ThreadFilter::default();
    // Default: no small image, no image shown in the HTML, no duplicate.
    let (rows, _, hidden) = list(&store, &everything, &f, None, &[], &[], false, AttachmentSort::Date, false, None, 200);
    assert_eq!(names(&rows), ["Dévis final.pdf", "photo.jpg", "notes.txt", "devis.pdf"]);
    // icon.png only: logo.png is excluded as an image of the HTML body, not
    // hidden as a small image.
    assert_eq!(hidden, Some(1), "icon.png is the small image hidden");
    // With small_images: the small icon and the logo come back… the logo is
    // excluded anyway (shown in the HTML body), the icon is not.
    let (rows, _, hidden) = list(&store, &everything, &f, None, &[], &[], true, AttachmentSort::Date, false, None, 200);
    assert_eq!(names(&rows), ["Dévis final.pdf", "photo.jpg", "notes.txt", "icon.png", "devis.pdf"]);
    assert_eq!(hidden, Some(1), "the count is of the scope, shown or not");
    // The next pages do not count again: same scope and filters, same count.
    let (_, next, first) = list(&store, &everything, &f, None, &[], &[], true, AttachmentSort::Date, false, None, 2);
    let (_, _, later) = list(&store, &everything, &f, None, &[], &[], true, AttachmentSort::Date, false, next.as_deref(), 2);
    assert_eq!((first, later), (Some(1), None));
    // The duplicate: Bob's reply attached devis.pdf again (same conversation,
    // name, type and size): one row, on the oldest occurrence (Alice's mail).
    let devis: Vec<_> = rows.iter().filter(|r| r.filename.as_deref() == Some("devis.pdf")).collect();
    assert_eq!(devis.len(), 1);
    let alice_mail: i64 =
        store.conn().query_row("SELECT id FROM message WHERE subject = 'Fil'", [], |r| r.get(0)).unwrap();
    assert_eq!(devis[0].message_id, alice_mail, "the kept row is the oldest occurrence");
    // The image shown in the HTML (cid:) is excluded even when shown as a
    // small image: it belongs to the body.
    assert!(!rows.iter().any(|r| r.filename.as_deref() == Some("logo.png")));
    // An inline image no HTML shows stays listed: covered by the seed-based
    // test below (Apple Mail marks photos inline in plain text mails).
}

#[test]
fn the_same_message_in_two_accounts_gives_one_row() {
    // The same mbox imported into two accounts: every message exists twice,
    // with the same link_key (the rule of `s a` for a message present in
    // several folders). Each file is listed once, on the oldest occurrence
    // (the first import: equal dates, lower message id).
    let dir = tempfile::tempdir().unwrap();
    let raw = RawStore::open(dir.path()).unwrap();
    let path = dir.path().join("a.mbox");
    std::fs::write(&path, MBOX).unwrap();
    let store = Mutex::new(Store::open_in_memory().unwrap());
    for account in ["t1", "t2"] {
        let opts = ImportOptions {
            path: path.clone(),
            account: account.into(),
            address: "me@x.org".into(),
            mark_correspondents: false,
            source: Source::Cli,
            batch_size: 10,
            lock_budget: nm_store::import::LOCK_BUDGET,
        };
        import_mbox(&store, &raw, &opts, &mut |_, _, _| {}).unwrap();
    }
    let store = store.into_inner().unwrap();
    store.conn().execute("UPDATE attachment SET size = 30000 WHERE filename = 'photo.jpg'", []).unwrap();
    let everything = AttachmentScope::Everything(None);
    let f = ThreadFilter::default();
    let rows = all_pages(&store, &everything, &f, None, &[], &[], false, AttachmentSort::Date, false, 50);
    // Every file once, on the first account's messages (lower ids).
    assert_eq!(names(&rows), ["Dévis final.pdf", "photo.jpg", "notes.txt", "devis.pdf"]);
    let account1: i64 = store.conn().query_row("SELECT min(id) FROM account", [], |r| r.get(0)).unwrap();
    assert!(rows.iter().all(|r| r.account_id == account1));
    // The view of the second account alone lists its own copies: the older
    // occurrences of the first account are outside the perimeter, so they
    // hide nothing (a regression: they hid every file).
    let account2: i64 = store.conn().query_row("SELECT max(id) FROM account", [], |r| r.get(0)).unwrap();
    let rows = all_pages(&store, &AttachmentScope::Everything(Some(account2)), &f, None, &[], &[], false, AttachmentSort::Date, false, 50);
    assert_eq!(names(&rows), ["Dévis final.pdf", "photo.jpg", "notes.txt", "devis.pdf"]);
    assert!(rows.iter().all(|r| r.account_id == account2));
}

/// The message id of the mail of `subject`.
fn message(store: &Store, subject: &str) -> i64 {
    store.conn().query_row("SELECT id FROM message WHERE subject = ?1", [subject], |r| r.get(0)).unwrap()
}

/// The rows of devis.pdf in `rows`: their message ids.
fn devis(rows: &[nm_api::AttachmentRow]) -> Vec<i64> {
    rows.iter().filter(|r| r.filename.as_deref() == Some("devis.pdf")).map(|r| r.message_id).collect()
}

#[test]
fn a_duplicate_is_found_whatever_the_order_the_bodies_arrived_in() {
    // A regression: the duplicate was flagged when its body arrived, against
    // the older bodies already there. The synchronization downloads the
    // newest first, so Bob's reply came before Alice's mail, was not flagged,
    // and devis.pdf was listed twice.
    let (_dir, store) = imported_from(&reversed_mbox(), "t");
    store.conn().execute("UPDATE attachment SET size = 30000 WHERE filename = 'photo.jpg'", []).unwrap();
    let f = ThreadFilter::default();
    let rows = all_pages(&store, &AttachmentScope::Everything(None), &f, None, &[], &[], false, AttachmentSort::Date, false, 50);
    assert_eq!(names(&rows), ["Dévis final.pdf", "photo.jpg", "notes.txt", "devis.pdf"]);
    // Kept on the oldest occurrence: Alice's mail, which brought the file.
    assert_eq!(devis(&rows), [message(&store, "Fil")]);
}

#[test]
fn a_duplicate_whose_older_occurrence_is_not_listed_is_listed() {
    // A regression: the oldest occurrence was chosen in the whole base, so a
    // file whose oldest occurrence was outside the list did not appear at
    // all (a file sent by the user then attached again to the answer, in
    // the Inbox; a message in two folders).
    let (_dir, store) = fixture();
    let f = ThreadFilter::default();
    let archive = folder_id(&store, "archive");
    let (alice, bob) = (message(&store, "Fil"), message(&store, "Re: Fil"));
    // Alice's mail goes to another folder: the Archive lists Bob's copy.
    let other: i64 = store.conn().query_row("SELECT id FROM folder WHERE id <> ?1 LIMIT 1", [archive], |r| r.get(0)).unwrap();
    store.conn().execute("UPDATE message SET folder_id = ?2 WHERE id = ?1", [alice, other]).unwrap();
    let rows = all_pages(&store, &AttachmentScope::Folders(vec![archive]), &f, None, &[], &[], false, AttachmentSort::Date, false, 50);
    assert_eq!(devis(&rows), [bob], "the Archive alone: Bob's occurrence");
    // Both folders: one row, on Alice's.
    let rows = all_pages(&store, &AttachmentScope::Folders(vec![archive, other]), &f, None, &[], &[], false, AttachmentSort::Date, false, 50);
    assert_eq!(devis(&rows), [alice], "both folders: the oldest occurrence");
    // The small images follow the same rule in the count of the hidden ones:
    // icon.png is only on Alice's mail, out of the Archive now.
    let (_, _, hidden) = list(&store, &AttachmentScope::Folders(vec![archive]), &f, None, &[], &[], false, AttachmentSort::Date, false, None, 200);
    assert_eq!(hidden, Some(0));
}

#[test]
fn a_duplicate_comes_back_when_its_older_occurrence_is_deleted() {
    // A regression: a stored flag stayed on the newer occurrence after the
    // older one was deleted (expunged on the server), and the file vanished.
    let (_dir, store) = fixture();
    let f = ThreadFilter::default();
    store.conn().execute("DELETE FROM message WHERE id = ?1", [message(&store, "Fil")]).unwrap();
    let rows = all_pages(&store, &AttachmentScope::Everything(None), &f, None, &[], &[], false, AttachmentSort::Date, false, 50);
    assert_eq!(devis(&rows), [message(&store, "Re: Fil")]);
}

#[test]
fn the_duplicates_follow_the_conversations() {
    // Two conversations merged later (a missing parent arrives, `insert.rs`)
    // have their duplicates merged; apart, each keeps its file. Nothing is
    // stored, so nothing has to be recomputed.
    let (_dir, store) = fixture();
    let f = ThreadFilter::default();
    let (alice, bob) = (message(&store, "Fil"), message(&store, "Re: Fil"));
    let thread: i64 = store.conn().query_row("SELECT thread_id FROM message WHERE id = ?1", [alice], |r| r.get(0)).unwrap();
    store.conn().execute("UPDATE message SET thread_id = NULL WHERE id = ?1", [bob]).unwrap();
    let rows = all_pages(&store, &AttachmentScope::Everything(None), &f, None, &[], &[], false, AttachmentSort::Date, false, 50);
    assert_eq!(devis(&rows), [bob, alice], "apart: one row each, newest first");
    store.conn().execute("UPDATE message SET thread_id = ?2 WHERE id = ?1", [bob, thread]).unwrap();
    let rows = all_pages(&store, &AttachmentScope::Everything(None), &f, None, &[], &[], false, AttachmentSort::Date, false, 50);
    assert_eq!(devis(&rows), [alice], "merged: one row, on the oldest occurrence");
}

#[test]
fn the_name_filter_ignores_case_and_accents() {
    let (_dir, store) = fixture();
    let everything = AttachmentScope::Everything(None);
    let f = ThreadFilter::default();
    let rows = all_pages(&store, &everything, &f, Some("DEVIS"), &[], &[], false, AttachmentSort::Date, false, 50);
    assert_eq!(names(&rows), ["Dévis final.pdf", "devis.pdf"], "case and accents folded");
    let rows = all_pages(&store, &everything, &f, Some("dévis f"), &[], &[], false, AttachmentSort::Date, false, 50);
    assert_eq!(names(&rows), ["Dévis final.pdf"]);
    let rows = all_pages(&store, &everything, &f, Some("photo"), &[], &[], false, AttachmentSort::Date, false, 50);
    assert_eq!(names(&rows), ["photo.jpg"]);
    let rows = all_pages(&store, &everything, &f, Some("zzz"), &[], &[], false, AttachmentSort::Date, false, 50);
    assert!(rows.is_empty());
}

#[test]
fn the_name_filter_finds_a_name_with_decomposed_accents() {
    // A file named on a Mac: its accents decomposed (NFD), `e` then the
    // combining acute U+0301, as the Finder writes them. A regression: the
    // folded name kept the combining accent, and neither "signe" nor
    // "signé" typed (precomposed) found "final signé.pdf".
    let nfd = "De\u{301}vis final sign\u{65}\u{301}.pdf";
    let (_dir, store) = imported_from(&MBOX.replace("Dévis final.pdf", nfd), "t");
    let everything = AttachmentScope::Everything(None);
    let f = ThreadFilter::default();
    for typed in ["signe", "signé", "SIGNÉ", "sign\u{65}\u{301}", "devis final", "dévis"] {
        let rows = all_pages(&store, &everything, &f, Some(typed), &[], &[], false, AttachmentSort::Date, false, 50);
        assert!(names(&rows).iter().any(|n| n == nfd), "{typed:?}: {:?}", names(&rows));
    }
    // Stored folded, without the combining accents: the name sort puts it
    // with the precomposed "devis".
    let norm: String = store
        .conn()
        .query_row("SELECT name_norm FROM attachment WHERE filename = ?1", [nfd], |r| r.get(0))
        .unwrap();
    assert_eq!(norm, "devis final signe.pdf");
}

#[test]
fn the_kind_filters_want_or_exclude_categories() {
    let (_dir, store) = fixture();
    let everything = AttachmentScope::Everything(None);
    let f = ThreadFilter::default();
    let pdf = all_pages(&store, &everything, &f, None, &[AttachmentKind::Pdf], &[], true, AttachmentSort::Date, false, 50);
    assert_eq!(names(&pdf), ["Dévis final.pdf", "devis.pdf"]);
    let images = all_pages(&store, &everything, &f, None, &[AttachmentKind::Image], &[], true, AttachmentSort::Date, false, 50);
    assert_eq!(names(&images), ["photo.jpg", "icon.png"], "logo.png is shown in the HTML: excluded");
    // Wanted OR-ed.
    let both = all_pages(
        &store, &everything, &f, None,
        &[AttachmentKind::Pdf, AttachmentKind::Image], &[], true, AttachmentSort::Date, false, 50,
    );
    assert_eq!(names(&both), ["Dévis final.pdf", "photo.jpg", "icon.png", "devis.pdf"]);
    // Excluded.
    let no_pdf = all_pages(&store, &everything, &f, None, &[], &[AttachmentKind::Pdf], true, AttachmentSort::Date, false, 50);
    assert_eq!(names(&no_pdf), ["photo.jpg", "notes.txt", "icon.png"]);
    let text = all_pages(&store, &everything, &f, None, &[AttachmentKind::Text], &[], true, AttachmentSort::Date, false, 50);
    assert_eq!(names(&text), ["notes.txt"]);
}

#[test]
fn every_sort_in_both_directions_and_the_cursor() {
    let (_dir, store) = fixture();
    let everything = AttachmentScope::Everything(None);
    let f = ThreadFilter::default();
    // Date, newest first by default: the four files by their message's date.
    let rows = all_pages(&store, &everything, &f, None, &[], &[], true, AttachmentSort::Date, false, 2);
    assert_eq!(names(&rows), ["Dévis final.pdf", "photo.jpg", "notes.txt", "icon.png", "devis.pdf"]);
    // Pages of 2: the order is stable across pages (date desc, then id desc).
    let paged: Vec<String> = {
        let mut out = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let (items, next, _) = list(&store, &everything, &f, None, &[], &[], true, AttachmentSort::Date, false, cursor.as_deref(), 2);
            out.extend(names(&items));
            match next {
                Some(c) => cursor = Some(c),
                None => break,
            }
        }
        out
    };
    assert_eq!(paged, names(&rows), "the cursor keeps the order stable between pages");
    // Ascending date.
    let rows = all_pages(&store, &everything, &f, None, &[], &[], true, AttachmentSort::Date, true, 50);
    assert_eq!(names(&rows), ["devis.pdf", "icon.png", "notes.txt", "photo.jpg", "Dévis final.pdf"]);
    // By name (folded: "dévis final.pdf" sorts as "devis final.pdf", before
    // "devis.pdf" — a space sorts before a dot), ascending then descending.
    let rows = all_pages(&store, &everything, &f, None, &[], &[], true, AttachmentSort::Name, true, 50);
    assert_eq!(names(&rows), ["Dévis final.pdf", "devis.pdf", "icon.png", "notes.txt", "photo.jpg"]);
    let rows = all_pages(&store, &everything, &f, None, &[], &[], true, AttachmentSort::Name, false, 50);
    assert_eq!(names(&rows), ["photo.jpg", "notes.txt", "icon.png", "devis.pdf", "Dévis final.pdf"]);
    // By size, ascending: icon.png (8), notes.txt (5)? — sizes: notes.txt is
    // 5 octets, icon.png 8, devis 9, photo 30000, Dévis final 9.
    let rows = all_pages(&store, &everything, &f, None, &[], &[], true, AttachmentSort::Size, true, 50);
    assert_eq!(names(&rows), ["notes.txt", "icon.png", "devis.pdf", "Dévis final.pdf", "photo.jpg"]);
    // By sender, ascending (alice < bob < carol < lettre).
    let rows = all_pages(&store, &everything, &f, None, &[], &[], true, AttachmentSort::Sender, true, 50);
    let senders: Vec<_> = rows.iter().map(|r| r.sender_name.clone().unwrap_or_default()).collect();
    assert_eq!(senders, ["Alice", "Alice", "Bob", "Bob", "Carol"]);
    // By kind, ascending: archive < audio < … < image < pdf < text (the kind
    // strings in ASCII order: image, pdf, text).
    let rows = all_pages(&store, &everything, &f, None, &[], &[], true, AttachmentSort::Kind, true, 50);
    let kinds: Vec<_> = rows.iter().map(|r| r.kind).collect();
    assert_eq!(kinds, [AttachmentKind::Image, AttachmentKind::Image, AttachmentKind::Pdf, AttachmentKind::Pdf, AttachmentKind::Text]);
    // A cursor of another sort is refused.
    let (items, next, _) = list(&store, &everything, &f, None, &[], &[], true, AttachmentSort::Date, false, None, 2);
    assert!(!items.is_empty());
    let cursor = next.unwrap();
    let refused = store.list_attachments(
        &everything, &f, None, &[], &[], true, None, AttachmentSort::Name, false, Some(&cursor), 200, &[],
    );
    assert!(refused.is_err(), "a cursor is only valid with its sort");
    // A malformed cursor is refused too.
    assert!(store
        .list_attachments(&everything, &f, None, &[], &[], true, None, AttachmentSort::Date, false, Some("nonsense"), 200, &[])
        .is_err());
    // A row's fields: the line is displayed and `o` opens its mail without
    // another request.
    let row = &rows[0];
    assert_eq!(row.kind, AttachmentKind::Image);
    assert_eq!(row.size, 8);
    assert_eq!(row.sender_address.as_deref(), Some("alice@x.org"));
    assert_eq!(row.subject, "Fil");
    assert!(row.thread_id.is_some() && row.link_key.is_some());
    assert!(row.folder_id > 0 && row.account_id > 0 && row.message_id > 0 && row.attachment_id > 0);
}

#[test]
fn every_sort_pages_through_every_row_with_accented_senders_and_names() {
    // A regression: the sender cursor was computed again in Rust, whose
    // `to_lowercase` folds "É" while SQLite's `lower` does not: the next
    // page compared "élodie" with "Élodie" and skipped the rows after it
    // (5 rows in one page, 1 in pages of one). Every sort, in both
    // directions, in pages of one row, must give the same rows as one page.
    let (_dir, store) = fixture();
    store.conn().execute("UPDATE address SET name = NULL", []).unwrap();
    store.conn().execute("UPDATE message SET from_name = 'Élodie ' || (id % 2)", []).unwrap();
    store.conn().execute("UPDATE message SET from_name = NULL, from_addr = NULL WHERE subject = 'Photo'", []).unwrap();
    let everything = AttachmentScope::Everything(None);
    let f = ThreadFilter::default();
    for sort in [AttachmentSort::Date, AttachmentSort::Name, AttachmentSort::Sender, AttachmentSort::Size, AttachmentSort::Kind] {
        for ascending in [true, false] {
            let whole = all_pages(&store, &everything, &f, None, &[], &[], true, sort, ascending, 200);
            let paged = all_pages(&store, &everything, &f, None, &[], &[], true, sort, ascending, 1);
            assert_eq!(whole.len(), 5, "{sort:?} {ascending}");
            let ids = |rows: &[nm_api::AttachmentRow]| rows.iter().map(|r| r.attachment_id).collect::<Vec<_>>();
            assert_eq!(ids(&paged), ids(&whole), "{sort:?} ascending={ascending}: pages of one row");
        }
    }
}

/// The objective of the sorts other than the date (`fichiers.md`, section
/// 9): 300 ms for the product, a release build, which `make test` checks
/// with a release run of this test. In a debug build, SQLite's work per row
/// costs about two and a half times more (the From / To sort of the
/// generated base: 125 ms in release, 300 in debug, since the sort by the
/// name shown reads the first recipient of every sent file): the bound is
/// three times wider there, still a guard against a page that sorts the
/// mailbox several times over.
const SORTED: u128 = if cfg!(debug_assertions) { 900 } else { 300 };

#[test]
fn a_seeded_base_lists_files_and_the_performance_objective_holds() {
    // The performance objective of `fichiers.md`, section 9: the first page
    // in less than 50 ms with the date sort, less than 300 ms with the other
    // sorts, on a generated base of 100 000 attachments.
    let mut store = Store::open_in_memory().unwrap();
    seed(&mut store, &SeedOptions { threads: 5_000, seed: 7, now: 1_750_000_000 }).unwrap();
    let conn = store.conn();
    // 100 000 attachments spread over the seeded messages (20 per message),
    // with the columns the screen's query reads already computed, as at
    // ingestion.
    // Exactly the 100 000 files of the test, on top of the seeded ones.
    conn.execute("DELETE FROM attachment", []).unwrap();
    let messages: Vec<i64> =
        conn.prepare("SELECT id FROM message ORDER BY id").unwrap().query_map([], |r| r.get(0)).unwrap()
            .map(|r| r.unwrap()).collect();
    let tx = conn.unchecked_transaction().unwrap();
    let mut ins = tx
        .prepare(
            "INSERT INTO attachment (message_id, part_id, filename, mime_type, size, kind, name_norm)
             VALUES (?1, ?2, ?3, 'application/pdf', ?4, 'pdf', ?5)",
        )
        .unwrap();
    let mut n = 0i64;
    for round in 0..20 {
        for &m in &messages {
            if n >= 100_000 {
                break;
            }
            let name = format!("devis-{m}-{round}.pdf");
            ins.execute(nm_store::rusqlite::params![m, format!("{}.{round}", round + 2), name, 1000 + n, name.to_lowercase()])
                .unwrap();
            n += 1;
        }
    }
    drop(ins);
    tx.commit().unwrap();
    assert_eq!(
        conn.query_row("SELECT count(*) FROM attachment", [], |r| r.get::<_, i64>(0)).unwrap(),
        100_000
    );
    let everything = AttachmentScope::Everything(None);
    let f = ThreadFilter::default();
    // Date sort: the walk through the message date index stops after a page.
    let start = std::time::Instant::now();
    let (rows, next, _) = list(&store, &everything, &f, None, &[], &[], false, AttachmentSort::Date, false, None, 200);
    let date_ms = start.elapsed().as_millis();
    assert_eq!(rows.len(), 200);
    assert!(next.is_some());
    assert!(date_ms < 50, "first page by date: {date_ms} ms (objectif 50 ms)");
    // The other sorts.
    for sort in [AttachmentSort::Name, AttachmentSort::Sender, AttachmentSort::Size, AttachmentSort::Kind] {
        let start = std::time::Instant::now();
        let (rows, _, _) = list(&store, &everything, &f, None, &[], &[], false, sort, false, None, 200);
        let ms = start.elapsed().as_millis();
        assert_eq!(rows.len(), 200);
        assert!(ms < SORTED, "first page by {sort:?}: {ms} ms (objectif {SORTED} ms)");
    }
    // The pages that follow are as fast (the cursor jumps in the index).
    let (_, next, _) = list(&store, &everything, &f, None, &[], &[], false, AttachmentSort::Date, false, None, 200);
    let start = std::time::Instant::now();
    let (rows, _, _) = list(&store, &everything, &f, None, &[], &[], false, AttachmentSort::Date, false, next.as_deref(), 200);
    let ms = start.elapsed().as_millis();
    assert_eq!(rows.len(), 200);
    assert!(ms < 50, "second page by date: {ms} ms");

    // A file repeated thousands of times — the same nameless text part of
    // 119 bytes on 5 000 messages, as in a real mailbox — and a small
    // perimeter: Work, a few messages in an Inbox. Regressions:
    // - the duplicates' check read every copy of the file for each copy,
    //   5 000 × 5 000 rows;
    // - the perimeter, tested on `folder.role`, came after that check, so
    //   it ran on every attachment of the mailbox: Work sorted by name took
    //   50 s on a real mailbox of 160,000 attachments;
    // - All Mail as a list of the folders it keeps made SQLite sort the
    //   whole mailbox instead of walking the dates.
    let tx = conn.unchecked_transaction().unwrap();
    tx.execute(
        "INSERT INTO attachment (message_id, part_id, filename, mime_type, size, kind, name_norm)
         SELECT id, '9', NULL, 'text/plain', 119, 'text', '' FROM message ORDER BY id LIMIT 5000",
        [],
    )
    .unwrap();
    let account: i64 = tx.query_row("SELECT min(id) FROM account", [], |r| r.get(0)).unwrap();
    tx.execute(
        "INSERT INTO folder (account_id, path, role, created_by, modified_by) VALUES (?1, 'Work test', 'waiting', 'cli', 'cli')",
        [account],
    )
    .unwrap();
    let waiting = tx.last_insert_rowid();
    tx.execute(
        "UPDATE message SET folder_id = ?1 WHERE id IN (SELECT id FROM message ORDER BY id DESC LIMIT 5)",
        [waiting],
    )
    .unwrap();
    tx.commit().unwrap();
    let work = AttachmentScope::Work(None);
    for sort in [AttachmentSort::Date, AttachmentSort::Name, AttachmentSort::Sender, AttachmentSort::Size, AttachmentSort::Kind] {
        let start = std::time::Instant::now();
        let (rows, _, _) = list(&store, &work, &f, None, &[], &[], false, sort, false, None, 200);
        let ms = start.elapsed().as_millis();
        assert!(!rows.is_empty(), "Work by {sort:?}: the files of Waiting");
        assert!(ms < SORTED, "Work, first page by {sort:?}: {ms} ms (objectif {SORTED} ms)");
    }
    for (label, scope) in [("Everything", everything.clone()), ("All Mail", AttachmentScope::AllMail(None))] {
        let start = std::time::Instant::now();
        let (rows, _, _) = list(&store, &scope, &f, None, &[], &[], false, AttachmentSort::Date, false, None, 200);
        let ms = start.elapsed().as_millis();
        assert_eq!(rows.len(), 200);
        assert!(ms < 50, "{label}, first page by date with a file repeated 5 000 times: {ms} ms (objectif 50 ms)");
        for sort in [AttachmentSort::Name, AttachmentSort::Sender, AttachmentSort::Size, AttachmentSort::Kind] {
            let start = std::time::Instant::now();
            list(&store, &scope, &f, None, &[], &[], false, sort, false, None, 200);
            let ms = start.elapsed().as_millis();
            assert!(ms < SORTED, "{label}, first page by {sort:?} with a file repeated 5 000 times: {ms} ms (objectif {SORTED} ms)");
        }
    }
}

/// A conversation with Helen, both ways (`fichiers.md`, section 3): she
/// sends `devis-helen.pdf`; the user (me@x.org, the account's address)
/// answers with `plan.pdf`; she sends `plan.pdf` back, edited in nothing
/// (the same file: a duplicate of the user's); and a mail the user sent
/// from an address the mailbox does not declare, filed in Sent, with
/// `photo-chantier.jpg` to Helen in Cc.
const HELEN: &str = "From x Mon Nov  9 10:00:00 2026
From: Helen Martin <helen@x.org>
To: me@x.org
Subject: Devis cuisine
Message-ID: <h1@x>
MIME-Version: 1.0
Content-Type: multipart/mixed; boundary=\"H\"

--H
Content-Type: text/plain

Le devis.
--H
Content-Type: application/pdf; name=\"devis-helen.pdf\"
Content-Disposition: attachment; filename=\"devis-helen.pdf\"
Content-Transfer-Encoding: base64

JVBERi0xLjQKaGVsZW4=
--H--

From x Mon Nov  9 11:00:00 2026
From: Me <me@x.org>
To: Helen Martin <helen@x.org>
Cc: Zoe <zoe@x.org>
Subject: Re: Devis cuisine
Message-ID: <h2@x>
In-Reply-To: <h1@x>
References: <h1@x>
MIME-Version: 1.0
Content-Type: multipart/mixed; boundary=\"I\"

--I
Content-Type: text/plain

Le plan.
--I
Content-Type: application/pdf; name=\"plan.pdf\"
Content-Disposition: attachment; filename=\"plan.pdf\"
Content-Transfer-Encoding: base64

JVBERi0xLjQKcGxhbg==
--I--

From x Mon Nov  9 12:00:00 2026
From: Helen Martin <helen@x.org>
To: me@x.org
Subject: Re: Re: Devis cuisine
Message-ID: <h3@x>
In-Reply-To: <h2@x>
References: <h1@x> <h2@x>
MIME-Version: 1.0
Content-Type: multipart/mixed; boundary=\"J\"

--J
Content-Type: text/plain

Le plan en retour.
--J
Content-Type: application/pdf; name=\"plan.pdf\"
Content-Disposition: attachment; filename=\"plan.pdf\"
Content-Transfer-Encoding: base64

JVBERi0xLjQKcGxhbg==
--J--

From x Mon Nov  9 13:00:00 2026
From: Old Me <old-alias@x.org>
To: Bob <bob@x.org>
Cc: Helen Martin <helen@x.org>
Subject: Photos
Message-ID: <h4@x>
MIME-Version: 1.0
Content-Type: multipart/mixed; boundary=\"K\"

--K
Content-Type: text/plain

Les photos.
--K
Content-Type: image/jpeg; name=\"photo-chantier.jpg\"
Content-Disposition: attachment; filename=\"photo-chantier.jpg\"
Content-Transfer-Encoding: base64

/9j/4AAQSkZJRgABAQ==
--K--
";

/// The Helen mailbox, its last mail filed in Sent, its photo made large.
fn helen() -> (tempfile::TempDir, Store) {
    let (dir, store) = imported_from(HELEN, "t");
    let sent = folder_id(&store, "sent");
    store.conn().execute("UPDATE message SET folder_id = ?1 WHERE subject = 'Photos'", [sent]).unwrap();
    // A photo, not a small image (hidden by default).
    store.conn().execute("UPDATE attachment SET size = 30000 WHERE filename = 'photo-chantier.jpg'", []).unwrap();
    (dir, store)
}

/// `(name, sent, recipient shown)` of each row.
fn directions(rows: &[nm_api::AttachmentRow]) -> Vec<(String, bool, Option<String>)> {
    rows.iter()
        .map(|r| (r.filename.clone().unwrap_or_default(), r.sent, r.recipient_name.clone().or(r.recipient_address.clone())))
        .collect()
}

#[test]
fn sent_files_are_listed_with_their_first_recipient() {
    let (_dir, store) = helen();
    let everything = AttachmentScope::Everything(None);
    let rows = direction_pages(&store, &everything, &ThreadFilter::default(), None, AttachmentSort::Date, 50);
    // Oldest first: the user's `plan.pdf` is the oldest occurrence, so
    // Helen's copy sent back is the duplicate.
    assert_eq!(
        directions(&rows),
        [
            ("devis-helen.pdf".to_string(), false, None),
            ("plan.pdf".to_string(), true, Some("Helen Martin".to_string())),
            // Filed in Sent from an address the mailbox does not declare:
            // the user's by its folder; its first recipient is the To,
            // Bob, before Helen in Cc.
            ("photo-chantier.jpg".to_string(), true, Some("Bob".to_string())),
        ]
    );
    let plan = rows.iter().find(|r| r.filename.as_deref() == Some("plan.pdf")).unwrap();
    assert_eq!(plan.recipient_address.as_deref(), Some("helen@x.org"));
    // A received file has no recipient.
    assert!(rows[0].recipient_name.is_none() && rows[0].recipient_address.is_none());
}

#[test]
fn with_lists_both_ways_and_from_only_what_was_received() {
    let (_dir, store) = helen();
    let everything = AttachmentScope::Everything(None);
    let with = ThreadFilter { with: vec!["helen".into()], ..Default::default() };
    let rows = direction_pages(&store, &everything, &with, None, AttachmentSort::Date, 50);
    assert_eq!(names(&rows), ["devis-helen.pdf", "plan.pdf", "photo-chantier.jpg"], "from her and to her (To, Cc)");
    let from = ThreadFilter { from: vec!["helen".into()], ..Default::default() };
    let rows = direction_pages(&store, &everything, &from, None, AttachmentSort::Date, 50);
    // From her only: her copy of `plan.pdf` is listed, the user's (older,
    // not from her) hiding nothing.
    assert_eq!(names(&rows), ["devis-helen.pdf", "plan.pdf"]);
    assert!(rows.iter().all(|r| !r.sent));
    let not_with = ThreadFilter { not_with: vec!["helen".into()], ..Default::default() };
    assert!(direction_pages(&store, &everything, &not_with, None, AttachmentSort::Date, 50).is_empty());
}

#[test]
fn the_direction_keeps_one_way_on_every_page() {
    use nm_api::AttachmentDirection::{Received, Sent};
    let (_dir, store) = helen();
    let everything = AttachmentScope::Everything(None);
    let f = ThreadFilter::default();
    for limit in [1, 50] {
        let sent = direction_pages(&store, &everything, &f, Some(Sent), AttachmentSort::Date, limit);
        assert_eq!(names(&sent), ["plan.pdf", "photo-chantier.jpg"], "pages of {limit}");
        assert!(sent.iter().all(|r| r.sent));
        // Received: Helen's `plan.pdf` comes back, the user's older copy
        // not being listed (`fichiers.md`, section 3, "les doublons").
        let received = direction_pages(&store, &everything, &f, Some(Received), AttachmentSort::Date, limit);
        assert_eq!(names(&received), ["devis-helen.pdf", "plan.pdf"], "pages of {limit}");
        assert!(received.iter().all(|r| !r.sent));
        assert!(received[1].sender_address.as_deref() == Some("helen@x.org"));
    }
}

#[test]
fn the_from_to_sort_puts_a_file_sent_to_helen_with_hers() {
    let (_dir, store) = helen();
    let everything = AttachmentScope::Everything(None);
    let f = ThreadFilter::default();
    for limit in [1, 50] {
        let rows = direction_pages(&store, &everything, &f, None, AttachmentSort::Sender, limit);
        // Ascending by the name shown: Bob (the To of the user's photos),
        // then Helen Martin, received and sent alike.
        assert_eq!(names(&rows), ["photo-chantier.jpg", "devis-helen.pdf", "plan.pdf"], "pages of {limit}");
    }
}
