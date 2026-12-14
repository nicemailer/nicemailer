//! Private replies to a discussion list are conversations of their own
//! (`list_split.rs`; `modele de donnees.md`, `thread`, "Réponses privées
//! à une liste").
//!
//! The mails go through the real insertion, one batch each unless said
//! otherwise, so threading, merging and splitting run as in the core.
//!
//! The case, anonymized: the user (me@example.org) writes to the list
//! club@lists.example, which sends the mail back; Alice, Bob and Carol
//! answer the user alone; the user answers Alice and Bob; they answer
//! again.

use std::collections::{BTreeSet, HashMap};
use std::sync::Mutex;

use nm_core::Source;
use nm_store::ChangeSet;
use nm_store::ingest::parse_headers;
use nm_store::insert::{Flags, Inserter, NewMessage};
use nm_store::{Store, rusqlite};

const ME: &str = "me@example.org";
const LIST: &str = "club@lists.example";

/// A mail of the case: its Message-ID, folder, sender, recipients, the
/// ids it cites (oldest first, the last one answered), and whether it
/// came through the list.
struct Mail {
    msgid: &'static str,
    folder: &'static str,
    from: &'static str,
    to: &'static str,
    refs: &'static [&'static str],
    list: bool,
    date: i64,
}

const fn mail(
    msgid: &'static str,
    folder: &'static str,
    from: &'static str,
    to: &'static str,
    refs: &'static [&'static str],
    list: bool,
    date: i64,
) -> Mail {
    Mail { msgid, folder, from, to, refs, list, date }
}

const ROOT: Mail = mail("root@example.org", "sent", ME, LIST, &[], false, 100);
const ROOT_COPY: Mail = mail("root@example.org", "inbox", ME, LIST, &[], true, 101);
const A1: Mail = mail("a1@a.example", "inbox", "alice@a.example", ME, &["root@example.org"], false, 110);
const B1: Mail = mail("b1@b.example", "inbox", "bob@b.example", ME, &["root@example.org"], false, 120);
const C1: Mail = mail("c1@c.example", "inbox", "carol@c.example", ME, &["root@example.org"], false, 130);
const ME_A: Mail = mail("me-a@example.org", "sent", ME, "alice@a.example", &["root@example.org", "a1@a.example"], false, 140);
const ME_B: Mail = mail("me-b@example.org", "sent", ME, "bob@b.example", &["root@example.org", "b1@b.example"], false, 150);
const A2: Mail =
    mail("a2@a.example", "inbox", "alice@a.example", ME, &["root@example.org", "a1@a.example", "me-a@example.org"], false, 160);
const B2: Mail = mail("b2@b.example", "inbox", "bob@b.example", ME, &["root@example.org", "b1@b.example", "me-b@example.org"], false, 170);
/// A list member answers on the list: it stays in the list's conversation.
const D1: Mail = mail("d1@d.example", "inbox", "dave@d.example", LIST, &["root@example.org"], true, 180);

/// The whole case, in date order.
const ALL: [&Mail; 10] = [&ROOT, &ROOT_COPY, &A1, &B1, &C1, &ME_A, &ME_B, &A2, &B2, &D1];

struct Env {
    store: Store,
    account: i64,
    next_uid: u32,
    /// The headers of each message inserted, by id: its raw file, for the
    /// catch-up of version 31.
    raws: HashMap<i64, String>,
}

impl Env {
    fn new() -> Env {
        let mut store = Store::open_in_memory().unwrap();
        store.set_own_addresses(&[ME.to_string()], &[]).unwrap();
        let c = store.conn();
        c.execute("INSERT INTO account (config_key, kind, created_by, modified_by) VALUES ('perso', 'imap', 'core', 'core')", [])
            .unwrap();
        let account = c.last_insert_rowid();
        for role in ["inbox", "sent"] {
            c.execute(
                "INSERT INTO folder (account_id, path, delimiter, role, created_by, modified_by) VALUES (?1, ?2, '/', ?2, 'core', 'core')",
                rusqlite::params![account, role],
            )
            .unwrap();
        }
        Env { store, account, next_uid: 1, raws: HashMap::new() }
    }

