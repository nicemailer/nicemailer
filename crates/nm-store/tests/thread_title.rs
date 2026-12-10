//! The private title of a conversation (`thread_title.rs`, `ui.md`, "Titre
//! privé d'une conversation"): set, taken away, refused, undone, shown in
//! the lists, found by the search and the filters, kept by a merge — and
//! never written in a mail: the replies, the forward, the mail sent and the
//! evidence record all keep the subject of the mail.

use std::collections::BTreeSet;

use nm_api::{ThreadFilter, ThreadSort, ThreadSummary};
use nm_core::Source;
use nm_core::compose::Mailbox;
use nm_store::drafts::{Identities, Sending};
use nm_store::ingest::parse;
use nm_store::insert::{Body, Flags, Inserter, NewMessage};
use nm_store::raw::RawStore;
use nm_store::sync::ListedFolder;
use nm_store::{Store, StoreError};

const ME: &str = "me@hey.example";
/// The title of the tests: what the subject "Devis" does not say.
const TITLE: &str = "Payer la facture Réunion";

struct Env {
    s: Store,
    raw: RawStore,
    _dir: tempfile::TempDir,
    acc: i64,
    ins: Inserter,
    ids: Identities,
    next_uid: u32,
}

/// An IMAP account with the folders of the workflow, as `tests/drafts.rs`
/// builds it, with the outgoing store a forward and a send need.
fn env() -> Env {
    let dir = tempfile::tempdir().unwrap();
    let raw = RawStore::open(dir.path()).unwrap();
    let mut s = Store::open_in_memory().unwrap();
    s.conn()
        .execute("INSERT INTO account (config_key, kind, created_by, modified_by) VALUES ('perso', 'imap', 'core', 'core')", [])
        .unwrap();
    let acc = s.conn().last_insert_rowid();
    let roles = ["inbox", "quarantine", "todo", "waiting", "archive", "sent", "newsletter", "drafts", "deleted"];
    let listed: Vec<ListedFolder> = roles
        .iter()
        .enumerate()
        .map(|(i, r)| ListedFolder {
            path: if *r == "inbox" { "INBOX".into() } else { r.to_string() },
            delimiter: Some("/".into()),
            proposed_role: Some(r),
            uidvalidity: Some(i as u32 + 1),
        })
        .collect();
    s.sync_folder_list(acc, &listed).unwrap();
    s.set_server_accounts(BTreeSet::from([acc])).unwrap();
    s.set_outgoing(nm_store::outgoing::OutgoingStore::open(dir.path()).unwrap());
    let ids = Identities { list: vec![Mailbox::new(ME, Some("Me"))], ..Default::default() };
    Env { s, raw, _dir: dir, acc, ins: Inserter::new(Source::Imap, None), ids, next_uid: 1 }
}

impl Env {
    /// A complete mail in the Inbox; returns its id.
    fn deliver(&mut self, raw: &str) -> i64 {
        let f: i64 = self.s.conn().query_row("SELECT id FROM folder WHERE role = 'inbox'", [], |r| r.get(0)).unwrap();
        let written = self.raw.write(raw.as_bytes()).unwrap();
        let parsed = parse(raw.as_bytes());
        let uid = self.next_uid;
        self.next_uid += 1;
        let m = NewMessage {
            account_id: self.acc,
            folder_id: f,
            uid: Some(uid),
            date_received: 1_700_000_000 + i64::from(uid),
            size: Some(written.size),
            modseq: None,
            flags: Flags::default(),
            auth: (nm_core::AuthResult::Pass, Some("server")),
            headers: &parsed,
        };
        let mut changes = Default::default();
        let tx = self.s.transaction().unwrap();
        let id = self.ins.insert(&tx, &m, Some(Body { written: &written, parsed: &parsed }), &mut changes).unwrap();
        self.ins.commit(tx, &mut changes).unwrap();
        id
    }

    fn thread_of(&self, message: i64) -> i64 {
        self.s.conn().query_row("SELECT thread_id FROM message WHERE id = ?1", [message], |r| r.get(0)).unwrap()
    }

    fn int(&self, sql: &str) -> i64 {
        self.s.conn().query_row(sql, [], |r| r.get(0)).unwrap()
    }

    fn text(&self, sql: &str) -> Option<String> {
        self.s.conn().query_row(sql, [], |r| r.get(0)).unwrap()
    }

    /// The rows of Everything, as a client lists them.
    fn rows(&self, filter: &ThreadFilter) -> Vec<ThreadSummary> {
        self.s.list_everything(None, None, 50, ThreadSort::Received, filter, &[]).unwrap().0
    }

