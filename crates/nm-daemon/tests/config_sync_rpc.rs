//! The configuration sync between Macs end to end
//! (`synchronisation-configuration.md`; `plan-synchronisation-configuration.md`,
//! phase 4): two or three real cores on one mailbox of the test Dovecot,
//! each playing a Mac, and a plain IMAP session playing the other clients
//! (a webmail that deletes the folder, a newer NiceMailer).
//!
//! `sync_now` makes a core read the folder and send its outbox at once,
//! whatever the timers: the tests never wait for `poll_interval_secs`.
//!
//! `#[ignore]`: needs the test servers (`make imap-up`, then
//! `make imap-test`). Each test runs on a new random user, so an empty
//! mailbox.

mod common;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use common::{Client, start_with};
use nm_proto::imap::{FetchItems, MailboxName, Security, ServerSpec, Session, Timeouts, Uids};
use serde_json::{Value, json};

const FULL: u16 = 31993;
const MINIMAL: u16 = 32993;
const FOLDER: &str = "nicemailer-sync";

fn ca() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../dev/dovecot/tls/ca.crt")
}

/// A user nobody else uses: a new, empty mailbox. Random, not from the
/// clock: tests started together would share one.
fn new_user() -> String {
    format!("c{:016x}", rand::random::<u64>())
}

/// A core on a fresh data directory, sharing its settings under `author`.
/// `[config_sync]` compacts beyond 10 updates, the smallest allowed.
fn core(dir: &Path, port: u16, user: &str, author: &str, env: &[(&str, &str)]) -> (common::Core, Client) {
    std::fs::write(
        dir.join("accounts.toml"),
        format!(
            "[accounts.dovecot]\nemail = \"{user}@example.com\"\nconfig_sync = true\nconfig_sync_author = \"{author}\"\n\
             [accounts.dovecot.imap]\nhost = \"127.0.0.1\"\nport = {port}\nsecurity = \"tls\"\nusername = \"{user}\"\nca_file = \"{}\"\n",
            ca().display()
        ),
    )
    .unwrap();
    std::fs::write(dir.join("config.toml"), "[config_sync]\ncompact_max_updates = 10\n").unwrap();
    let core = start_with(dir, env);
    let mut c = Client::connect(dir);
    c.call("set_password", json!({"account": "dovecot", "password": "nicemailer"})).unwrap();
    (core, c)
}

fn account(c: &mut Client) -> Value {
    c.call("sync_status", json!({"account": "dovecot"})).unwrap()["accounts"][0].clone()
}