    /// Inserts `mails` in one batch.
    fn insert(&mut self, mails: &[&Mail]) {
        let mut ins = Inserter::new(Source::Imap, None);
        let mut changes = ChangeSet::default();
        let tx = self.store.transaction().unwrap();
        for m in mails {
            let folder: i64 = tx
                .query_row("SELECT id FROM folder WHERE account_id = ?1 AND role = ?2", rusqlite::params![self.account, m.folder], |r| {
                    r.get(0)
                })
                .unwrap();
            let mut raw = format!("Message-ID: <{}>\r\nFrom: {}\r\nTo: {}\r\nSubject: Sortie du 12\r\n", m.msgid, m.from, m.to);
            if let Some(last) = m.refs.last() {
                let refs: Vec<String> = m.refs.iter().map(|r| format!("<{r}>")).collect();
                raw.push_str(&format!("References: {}\r\nIn-Reply-To: <{last}>\r\n", refs.join(" ")));
            }
            if m.list {
                raw.push_str(&format!("List-Id: <club.lists.example>\r\nList-Post: <mailto:{LIST}>\r\n"));
            }
            raw.push_str("\r\n");
            let h = parse_headers(raw.as_bytes());
            let nm = NewMessage {
                account_id: self.account,
                folder_id: folder,
                uid: Some(self.next_uid),
                date_received: m.date,
                size: Some(raw.len() as u64),
                modseq: None,
                flags: Flags::default(),
                auth: (nm_core::AuthResult::Unknown, None),
                headers: &h,
            };
            self.next_uid += 1;
            let id = ins.insert(&tx, &nm, None, &mut changes).unwrap();
            self.raws.insert(id, raw);
        }
        ins.commit(tx, &mut changes).unwrap();
    }

    /// Each in its own batch.
    fn insert_each(&mut self, mails: &[&Mail]) {
        for m in mails {
            self.insert(&[m]);
        }
    }

    /// The thread of the (first row of the) mail `msgid`.
    fn thread(&self, msgid: &str) -> i64 {
        self.store
            .conn()
            .query_row("SELECT thread_id FROM message WHERE message_id_hdr = ?1 ORDER BY id LIMIT 1", [msgid], |r| r.get(0))
            .unwrap()
    }

    /// The conversations, each as its sorted Message-IDs, sorted: what the
    /// split gives, whatever the ids.
    fn groups(&self) -> BTreeSet<Vec<String>> {
        let c = self.store.conn();
        let threads: Vec<i64> =
            c.prepare("SELECT id FROM thread").unwrap().query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
        threads
            .into_iter()
            .map(|t| {
                let mut ids: Vec<String> = c
                    .prepare("SELECT DISTINCT message_id_hdr FROM message WHERE thread_id = ?1")
                    .unwrap()
                    .query_map([t], |r| r.get(0))
                    .unwrap()
                    .map(Result::unwrap)
                    .collect();
                ids.sort();
                ids
            })
            .collect()
    }

    fn thread_count(&self) -> i64 {
        self.store.conn().query_row("SELECT count(*) FROM thread", [], |r| r.get(0)).unwrap()
    }
}

/// The conversations expected for `mails`: the list's, then one per
/// person who answered in private.
fn expected(mails: &[&Mail]) -> BTreeSet<Vec<String>> {
    let parts: [&[&str]; 4] = [
        &["root@example.org", "d1@d.example"],
        &["a1@a.example", "me-a@example.org", "a2@a.example"],
        &["b1@b.example", "me-b@example.org", "b2@b.example"],
        &["c1@c.example"],
    ];
    let present: BTreeSet<&str> = mails.iter().map(|m| m.msgid).collect();
    parts
        .iter()
        .map(|p| {
            let mut ids: Vec<String> = p.iter().filter(|id| present.contains(*id)).map(|id| id.to_string()).collect();
            ids.sort();
            ids
        })
        .filter(|ids| !ids.is_empty())
        .collect()
}

#[test]
fn each_private_answer_to_a_list_is_a_conversation_of_its_own() {
    let mut env = Env::new();
    env.insert_each(&ALL);
    assert_eq!(env.groups(), expected(&ALL));
    // The list's conversation is the first one, and keeps the subject.
    assert!(env.thread(ROOT.msgid) < env.thread(A1.msgid));
    let subject: String =
        env.store.conn().query_row("SELECT subject FROM thread WHERE id = ?1", [env.thread(A1.msgid)], |r| r.get(0)).unwrap();
    assert_eq!(subject, "Sortie du 12");
}