    fn row(&self, thread: i64) -> ThreadSummary {
        self.rows(&ThreadFilter::default()).into_iter().find(|t| t.id == thread).expect("thread listed")
    }

    fn sending(&self) -> Sending {
        Sending::own_account(self.acc, self.ids.clone())
    }
}

/// A mail of Alice, subject "Devis", in a conversation of its own.
fn alice(id: &str, subject: &str) -> String {
    format!(
        "Message-ID: <{id}>\r\nFrom: Alice <alice@a.example>\r\nTo: Me <{ME}>\r\nSubject: {subject}\r\n\
         Date: Sat, 07 Nov 2026 10:12:00 +0100\r\n\r\nBonjour,\r\nVoici le devis.\r\n"
    )
}

/// The mail with a renamed thread: the environment, the mail, its thread.
fn renamed() -> (Env, i64, i64) {
    let mut e = env();
    let m = e.deliver(&alice("a1@a.example", "Devis"));
    let t = e.thread_of(m);
    e.s.rename_thread(t, Some(TITLE), Source::App).unwrap();
    (e, m, t)
}

#[test]
fn a_title_shows_in_the_list_and_the_subject_stays() {
    let mut e = env();
    let m = e.deliver(&alice("a1@a.example", "Devis"));
    let t = e.thread_of(m);
    assert_eq!(e.row(t).custom_subject, None);
    // Trimmed, as typed in the panel.
    let out = e.s.rename_thread(t, Some(&format!("  {TITLE} ")), Source::App).unwrap();
    assert!(out.undo.is_some());
    let row = e.row(t);
    assert_eq!(row.custom_subject.as_deref(), Some(TITLE));
    assert_eq!(row.subject, "Devis", "the subject of the thread is the mail's");
    assert_eq!(e.s.thread_title(t).unwrap().as_deref(), Some(TITLE));
    // The mails do not change: their subject, and nothing for the server.
    assert_eq!(e.int(&format!("SELECT count(*) FROM message WHERE id = {m} AND subject = 'Devis'")), 1);
    assert_eq!(e.int("SELECT count(*) FROM pending_action"), 0, "nothing is sent to the server");
    // The folded copy, for the search.
    assert_eq!(e.int(&format!("SELECT count(*) FROM thread WHERE id = {t} AND custom_subject_norm = 'payer la facture reunion'")), 1);
    // The clients reload the row: the thread and its folder, announced.
    assert_eq!(out.changes.threads.len(), 1);
    assert_eq!(out.changes.threads[0].0, t);
    assert!(!out.changes.folders.is_empty());
    assert_eq!(out.changes.announced, out.changes.folders);
    assert_eq!(out.changes.changed_messages(), 0);
}

#[test]
fn an_empty_title_gives_the_subject_back() {
    let (mut e, _, t) = renamed();
    for empty in [None, Some(""), Some("   ")] {
        e.s.rename_thread(t, Some(TITLE), Source::App).unwrap();
        let out = e.s.rename_thread(t, empty, Source::App).unwrap();
        assert!(out.undo.is_some(), "{empty:?}");
        assert_eq!(e.row(t).custom_subject, None, "{empty:?}");
        assert_eq!(e.int(&format!("SELECT count(*) FROM thread WHERE id = {t} AND custom_subject_norm IS NULL")), 1);
    }
}

#[test]
fn the_same_title_changes_nothing() {
    let (mut e, _, t) = renamed();
    let lines = e.int("SELECT count(*) FROM audit_log");
    let out = e.s.rename_thread(t, Some(TITLE), Source::App).unwrap();
    assert_eq!(out.undo, None);
    assert!(out.changes.threads.is_empty());
    assert_eq!(e.int("SELECT count(*) FROM audit_log"), lines);
}

#[test]
fn a_title_too_long_or_on_two_lines_is_refused() {
    let (mut e, _, t) = renamed();
    let long = "x".repeat(nm_api::THREAD_TITLE_MAX_CHARS + 1);
    for bad in [long.as_str(), "deux\nlignes", "deux\r\nlignes", "a\u{2028}b"] {
        match e.s.rename_thread(t, Some(bad), Source::App) {
            Err(StoreError::Invalid(why)) => assert_eq!(why.reason, nm_api::reason::THREAD_TITLE_INVALID),
            other => panic!("{bad:?}: {other:?}"),
        }
    }
    // The limit counts characters, not bytes: 200 accented letters fit.
    e.s.rename_thread(t, Some(&"é".repeat(nm_api::THREAD_TITLE_MAX_CHARS)), Source::App).unwrap();
    // The title refused left the previous one.
    assert!(matches!(e.s.rename_thread(9_999, Some("x"), Source::App), Err(StoreError::NotFound(_))));
}

