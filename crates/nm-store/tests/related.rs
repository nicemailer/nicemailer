//! The conversations of other accounts linked to a conversation
//! (`related.rs`; `ui.md`, "Conversation suivie dans un autre compte").
//!
//! The mails go through the real insertion, so the threading runs as in
//! the core: the tests check both that the two accounts keep their own
//! conversations, and that each one names the other.

use nm_api::RelatedPosition;
use nm_core::Source;
use nm_store::ChangeSet;
use nm_store::ingest::parse_headers;
use nm_store::insert::{Flags, Inserter, NewMessage};
use nm_store::{Store, rusqlite};

/// A database with the accounts asked for, each with the folders used.
struct Env {
    store: Store,
    next_uid: u32,
}

impl Env {
    fn new() -> Env {
        Env { store: Store::open_in_memory().unwrap(), next_uid: 1 }
    }

    /// A new account named `key` (`kind`: `imap` or `archive`).
    fn account(&self, key: &str, kind: &str) -> i64 {
        let c = self.store.conn();
        c.execute(
            "INSERT INTO account (config_key, kind, created_by, modified_by) VALUES (?1, ?2, 'core', 'core')",
            rusqlite::params![key, kind],
        )
        .unwrap();
        c.last_insert_rowid()
    }

    /// The folder of `role` in `account`, created the first time.
    fn folder(&self, account: i64, role: &str) -> i64 {
        let c = self.store.conn();
        c.execute(
            "INSERT OR IGNORE INTO folder (account_id, path, delimiter, role, created_by, modified_by)
             VALUES (?1, ?2, '/', ?2, 'core', 'core')",
            rusqlite::params![account, role],
        )
        .unwrap();
        c.query_row("SELECT id FROM folder WHERE account_id = ?1 AND role = ?2", rusqlite::params![account, role], |r| r.get(0))
            .unwrap()
    }

    /// A mail from its headers, in the folder `role` of `account`, received
    /// at `date`; `refs` is its `References` header (empty: none). Returns
    /// its id.
    fn mail(&mut self, account: i64, role: &str, date: i64, msgid: &str, from: &str, refs: &str) -> i64 {
        let folder = self.folder(account, role);
        let refs = if refs.is_empty() { String::new() } else { format!("References: {refs}\r\nIn-Reply-To: {}\r\n", refs.split(' ').next_back().unwrap()) };
        let raw = format!("Message-ID: <{msgid}>\r\nFrom: {from}\r\nTo: me@example.org\r\n{refs}Subject: La Palme - offre\r\n\r\n");
        let h = parse_headers(raw.as_bytes());
        let uid = self.next_uid;
        self.next_uid += 1;
        let m = NewMessage {
            account_id: account,
            folder_id: folder,
            uid: Some(uid),
            date_received: date,
            size: Some(raw.len() as u64),
            modseq: None,
            flags: Flags::default(),
            auth: (nm_core::AuthResult::Unknown, None),
            headers: &h,
        };
        let mut ins = Inserter::new(Source::Imap, None);
        let mut changes = ChangeSet::default();
        let tx = self.store.transaction().unwrap();
        let id = ins.insert(&tx, &m, None, &mut changes).unwrap();
        ins.commit(tx, &mut changes).unwrap();
        id
    }

    fn thread_of(&self, message: i64) -> i64 {
        self.store.conn().query_row("SELECT thread_id FROM message WHERE id = ?1", [message], |r| r.get(0)).unwrap()
    }

    /// `(thread_id, account_name, position)` of each related conversation.
    fn related(&self, thread: i64) -> Vec<(i64, String, RelatedPosition)> {
        self.store.related_threads(thread).unwrap().into_iter().map(|r| (r.thread_id, r.account_name, r.position)).collect()
    }
}

const MARCH: i64 = 1_773_140_000;
const JULY: i64 = 1_784_800_000;
const NOVEMBER: i64 = 1_795_700_000;

