//! The alias a mail used, as the list and the reader show it (`ui.md`,
//! "Alias"; `alias.rs`): real mails imported from an mbox, the identities
//! given as the core writes them from `accounts.toml`
//! (`Store::set_own_addresses`), then listed and read as a client does.

use std::sync::Mutex;

use nm_api::{ThreadFilter, ThreadSort, ThreadSummary};
use nm_core::Source;
use nm_store::Store;
use nm_store::import::{ImportOptions, import_mbox};
use nm_store::raw::RawStore;

/// `me@perso.example` is the main address of an account of `accounts.toml`
/// with the alias `billing@perso.example`; the mails are imported into an
/// archive account `old@old.example`, and one into the archive account of
/// the alias itself.
const MBOX: &str = "From a Mon Nov  2 10:00:00 2026
Delivered-To: billing@perso.example
From: Alice <alice@a.example>
To: list@l.example
Subject: In Bcc
Message-ID: <bcc@a>

Invoice ?

From me Mon Nov  2 10:00:00 2026
From: Billing <billing@perso.example>
To: client@c.example
Subject: Sent from the alias
Message-ID: <sent@a>

Invoice.

From a Mon Nov  2 10:00:00 2026
Delivered-To: me@perso.example
From: Alice <alice@a.example>
To: billing@perso.example
Subject: In To
Message-ID: <to@a>

Invoice ?

From a Mon Nov  2 10:00:00 2026
Delivered-To: me@perso.example
From: Alice <alice@a.example>
To: me@perso.example
Subject: Main address
Message-ID: <main@a>

Hello.

From a Mon Nov  2 10:00:00 2026
From: Alice <alice@a.example>
To: billing@perso.example
Subject: Answered from the main address
Message-ID: <q@a>

Question ?

From me Mon Nov  2 11:00:00 2026
From: me@perso.example
To: alice@a.example
Subject: Re: Answered from the main address
Message-ID: <r@a>
In-Reply-To: <q@a>

Answer.
";

/// The account of `accounts.toml`, as the daemon gives it.
fn declared() -> Vec<String> {
    vec!["me@perso.example".into(), "billing@perso.example".into()]
}

fn import(store: &Mutex<Store>, raw: &RawStore, dir: &std::path::Path, account: &str, address: &str, mbox: &str) {
    let path = dir.join(format!("{account}.mbox"));
    std::fs::write(&path, mbox).unwrap();
    let opts = ImportOptions {
        path,
        account: account.into(),
        address: address.into(),
        mark_correspondents: false,
        source: Source::Cli,
        batch_size: 10,
        lock_budget: nm_store::import::LOCK_BUDGET,
    };
    import_mbox(store, raw, &opts, &mut |_, _, _| {}).unwrap();
}

/// The store with the mbox imported, the alias declared or not.
fn store(with_alias: bool) -> (Store, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let raw = RawStore::open(dir.path()).unwrap();
    let store = Mutex::new(Store::open_in_memory().unwrap());
    import(&store, &raw, dir.path(), "old", "old@old.example", MBOX);
    let own = "From a Mon Nov  2 10:00:00 2026\nFrom: Alice <alice@a.example>\nTo: billing@perso.example\nSubject: In its own archive\nMessage-ID: <own@a>\n\nHi.\n";
    import(&store, &raw, dir.path(), "billing", "billing@perso.example", own);
    let mut store = store.into_inner().unwrap();
    let identities: Vec<String> = if with_alias { vec!["billing@perso.example".into()] } else { vec![] };
    store.set_own_addresses(&declared(), &identities).unwrap();
    (store, dir)
}

fn rows(store: &Store) -> Vec<ThreadSummary> {
    store.list_everything(None, None, 50, ThreadSort::Received, &ThreadFilter::default(), &declared()).unwrap().0
}

/// The alias of each row, by subject.
fn listed(store: &Store) -> Vec<(String, Option<String>)> {
    let mut out: Vec<(String, Option<String>)> = rows(store).into_iter().map(|t| (t.subject, t.alias)).collect();
    out.sort();
    out
}

#[test]
fn the_list_names_the_alias_of_the_latest_mail() {
    let (s, _dir) = store(true);
    let alias = Some("billing@perso.example".to_string());
    assert_eq!(
        listed(&s),
        [
            // The latest mail is the answer from the main address.
            ("Answered from the main address".to_string(), None),
            // Reached in Bcc: only `Delivered-To` says it.
            ("In Bcc".to_string(), alias.clone()),
            // `Delivered-To` is the mailbox, the alias is in To.
            ("In To".to_string(), alias.clone()),
            // The archive account of the alias itself: every mail of it
            // would say the same, so none does.
            ("In its own archive".to_string(), None),
            ("Main address".to_string(), None),
            ("Sent from the alias".to_string(), alias),
        ]
    );
}

#[test]
fn the_reader_names_the_alias_of_each_mail() {
    let (s, _dir) = store(true);
    let thread = rows(&s).into_iter().find(|t| t.subject == "Answered from the main address").unwrap().id;
    let (_, messages) = s.get_thread(thread, &declared()).unwrap();
    let aliases: Vec<Option<&str>> = messages.iter().map(|m| m.alias.as_deref()).collect();
    // The question came to the alias; the answer left from the main address.
    assert_eq!(aliases, [Some("billing@perso.example"), None]);
}

/// Without identity, nothing is named; declared later, every mail already
/// stored is named at once, without reading them again.
#[test]
fn an_identity_declared_later_names_the_mails_already_stored() {
    let (mut s, _dir) = store(false);
    assert!(listed(&s).iter().all(|(_, a)| a.is_none()));
    assert!(s.set_own_addresses(&declared(), &["Billing@perso.example".into()]).unwrap());
    let named: Vec<String> = listed(&s).into_iter().filter(|(_, a)| a.is_some()).map(|(s, _)| s).collect();
    assert_eq!(named, ["In Bcc", "In To", "Sent from the alias"]);
    // The same again: nothing written.
    assert!(!s.set_own_addresses(&declared(), &["billing@perso.example".into()]).unwrap());
}