#[test]
fn undo_gives_the_previous_title_back() {
    let (mut e, _, t) = renamed();
    let out = e.s.rename_thread(t, Some("Second"), Source::App).unwrap();
    e.s.undo(out.undo.as_deref().unwrap(), Source::App).unwrap();
    assert_eq!(e.row(t).custom_subject.as_deref(), Some(TITLE));
    // Undoing again finds the title changed since: nothing happens.
    let again = e.s.undo(out.undo.as_deref().unwrap(), Source::App).unwrap();
    assert_eq!(again.undo, None);
    assert_eq!(e.row(t).custom_subject.as_deref(), Some(TITLE));
    // A title taken away comes back the same way.
    let out = e.s.rename_thread(t, None, Source::App).unwrap();
    let back = e.s.undo(out.undo.as_deref().unwrap(), Source::App).unwrap();
    assert_eq!(e.row(t).custom_subject.as_deref(), Some(TITLE));
    assert_eq!(back.changes.threads.len(), 1, "the undo reloads the row too");
}

#[test]
fn a_title_changed_since_is_not_undone() {
    let (mut e, _, t) = renamed();
    let out = e.s.rename_thread(t, Some("Second"), Source::App).unwrap();
    e.s.rename_thread(t, Some("Third"), Source::Cli).unwrap();
    e.s.undo(out.undo.as_deref().unwrap(), Source::App).unwrap();
    assert_eq!(e.row(t).custom_subject.as_deref(), Some("Third"));
}

#[test]
fn the_history_tells_the_rename() {
    let (e, m, _) = renamed();
    let (lines, _) = e.s.list_history(None, 10).unwrap();
    let line = lines.iter().find(|l| l.action == "rename_thread").expect("a line");
    // On the first mail of the thread, which opens it from the History.
    assert_eq!((line.entity.as_str(), line.entity_id), ("message", m));
    assert_eq!(line.summary, format!("Devis → “{TITLE}”"));
    assert_eq!(line.source, "app");
}

#[test]
fn a_new_mail_keeps_the_title() {
    let (mut e, _, t) = renamed();
    let reply = "Message-ID: <a2@a.example>\r\nIn-Reply-To: <a1@a.example>\r\nReferences: <a1@a.example>\r\n\
                 From: Alice <alice@a.example>\r\nTo: Me <me@hey.example>\r\nSubject: Re: Devis\r\n\r\nEt aussi.\r\n";
    let m2 = e.deliver(reply);
    assert_eq!(e.thread_of(m2), t);
    assert_eq!(e.row(t).custom_subject.as_deref(), Some(TITLE));
}

#[test]
fn a_merge_keeps_a_title() {
    let mut e = env();
    let a = e.deliver(&alice("x1@a.example", "Premier"));
    let b = e.deliver(&alice("y1@a.example", "Second"));
    let (ta, tb) = (e.thread_of(a), e.thread_of(b));
    assert!(ta < tb);
    // The newer thread has the title; a mail citing both merges them into
    // the older one, which takes it.
    e.s.rename_thread(tb, Some(TITLE), Source::App).unwrap();
    let both = "Message-ID: <z1@a.example>\r\nReferences: <x1@a.example> <y1@a.example>\r\n\
                From: Alice <alice@a.example>\r\nTo: Me <me@hey.example>\r\nSubject: Re: tout\r\n\r\nLes deux.\r\n";
    let m = e.deliver(both);
    assert_eq!(e.thread_of(m), ta);
    assert_eq!(e.thread_of(b), ta);
    assert_eq!(e.row(ta).custom_subject.as_deref(), Some(TITLE));
    // It came with its key and its date.
    assert_eq!(e.text(&format!("SELECT custom_subject_key FROM thread WHERE id = {ta}")).as_deref(), Some("y1@a.example"));
}