/// The case that made the feature: an exchange of March to July in an old
/// mailbox kept as an archive (`hey`), continued in November in the new
/// account (`bertes`), by a correspondent who also changed address. Each
/// account keeps its conversation; each names the other, on its side.
#[test]
fn an_exchange_moved_to_another_account_names_its_other_part() {
    let mut e = Env::new();
    let bertes = e.account("bertes", "imap");
    let hey = e.account("hey", "archive");
    let a = e.mail(hey, "archive", MARCH, "a@gmail.com", "lucille@gmail.example", "");
    let b = e.mail(hey, "archive", JULY, "b@gmail.com", "lucille@gmail.example", "<a@gmail.com>");
    let c = e.mail(bertes, "archive", NOVEMBER, "c@pm.me", "lucille@pm.example", "<a@gmail.com> <b@gmail.com>");
    let old = e.thread_of(a);
    assert_eq!(e.thread_of(b), old);
    let new = e.thread_of(c);
    assert_ne!(new, old, "one conversation per account (modele de donnees.md)");

    let r = e.store.related_threads(new).unwrap();
    assert_eq!(r.len(), 1, "{r:?}");
    let r = &r[0];
    assert_eq!((r.thread_id, r.account_id, r.account_name.as_str()), (old, hey, "hey"));
    assert_eq!(r.position, RelatedPosition::Earlier);
    assert_eq!(r.message_count, 2);
    assert_eq!((r.date_first, r.date_last), (MARCH, JULY));
    // Opened on its latest message, in its folder.
    assert_eq!((r.message_id, r.folder_id), (b, e.folder(hey, "archive")));
    assert_eq!(r.subject, "La Palme - offre");

    assert_eq!(e.related(old), vec![(new, "bertes".to_string(), RelatedPosition::Later)]);
}

/// Within one account, a new address of the correspondent changes nothing:
/// the threading reads `References`, never the sender. Nothing is related.
#[test]
fn a_new_address_of_the_correspondent_stays_in_the_same_conversation() {
    let mut e = Env::new();
    let me = e.account("perso", "imap");
    e.account("other", "imap");
    let a = e.mail(me, "inbox", MARCH, "a@gmail.com", "lucille@gmail.example", "");
    let b = e.mail(me, "inbox", NOVEMBER, "b@pm.me", "lucille@pm.example", "<a@gmail.com>");
    assert_eq!(e.thread_of(a), e.thread_of(b));
    assert!(e.related(e.thread_of(a)).is_empty());
}

/// The same mail received on two accounts is a copy: its conversation in
/// the other account brings nothing, and is not named (`related.rs`,
/// "Copies"). Once the other account holds a mail this one has not (the
/// reply arrived there), it is.
#[test]
fn a_copy_is_named_only_once_it_holds_more_mails() {
    let mut e = Env::new();
    let one = e.account("one", "imap");
    let two = e.account("two", "imap");
    let a1 = e.mail(one, "inbox", MARCH, "same@x.org", "bob@x.org", "");
    let a2 = e.mail(two, "inbox", MARCH + 5, "same@x.org", "bob@x.org", "");
    let other = e.mail(two, "inbox", JULY, "other@x.org", "bob@x.org", "");
    assert!(e.related(e.thread_of(a1)).is_empty());
    assert!(e.related(e.thread_of(a2)).is_empty());

    let reply = e.mail(two, "inbox", JULY + 10, "reply@x.org", "bob@x.org", "<same@x.org>");
    assert_eq!(e.thread_of(reply), e.thread_of(a2));
    assert_eq!(e.related(e.thread_of(a1)), vec![(e.thread_of(a2), "two".to_string(), RelatedPosition::Later)]);
    // The other side holds every mail of the first one: nothing to name.
    assert!(e.related(e.thread_of(a2)).is_empty());
    assert!(e.related(e.thread_of(other)).is_empty());
}

/// Two linked conversations that are copies of each other (one mailbox
/// kept twice, as an IMAP account and as an archive) make one line: the
/// one with the most mails.
#[test]
fn copies_of_each_other_make_one_line() {
    let mut e = Env::new();
    let imap = e.account("imap", "imap");
    let archive = e.account("archive", "archive");
    let new = e.account("new", "imap");
    e.mail(imap, "archive", MARCH, "a@x.org", "bob@x.org", "");
    let a = e.mail(archive, "archive", MARCH, "a@x.org", "bob@x.org", "");
    let b = e.mail(archive, "archive", JULY, "b@x.org", "bob@x.org", "<a@x.org>");
    let n = e.mail(new, "inbox", NOVEMBER, "n@x.org", "bob@x.org", "<a@x.org> <b@x.org>");
    assert_eq!(e.thread_of(a), e.thread_of(b));
    assert_eq!(e.related(e.thread_of(n)), vec![(e.thread_of(a), "archive".to_string(), RelatedPosition::Earlier)]);
}

