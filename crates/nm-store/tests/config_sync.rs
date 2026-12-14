//! The database side of the configuration sync (`config_sync.rs`,
//! `synchronisation-configuration.md`): the outbox filled by the triggers
//! for each local change and each automatic acceptance, and never for a
//! received change; what the first mail of an address publishes; the privacy filter; what a send reads and removes; the
//! application of received entries (newer, older, ties, tombstones, unknown
//! things, entries kept for later); the authors.

use std::collections::BTreeSet;

use nm_core::{FolderRole, ScreeningTarget, SenderKind, Source};
use nm_store::Store;
use nm_store::ingest::parse;
use nm_store::insert::{Body, Flags, Inserter, NewMessage};
use nm_store::raw::RawStore;
use nm_store::setup::RoleAssignment;
use nm_store::sync::ListedFolder;
use nm_sync::Document;
use nm_sync::document::{EntryPath, section};
use serde_json::{Value, json};

const ME: &str = "me@hey.example";
/// A date in the past, as the entries of another Mac carry: older than any
/// change made here during the test.
const PAST: i64 = 1_700_000_000;
/// A date in the future of the test (but not of the checks, which run in
/// `nm-sync`): newer than any change made here.
const LATER: i64 = 4_000_000_000;

struct Env {
    s: Store,
    raw: RawStore,
    _dir: tempfile::TempDir,
    acc: i64,
    ins: Inserter,
    next_uid: u32,
}

/// An IMAP account with the folders of the workflow, and one mail from
/// Alice: `alice@a.example` and the user's address are seen in the box.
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
    let mut e = Env { s, raw, _dir: dir, acc, ins: Inserter::new(Source::Imap, None), next_uid: 1 };
    e.deliver(&mail("a1@a.example", "Alice <alice@a.example>", "Devis", ""));
    e
}

fn mail(id: &str, from: &str, subject: &str, references: &str) -> String {
    let refs = if references.is_empty() { String::new() } else { format!("References: <{references}>\r\n") };
    format!(
        "Message-ID: <{id}>\r\n{refs}From: {from}\r\nTo: Me <{ME}>\r\nSubject: {subject}\r\n\
         Date: Sat, 07 Nov 2026 10:12:00 +0100\r\n\r\nBonjour.\r\n"
    )
}

impl Env {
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
            date_received: PAST + i64::from(uid),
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