#[test]
fn the_split_does_not_depend_on_the_order_the_mails_arrive_in() {
    // Reversed, one batch each: the replies come before the list's mail,
    // as when Sent is synchronized after the Inbox.
    let mut reversed = Env::new();
    let mut all = ALL;
    all.reverse();
    reversed.insert_each(&all);
    assert_eq!(reversed.groups(), expected(&ALL));
    // All in one batch.
    let mut batch = Env::new();
    batch.insert(&ALL);
    assert_eq!(batch.groups(), expected(&ALL));
    // The list's copy last.
    let mut late_copy = Env::new();
    let without_copy: Vec<&Mail> = ALL.iter().copied().filter(|m| !m.list).collect();
    late_copy.insert_each(&without_copy);
    late_copy.insert(&[&ROOT_COPY, &D1]);
    assert_eq!(late_copy.groups(), expected(&ALL));
}

#[test]
fn without_the_lists_mail_the_replies_stay_together_until_it_arrives() {
    let mut env = Env::new();
    env.insert_each(&[&A1, &B1, &ME_A]);
    // Nothing says yet that they left a list: one conversation.
    assert_eq!(env.thread_count(), 1);
    let before = env.thread(A1.msgid);
    env.insert_each(&[&ROOT, &ROOT_COPY]);
    assert_eq!(env.groups(), expected(&[&ROOT, &ROOT_COPY, &A1, &B1, &ME_A]));
    // The list's conversation keeps the id the replies had.
    assert_eq!(env.thread(ROOT.msgid), before);
}

#[test]
fn a_new_reply_keeps_the_ids_of_the_conversations() {
    let mut env = Env::new();
    env.insert_each(&[&ROOT, &ROOT_COPY, &A1, &B1, &C1, &ME_A, &ME_B]);
    let (list, alice, bob) = (env.thread(ROOT.msgid), env.thread(A1.msgid), env.thread(B1.msgid));
    let count = env.thread_count();
    // A2 cites the list's mail and Alice's exchange: the threading merges
    // them, the split takes them apart again, each keeping its id.
    env.insert_each(&[&A2, &B2, &D1]);
    assert_eq!(env.thread(A2.msgid), alice);
    assert_eq!(env.thread(B2.msgid), bob);
    assert_eq!(env.thread(D1.msgid), list);
    assert_eq!(env.thread(ROOT.msgid), list);
    assert_eq!(env.thread_count(), count);
}

#[test]
fn the_private_titles_stay_with_their_conversations() {
    let mut env = Env::new();
    env.insert_each(&[&ROOT, &ROOT_COPY, &A1, &ME_A]);
    let (list, alice) = (env.thread(ROOT.msgid), env.thread(A1.msgid));
    env.store.rename_thread(list, Some("Club"), Source::App).unwrap();
    env.store.rename_thread(alice, Some("Alice"), Source::App).unwrap();
    env.insert_each(&[&A2]);
    assert_eq!(env.store.thread_title(list).unwrap().as_deref(), Some("Club"));
    assert_eq!(env.store.thread_title(alice).unwrap().as_deref(), Some("Alice"));
}

#[test]
fn a_mail_to_several_people_answered_in_private_is_not_split() {
    // No list: the user writes to Alice and Bob, Alice answers alone.
    let to_both: Mail = mail("root@example.org", "sent", ME, "alice@a.example, bob@b.example", &[], false, 100);
    let mut env = Env::new();
    env.insert_each(&[&to_both, &A1, &ME_A]);
    assert_eq!(env.thread_count(), 1);
}