/// Two replies to a message neither account has (the "phantom parent" of
/// JWZ) are the same exchange: linked.
#[test]
fn two_replies_to_a_missing_message_are_linked() {
    let mut e = Env::new();
    let one = e.account("one", "imap");
    let two = e.account("two", "archive");
    let r1 = e.mail(one, "inbox", JULY, "r1@x.org", "bob@x.org", "<missing@x.org>");
    let r2 = e.mail(two, "archive", MARCH, "r2@x.org", "carol@x.org", "<missing@x.org>");
    assert_eq!(e.related(e.thread_of(r1)), vec![(e.thread_of(r2), "two".to_string(), RelatedPosition::Earlier)]);
}

/// The message opened is the latest one where the conversation is filed:
/// not the user's reply in Sent, nor a mail in Deleted, even when later.
/// A conversation all in Sent still opens there.
#[test]
fn the_conversation_opens_where_it_is_filed() {
    let mut e = Env::new();
    let old = e.account("old", "archive");
    let new = e.account("new", "imap");
    let a = e.mail(old, "archive", MARCH, "a@x.org", "bob@x.org", "");
    e.mail(old, "sent", JULY, "b@me.org", "me@example.org", "<a@x.org>");
    e.mail(old, "deleted", JULY + 10, "c@x.org", "bob@x.org", "<a@x.org> <b@me.org>");
    let n = e.mail(new, "inbox", NOVEMBER, "n@x.org", "bob@x.org", "<a@x.org> <b@me.org> <c@x.org>");
    let r = e.store.related_threads(e.thread_of(n)).unwrap();
    assert_eq!((r[0].message_id, r[0].folder_id), (a, e.folder(old, "archive")));

    // Only a mail the user sent, cited by the new one.
    let s = e.mail(old, "sent", MARCH, "s@me.org", "me@example.org", "");
    let m = e.mail(new, "inbox", NOVEMBER, "m@x.org", "bob@x.org", "<s@me.org>");
    let r = e.store.related_threads(e.thread_of(m)).unwrap();
    assert_eq!((r[0].message_id, r[0].folder_id), (s, e.folder(old, "sent")));
}

/// Several linked accounts: the earlier ones first, by date, then the later
/// ones. A database of one account, or a thread that does not exist, gives
/// nothing.
#[test]
fn several_accounts_are_sorted_earlier_first_and_one_account_gives_nothing() {
    let mut e = Env::new();
    let first = e.account("first", "archive");
    let second = e.account("second", "archive");
    let third = e.account("third", "imap");
    let fourth = e.account("fourth", "imap");
    let a = e.mail(second, "archive", JULY - 100, "a@x.org", "bob@x.org", "<z@x.org>");
    let z = e.mail(first, "archive", MARCH, "z@x.org", "bob@x.org", "");
    let c = e.mail(third, "inbox", JULY, "c@x.org", "bob@x.org", "<z@x.org> <a@x.org>");
    let d = e.mail(fourth, "inbox", NOVEMBER, "d@x.org", "bob@x.org", "<z@x.org> <a@x.org> <c@x.org>");
    let found = e.related(e.thread_of(c));
    let order: Vec<i64> = found.iter().map(|r| r.0).collect();
    assert_eq!(order, vec![e.thread_of(z), e.thread_of(a), e.thread_of(d)]);
    let positions: Vec<RelatedPosition> = found.into_iter().map(|r| r.2).collect();
    assert_eq!(positions, vec![RelatedPosition::Earlier, RelatedPosition::Earlier, RelatedPosition::Later]);
    assert!(e.store.related_threads(999_999).unwrap().is_empty());

    let mut single = Env::new();
    let only = single.account("only", "imap");
    let x = single.mail(only, "inbox", MARCH, "x@x.org", "bob@x.org", "");
    assert!(single.related(single.thread_of(x)).is_empty());
}