/// Two titled threads merge: the most recent title wins, with its key, the
/// same on every Mac whatever the order the mails came in
/// (`synchronisation-configuration.md`, "Titres de conversation").
#[test]
fn a_merge_keeps_the_most_recent_title() {
    for (older_first, kept) in [(true, "Récent"), (false, "Récent")] {
        let mut e = env();
        let a = e.deliver(&alice("x1@a.example", "Premier"));
        let c = e.deliver(&alice("w1@a.example", "Second"));
        let (ta, tc) = (e.thread_of(a), e.thread_of(c));
        e.s.rename_thread(ta, Some("Ancien"), Source::App).unwrap();
        e.s.rename_thread(tc, Some("Récent"), Source::App).unwrap();
        // The dates the titles got on their Macs: either thread may hold the
        // most recent one.
        let (da, dc) = if older_first { (100, 200) } else { (200, 100) };
        let (title_a, title_c) = if older_first { ("Ancien", "Récent") } else { ("Récent", "Ancien") };
        e.s.conn()
            .execute(&format!("UPDATE thread SET custom_subject = '{title_a}', date_custom_subject_modified = {da} WHERE id = {ta}"), [])
            .unwrap();
        e.s.conn()
            .execute(&format!("UPDATE thread SET custom_subject = '{title_c}', date_custom_subject_modified = {dc} WHERE id = {tc}"), [])
            .unwrap();
        let key_of_recent = if older_first { "w1@a.example" } else { "x1@a.example" };
        let both = "Message-ID: <z1@a.example>\r\nReferences: <x1@a.example> <w1@a.example>\r\n\
                    From: Alice <alice@a.example>\r\nTo: Me <me@hey.example>\r\nSubject: Re: tout\r\n\r\nLes deux.\r\n";
        e.deliver(both);
        assert_eq!(e.thread_of(c), ta);
        assert_eq!(e.row(ta).custom_subject.as_deref(), Some(kept), "older_first = {older_first}");
        assert_eq!(e.int(&format!("SELECT date_custom_subject_modified FROM thread WHERE id = {ta}")), 200);
        assert_eq!(e.text(&format!("SELECT custom_subject_key FROM thread WHERE id = {ta}")).as_deref(), Some(key_of_recent));
    }
}

#[test]
fn a_title_removed_after_the_other_was_given_stays_removed() {
    let mut e = env();
    let a = e.deliver(&alice("x1@a.example", "Premier"));
    let c = e.deliver(&alice("w1@a.example", "Second"));
    let (ta, tc) = (e.thread_of(a), e.thread_of(c));
    e.s.rename_thread(ta, Some("Ancien"), Source::App).unwrap();
    e.s.rename_thread(ta, None, Source::App).unwrap();
    e.s.rename_thread(tc, Some("Autre"), Source::App).unwrap();
    e.s.conn().execute(&format!("UPDATE thread SET date_custom_subject_modified = 300 WHERE id = {ta}"), []).unwrap();
    e.s.conn().execute(&format!("UPDATE thread SET date_custom_subject_modified = 100 WHERE id = {tc}"), []).unwrap();
    let both = "Message-ID: <z1@a.example>\r\nReferences: <x1@a.example> <w1@a.example>\r\n\
                From: Alice <alice@a.example>\r\nTo: Me <me@hey.example>\r\nSubject: Re: tout\r\n\r\nLes deux.\r\n";
    e.deliver(both);
    assert_eq!(e.row(ta).custom_subject, None, "the removal is more recent");
}

/// The key that names the title on the other Macs is chosen once.
#[test]
fn the_key_of_a_title_is_chosen_once_and_its_date_follows_the_changes() {
    let (mut e, _, t) = renamed();
    let key = |e: &Env| e.text(&format!("SELECT custom_subject_key FROM thread WHERE id = {t}"));
    assert_eq!(key(&e).as_deref(), Some("a1@a.example"));
    // A mail older than the first one joins the thread: the key stays.
    let reply = "Message-ID: <a0@a.example>\r\nReferences: <a1@a.example>\r\n\
                 From: Alice <alice@a.example>\r\nTo: Me <me@hey.example>\r\nSubject: Re: Devis\r\n\r\nAvant.\r\n";
    let older = e.deliver(reply);
    e.s.conn().execute(&format!("UPDATE message SET date_received = 1 WHERE id = {older}"), []).unwrap();
    e.s.rename_thread(t, Some("Second"), Source::App).unwrap();
    assert_eq!(key(&e).as_deref(), Some("a1@a.example"));
    // A date set ahead by another Mac's clock: a change made here comes after.
    e.s.conn().execute(&format!("UPDATE thread SET date_custom_subject_modified = 4000000000 WHERE id = {t}"), []).unwrap();
    e.s.rename_thread(t, None, Source::App).unwrap();
    assert_eq!(e.int(&format!("SELECT date_custom_subject_modified FROM thread WHERE id = {t}")), 4_000_000_001);
    // Removed: a tombstone, the key and the date stay.
    assert_eq!(key(&e).as_deref(), Some("a1@a.example"));
}