/// Waits for a pass after `passes`; the configuration sync runs right
/// after the pass, before the connection goes back to "idle".
fn settled(c: &mut Client, passes: u64) -> u64 {
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        let a = account(c);
        let n = a["passes"].as_u64().unwrap_or(0);
        if n > passes && a["state"] == "idle" && a["actions_pending"] == 0 {
            return n;
        }
        assert!(Instant::now() < deadline, "not settled: {a}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// `sync_now`: a pass, a read of the folder, the send of the outbox.
fn sync(c: &mut Client) -> u64 {
    let before = account(c)["passes"].as_u64().unwrap_or(0);
    c.call("sync_now", json!({"account": "dovecot"})).unwrap();
    settled(c, before)
}

fn db(dir: &Path) -> nm_store::rusqlite::Connection {
    nm_store::rusqlite::Connection::open_with_flags(dir.join("nicemailer.db"), nm_store::rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap()
}

fn screening(dir: &Path, addr: &str) -> Option<String> {
    db(dir).query_row("SELECT screening_target FROM address WHERE addr = ?1", [addr], |r| r.get(0)).unwrap_or(None)
}

fn problem(dir: &Path) -> Option<String> {
    db(dir).query_row("SELECT problem FROM config_sync_state", [], |r| r.get(0)).unwrap_or(None)
}

fn outbox(dir: &Path) -> i64 {
    db(dir).query_row("SELECT count(*) FROM config_sync_outbox", [], |r| r.get(0)).unwrap()
}

/// Another client of the mailbox, with its own little runtime.
struct Phone {
    rt: tokio::runtime::Runtime,
    s: Session,
}

impl Phone {
    fn open(port: u16, user: &str) -> Phone {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let s = rt.block_on(async {
            let spec = ServerSpec { host: "127.0.0.1".into(), port, security: Security::Tls, ca_file: Some(ca()) };
            let mut s = Session::connect(&spec, Timeouts::default()).await.unwrap();
            s.login(user, &nm_core::secret::SecretString::new("nicemailer")).await.unwrap();
            s
        });
        Phone { rt, s }
    }

    /// A mail from `from` in the Inbox: the address is then "seen" in
    /// this mailbox, and its decisions are published there (section 6).
    fn deliver(&mut self, from: &str, id: &str) {
        let mail = format!(
            "From: {from}\r\nTo: owner@example.com\r\nSubject: Offer {id}\r\nMessage-ID: <{id}@test.nicemailer>\r\n\
             Date: Thu, 05 Nov 2026 10:00:00 +0000\r\n\r\nBody of {id}.\r\n"
        );
        self.rt.block_on(self.s.append(&MailboxName::inbox(), &[], None, mail.into_bytes())).unwrap();
    }

    fn append(&mut self, raw: Vec<u8>) {
        self.rt.block_on(self.s.append(&MailboxName::new(FOLDER), &["\\Seen"], None, raw)).unwrap();
    }

    /// The subjects in the folder, in UID order.
    fn subjects(&mut self) -> Vec<String> {
        let sel = self.rt.block_on(self.s.select(&MailboxName::new(FOLDER), None)).unwrap_or_else(|e| panic!("select {FOLDER}: {e}"));
        if sel.exists == 0 {
            return Vec::new();
        }
        let items = FetchItems { header: true, ..FetchItems::default() };
        let got = self.rt.block_on(self.s.uid_fetch(&Uids::From(1), &items)).unwrap();
        got.into_iter()
            .map(|f| {
                let h = String::from_utf8_lossy(f.header.as_deref().unwrap_or_default()).into_owned();
                h.lines().find_map(|l| l.strip_prefix("Subject: ")).unwrap_or_default().trim().to_string()
            })
            .collect()
    }

    fn folder_exists(&mut self) -> bool {
        self.rt.block_on(self.s.status(&MailboxName::new(FOLDER))).is_ok()
    }
}

/// A command sent as is to the complete server: what a webmail would do.
fn raw_command(user: &str, command: &str) {
    use std::io::Write;
    let mut child = std::process::Command::new("/usr/bin/openssl")
        .args(["s_client", "-connect", "127.0.0.1:31993", "-quiet", "-CAfile"])
        .arg(ca())
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    write!(stdin, "a LOGIN {user} nicemailer\r\nb {command}\r\nc LOGOUT\r\n").unwrap();
    drop(stdin);
    let out = child.wait_with_output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("b OK"), "{command}: {text}");
}

fn thread_of(dir: &Path, id: &str) -> i64 {
    db(dir)
        .query_row("SELECT thread_id FROM message WHERE message_id_hdr = ?1", [format!("{id}@test.nicemailer")], |r| r.get(0))
        .unwrap()
}

fn title(dir: &Path, id: &str) -> Option<String> {
    let t = thread_of(dir, id);
    db(dir).query_row("SELECT custom_subject FROM thread WHERE id = ?1", [t], |r| r.get(0)).unwrap()
}

fn decisions_titles_and_tombstones_reach_the_other_mac(port: u16) {
    let user = new_user();
    let mut phone = Phone::open(port, &user);
    phone.deliver("News <news@shop.example>", "n1");
    let (a_dir, b_dir) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (_a, mut a) = core(a_dir.path(), port, &user, "alice", &[]);
    settled(&mut a, 0);
    let (_b, mut b) = core(b_dir.path(), port, &user, "bob", &[]);
    settled(&mut b, 0);
    // The folder exists, hidden from the folder list of each Mac.
    assert!(phone.folder_exists());
    for dir in [a_dir.path(), b_dir.path()] {
        let role: String = db(dir).query_row("SELECT role FROM folder WHERE path = ?1", [FOLDER], |r| r.get(0)).unwrap();
        assert_eq!(role, "config");
        let messages: i64 = db(dir).query_row("SELECT count(*) FROM message m JOIN folder f ON f.id = m.folder_id WHERE f.path = ?1", [FOLDER], |r| r.get(0)).unwrap();
        assert_eq!(messages, 0, "no message rows for the folder");
    }

    // A decision on A reaches B, signed by A's author.
    a.call("set_address_screening", json!({"addr": "news@shop.example", "target": "newsletter"})).unwrap();
    sync(&mut a);
    assert_eq!(outbox(a_dir.path()), 0, "sent");
    assert!(phone.subjects().iter().any(|s| s.ends_with("_update_alice")), "{:?}", phone.subjects());
    sync(&mut b);
    assert_eq!(screening(b_dir.path(), "news@shop.example").as_deref(), Some("newsletter"));
    let author: String = db(b_dir.path())
        .query_row("SELECT author FROM audit_log WHERE created_by = 'config_sync' ORDER BY id DESC LIMIT 1", [], |r| r.get(0))
        .unwrap();
    assert_eq!(author, "alice");
    // Applying sent nothing back.
    assert_eq!(outbox(b_dir.path()), 0);

    // A title, then a decision taken away: the tombstone travels.
    a.call("rename_thread", json!({"thread_id": thread_of(a_dir.path(), "n1"), "title": "Promo à suivre"})).unwrap();
    a.call("set_address_screening", json!({"addr": "news@shop.example", "target": null})).unwrap();
    sync(&mut a);
    sync(&mut b);
    assert_eq!(title(b_dir.path(), "n1").as_deref(), Some("Promo à suivre"));
    assert_eq!(screening(b_dir.path(), "news@shop.example"), None);

    // And back: B's change reaches A.
    b.call("set_address_screening", json!({"addr": "news@shop.example", "target": "banned"})).unwrap();
    sync(&mut b);
    sync(&mut a);
    assert_eq!(screening(a_dir.path(), "news@shop.example").as_deref(), Some("banned"));
    assert_eq!(problem(a_dir.path()), None);
    assert_eq!(problem(b_dir.path()), None);
}

#[test]
#[ignore = "needs the test servers: make imap-up, then make imap-test"]
fn decisions_titles_and_tombstones_reach_the_other_mac_on_the_complete_server() {
    decisions_titles_and_tombstones_reach_the_other_mac(FULL);
}

#[test]
#[ignore = "needs the test servers: make imap-up, then make imap-test"]
fn decisions_titles_and_tombstones_reach_the_other_mac_on_the_minimal_server() {
    decisions_titles_and_tombstones_reach_the_other_mac(MINIMAL);
}

#[test]
#[ignore = "needs the test servers: make imap-up, then make imap-test"]
fn the_updates_are_compacted_and_a_late_mac_finds_everything() {
    let user = new_user();
    let mut phone = Phone::open(FULL, &user);
    let senders: Vec<String> = (0..12).map(|i| format!("s{i}@shop.example")).collect();
    for (i, s) in senders.iter().enumerate() {
        phone.deliver(s, &format!("m{i}"));
    }
    let a_dir = tempfile::tempdir().unwrap();
    let (_a, mut a) = core(a_dir.path(), FULL, &user, "alice", &[("NICEMAILER_TEST_COMPACT_AT_ONCE", "1")]);
    settled(&mut a, 0);
    // One update per decision: twelve, more than the ten allowed.
    for s in &senders {
        a.call("set_address_screening", json!({"addr": s, "target": "paperwork"})).unwrap();
        sync(&mut a);
    }
    sync(&mut a);
    let subjects = phone.subjects();
    let updates = subjects.iter().filter(|s| s.contains("_update_")).count();
    let stocks = subjects.iter().filter(|s| s.contains("_stock_")).count();
    assert_eq!(stocks, 1, "{subjects:?}");
    assert!(updates <= 10, "compacted: {subjects:?}");

    // A Mac that comes later reads the stock and the updates left.
    let c_dir = tempfile::tempdir().unwrap();
    let (_c, mut c) = core(c_dir.path(), FULL, &user, "carol", &[]);
    settled(&mut c, 0);
    sync(&mut c);
    for s in &senders {
        assert_eq!(screening(c_dir.path(), s).as_deref(), Some("paperwork"), "{s}");
    }
}

#[test]
#[ignore = "needs the test servers: make imap-up, then make imap-test"]
fn the_outbox_leaves_when_the_core_stops() {
    let user = new_user();
    let mut phone = Phone::open(FULL, &user);
    phone.deliver("Bank <statements@bank.example>", "b1");
    let a_dir = tempfile::tempdir().unwrap();
    let (mut a_core, mut a) = core(a_dir.path(), FULL, &user, "alice", &[]);
    settled(&mut a, 0);
    let before = phone.subjects().len();
    // Taken just before quitting: the send waits for its quiet delay (60
    // s), but the stop does not.
    a.call("set_address_screening", json!({"addr": "statements@bank.example", "target": "paperwork"})).unwrap();
    assert_eq!(outbox(a_dir.path()), 1);
    std::process::Command::new("kill").arg(a_core.pid().to_string()).status().unwrap();
    a_core.exit_status(20);
    let subjects = phone.subjects();
    assert!(subjects.len() > before && subjects.last().unwrap().ends_with("_update_alice"), "{subjects:?}");

    let b_dir = tempfile::tempdir().unwrap();
    let (_b, mut b) = core(b_dir.path(), FULL, &user, "bob", &[]);
    settled(&mut b, 0);
    assert_eq!(screening(b_dir.path(), "statements@bank.example").as_deref(), Some("paperwork"));
}

#[test]
#[ignore = "needs the test servers: make imap-up, then make imap-test"]
fn a_mac_whose_clock_is_ahead_keeps_its_changes() {
    let user = new_user();
    let mut phone = Phone::open(FULL, &user);
    phone.deliver("News <news@shop.example>", "n1");
    let a_dir = tempfile::tempdir().unwrap();
    let (_a, mut a) = core(a_dir.path(), FULL, &user, "alice", &[("NICEMAILER_TEST_CLOCK_AHEAD", "3600")]);
    settled(&mut a, 0);
    a.call("set_address_screening", json!({"addr": "news@shop.example", "target": "newsletter"})).unwrap();
    sync(&mut a);
    // Its messages would be refused by the other Macs: deleted at once,
    // the change kept for later, the user told.
    assert!(phone.subjects().iter().all(|s| !s.contains("_alice")), "{:?}", phone.subjects());
    assert!(outbox(a_dir.path()) >= 1);
    assert_eq!(problem(a_dir.path()).as_deref(), Some("clock_ahead"));
}

#[test]
#[ignore = "needs the test servers: make imap-up, then make imap-test"]
fn a_folder_deleted_elsewhere_stops_the_sync_for_good() {
    let user = new_user();
    let mut phone = Phone::open(FULL, &user);
    phone.deliver("News <news@shop.example>", "n1");
    let a_dir = tempfile::tempdir().unwrap();
    let (_a, mut a) = core(a_dir.path(), FULL, &user, "alice", &[]);
    settled(&mut a, 0);
    assert!(phone.folder_exists());
    // Deleted from a webmail: the way to stop the sync on every Mac.
    raw_command(&user, &format!("DELETE {FOLDER}"));
    a.call("set_address_screening", json!({"addr": "news@shop.example", "target": "newsletter"})).unwrap();
    sync(&mut a);
    sync(&mut a);
    assert_eq!(problem(a_dir.path()).as_deref(), Some("folder_gone"));
    assert!(!phone.folder_exists(), "never created again");
}

#[test]
#[ignore = "needs the test servers: make imap-up, then make imap-test"]
fn foreign_unreadable_and_newer_messages_are_kept() {
    let user = new_user();
    let mut phone = Phone::open(FULL, &user);
    let a_dir = tempfile::tempdir().unwrap();
    let (_a, mut a) = core(a_dir.path(), FULL, &user, "alice", &[]);
    settled(&mut a, 0);
    // Put there by others: a mail without the header, one of ours whose
    // subject is broken, and one of a newer NiceMailer.
    phone.append(b"From: someone@example.org\r\nSubject: hello\r\n\r\nNot a setting.\r\n".to_vec());
    phone.append(b"From: NiceMailer <sync@nicemailer.invalid>\r\nSubject: broken\r\nX-NiceMailer-Config: 1\r\n\r\nx\r\n".to_vec());
    let mut doc = nm_sync::Document::new();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
    doc.set_attribute("addresses", "promo@later.example", "screening", json!("newsletter"), now - 10, "app", None);
    doc.set_attribute("addresses", "promo@later.example", "mood", json!("calm"), now - 10, "app", None);
    let subject = nm_sync::Subject::new(now - 10, nm_sync::Kind::Update, "dave");
    let raw = String::from_utf8(nm_sync::message::build(&subject, &doc)).unwrap().replace("X-NiceMailer-Config: 1\r\n", "X-NiceMailer-Config: 2\r\n");
    phone.append(raw.into_bytes());
    let before = phone.subjects();
    sync(&mut a);
    // The sections it knows apply; nothing is deleted; it says why it
    // no longer compacts.
    assert_eq!(screening(a_dir.path(), "promo@later.example").as_deref(), Some("newsletter"));
    assert_eq!(problem(a_dir.path()).as_deref(), Some("format_newer"));
    let after = phone.subjects();
    for s in ["hello", "broken", "_update_dave"] {
        assert!(after.iter().any(|x| x.contains(s)), "{s} kept: {after:?}");
    }
    assert!(after.len() >= before.len(), "{before:?} -> {after:?}");
}

/// A message as another Mac writes it, dated now.
fn message(kind: nm_sync::Kind, author: &str, addr: &str, target: &str) -> Vec<u8> {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
    let mut doc = nm_sync::Document::new();
    let entry_author = (kind == nm_sync::Kind::Stock).then_some(author);
    doc.set_attribute("addresses", addr, "screening", json!(target), now - 5, "app", entry_author);
    nm_sync::message::build(&nm_sync::Subject::new(now - 5, kind, author), &doc)
}

#[test]
#[ignore = "needs the test servers: make imap-up, then make imap-test"]
fn two_stocks_are_read_together_then_replaced_by_one() {
    let user = new_user();
    let mut phone = Phone::open(FULL, &user);
    let a_dir = tempfile::tempdir().unwrap();
    let (_a, mut a) = core(a_dir.path(), FULL, &user, "alice", &[("NICEMAILER_TEST_COMPACT_AT_ONCE", "1")]);
    settled(&mut a, 0);
    // Two Macs compacted at the same moment: two stocks, a normal state.
    phone.append(message(nm_sync::Kind::Stock, "bob", "one@first.example", "newsletter"));
    phone.append(message(nm_sync::Kind::Stock, "carol", "two@second.example", "banned"));
    sync(&mut a);
    assert_eq!(screening(a_dir.path(), "one@first.example").as_deref(), Some("newsletter"));
    assert_eq!(screening(a_dir.path(), "two@second.example").as_deref(), Some("banned"));
    // Enough updates for a compaction: one stock remains, with everything.
    for i in 0..11 {
        phone.append(message(nm_sync::Kind::Update, "bob", &format!("u{i}@third.example"), "paperwork"));
    }
    sync(&mut a);
    let subjects = phone.subjects();
    assert_eq!(subjects.iter().filter(|s| s.contains("_stock_")).count(), 1, "{subjects:?}");
    assert_eq!(subjects.iter().filter(|s| s.contains("_update_")).count(), 0, "{subjects:?}");
    let c_dir = tempfile::tempdir().unwrap();
    let (_c, mut c) = core(c_dir.path(), FULL, &user, "carol", &[]);
    settled(&mut c, 0);
    assert_eq!(screening(c_dir.path(), "one@first.example").as_deref(), Some("newsletter"));
    assert_eq!(screening(c_dir.path(), "two@second.example").as_deref(), Some("banned"));
    assert_eq!(screening(c_dir.path(), "u10@third.example").as_deref(), Some("paperwork"));
}

#[test]
#[ignore = "needs the test servers: make imap-up, then make imap-test"]
fn a_new_uidvalidity_reads_the_folder_again() {
    let user = new_user();
    let mut phone = Phone::open(FULL, &user);
    let a_dir = tempfile::tempdir().unwrap();
    let (_a, mut a) = core(a_dir.path(), FULL, &user, "alice", &[]);
    settled(&mut a, 0);
    let before: i64 = db(a_dir.path()).query_row("SELECT uidvalidity FROM config_sync_state", [], |r| r.get(0)).unwrap();
    // The folder deleted and made again between two reads: new UIDs, the
    // UIDs already applied mean nothing any more.
    raw_command(&user, &format!("DELETE {FOLDER}"));
    raw_command(&user, &format!("CREATE {FOLDER}"));
    phone.append(message(nm_sync::Kind::Stock, "bob", "back@again.example", "inbox"));
    sync(&mut a);
    let after: i64 = db(a_dir.path()).query_row("SELECT uidvalidity FROM config_sync_state", [], |r| r.get(0)).unwrap();
    assert_ne!(before, after);
    assert_eq!(screening(a_dir.path(), "back@again.example").as_deref(), Some("inbox"));
    assert_eq!(problem(a_dir.path()), None);
}
