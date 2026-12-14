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

// --- Adding an account, turning the sharing on and off (phase 5) ---

/// A core with no account yet: the user adds one from the app.
fn empty_core(dir: &Path) -> (common::Core, Client) {
    std::fs::write(dir.join("accounts.toml"), "").unwrap();
    common::write_config(dir, "[config_sync]\ncompact_max_updates = 10\n");
    let core = start_with(dir, &[]);
    let c = Client::connect(dir);
    (core, c)
}

fn imap(port: u16, user: &str) -> Value {
    json!({ "host": "127.0.0.1", "port": port, "security": "tls", "username": user, "ca_file": ca().display().to_string() })
}

impl Phone {
    /// A mail the owner sent to `to`, in Sent: `to` is a correspondent,
    /// whom `add_account` accepts automatically.
    fn sent(&mut self, to: &str, id: &str) {
        let _ = self.rt.block_on(self.s.create(&MailboxName::new("Sent")));
        let mail = format!(
            "From: owner@example.com\r\nTo: {to}\r\nSubject: Re {id}\r\nMessage-ID: <{id}@test.nicemailer>\r\n\
             Date: Thu, 05 Nov 2026 10:00:00 +0000\r\n\r\nBody of {id}.\r\n"
        );
        self.rt.block_on(self.s.append(&MailboxName::new("Sent"), &["\\Seen"], None, mail.into_bytes())).unwrap();
    }

    fn in_folder(&mut self, folder: &str, id: &str) -> bool {
        self.rt.block_on(self.s.examine(&MailboxName::new(folder), None)).unwrap();
        let key = nm_proto::imap::SearchKey::Header("Message-ID".into(), format!("<{id}@test.nicemailer>"));
        !self.rt.block_on(self.s.uid_search(&key)).unwrap().is_empty()
    }

    fn folders(&mut self) -> Vec<String> {
        self.rt.block_on(self.s.list()).unwrap().into_iter().map(|e| e.name.name).collect()
    }
}