#[test]
fn the_filters_and_the_search_find_the_title() {
    let (mut e, m, t) = renamed();
    // Another conversation, whose mails say "facture": found by its text.
    let other = e.deliver(&alice("b1@a.example", "Une facture"));
    let to = e.thread_of(other);
    let ids = |f: &ThreadFilter| -> BTreeSet<i64> { e.rows(f).into_iter().map(|r| r.id).collect() };
    // `/`, Text… and Subject…: the words of the title, accents and case
    // ignored, found like those of the mails.
    for f in [
        ThreadFilter { contains: Some("reunion payer".into()), ..Default::default() },
        ThreadFilter { text: Some("RÉUNION".into()), ..Default::default() },
        ThreadFilter { subject: Some("réun".into()), ..Default::default() },
    ] {
        assert_eq!(ids(&f), BTreeSet::from([t]), "{f:?}");
    }
    // A word of the title and of another mail: both conversations.
    assert_eq!(ids(&ThreadFilter { subject: Some("facture".into()), ..Default::default() }), BTreeSet::from([t, to]));
    // The subject of the mail still finds it.
    assert_eq!(ids(&ThreadFilter { subject: Some("devis".into()), ..Default::default() }), BTreeSet::from([t]));
    // An excluded word of the title leaves it out.
    assert_eq!(ids(&ThreadFilter { subject: Some("facture -payer".into()), ..Default::default() }), BTreeSet::from([to]));
    // `%` and `_` typed are letters, not wildcards.
    assert!(ids(&ThreadFilter { subject: Some("pay%".into()), ..Default::default() }).is_empty());
    // The search: the titled conversation first, by its latest mail, with
    // its title; the mail the index found too is not given twice.
    let hits = e.s.search("facture", 10).unwrap();
    assert_eq!(hits[0].message_id, m);
    assert_eq!(hits[0].custom_subject.as_deref(), Some(TITLE));
    assert_eq!(hits[0].highlight, TITLE);
    assert!(hits.iter().any(|h| h.message_id == other && h.custom_subject.is_none()));
    assert_eq!(hits.iter().filter(|h| h.message_id == m).count(), 1);
    // A hit found by the index alone also says the title of its thread.
    let by_text = e.s.search("devis", 10).unwrap();
    assert!(by_text.iter().any(|h| h.message_id == m && h.custom_subject.as_deref() == Some(TITLE)));
}

#[test]
fn replies_and_forwards_keep_the_subject_of_the_mail() {
    let (mut e, m, _) = renamed();
    let sending = e.sending();
    // Prepared (the proposal the window opens on) and created, for each
    // kind: the subject is the mail's, the title appears nowhere.
    let prepared = [
        e.s.prepare_reply_draft(m, false, &sending, "On Nov 7, Alice wrote:", None, false).unwrap().0,
        e.s.prepare_reply_draft(m, true, &sending, "On Nov 7, Alice wrote:", None, false).unwrap().0,
        e.s.prepare_forward_draft(m, &sending, "Forwarded", None, &e.raw, false).unwrap().0,
    ];
    for (d, want) in prepared.iter().zip(["Re: Devis", "Re: Devis", "Fwd: Devis"]) {
        assert_eq!(d.subject, want);
        let json = serde_json::to_string(d).unwrap();
        assert!(!json.contains("Payer") && !json.contains("facture"), "{json}");
    }
    let reply = e.s.create_reply_draft(m, false, &sending, "On Nov 7, Alice wrote:", None, Source::App).unwrap().0;
    assert_eq!(reply.subject, "Re: Devis");
    let raw = RawStore::open(e._dir.path()).unwrap();
    let forward = e.s.create_forward_draft(m, &sending, "Forwarded", None, &raw, Source::App).unwrap().0;
    assert_eq!(forward.subject, "Fwd: Devis");
    // The mail that leaves: its MIME holds the subject, never the title.
    e.s.send_draft(reply.id, reply.revision, &format!("Merci.{}", reply.body), None, None, 0, "NiceMailer/test", Source::App)
        .unwrap();
    let jobs = e.s.send_claim(e.acc).unwrap();
    assert_eq!(jobs.len(), 1);
    let mime = String::from_utf8_lossy(&jobs[0].mime);
    assert!(mime.contains("Subject: Re: Devis"), "{mime}");
    assert!(!mime.contains("Payer") && !mime.contains("facture"), "{mime}");
}

#[test]
fn the_evidence_record_keeps_the_subject_of_the_mail() {
    let (e, m, _) = renamed();
    let record = e.s.message_record(&e.raw, m).unwrap();
    assert_eq!(record.subject, "Devis");
    let json = serde_json::to_string(&record).unwrap();
    assert!(!json.contains("Payer") && !json.contains("facture"), "{json}");
}