    /// The outbox, as `section key attribute by` lines.
    fn outbox(&self) -> Vec<String> {
        self.s
            .conn()
            .prepare("SELECT section || ' ' || entry_key || ' ' || attribute || ' ' || modified_by FROM config_sync_outbox ORDER BY 1")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    fn clear_outbox(&self) {
        self.s.conn().execute("DELETE FROM config_sync_outbox", []).unwrap();
    }

    fn screening(&self, addr: &str) -> (Option<String>, Option<i64>) {
        self.s
            .conn()
            .query_row("SELECT screening_target, date_screening_modified FROM address WHERE addr = ?1", [addr], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .unwrap()
    }

    fn apply(&mut self, doc: &Document) -> nm_store::config_sync::Applied {
        self.s.apply_config_sync(self.acc, doc, "me-mac").unwrap()
    }
}

/// An update of another Mac: one screening decision.
fn decision(addr: &str, target: Option<&str>, at: i64, author: &str) -> Document {
    let mut d = Document::new();
    d.set_attribute(section::ADDRESSES, addr, "screening", target.map_or(Value::Null, Value::from), at, "app", Some(author));
    d
}

/// An update of another Mac: one address its core accepted.
fn acceptance(addr: &str, author: &str) -> Document {
    let mut d = Document::new();
    d.set_attribute(section::ADDRESSES, addr, "correspondent", json!(true), PAST, "app", Some(author));
    d
}

#[test]
fn nothing_is_queued_while_the_sync_is_off() {
    let mut e = env();
    e.s.set_address_screening("alice@a.example", Some(ScreeningTarget::Newsletter), Source::App).unwrap();
    assert!(e.outbox().is_empty());
}

#[test]
fn local_changes_are_queued_through_the_privacy_filter() {
    let mut e = env();
    e.s.config_sync_enable(e.acc).unwrap();
    e.clear_outbox();
    // Seen in the box: queued, with its source.
    e.s.set_address_screening("alice@a.example", Some(ScreeningTarget::Newsletter), Source::Cli).unwrap();
    // Never seen in the box: kept private.
    e.s.set_address_screening("stranger@b.example", Some(ScreeningTarget::Banned), Source::App).unwrap();
    // A domain is published when one of its addresses, or of a subdomain's,
    // was seen.
    e.s.set_domain_screening("a.example", Some(ScreeningTarget::Inbox), Source::App).unwrap();
    e.s.set_domain_screening("b.example", Some(ScreeningTarget::Banned), Source::App).unwrap();
    let alice: i64 = e.int("SELECT id FROM address WHERE addr = 'alice@a.example'");
    e.s.set_sender_kind(alice, Some(SenderKind::Person), Source::App).unwrap();
    assert_eq!(
        e.outbox(),
        [
            "addresses alice@a.example screening cli",
            "addresses alice@a.example sender_kind app",
            "domains a.example screening app",
        ]
    );
}

#[test]
fn received_changes_are_never_queued() {
    let mut e = env();
    e.s.config_sync_enable(e.acc).unwrap();
    e.clear_outbox();
    e.apply(&decision("alice@a.example", Some("paperwork"), PAST, "bob"));
    assert_eq!(e.screening("alice@a.example").0.as_deref(), Some("paperwork"));
    // Nor is a received acceptance, on an address seen here.
    e.apply(&acceptance(ME, "bob"));
    assert_eq!(e.screening(ME), (Some("inbox".into()), Some(0)));
    assert!(e.outbox().is_empty(), "{:?}", e.outbox());
}

/// An acceptance of the core (the user wrote to the address) leaves as a
/// fact, `correspondent`, with a real date, never as a decision.
#[test]
fn an_automatic_acceptance_is_queued_as_a_correspondent() {
    let mut e = env();
    e.s.config_sync_enable(e.acc).unwrap();
    e.clear_outbox();
    e.s.add_correspondents(&["alice@a.example".into(), "stranger@b.example".into()], &[ME.into()]).unwrap();
    // The stranger was never seen in this mailbox: kept private.
    assert_eq!(e.outbox(), ["addresses alice@a.example correspondent core"]);
    let out = e.s.config_sync_outgoing(e.acc).unwrap();
    let entry = out.document.entry(&EntryPath::new(section::ADDRESSES, "alice@a.example")).unwrap();
    assert_eq!(entry["correspondent"], true);
    assert_eq!(entry["correspondent_by"], "app");
    assert!(entry["correspondent_at"].as_i64().unwrap() > PAST);
    assert!(entry.get("screening").is_none(), "{entry}");
    // The checks of the other Macs accept what leaves.
    let mut doc = out.document.clone();
    assert!(nm_sync::check::check(&mut doc, nm_sync::check::not_after(LATER)).is_empty());
    assert_eq!(doc, out.document);
    assert_eq!(e.s.config_sync_sent(e.acc, &out.rows).unwrap(), 1);
    assert!(e.outbox().is_empty());
    // Accepted, then decided by the user before the send: only the
    // decision leaves.
    e.s.add_correspondents(&[ME.into()], &[]).unwrap();
    e.s.set_address_screening(ME, Some(ScreeningTarget::Banned), Source::App).unwrap();
    let out = e.s.config_sync_outgoing(e.acc).unwrap();
    let entry = out.document.entry(&EntryPath::new(section::ADDRESSES, ME)).unwrap();
    assert_eq!(entry["screening"], "banned");
    assert!(entry.get("correspondent").is_none(), "{entry}");
}

/// A received acceptance never beats a decision, whatever the dates, and
/// any decision beats it.
#[test]
fn a_received_acceptance_only_fills_a_void() {
    let mut e = env();
    e.s.config_sync_enable(e.acc).unwrap();
    // No decision: accepted, dated 0, with its author in the history.
    let a = e.apply(&acceptance("alice@a.example", "bob"));
    assert_eq!(a.applied, 1);
    assert_eq!(e.screening("alice@a.example"), (Some("inbox".into()), Some(0)));
    assert_eq!(e.text("SELECT author FROM audit_log ORDER BY id DESC LIMIT 1").as_deref(), Some("bob"));
    // Read again: nothing.
    assert_eq!(e.apply(&acceptance("alice@a.example", "bob")).applied, 0);
    // A decision far older than the acceptance still wins.
    e.apply(&decision("alice@a.example", Some("newsletter"), 10, "carol"));
    assert_eq!(e.screening("alice@a.example"), (Some("newsletter".into()), Some(10)));
    e.apply(&acceptance("alice@a.example", "bob"));
    assert_eq!(e.screening("alice@a.example").0.as_deref(), Some("newsletter"));
    // A decision removed is a choice too.
    e.apply(&decision("gone@a.example", None, PAST, "carol"));
    e.apply(&acceptance("gone@a.example", "bob"));
    assert_eq!(e.screening("gone@a.example"), (None, Some(PAST)));
    // Both in one document, in any order: the decision.
    let mut both = acceptance("both@a.example", "bob");
    nm_sync::merge::merge(&mut both, &decision("both@a.example", Some("banned"), 10, "carol"));
    e.apply(&both);
    assert_eq!(e.screening("both@a.example"), (Some("banned".into()), Some(10)));
}

#[test]
fn an_acceptance_already_on_the_server_is_not_sent_again() {
    let mut e = env();
    e.s.config_sync_enable(e.acc).unwrap();
    e.clear_outbox();
    e.s.add_correspondents(&["alice@a.example".into()], &[ME.into()]).unwrap();
    assert_eq!(e.outbox().len(), 1);
    // The other Mac saw the same mail in Sent and was faster.
    e.apply(&acceptance("alice@a.example", "bob"));
    assert!(e.outbox().is_empty(), "{:?}", e.outbox());
}

#[test]
fn acceptances_of_an_author_are_refused_and_reverted() {
    let mut e = env();
    e.s.config_sync_enable(e.acc).unwrap();
    e.apply(&acceptance("alice@a.example", "bob"));
    e.clear_outbox();
    let (n, _) = e.s.revert_sync_author(e.acc, "bob", Source::App).unwrap();
    assert_eq!(n, 1);
    // Taken back as a choice of this Mac, which the others receive.
    let (target, date) = e.screening("alice@a.example");
    assert_eq!(target, None);
    assert!(date.unwrap() > PAST);
    assert_eq!(e.outbox(), ["addresses alice@a.example screening app"]);
    e.s.set_sync_author_refused(e.acc, "bob", true).unwrap();
    let a = e.apply(&acceptance("new@a.example", "bob"));
    assert_eq!((a.applied, a.refused), (0, 1));
}

/// Choosing Inbox for someone accepted automatically makes it the user's
/// decision, which leaves; doing it twice changes nothing more.
#[test]
fn confirming_an_automatic_acceptance_makes_it_a_decision() {
    let mut e = env();
    e.s.config_sync_enable(e.acc).unwrap();
    e.s.add_correspondents(&["alice@a.example".into()], &[ME.into()]).unwrap();
    e.clear_outbox();
    let o = e.s.set_address_screening("alice@a.example", Some(ScreeningTarget::Inbox), Source::App).unwrap();
    // Nothing to take back: accepted before, accepted after.
    assert_eq!(o.undo, None);
    let (target, date) = e.screening("alice@a.example");
    assert_eq!(target.as_deref(), Some("inbox"));
    assert!(date.unwrap() > PAST);
    assert_eq!(e.outbox(), ["addresses alice@a.example screening app"]);
    let rows = e.int("SELECT count(*) FROM audit_log");
    e.s.set_address_screening("alice@a.example", Some(ScreeningTarget::Inbox), Source::App).unwrap();
    assert_eq!(e.screening("alice@a.example").1, date);
    assert_eq!(e.int("SELECT count(*) FROM audit_log"), rows);
}

/// What was decided on an address before its first mail in the mailbox
/// leaves with that mail, once.
#[test]
fn the_first_mail_of_an_address_publishes_what_was_decided_before() {
    let mut e = env();
    e.s.config_sync_enable(e.acc).unwrap();
    e.s.set_address_screening("dora@d.example", Some(ScreeningTarget::Paperwork), Source::App).unwrap();
    e.s.set_domain_screening("d.example", Some(ScreeningTarget::Banned), Source::Cli).unwrap();
    e.s.set_group_member("VIP", Some("dora@d.example"), None, false, &[ME.to_string()], Source::App).unwrap();
    e.s.add_correspondents(&["earl@e.example".into()], &[ME.into()]).unwrap();
    // Received from another Mac, through another mailbox: never passed on.
    e.apply(&decision("fred@f.example", Some("inbox"), PAST, "bob"));
    let decided = e.screening("dora@d.example").1.unwrap();
    e.clear_outbox();

    e.deliver(&mail("d1@d.example", "Dora <dora@d.example>", "Bonjour", ""));
    let vip = e.text("SELECT sync_key FROM contact_group WHERE name = 'VIP'").unwrap();
    let mut want = vec![
        "addresses dora@d.example screening app".to_string(),
        "domains d.example screening cli".to_string(),
        format!("group_members {vip} dora@d.example  app"),
        format!("groups {vip}  app"),
    ];
    want.sort();
    assert_eq!(e.outbox(), want);
    // With the date of the decision, not of the mail.
    let out = e.s.config_sync_outgoing(e.acc).unwrap();
    let entry = out.document.entry(&EntryPath::new(section::ADDRESSES, "dora@d.example")).unwrap();
    assert_eq!(entry["screening_at"], decided);
    e.clear_outbox();

    // The second mail of Dora, then another address of the domain: the rule
    // is there already.
    e.deliver(&mail("d2@d.example", "Dora <dora@d.example>", "Encore", ""));
    e.deliver(&mail("d3@d.example", "Dan <dan@d.example>", "Moi aussi", ""));
    e.deliver(&mail("f1@f.example", "Fred <fred@f.example>", "Salut", ""));
    assert!(e.outbox().is_empty(), "{:?}", e.outbox());

    // As a recipient too, and an automatic acceptance as well.
    let cc = mail("a9@a.example", "Alice <alice@a.example>", "Pour Earl", "").replace("Subject:", "Cc: earl@e.example\r\nSubject:");
    e.deliver(&cc);
    assert_eq!(e.outbox(), ["addresses earl@e.example correspondent core"]);
}

#[test]
fn acceptances_are_compared_with_the_server() {
    let mut e = env();
    e.s.config_sync_enable(e.acc).unwrap();
    e.s.add_correspondents(&["alice@a.example".into()], &[ME.into()]).unwrap();
    // On the server and here, accepted by each Mac on its own: the same.
    let c = e.s.config_sync_compare(e.acc, &acceptance("alice@a.example", "bob")).unwrap();
    assert!(c.differences.is_empty(), "{:?}", c.differences);
    // Waiting to leave; then lost.
    let why = |e: &mut Env, doc: &Document| -> Vec<String> {
        e.s.config_sync_compare(e.acc, doc).unwrap().differences.into_iter().map(|d| format!("{} {}", d.key, d.why)).collect()
    };
    assert_eq!(why(&mut e, &Document::new()), ["alice@a.example outbox"]);
    e.clear_outbox();
    assert_eq!(why(&mut e, &Document::new()), ["alice@a.example not_sent"]);
    // Only on the server: not applied.
    let mut server = acceptance("alice@a.example", "bob");
    nm_sync::merge::merge(&mut server, &acceptance("z@a.example", "bob"));
    assert_eq!(why(&mut e, &server), ["z@a.example not_applied"]);
}

#[test]
fn tags_groups_members_titles_and_roles_are_queued() {
    let mut e = env();
    e.s.config_sync_enable(e.acc).unwrap();
    e.clear_outbox();
    let thread = e.thread_of(1);
    e.s.tag_thread(thread, "Client", false, Source::App).unwrap();
    e.s.set_group_member("VIP", Some("alice@a.example"), None, false, &[ME.to_string()], Source::App).unwrap();
    // A group whose members were never seen here stays private.
    e.s.set_group_member("Famille", Some("cousin@family.example"), None, false, &[ME.to_string()], Source::App).unwrap();
    e.s.rename_thread(thread, Some("Payer la facture"), Source::App).unwrap();
    e.s.set_folder_roles(e.acc, &[RoleAssignment { path: "archive".into(), delimiter: None, role: Some(FolderRole::Banned) }], Source::App)
        .unwrap();
    let vip = e.text("SELECT sync_key FROM contact_group WHERE name = 'VIP'").unwrap();
    let mut want = vec![
        "folder_roles archive  app".to_string(),
        "folder_roles banned  app".to_string(),
        format!("group_members {vip} alice@a.example  app"),
        format!("groups {vip}  app"),
        "tags Client  app".to_string(),
        "thread_titles a1@a.example  app".to_string(),
    ];
    want.sort();
    assert_eq!(e.outbox(), want);
}

#[test]
fn enabling_queues_the_past_choices_and_acceptances() {
    let mut e = env();
    e.s.set_address_screening("alice@a.example", Some(ScreeningTarget::Newsletter), Source::App).unwrap();
    e.s.conn()
        .execute("UPDATE address SET screening_target = 'inbox', date_screening_modified = 0, modified_by = 'core' WHERE addr = ?1", [ME])
        .unwrap();
    e.s.config_sync_enable(e.acc).unwrap();
    let out = e.outbox();
    assert!(out.contains(&"addresses alice@a.example screening app".to_string()), "{out:?}");
    assert_eq!(out.iter().filter(|l| l.contains(ME)).collect::<Vec<_>>(), [&format!("addresses {ME} correspondent core")], "{out:?}");
    // The roles proposed at the account's creation are automatic (date 0).
    assert!(!out.iter().any(|l| l.starts_with("folder_roles")), "{out:?}");
}

#[test]
fn a_send_reads_current_values_and_removes_only_what_did_not_change() {
    let mut e = env();
    e.s.config_sync_enable(e.acc).unwrap();
    e.clear_outbox();
    e.s.set_address_screening("alice@a.example", Some(ScreeningTarget::Newsletter), Source::App).unwrap();
    e.s.set_address_screening("alice@a.example", Some(ScreeningTarget::Paperwork), Source::App).unwrap();
    let thread = e.thread_of(1);
    e.s.rename_thread(thread, Some("Payer"), Source::App).unwrap();
    let out = e.s.config_sync_outgoing(e.acc).unwrap();
    assert_eq!(out.rows.len(), 2);
    let entry = out.document.entry(&EntryPath::new(section::ADDRESSES, "alice@a.example")).unwrap();
    assert_eq!(entry["screening"], "paperwork");
    assert_eq!(entry["screening_by"], "app");
    assert!(entry.get("screening_author").is_none());
    let title = out.document.entry(&EntryPath::new(section::THREAD_TITLES, "a1@a.example")).unwrap();
    assert_eq!(title["value"], json!({"title": "Payer"}));
    // Changed again while the message was on its way: stays queued.
    e.s.set_address_screening("alice@a.example", Some(ScreeningTarget::Inbox), Source::App).unwrap();
    assert_eq!(e.s.config_sync_sent(e.acc, &out.rows).unwrap(), 1);
    assert_eq!(e.outbox(), ["addresses alice@a.example screening app"]);
}

#[test]
fn a_first_decision_undone_leaves_as_a_tombstone() {
    let mut e = env();
    e.s.config_sync_enable(e.acc).unwrap();
    e.clear_outbox();
    let o = e.s.set_address_screening("alice@a.example", Some(ScreeningTarget::Banned), Source::App).unwrap();
    e.s.undo(&o.undo.unwrap(), Source::App).unwrap();
    assert_eq!(e.screening("alice@a.example"), (None, None));
    let out = e.s.config_sync_outgoing(e.acc).unwrap();
    let entry = out.document.entry(&EntryPath::new(section::ADDRESSES, "alice@a.example")).unwrap();
    assert_eq!(entry["screening"], Value::Null);
    assert!(entry["screening_at"].as_i64().unwrap() > PAST);
}

#[test]
fn a_received_entry_wins_only_when_newer() {
    let mut e = env();
    e.s.config_sync_enable(e.acc).unwrap();
    e.s.set_address_screening("alice@a.example", Some(ScreeningTarget::Newsletter), Source::App).unwrap();
    let (_, mine) = e.screening("alice@a.example");
    let mine = mine.unwrap();
    // Older: ignored.
    let a = e.apply(&decision("alice@a.example", Some("banned"), mine - 10, "bob"));
    assert_eq!((a.applied, e.screening("alice@a.example").0.as_deref()), (0, Some("newsletter")));
    // Same date, smaller value ("banned" < "newsletter"): ignored; greater: wins.
    e.apply(&decision("alice@a.example", Some("banned"), mine, "bob"));
    assert_eq!(e.screening("alice@a.example").0.as_deref(), Some("newsletter"));
    e.apply(&decision("alice@a.example", Some("paperwork"), mine, "bob"));
    assert_eq!(e.screening("alice@a.example").0.as_deref(), Some("paperwork"));
    // Newer tombstone: the decision goes, the date stays.
    let a = e.apply(&decision("alice@a.example", None, LATER, "bob"));
    assert_eq!(a.applied, 1);
    assert_eq!(e.screening("alice@a.example"), (None, Some(LATER)));
    // The local change waiting to be sent was superseded: not published.
    assert!(!e.outbox().iter().any(|l| l.starts_with("addresses alice")), "{:?}", e.outbox());
}

#[test]
fn an_unknown_address_is_created_and_the_change_journaled_with_its_author() {
    let mut e = env();
    let a = e.apply(&decision("New@Café.example", Some("banned"), PAST, "bob"));
    assert_eq!(a.applied, 1);
    assert!(a.contacts);
    assert_eq!(a.new_authors, ["bob"]);
    // Stored as the headers will carry it, punycode.
    assert_eq!(e.screening("new@xn--caf-dma.example"), (Some("banned".into()), Some(PAST)));
    let (by, author, detail): (String, Option<String>, String) = e
        .s
        .conn()
        .query_row("SELECT created_by, author, detail FROM audit_log ORDER BY id DESC LIMIT 1", [], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .unwrap();
    assert_eq!((by.as_str(), author.as_deref()), ("config_sync", Some("bob")));
    let detail: Value = serde_json::from_str(&detail).unwrap();
    assert_eq!(detail["after"], "banned");
    assert_eq!(detail["sync"]["by"], "app");
    // Seen once: not new any more.
    assert!(e.apply(&decision("x@a.example", Some("inbox"), PAST, "bob")).new_authors.is_empty());
    assert!(e.apply(&decision("y@a.example", Some("inbox"), PAST, "me-mac")).new_authors.is_empty());
}

#[test]
fn a_refused_author_is_skipped_until_accepted_again() {
    let mut e = env();
    e.s.config_sync_enable(e.acc).unwrap();
    e.apply(&decision("x@a.example", Some("inbox"), PAST, "bob"));
    assert!(e.s.set_sync_author_refused(e.acc, "bob", true).unwrap());
    e.s.conn().execute("UPDATE config_sync_state SET applied = '[1,2]'", []).unwrap();
    let a = e.apply(&decision("alice@a.example", Some("banned"), LATER, "bob"));
    assert_eq!((a.applied, a.refused), (0, 1));
    assert_eq!(e.screening("alice@a.example").0, None);
    let authors = e.s.list_sync_authors(e.acc).unwrap();
    assert!(authors[0].date_refused.is_some());
    // Accepting again makes the next read go over the whole folder.
    e.s.set_sync_author_refused(e.acc, "bob", false).unwrap();
    assert_eq!(e.text("SELECT applied FROM config_sync_state").as_deref(), Some("[]"));
    assert_eq!(e.apply(&decision("alice@a.example", Some("banned"), LATER, "bob")).applied, 1);
}

#[test]
fn reverting_an_author_puts_back_what_nobody_changed_since() {
    let mut e = env();
    e.s.config_sync_enable(e.acc).unwrap();
    e.s.set_address_screening("alice@a.example", Some(ScreeningTarget::Newsletter), Source::App).unwrap();
    let mut doc = decision("alice@a.example", Some("banned"), LATER, "bob");
    doc.set_attribute(section::ADDRESSES, "x@a.example", "screening", json!("banned"), LATER, "app", Some("bob"));
    e.apply(&doc);
    // Changed by the user since: stays.
    e.s.set_address_screening("x@a.example", Some(ScreeningTarget::Inbox), Source::App).unwrap();
    e.clear_outbox();
    let (n, _) = e.s.revert_sync_author(e.acc, "bob", Source::App).unwrap();
    assert_eq!(n, 1);
    let (target, at) = e.screening("alice@a.example");
    assert_eq!(target.as_deref(), Some("newsletter"));
    assert!(at.unwrap() > LATER, "a revert is a new change, dated as one");
    assert_eq!(e.screening("x@a.example").0.as_deref(), Some("inbox"));
    // A local change: published.
    assert_eq!(e.outbox(), ["addresses alice@a.example screening app"]);
}

#[test]
fn a_role_waits_for_its_folder() {
    let mut e = env();
    let mut doc = Document::new();
    doc.set_block(&EntryPath::new(section::FOLDER_ROLES, "paperwork"), Some(json!({"path": "Papiers"})), PAST, "app", Some("bob"));
    let a = e.apply(&doc);
    assert_eq!((a.applied, a.pending), (0, 1));
    let listed = ListedFolder { path: "Papiers".into(), delimiter: Some("/".into()), proposed_role: None, uidvalidity: Some(99) };
    let mut all: Vec<ListedFolder> = e
        .s
        .conn()
        .prepare("SELECT path FROM folder WHERE account_id = 1")
        .unwrap()
        .query_map([], |r| r.get::<_, String>(0))
        .unwrap()
        .map(|p| ListedFolder { path: p.unwrap(), delimiter: Some("/".into()), proposed_role: None, uidvalidity: Some(1) })
        .collect();
    all.push(listed);
    e.s.sync_folder_list(e.acc, &all).unwrap();
    let a = e.s.apply_config_sync_pending(e.acc).unwrap();
    assert_eq!((a.applied, a.pending), (1, 0));
    assert!(a.changes.accounts.contains(&e.acc));
    assert_eq!(e.text("SELECT role FROM folder WHERE path = 'Papiers'").as_deref(), Some("paperwork"));
    assert_eq!(e.int("SELECT count(*) FROM config_sync_pending"), 0);
}

#[test]
fn a_role_moves_from_the_folder_that_had_it() {
    let mut e = env();
    let mut doc = Document::new();
    doc.set_block(&EntryPath::new(section::FOLDER_ROLES, "archive"), Some(json!({"path": "newsletter"})), LATER, "app", Some("bob"));
    e.apply(&doc);
    assert_eq!(e.text("SELECT role FROM folder WHERE path = 'archive'"), None);
    assert_eq!(e.text("SELECT role FROM folder WHERE path = 'newsletter'").as_deref(), Some("archive"));
}

#[test]
fn a_title_waits_for_its_conversation_then_finds_it_by_references() {
    let mut e = env();
    let title = |t: &str, at: i64| {
        let mut doc = Document::new();
        doc.set_block(&EntryPath::new(section::THREAD_TITLES, "gone@b.example"), Some(json!({"title": t})), at, "app", Some("bob"));
        doc
    };
    assert_eq!(e.apply(&title("Payer la facture", PAST)).pending, 1);
    // An older entry of the same key does not replace the one waiting.
    e.apply(&title("Ancien titre", PAST - 1));
    assert_eq!(e.int("SELECT count(*) FROM config_sync_pending"), 1);
    // The keyed mail never comes, but a reply that cites it does.
    let m = e.deliver(&mail("r1@b.example", "Bob <bob@b.example>", "Re: Facture", "gone@b.example"));
    let a = e.s.apply_config_sync_pending(e.acc).unwrap();
    assert_eq!(a.applied, 1);
    let t = e.thread_of(m);
    assert_eq!(e.text(&format!("SELECT custom_subject FROM thread WHERE id = {t}")).as_deref(), Some("Payer la facture"));
    assert_eq!(e.text(&format!("SELECT custom_subject_key FROM thread WHERE id = {t}")).as_deref(), Some("gone@b.example"));
    assert_eq!(e.text(&format!("SELECT custom_subject_by FROM thread WHERE id = {t}")).as_deref(), Some("config_sync"));
    assert!(a.changes.threads.iter().any(|(id, _)| *id == t));
}

#[test]
fn received_tags_and_groups_never_take_a_name_already_used() {
    let mut e = env();
    let thread = e.thread_of(1);
    e.s.tag_thread(thread, "Client", false, Source::App).unwrap();
    e.s.set_group_member("VIP", Some("alice@a.example"), None, false, &[ME.to_string()], Source::App).unwrap();
    let mut doc = Document::new();
    doc.set_block(&EntryPath::new(section::TAGS, "client2"), Some(json!({"name": "client", "color": "#3b82f6"})), PAST, "app", Some("bob"));
    doc.set_block(&EntryPath::new(section::GROUPS, "g_00000000000000aa"), Some(json!({"name": "VIP", "position": 1})), PAST, "app", Some("bob"));
    doc.set_block(&EntryPath::member("g_00000000000000aa", "zoe@a.example"), Some(json!({"member": true})), PAST, "app", Some("bob"));
    let a = e.apply(&doc);
    assert_eq!(a.applied, 3);
    assert_eq!(e.text("SELECT name FROM tag WHERE keyword = 'client2'").as_deref(), Some("client (2)"));
    assert_eq!(e.text("SELECT color FROM tag WHERE keyword = 'client2'").as_deref(), Some("#3b82f6"));
    assert_eq!(e.text("SELECT name FROM contact_group WHERE sync_key = 'g_00000000000000aa'").as_deref(), Some("VIP (2)"));
    assert_eq!(
        e.int(
            "SELECT count(*) FROM contact_group_member gm JOIN contact_group g ON g.id = gm.group_id
              JOIN address a ON a.id = gm.address_id WHERE g.sync_key = 'g_00000000000000aa' AND a.addr = 'zoe@a.example'"
        ),
        1
    );
    // A tombstone removes the member, then the group.
    let mut doc = Document::new();
    doc.set_block(&EntryPath::member("g_00000000000000aa", "zoe@a.example"), None, PAST + 1, "app", Some("bob"));
    doc.set_block(&EntryPath::new(section::GROUPS, "g_00000000000000aa"), None, PAST + 1, "app", Some("bob"));
    e.apply(&doc);
    assert_eq!(e.int("SELECT count(*) FROM contact_group WHERE sync_key = 'g_00000000000000aa' AND date_deleted IS NULL"), 0);
    assert_eq!(e.int("SELECT count(*) FROM contact_group_member WHERE date_removed IS NOT NULL"), 1);
}

#[test]
fn a_member_of_an_unknown_group_waits() {
    let mut e = env();
    let mut doc = Document::new();
    doc.set_block(&EntryPath::member("g_00000000000000bb", "zoe@a.example"), Some(json!({"member": true})), PAST, "app", Some("bob"));
    assert_eq!(e.apply(&doc).pending, 1);
    let mut doc = Document::new();
    doc.set_block(&EntryPath::new(section::GROUPS, "g_00000000000000bb"), Some(json!({"name": "Club"})), PAST, "app", Some("bob"));
    e.apply(&doc);
    assert_eq!(e.s.apply_config_sync_pending(e.acc).unwrap().applied, 1);
}

#[test]
fn disabling_forgets_the_queue_but_keeps_what_was_applied() {
    let mut e = env();
    e.s.config_sync_enable(e.acc).unwrap();
    e.s.set_address_screening("alice@a.example", Some(ScreeningTarget::Newsletter), Source::App).unwrap();
    e.apply(&decision("x@a.example", Some("inbox"), PAST, "bob"));
    e.s.config_sync_disable(e.acc).unwrap();
    assert!(e.outbox().is_empty());
    assert!(e.s.config_sync_accounts().unwrap().is_empty());
    assert_eq!(e.screening("x@a.example").0.as_deref(), Some("inbox"));
    assert_eq!(e.s.list_sync_authors(e.acc).unwrap().len(), 1);
    // Off: changes are no longer queued.
    e.s.set_address_screening("alice@a.example", Some(ScreeningTarget::Paperwork), Source::App).unwrap();
    assert!(e.outbox().is_empty());
}

/// The cost of the triggers and of the activation on a big mailbox
/// (`make bench`'s 100,000 conversations, made by `seed`). Run by hand:
/// `cargo test --release -p nm-store --test config_sync -- --ignored --nocapture`.
/// What to expect: a decision well under a millisecond more than without
/// the sync, a domain decision and the activation well under a second.
#[test]
#[ignore]
fn the_triggers_stay_cheap_on_a_big_mailbox() {
    use std::time::Instant;
    let mut s = Store::open_in_memory().unwrap();
    let opts = nm_store::seed::SeedOptions { threads: 100_000, seed: 7, now: PAST };
    nm_store::seed::seed(&mut s, &opts).unwrap();
    let acc: i64 = s.conn().query_row("SELECT min(id) FROM account", [], |r| r.get(0)).unwrap();
    // The busiest senders: the worst case of the "seen in the box" test.
    let busy: Vec<String> = s
        .conn()
        .prepare("SELECT a.addr FROM address a JOIN message m ON m.from_address_id = a.id GROUP BY a.id ORDER BY count(*) DESC LIMIT 50")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    let time = |s: &mut Store, label: &str| {
        let t = Instant::now();
        for (i, a) in busy.iter().enumerate() {
            let target = if i % 2 == 0 { ScreeningTarget::Newsletter } else { ScreeningTarget::Paperwork };
            s.set_address_screening(a, Some(target), Source::App).unwrap();
        }
        println!("{label}: {:?} per decision", t.elapsed() / busy.len() as u32);
    };
    time(&mut s, "sync off (cold)");
    time(&mut s, "sync off");
    let t = Instant::now();
    s.config_sync_enable(acc).unwrap();
    println!("enable: {:?}", t.elapsed());
    time(&mut s, "sync on");
    time(&mut s, "sync on, again");
    let domain = busy[0].rsplit_once('@').unwrap().1.to_string();
    let t = Instant::now();
    s.set_domain_screening(&domain, Some(ScreeningTarget::Newsletter), Source::App).unwrap();
    println!("domain decision: {:?}", t.elapsed());
    // The ingestion: one PK lookup per address, the decisions read once.
    let t = Instant::now();
    s.conn().execute("DELETE FROM config_sync_seen", []).unwrap();
    let n = s
        .conn()
        .execute(
            "INSERT INTO config_sync_seen (account_id, entity, entity_id)
             SELECT DISTINCT account_id, 'address', from_address_id FROM message WHERE account_id = ?1 AND from_address_id IS NOT NULL",
            [acc],
        )
        .unwrap();
    println!("{n} addresses first seen: {:?}", t.elapsed());
    let t = Instant::now();
    let out = s.config_sync_outgoing(acc).unwrap();
    println!("outgoing ({} entries): {:?}", out.rows.len(), t.elapsed());
}

#[test]
fn the_comparison_with_the_server_explains_each_difference() {
    let mut e = env();
    e.s.config_sync_enable(e.acc).unwrap();
    // Received from bob and applied: the same on both sides.
    let mut server = decision("alice@a.example", Some("paperwork"), PAST, "bob");
    e.apply(&server);
    // Carol is refused: her entry on the server is not applied here.
    e.apply(&decision("carol-first@a.example", Some("inbox"), PAST, "carol"));
    e.s.set_sync_author_refused(e.acc, "carol", true).unwrap();
    server.set_attribute(section::ADDRESSES, "carol-first@a.example", "screening", json!("inbox"), PAST, "app", Some("carol"));
    server.set_attribute(section::ADDRESSES, "z@a.example", "screening", json!("banned"), PAST, "app", Some("carol"));
    // A title whose conversation is not here yet: it waits.
    let title = EntryPath::new(section::THREAD_TITLES, "later@c.example");
    let mut waiting = Document::new();
    waiting.set_block(&title, Some(json!({"title": "Plus tard"})), PAST, "app", Some("bob"));
    e.apply(&waiting);
    server.set_block(&title, Some(json!({"title": "Plus tard"})), PAST, "app", Some("bob"));
    // A decision of bob this Mac never read.
    server.set_attribute(section::ADDRESSES, "x@a.example", "screening", json!("banned"), PAST + 5, "app", Some("bob"));
    // A choice of this Mac lost: not in the outbox, not on the server.
    e.deliver(&mail("d1@a.example", "Dora <dora@a.example>", "Bonjour", ""));
    e.s.set_address_screening("dora@a.example", Some(ScreeningTarget::Paperwork), Source::App).unwrap();
    e.clear_outbox();
    // A choice of this Mac waiting to leave.
    e.s.set_address_screening(ME, Some(ScreeningTarget::Inbox), Source::App).unwrap();

    let before = e.outbox();
    let c = e.s.config_sync_compare(e.acc, &server).unwrap();
    // Rolled back: the outbox is as it was.
    assert_eq!(e.outbox(), before);
    let found: Vec<(String, String)> = c.differences.iter().map(|d| (d.key.clone(), d.why.clone())).collect();
    let want = [
        // The unexplained first.
        ("dora@a.example", "not_sent"),
        ("x@a.example", "not_applied"),
        (ME, "outbox"),
        ("z@a.example", "refused"),
        ("later@c.example", "pending"),
    ];
    assert_eq!(found.len(), want.len(), "{found:?}");
    for (key, why) in want {
        assert!(found.contains(&(key.to_string(), why.to_string())), "{key} {why} not in {found:?}");
    }
    assert!(found[..2].iter().all(|(_, w)| w.starts_with("not_")), "{found:?}");
    let x = c.differences.iter().find(|d| d.key == "x@a.example").unwrap();
    assert_eq!((x.server.clone(), x.server_at, x.server_author.as_deref(), x.local.clone()), (Some(json!("banned")), Some(PAST + 5), Some("bob"), None));
    // alice, carol-first, z, the title, x on the server; dora and me here.
    assert_eq!((c.server_entries, c.local_entries), (5, 2));
}

#[test]
fn the_history_keeps_the_changes_of_one_author() {
    use nm_store::library::{HistoryFilter, HistoryGroupQuery};
    let mut e = env();
    let mut bob = decision("x@a.example", Some("inbox"), PAST, "bob");
    bob.set_attribute(section::ADDRESSES, "y@a.example", "screening", json!("inbox"), PAST, "app", Some("bob"));
    e.apply(&bob);
    e.apply(&decision("z@a.example", Some("inbox"), PAST, "carol"));
    e.s.set_address_screening("alice@a.example", Some(ScreeningTarget::Banned), Source::App).unwrap();

    let only_bob = HistoryFilter { authors: vec!["bob".into()], ..Default::default() };
    let (lines, _) = e.s.list_history_filtered(None, 50, &only_bob).unwrap();
    assert_eq!(lines.len(), 2);
    assert!(lines.iter().all(|l| l.author.as_deref() == Some("bob") && l.source == "config_sync"));
    let (all, _) = e.s.list_history_filtered(None, 50, &HistoryFilter::default()).unwrap();
    assert!(all.iter().any(|l| l.source == "app" && l.author.is_none()));

    // On the screen: bob's two lines make one group, carol's another, even
    // written in the same second by the same source.
    let (groups, _) = e.s.list_history_groups(None, 50, &HistoryGroupQuery { sources: vec!["config_sync".into()], ..Default::default() }).unwrap();
    let by: Vec<(Option<String>, i64)> = groups.iter().map(|g| (g.author.clone(), g.count)).collect();
    assert_eq!(by, [(Some("carol".into()), 1), (Some("bob".into()), 2)]);
    let (groups, _) = e.s.list_history_groups(None, 50, &HistoryGroupQuery { authors: vec!["carol".into()], ..Default::default() }).unwrap();
    assert_eq!(groups.len(), 1);
}

#[test]
fn pre_v26_titled_thread_with_null_source_enables_and_compares() {
    let mut e = env();
    let msg = e.deliver(&mail("t1@a.example", "Alice <alice@a.example>", "Hello", ""));
    let t = e.thread_of(msg);
    // Simulate a thread titled before v26 (`custom_subject_by` still NULL).
    e.s.conn()
        .execute(
            "UPDATE thread SET custom_subject = 'Old title', custom_subject_norm = 'old title',
                               custom_subject_key = 't1@a.example', date_custom_subject_modified = ?2,
                               custom_subject_by = NULL
              WHERE id = ?1",
            rusqlite::params![t, PAST],
        )
        .unwrap();
    e.s.config_sync_enable(e.acc).unwrap();
    let out = e.s.config_sync_outgoing(e.acc).unwrap();
    assert_eq!(out.document.entry(&EntryPath::new(section::THREAD_TITLES, "t1@a.example")).unwrap()["value"]["title"], "Old title");
    let c = e.s.config_sync_compare(e.acc, &Document::new()).unwrap();
    assert_eq!(c.local_entries, 1);
}

#[test]
fn received_tag_reusing_locally_deleted_tag_name_succeeds() {
    let mut e = env();
    e.s.config_sync_enable(e.acc).unwrap();
    let thread = e.thread_of(1);
    e.s.tag_thread(thread, "Urgent", false, Source::App).unwrap();
    e.s.delete_tag("Urgent", Source::App).unwrap();

    // Another Mac created a tag with a different keyword but the same name.
    let mut doc = Document::new();
    doc.set_block(&EntryPath::new(section::TAGS, "other_kw"), Some(json!({"name": "Urgent", "color": "#ff0000"})), PAST + 100, "app", Some("bob"));
    let applied = e.apply(&doc);
    assert_eq!(applied.applied, 1);
    let active: Vec<String> = e
        .s
        .conn()
        .prepare("SELECT keyword || ':' || name FROM tag WHERE account_id = ?1 AND date_deleted IS NULL")
        .unwrap()
        .query_map([e.acc], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(active, ["other_kw:Urgent"]);
}

#[test]
fn older_title_under_second_key_does_not_overwrite_newer_title() {
    let mut e = env();
    e.s.config_sync_enable(e.acc).unwrap();
    let m1 = e.deliver(&mail("k1@a.example", "Alice <alice@a.example>", "Hello", ""));
    let m2 = e.deliver(&mail("k2@a.example", "Bob <bob@a.example>", "Re: Hello", "k1@a.example"));
    let t = e.thread_of(m1);
    assert_eq!(t, e.thread_of(m2));
    // Title set under k1 at PAST + 200.
    let mut newer = Document::new();
    newer.set_block(&EntryPath::new(section::THREAD_TITLES, "k1@a.example"), Some(json!({"title": "Newer"})), PAST + 200, "app", Some("alice"));
    e.apply(&newer);

    // An older title arrives for the same thread under k2 at PAST + 100.
    let mut older = Document::new();
    older.set_block(&EntryPath::new(section::THREAD_TITLES, "k2@a.example"), Some(json!({"title": "Older"})), PAST + 100, "app", Some("bob"));
    let applied = e.apply(&older);
    assert_eq!(applied.applied, 0);
    let title: (Option<String>, Option<String>) = e
        .s
        .conn()
        .query_row("SELECT custom_subject, custom_subject_key FROM thread WHERE id = ?1", [t], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap();
    assert_eq!(title, (Some("Newer".into()), Some("k1@a.example".into())));

    // Server has both keys (as after a merge): `verify` reports zero differences.
    let mut server = newer.clone();
    nm_sync::merge::merge(&mut server, &older);
    let compared = e.s.config_sync_compare(e.acc, &server).unwrap();
    assert!(compared.differences.is_empty(), "{:?}", compared.differences);
}

#[test]
fn folder_role_tombstones_protection_and_pending_refusal_work() {
    let mut e = env();
    e.s.config_sync_enable(e.acc).unwrap();
    e.s.config_sync_folder(e.acc, "nicemailer-sync", Some("/")).unwrap();

    // A peer trying to assign a workflow role to `nicemailer-sync` is ignored.
    let mut hijack = Document::new();
    hijack.set_block(&EntryPath::new(section::FOLDER_ROLES, "archive"), Some(json!({"path": "nicemailer-sync"})), PAST + 100, "app", Some("bob"));
    assert_eq!(e.apply(&hijack).applied, 0);
    assert_eq!(e.s.config_sync_folder_path(e.acc).unwrap().as_deref(), Some("nicemailer-sync"));

    // Receiving a cleared folder role tombstone remembers its date, prevents
    // older updates from resurrecting it, matches `compare`, and can be reverted.
    let mut set_role = Document::new();
    set_role.set_block(&EntryPath::new(section::FOLDER_ROLES, "archive"), Some(json!({"path": "archive"})), PAST + 10, "app", Some("bob"));
    e.apply(&set_role);
    let mut clear_role = Document::new();
    clear_role.set_block(&EntryPath::new(section::FOLDER_ROLES, "archive"), None, PAST + 50, "app", Some("bob"));
    e.apply(&clear_role);
    // Older assignment must not resurrect it.
    let mut old_role = Document::new();
    old_role.set_block(&EntryPath::new(section::FOLDER_ROLES, "archive"), Some(json!({"path": "archive"})), PAST + 30, "app", Some("carol"));
    assert_eq!(e.apply(&old_role).applied, 0);
    assert!(e.s.config_sync_compare(e.acc, &clear_role).unwrap().differences.is_empty());
    // Reverting bob restores the archive role.
    let (reverted, _) = e.s.revert_sync_author(e.acc, "bob", Source::App).unwrap();
    assert_eq!(reverted, 1);

    // A pending entry from a later-refused author is not applied when its target appears.
    let mut pending = Document::new();
    pending.set_block(&EntryPath::new(section::THREAD_TITLES, "pending@c.example"), Some(json!({"title": "Nope"})), PAST + 60, "app", Some("carol"));
    e.apply(&pending);
    e.s.set_sync_author_refused(e.acc, "carol", true).unwrap();
    let msg = e.deliver(&mail("pending@c.example", "Carol <carol@c.example>", "Hi", ""));
    let t = e.thread_of(msg);
    let retried = e.s.apply_config_sync_pending(e.acc).unwrap();
    assert_eq!((retried.applied, retried.refused), (0, 1));
    let subj: Option<String> = e.s.conn().query_row("SELECT custom_subject FROM thread WHERE id = ?1", [t], |r| r.get(0)).unwrap();
    assert_eq!(subj, None);
}

#[test]
fn normalized_values_and_disambiguated_names_are_idempotent_and_revertible() {
    let mut e = env();
    e.s.config_sync_enable(e.acc).unwrap();
    // Create a local group "VIP" so bob's group "VIP" must be disambiguated to "VIP (2)".
    e.s.set_group_member("VIP", Some("alice@a.example"), None, false, &[ME.to_string()], Source::App).unwrap();
    e.clear_outbox();

    let mut doc = Document::new();
    // Group omitting `position` and with `color: null`.
    doc.set_block(&EntryPath::new(section::GROUPS, "g_1111222233334444"), Some(json!({"name": "VIP", "color": null})), PAST + 10, "app", Some("bob"));
    // Unknown tag tombstone.
    doc.set_block(&EntryPath::new(section::TAGS, "never_existed"), None, PAST + 10, "app", Some("bob"));
    // `auth_policy = null`.
    doc.set_attribute(section::ADDRESSES, "alice@a.example", "auth_policy", Value::Null, PAST + 10, "app", Some("bob"));

    assert_eq!(e.apply(&doc).applied, 3);
    // Re-applying the exact same document must be a no-op (no infinite loop).
    assert_eq!(e.apply(&doc).applied, 0);
    // `compare` reports zero discrepancies for bob's three entries.
    let cmp = e.s.config_sync_compare(e.acc, &doc).unwrap();
    assert!(cmp.differences.iter().all(|d| d.why != "not_applied"), "{:?}", cmp.differences);
    // Reverting bob reverts all three entries cleanly.
    let (reverted, _) = e.s.revert_sync_author(e.acc, "bob", Source::App).unwrap();
    assert_eq!(reverted, 3);
}

#[test]
fn per_attribute_origin_prevents_drop_and_cross_account_republication() {
    let mut e = env();
    // Add a second account `work` with its own INBOX holding a mail from Alice.
    e.s.conn()
        .execute("INSERT INTO account (config_key, kind, created_by, modified_by) VALUES ('work', 'imap', 'core', 'core')", [])
        .unwrap();
    let acc2 = e.s.conn().last_insert_rowid();
    e.s.conn()
        .execute("INSERT INTO folder (account_id, path, delimiter, role, created_by, modified_by) VALUES (?1, 'INBOX', '/', 'inbox', 'imap', 'imap')", [acc2])
        .unwrap();
    let inbox2: i64 = e.s.conn().query_row("SELECT id FROM folder WHERE account_id = ?1 AND role = 'inbox'", [acc2], |r| r.get(0)).unwrap();
    let raw = mail("m2@a.example", "Alice <alice@a.example>", "Work", "");
    let written = e.raw.write(raw.as_bytes()).unwrap();
    let parsed = parse(raw.as_bytes());
    let m = NewMessage {
        account_id: acc2,
        folder_id: inbox2,
        uid: Some(1),
        date_received: PAST + 50,
        size: Some(written.size),
        modseq: None,
        flags: Flags::default(),
        auth: (nm_core::AuthResult::Pass, Some("server")),
        headers: &parsed,
    };
    let mut changes = Default::default();
    let tx = e.s.transaction().unwrap();
    e.ins.insert(&tx, &m, Some(Body { written: &written, parsed: &parsed }), &mut changes).unwrap();
    e.ins.commit(tx, &mut changes).unwrap();

    // Receive `screening` from bob on account 1.
    e.s.config_sync_enable(e.acc).unwrap();
    e.apply(&decision("alice@a.example", Some("newsletter"), PAST + 10, "bob"));
    // Locally change `sender_kind` on alice (sets `address.modified_by = 'app'`).
    let aid: i64 = e.s.conn().query_row("SELECT id FROM address WHERE addr = 'alice@a.example'", [], |r| r.get(0)).unwrap();
    e.s.set_sender_kind(aid, Some(SenderKind::Person), Source::App).unwrap();
    // Enable sync on account 2: `queue_own` must publish `sender_kind` (local)
    // and NOT republish `screening` (received via `config_sync`).
    e.s.config_sync_enable(acc2).unwrap();
    let out2 = e.s.config_sync_outgoing(acc2).unwrap();
    let entry = out2.document.entry(&EntryPath::new(section::ADDRESSES, "alice@a.example")).unwrap();
    assert_eq!(entry.get("sender_kind").and_then(Value::as_str), Some("person"));
    assert!(entry.get("screening").is_none(), "must not republish config_sync screening: {entry}");
}