#[test]
#[ignore = "needs the test servers: make imap-up, then make imap-test"]
fn a_new_mac_on_a_shared_mailbox_applies_the_settings_first() {
    let user = new_user();
    let me = format!("{user}@example.com");
    let mut phone = Phone::open(FULL, &user);
    phone.deliver("News <news@shop.example>", "n1");
    // The owner once wrote to the shop: a correspondent, accepted
    // automatically at the import, unless a decision says otherwise.
    phone.sent("news@shop.example", "s1");
    phone.sent("partner@firm.example", "s2");

    // Mac A shares the mailbox; its user decided, and gave Todo a folder
    // of their own.
    let a_dir = tempfile::tempdir().unwrap();
    let (_a, mut a) = core(a_dir.path(), FULL, &user, "alice", &[]);
    settled(&mut a, 0);
    a.call("set_folder_roles", json!({"account": "dovecot", "roles": {"todo": "Suivi"}, "create_missing": true})).unwrap();
    a.call("set_address_screening", json!({"addr": "news@shop.example", "target": "newsletter"})).unwrap();
    a.call("set_address_screening", json!({"addr": "partner@firm.example", "target": "paperwork"})).unwrap();
    sync(&mut a);
    assert_eq!(outbox(a_dir.path()), 0);
    let before = phone.subjects();

    // Mac B: the import screen says the mailbox is shared, by whom, and
    // proposes A's folder for Todo.
    let b_dir = tempfile::tempdir().unwrap();
    let (_b, mut b) = empty_core(b_dir.path());
    let r = b.call("test_account", json!({"email": me, "imap": imap(FULL, &user), "password": "nicemailer"})).unwrap();
    assert_eq!(r["shared"]["authors"], json!(["alice"]), "{r:#}");
    assert!(r["shared"]["entries"].as_u64().unwrap() >= 3, "{r:#}");
    let todo = r["roles"].as_array().unwrap().iter().find(|p| p["role"] == "todo").cloned().unwrap();
    assert_eq!((todo["path"].as_str(), todo["exists"].as_bool()), (Some("Suivi"), Some(true)), "{r:#}");
    assert_eq!(phone.subjects(), before, "test_account writes nothing");

    // Without an author name, the account is refused, nothing written.
    let params = json!({"key": "dovecot", "email": me, "imap": imap(FULL, &user), "password": "nicemailer", "uidnext": r["inbox_uidnext"]});
    let e = b.call("add_account", params.clone()).unwrap_err();
    assert_eq!(e["data"]["reason"], "config_sync_author_missing", "{e}");
    assert_eq!(std::fs::read_to_string(b_dir.path().join("accounts.toml")).unwrap(), "");

    // A mail of the partner arrives while the screen is open: B screens it
    // with A's decision, never into the Quarantine.
    phone.deliver("Partner <partner@firm.example>", "p1");
    let mut params = params;
    params["config_sync_author"] = json!("bob");
    let res = b.call("add_account", params).unwrap();
    assert_eq!(res["config_sync"], true, "{res:#}");
    // The two decisions and the role Todo: the screen showed A's folder,
    // kept as is, so A's role wins over B's automatic one.
    assert_eq!(res["shared_applied"], 3, "{res:#}");
    assert_eq!(res["correspondents"], 0, "both correspondents were decided by A: {res:#}");
    assert_eq!(res["roles"]["todo"], "Suivi", "{res:#}");
    let created: Vec<&str> = res["created"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
    assert!(!created.contains(&"Todo"), "no second Todo folder: {created:?}");
    let file = std::fs::read_to_string(b_dir.path().join("accounts.toml")).unwrap();
    assert!(file.contains("config_sync = true") && file.contains("config_sync_author = \"bob\""), "{file}");
    settled(&mut b, 0);

    // A's decisions won over B's automatic acceptance of correspondents.
    assert_eq!(screening(b_dir.path(), "news@shop.example").as_deref(), Some("newsletter"));
    assert_eq!(screening(b_dir.path(), "partner@firm.example").as_deref(), Some("paperwork"));
    assert!(!phone.in_folder("Quarantine", "p1"), "a decided sender is not quarantined");
    assert!(!phone.folders().iter().any(|f| f == "Todo"), "{:?}", phone.folders());
    let (by, author): (String, String) = db(b_dir.path())
        .query_row(
            "SELECT modified_by, (SELECT author FROM audit_log WHERE entity = 'folder' AND entity_id = folder.id AND action = 'role' ORDER BY id DESC LIMIT 1)
               FROM folder WHERE role = 'todo'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((by.as_str(), author.as_str()), ("config_sync", "alice"));
    // The read was recorded: B wrote no first stock, and nothing back.
    sync(&mut b);
    let after = phone.subjects();
    assert!(!after.iter().any(|s| s.ends_with("_bob")), "B had nothing of its own to send: {after:?}");
    assert_eq!(outbox(b_dir.path()), 0);
    assert_eq!(problem(b_dir.path()), None);

    // And B is a Mac like the others: its next decision reaches A.
    b.call("set_address_screening", json!({"addr": "news@shop.example", "target": "banned"})).unwrap();
    sync(&mut b);
    sync(&mut a);
    assert_eq!(screening(a_dir.path(), "news@shop.example").as_deref(), Some("banned"));
}

/// Someone accepted by Mac A for a reason Mac B cannot see (the user wrote
/// to them from an archive imported on A only), and a decision taken on A
/// before the address ever wrote to the mailbox: both reach B.
#[test]
#[ignore = "needs the test servers: make imap-up, then make imap-test"]
fn acceptances_and_earlier_decisions_reach_the_other_mac() {
    let user = new_user();
    let mut phone = Phone::open(FULL, &user);
    phone.deliver("Friend <friend@home.example>", "f1");
    let (a_dir, b_dir) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (_a, mut a) = core(a_dir.path(), FULL, &user, "alice", &[]);
    settled(&mut a, 0);
    assert_eq!(screening(a_dir.path(), "friend@home.example"), None);

    // The archive: one mail the owner once sent to their friend.
    let mbox = a_dir.path().join("old.mbox");
    std::fs::write(
        &mbox,
        "From owner@old.example Thu Nov  5 10:00:00 2020\nFrom: owner@old.example\nTo: friend@home.example\nSubject: Hello\n\
         Message-ID: <old1@test.nicemailer>\nDate: Thu, 05 Nov 2020 10:00:00 +0000\n\nHello.\n",
    )
    .unwrap();
    a.call("import_mbox", json!({"path": mbox.to_str().unwrap(), "account": "old", "address": "owner@old.example"})).unwrap();
    eventually("the archive's correspondent is accepted", || screening(a_dir.path(), "friend@home.example").as_deref() == Some("inbox"));
    // Never seen in the mailbox: A keeps it for itself.
    a.call("set_address_screening", json!({"addr": "bank@later.example", "target": "paperwork"})).unwrap();
    assert_eq!(outbox(a_dir.path()), 1, "the friend only");
    sync(&mut a);
    assert_eq!(outbox(a_dir.path()), 0);

    let (_b, mut b) = core(b_dir.path(), FULL, &user, "bob", &[]);
    settled(&mut b, 0);
    assert_eq!(screening(b_dir.path(), "friend@home.example").as_deref(), Some("inbox"));
    assert_eq!(screening(b_dir.path(), "bank@later.example"), None);

    // The bank writes for the first time, and its decision leaves then.
    phone.deliver("Bank <bank@later.example>", "l1");
    sync(&mut a);
    sync(&mut a);
    assert_eq!(outbox(a_dir.path()), 0);
    sync(&mut b);
    assert_eq!(screening(b_dir.path(), "bank@later.example").as_deref(), Some("paperwork"));
    for c in [&mut a, &mut b] {
        let v = c.call("config_sync_verify", json!({"account": "dovecot"})).unwrap();
        assert_eq!(v["differences"], json!([]), "{v:#}");
    }
    // Nothing sent back by B.
    assert!(!phone.subjects().iter().any(|s| s.ends_with("_update_bob")), "{:?}", phone.subjects());
}

#[test]
#[ignore = "needs the test servers: make imap-up, then make imap-test"]
fn sharing_is_turned_on_then_off_from_the_account_settings() {
    let user = new_user();
    let me = format!("{user}@example.com");
    let mut phone = Phone::open(FULL, &user);
    phone.deliver("Bank <statements@bank.example>", "b1");
    let dir = tempfile::tempdir().unwrap();
    let (_core, mut c) = empty_core(dir.path());
    let r = c.call("test_account", json!({"email": me, "imap": imap(FULL, &user), "password": "nicemailer"})).unwrap();
    assert!(r["shared"].is_null(), "a mailbox not shared yet: {r:#}");
    let res = c
        .call("add_account", json!({"key": "dovecot", "email": me, "imap": imap(FULL, &user), "password": "nicemailer", "uidnext": r["inbox_uidnext"]}))
        .unwrap();
    assert_eq!(res["config_sync"], false);
    settled(&mut c, 0);
    // A decision taken before the sharing: published by the first stock.
    c.call("set_address_screening", json!({"addr": "statements@bank.example", "target": "paperwork"})).unwrap();
    assert!(!phone.folder_exists());

    // Without a name, turning it on is refused.
    let e = c.call("update_account", json!({"account": "dovecot", "config_sync": true})).unwrap_err();
    assert_eq!(e["data"]["reason"], "config_sync_author_missing", "{e}");
    let u = c.call("update_account", json!({"account": "dovecot", "config_sync": true, "config_sync_author": "alice"})).unwrap();
    assert_eq!(u["config_sync"], true);
    // The worker restarts with the file, creates the folder and writes a
    // stock first.
    let deadline = Instant::now() + Duration::from_secs(60);
    while !phone.folder_exists() || !phone.subjects().iter().any(|s| s.ends_with("_stock_alice")) {
        assert!(Instant::now() < deadline, "no stock");
        std::thread::sleep(Duration::from_millis(200));
    }
    let other = tempfile::tempdir().unwrap();
    let (_o, mut o) = core(other.path(), FULL, &user, "bob", &[]);
    settled(&mut o, 0);
    assert_eq!(screening(other.path(), "statements@bank.example").as_deref(), Some("paperwork"));

    // Turned off: the name stays in the file, changes stop leaving.
    let u = c.call("update_account", json!({"account": "dovecot", "config_sync": false})).unwrap();
    assert_eq!(u["config_sync"], false);
    let file = std::fs::read_to_string(dir.path().join("accounts.toml")).unwrap();
    assert!(file.contains("config_sync = false") && file.contains("config_sync_author = \"alice\""), "{file}");
    let deadline = Instant::now() + Duration::from_secs(30);
    while db(dir.path()).query_row("SELECT count(*) FROM config_sync_state", [], |r| r.get::<_, i64>(0)).unwrap() > 0 {
        assert!(Instant::now() < deadline, "still on");
        std::thread::sleep(Duration::from_millis(200));
    }
    let before = phone.subjects();
    c.call("set_address_screening", json!({"addr": "statements@bank.example", "target": "banned"})).unwrap();
    assert_eq!(outbox(dir.path()), 0, "nothing queued once off");
    sync(&mut c);
    assert_eq!(phone.subjects(), before);
    assert!(phone.folder_exists(), "the folder stays for the others");
}

/// Waits until `f` holds, polling the database; panics after 60 s.
fn eventually(what: &str, mut f: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !f() {
        assert!(Instant::now() < deadline, "never: {what}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Phase 6 of the plan: the methods of the contract. A new author is
/// announced; refused, its changes stop applying; its past changes put
/// back; accepted again, the folder is read again and they apply; the
/// verification explains each difference.
#[test]
#[ignore = "needs the test servers: make imap-up, then make imap-test"]
fn authors_are_announced_refused_reverted_accepted_and_the_folder_verified() {
    let user = new_user();
    let mut phone = Phone::open(FULL, &user);
    phone.deliver("News <news@shop.example>", "n1");
    phone.deliver("Promo <promo@shop.example>", "p1");
    let (a_dir, b_dir) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (_a, mut a) = core(a_dir.path(), FULL, &user, "alice", &[]);
    settled(&mut a, 0);
    let (_b, mut b) = core(b_dir.path(), FULL, &user, "bob", &[]);
    settled(&mut b, 0);
    let mut events = Client::connect(b_dir.path());
    events.call("subscribe", json!({})).unwrap();

    // Alice's first change: B announces her.
    a.call("set_address_screening", json!({"addr": "news@shop.example", "target": "newsletter"})).unwrap();
    sync(&mut a);
    sync(&mut b);
    let e = events.event("ConfigSyncNewAuthor", 30);
    assert_eq!(e["author"], "alice");
    let st = b.call("config_sync_status", json!({"account": "dovecot"})).unwrap()["accounts"][0].clone();
    assert_eq!((st["author"].as_str(), st["folder"].as_str(), st["read"].as_bool()), (Some("bob"), Some(FOLDER), Some(true)));
    assert_eq!(st["authors"].as_array().unwrap().len(), 1, "{st}");
    assert_eq!((st["authors"][0]["name"].as_str(), st["authors"][0]["refused"].is_null()), (Some("alice"), true));
    assert_eq!((st["outbox"].as_u64(), st["pending"].as_u64(), st["problem"].is_null()), (Some(0), Some(0), true));
    // Every account that shares: one here.
    assert_eq!(b.call("config_sync_status", json!({})).unwrap()["accounts"].as_array().unwrap().len(), 1);
    let v = b.call("config_sync_verify", json!({"account": "dovecot"})).unwrap();
    assert_eq!((v["ok"].as_bool(), v["differences_count"].as_u64()), (Some(true), Some(0)), "{v}");
    assert!(v["server_entries"].as_u64().unwrap() >= 1, "{v}");

    // Refused: her next change stays out of B, explained by the verification.
    let r = b.call("set_sync_author_refused", json!({"account": "dovecot", "author": "alice", "refused": true})).unwrap();
    assert_eq!(r["changed"], true);
    events.event("ConfigSyncChanged", 10);
    let r = b.call("set_sync_author_refused", json!({"account": "dovecot", "author": "alice", "refused": true})).unwrap();
    assert_eq!(r["changed"], false);
    a.call("set_address_screening", json!({"addr": "promo@shop.example", "target": "banned"})).unwrap();
    sync(&mut a);
    sync(&mut b);
    assert_eq!(screening(b_dir.path(), "promo@shop.example"), None);
    let v = b.call("config_sync_verify", json!({"account": "dovecot"})).unwrap();
    assert_eq!(v["ok"], true, "{v}");
    let d = &v["differences"][0];
    assert_eq!((d["key"].as_str(), d["why"].as_str(), d["server_author"].as_str()), (Some("promo@shop.example"), Some("refused"), Some("alice")));

    // Her past change put back: B's own change, sent to A.
    let r = b.call("revert_sync_author", json!({"account": "dovecot", "author": "alice"})).unwrap();
    assert_eq!(r["reverted"], 1);
    assert_eq!(screening(b_dir.path(), "news@shop.example"), None);
    sync(&mut b);
    sync(&mut a);
    assert_eq!(screening(a_dir.path(), "news@shop.example"), None);
    let rows: i64 = db(b_dir.path())
        .query_row("SELECT count(*) FROM audit_log WHERE created_by = 'config_sync' AND author = 'alice'", [], |r| r.get(0))
        .unwrap();
    let history = b.call("list_history", json!({"authors": ["alice"]})).unwrap();
    assert_eq!(history["items"].as_array().unwrap().len() as i64, rows);
    assert!(history["items"].as_array().unwrap().iter().all(|l| l["author"] == "alice"));

    // Accepted again: the folder is read again at once, her refused change
    // applies, without a `sync_now`.
    let r = b.call("set_sync_author_refused", json!({"account": "dovecot", "author": "alice", "refused": false})).unwrap();
    assert_eq!(r["changed"], true);
    eventually("promo banned on B", || screening(b_dir.path(), "promo@shop.example").as_deref() == Some("banned"));
    let v = b.call("config_sync_verify", json!({"account": "dovecot"})).unwrap();
    assert_eq!((v["ok"].as_bool(), v["differences_count"].as_u64()), (Some(true), Some(0)), "{v}");

    // Unknown names and accounts are refused.
    let e = b.call("revert_sync_author", json!({"account": "dovecot", "author": "nobody"})).unwrap_err();
    assert_eq!(e["data"]["reason"], "sync_author_unknown", "{e}");
    let e = b.call("set_sync_author_refused", json!({"account": "nope", "author": "alice", "refused": true})).unwrap_err();
    assert_eq!(e["data"]["reason"], "account_not_synchronized", "{e}");
}

/// The methods of the shared settings refuse an account that does not
/// share them.
#[test]
#[ignore = "needs the test servers: make imap-up, then make imap-test"]
fn an_account_that_does_not_share_is_refused() {
    let user = new_user();
    let dir = tempfile::tempdir().unwrap();
    let (_c, mut c) = core(dir.path(), FULL, &user, "alice", &[]);
    settled(&mut c, 0);
    c.call("update_account", json!({"account": "dovecot", "config_sync": false})).unwrap();
    eventually("sharing off", || {
        c.call("config_sync_status", json!({})).unwrap()["accounts"].as_array().is_some_and(|a| a.is_empty())
    });
    for (method, params) in [
        ("config_sync_status", json!({"account": "dovecot"})),
        ("config_sync_verify", json!({"account": "dovecot"})),
        ("revert_sync_author", json!({"account": "dovecot", "author": "bob"})),
    ] {
        let e = c.call(method, params).unwrap_err();
        assert_eq!(e["data"]["reason"], "config_sync_off", "{method}: {e}");
    }
}