#[test]
fn the_conversations_stored_before_version_31_are_split_by_the_catch_up() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v30.db");
    let raws;
    {
        let mut env = Env::new();
        env.insert_each(&ALL);
        raws = env.raws.clone();
        env.store.conn().execute("VACUUM INTO ?1", [path.to_str().unwrap()]).unwrap();
    }
    // Version 30: no `list_addr`, and every mail in one conversation, as
    // the threading put them before version 31.
    let list_thread;
    {
        let c = rusqlite::Connection::open(&path).unwrap();
        list_thread = c
            .query_row("SELECT thread_id FROM message WHERE message_id_hdr = 'root@example.org' LIMIT 1", [], |r| r.get::<_, i64>(0))
            .unwrap();
        c.execute("UPDATE message SET thread_id = ?1", [list_thread]).unwrap();
        c.execute("DELETE FROM thread WHERE id <> ?1", [list_thread]).unwrap();
        // Version 32 first: its triggers name a table about to go, and would
        // stop the `ALTER TABLE`.
        let triggers: Vec<String> = c
            .prepare("SELECT 'DROP TRIGGER ' || name FROM sqlite_master WHERE type = 'trigger' AND name LIKE 'config_sync_%'")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        for drop in triggers {
            c.execute_batch(&drop).unwrap();
        }
        c.execute_batch("DROP TABLE config_sync_seen").unwrap();
        c.execute_batch("DROP INDEX idx_message_list_pending; ALTER TABLE message DROP COLUMN list_addr; PRAGMA user_version = 30")
            .unwrap();
    }
    let store = Store::open(&path).unwrap();
    // The migration reads no raw file: the two list mails wait.
    assert_eq!(nm_store::list_split::pending(&store).unwrap(), 2);
    let store = Mutex::new(store);
    let header = |id: i64, _: Option<&[u8]>| raws.get(&id).map(|r| r.clone().into_bytes());
    let mut batches = 0;
    let report = nm_store::list_split::backfill(&store, &header, 1, &mut |_, changes| {
        batches += 1;
        // Each batch says what it moved, for the events of the core.
        if batches == 1 {
            assert!(!changes.messages.is_empty() && !changes.folders.is_empty());
        }
    })
    .unwrap();
    assert_eq!((report.read, report.created), (2, 3));
    let env = Env { store: store.into_inner().unwrap(), account: 1, next_uid: 100, raws: HashMap::new() };
    assert_eq!(nm_store::list_split::pending(&env.store).unwrap(), 0);
    assert_eq!(env.groups(), expected(&ALL));
    // The list's conversation keeps its id (and its private title).
    assert_eq!(env.thread(ROOT.msgid), list_thread);
    // The new conversations have their counters.
    let count: i64 = env
        .store
        .conn()
        .query_row("SELECT message_count FROM thread WHERE id = ?1", [env.thread(A1.msgid)], |r| r.get(0))
        .unwrap();
    assert_eq!(count, 3);
}

#[test]
fn a_list_that_does_not_give_its_address_splits_nothing() {
    // `List-Id` of a list that is not a Google Group: the mail is a list
    // mail, but its address is unknown.
    let mut env = Env::new();
    env.insert_each(&ALL);
    env.store.conn().execute("UPDATE message SET list_addr = '' WHERE list_addr IS NOT NULL", []).unwrap();
    let t = env.thread(ROOT.msgid);
    env.store.conn().execute("UPDATE message SET thread_id = ?1", [t]).unwrap();
    env.insert_each(&[&mail("e1@e.example", "inbox", "erin@e.example", ME, &["root@example.org"], false, 200)]);
    assert_eq!(env.thread("e1@e.example"), t);
}

#[test]
fn the_list_and_its_private_replies_name_each_other() {
    use nm_api::{RelatedKind, RelatedPosition};
    let mut env = Env::new();
    env.insert_each(&ALL);
    let (list, alice, bob, carol) = (env.thread(ROOT.msgid), env.thread(A1.msgid), env.thread(B1.msgid), env.thread(C1.msgid));
    // The list's conversation names the three exchanges, in date order.
    let r = env.store.related_threads(list).unwrap();
    let got: Vec<(i64, RelatedKind, RelatedPosition, Option<String>)> =
        r.iter().map(|r| (r.thread_id, r.kind, r.position, r.with.clone())).collect();
    assert_eq!(
        got,
        vec![
            (alice, RelatedKind::Private, RelatedPosition::Later, Some("alice@a.example".into())),
            (bob, RelatedKind::Private, RelatedPosition::Later, Some("bob@b.example".into())),
            (carol, RelatedKind::Private, RelatedPosition::Later, Some("carol@c.example".into())),
        ]
    );
    // Each exchange names the list's conversation, not the other exchanges.
    let r = env.store.related_threads(alice).unwrap();
    assert_eq!(r.len(), 1);
    assert_eq!((r[0].thread_id, r[0].kind, r[0].position), (list, RelatedKind::List, RelatedPosition::Earlier));
    assert_eq!(r[0].with.as_deref(), Some(LIST));
    assert_eq!(r[0].message_count, 3, "the user's mail, its copy and Dave's");
}

#[test]
fn an_exchange_the_user_starts_is_with_the_person_written_to() {
    // The user answers Dave's list mail in private; Dave does not answer.
    let me_d: Mail = mail("me-d@example.org", "sent", ME, "dave@d.example", &["root@example.org", "d1@d.example"], false, 190);
    let mut env = Env::new();
    env.insert_each(&[&ROOT, &ROOT_COPY, &D1, &me_d]);
    let private = env.thread(me_d.msgid);
    assert_ne!(private, env.thread(ROOT.msgid));
    let r = env.store.related_threads(env.thread(ROOT.msgid)).unwrap();
    assert_eq!(r[0].thread_id, private);
    assert_eq!(r[0].with.as_deref(), Some("dave@d.example"));
}
