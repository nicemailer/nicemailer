//! End-to-end test of the folder workflow through the socket: the result of
//! `move_thread` (decision, filing, undo token), the confirmation a suspect
//! sender requires, `set_address_screening`, `set_domain_screening` and
//! `undo` (`dossiers.md`, "Décision sur un expéditeur").

mod common;

use common::{Client, start};
use nm_store::Store;
use nm_store::rusqlite::params;
use nm_store::seed::{SeedOptions, seed};
use serde_json::json;

/// A database with the seed's empty account and three mails in
/// Quarantine: two from jean@pme.fr (one forged), one from news@shop.fr.
/// Returns the ids of the Quarantine folder and of the three threads.
fn prepare(dir: &std::path::Path) -> (i64, [i64; 3]) {
    let mut store = Store::open(&dir.join("nicemailer.db")).unwrap();
    seed(&mut store, &SeedOptions { threads: 0, seed: 1, now: 1_790_000_000 }).unwrap();
    let c = store.conn();
    let quarantine: i64 = c.query_row("SELECT id FROM folder WHERE role = 'quarantine'", [], |r| r.get(0)).unwrap();
    let mut threads = [0; 3];
    for (i, (from, verdict, suspect)) in
        [("jean@pme.fr", "pass", false), ("jean@pme.fr", "fail", true), ("news@shop.fr", "pass", false)].iter().enumerate()
    {
        c.execute("INSERT INTO address (addr, created_by, modified_by) VALUES (?1, 'imap', 'imap') ON CONFLICT DO NOTHING", [from])
            .unwrap();
        c.execute("INSERT INTO thread (account_id, subject) VALUES (1, 'sujet')", []).unwrap();
        threads[i] = c.last_insert_rowid();
        c.execute(
            "INSERT INTO message (account_id, folder_id, thread_id, subject, from_address_id, from_addr, date_received,
                                  auth_result, auth_suspect, created_by, modified_by)
             VALUES (1, ?1, ?2, 'sujet', (SELECT id FROM address WHERE addr = ?3), ?3, ?4, ?5, ?6, 'imap', 'imap')",
            params![quarantine, threads[i], from, 1_700_000_000 + i as i64, verdict, suspect],
        )
        .unwrap();
    }
    (quarantine, threads)
}

#[test]
fn workflow_commands_report_decisions_filing_and_undo() {
    let dir = tempfile::tempdir().unwrap();
    let (quarantine, [first, forged, _news]) = prepare(dir.path());
    let _core = start(dir.path());
    let mut c = Client::connect(dir.path());

    // The forged mail's sender needs a confirmation, with what to show.
    let err = c
        .call("move_thread", json!({"thread_id": forged, "target": "inbox", "from_folder_id": quarantine}))
        .unwrap_err();
    assert_eq!(err["code"], 1005);
    assert_eq!(err["data"], json!({"reason": "confirmation_required", "addr": "jean@pme.fr", "verdict": "fail"}));

    // Accepting the sender from the genuine mail: the forged one stays.
    let r = c.call("move_thread", json!({"thread_id": first, "target": "inbox", "from_folder_id": quarantine})).unwrap();
    assert_eq!((r["moved"].as_u64(), r["filed"].as_u64()), (Some(1), Some(0)));
    assert_eq!(r["decision"], json!({"kind": "address", "name": "jean@pme.fr", "before": null, "after": "inbox"}));
    let token = r["undo"].as_str().unwrap().to_string();

    // Confirmed, with a policy: accepted.
    let r = c
        .call(
            "move_thread",
            json!({"thread_id": forged, "target": "inbox", "from_folder_id": quarantine,
                   "confirm_suspect": true, "auth_policy": "not_required"}),
        )
        .unwrap();
    assert_eq!(r["moved"], 1);

    // A domain decision, then undoing the first move.
    let r = c.call("set_domain_screening", json!({"domain": "shop.fr", "target": "newsletter"})).unwrap();
    assert_eq!((r["filed"].as_u64(), r["decision"]["kind"].as_str()), (Some(1), Some("domain")));
    let r = c.call("undo", json!({"token": token})).unwrap();
    assert_eq!(r["moved"], 1);
    let contacts = c.call("list_contacts", json!({"query": "pme.fr"})).unwrap();
    assert_eq!(contacts["items"][0]["screening_target"], json!(null));
    assert_eq!(contacts["items"][0]["auth_policy"], "not_required");

    // Removing a decision; bad parameters.
    let r = c.call("set_address_screening", json!({"addr": "news@shop.fr", "target": "banned"})).unwrap();
    assert_eq!(r["decision"]["after"], "banned");
    let r = c.call("set_address_screening", json!({"addr": "news@shop.fr"})).unwrap();
    assert_eq!(r["decision"]["after"], json!(null));
    assert_eq!(c.call("undo", json!({"token": "x"})).unwrap_err()["code"], -32602);
    assert_eq!(c.call("set_address_screening", json!({"addr": "a@b.fr", "target": "todo"})).unwrap_err()["code"], -32602);
}

/// Grouped commands through the socket (`ui.md`, "Actions groupées"): one
/// request for every marked thread.
#[test]
fn grouped_commands_take_every_thread_in_one_request() {
    let dir = tempfile::tempdir().unwrap();
    let (quarantine, [first, forged, news]) = prepare(dir.path());
    let _core = start(dir.path());
    let mut c = Client::connect(dir.path());

    // Read, flagged, tagged: `thread_ids`.
    let r = c.call("set_thread_seen", json!({"thread_ids": [first, forged, news], "seen": true})).unwrap();
    assert_eq!(r["changed"], 3);
    let r = c.call("set_thread_flagged", json!({"thread_ids": [first, news], "flagged": true})).unwrap();
    assert_eq!(r["changed"], 2);
    let r = c.call("tag_thread", json!({"thread_ids": [first, news], "name": "Clients"})).unwrap();
    assert_eq!(r["changed"], 2);
    // One of `thread_id` and `thread_ids`, not both, not neither.
    for bad in [json!({"thread_id": first, "thread_ids": [news], "seen": true}), json!({"seen": true})] {
        assert_eq!(c.call("set_thread_seen", bad).unwrap_err()["code"], -32602);
    }

    // Moved together: the genuine mail and the newsletter; the forged
    // sender left for a confirmation, with what to show.
    let r = c
        .call(
            "move_threads",
            json!({"threads": [
                {"thread_id": first, "from_folder_id": quarantine},
                {"thread_id": forged, "from_folder_id": quarantine},
                {"thread_id": news, "from_folder_id": quarantine}],
                "target": "inbox"}),
        )
        .unwrap();
    assert_eq!(r["moved_threads"], json!([first, news]));
    assert_eq!(r["suspects"], json!([{"thread_id": forged, "addr": "jean@pme.fr", "verdict": "fail"}]));
    assert_eq!(r["decisions"].as_array().unwrap().len(), 2);
    // One token undoes both.
    let token = r["undo"].as_str().unwrap().to_string();
    let undone = c.call("undo", json!({"token": token})).unwrap();
    assert_eq!(undone["moved"], 2);
}

/// `set_sender_kind` (`expediteurs.md`, section 9): the verdict forced on an
/// address shows in `list_contacts`, `undo` gives it back to the
/// computation, and the list filter `human` is accepted.
#[test]
fn set_sender_kind_forces_the_verdict_of_a_contact() {
    let dir = tempfile::tempdir().unwrap();
    let (quarantine, _) = prepare(dir.path());
    let _core = start(dir.path());
    let mut c = Client::connect(dir.path());
    let contacts = c.call("list_contacts", json!({"query": "shop.fr"})).unwrap();
    let id = contacts["items"][0]["id"].as_i64().unwrap();

    let r = c.call("set_sender_kind", json!({"address_id": id, "kind": "person"})).unwrap();
    let token = r["undo"].as_str().unwrap().to_string();
    let contacts = c.call("list_contacts", json!({"query": "shop.fr"})).unwrap();
    assert_eq!(contacts["items"][0]["sender_kind"], "person");
    assert_eq!(contacts["items"][0]["sender_kind_forced"], true);

    c.call("undo", json!({"token": token})).unwrap();
    let contacts = c.call("list_contacts", json!({"query": "shop.fr"})).unwrap();
    assert_eq!(contacts["items"][0]["sender_kind_forced"], false);

    // A kind the core does not know, and an unknown address, are refused.
    assert_eq!(c.call("set_sender_kind", json!({"address_id": id, "kind": "alien"})).unwrap_err()["code"], -32602);
    assert!(c.call("set_sender_kind", json!({"address_id": 999_999, "kind": "robot"})).is_err());

    // The filter of the list.
    let page = c.call("list_threads", json!({"folder_id": quarantine, "filter": {"human": false}})).unwrap();
    assert!(page["items"].is_array());
}

/// The private title of a thread through the socket (`ui.md`, "Titre privé
/// d'une conversation"): shown by `list_threads`, `get_thread` and
/// `search`, announced to the clients, undone by `z`'s token, refused to
/// an AI agent.
#[test]
fn rename_thread_gives_a_private_title_and_undo_takes_it_back() {
    let dir = tempfile::tempdir().unwrap();
    let (quarantine, [first, _, _]) = prepare(dir.path());
    // Its folder and dates, so that the lists show it (`prepare` writes
    // the rows alone).
    Store::open(&dir.path().join("nicemailer.db")).unwrap().refresh_thread_aggregates(first).unwrap();
    let _core = start(dir.path());
    let mut c = Client::connect(dir.path());
    c.call("subscribe", json!({})).unwrap();
    c.clear_events();

    let r = c.call("rename_thread", json!({"thread_id": first, "title": "  Payer la facture "})).unwrap();
    let token = r["undo"].as_str().unwrap().to_string();
    // The clients reload the row: the thread, its folder announced.
    let e = c.event("ThreadChanged", 5);
    assert_eq!(e["thread_id"], first);
    let e = c.event("FolderChanged", 5);
    assert_eq!((e["folder_id"].as_i64(), e["threads_announced"].as_bool()), (Some(quarantine), Some(true)));

    let list = c.call("list_threads", json!({"folder_id": quarantine})).unwrap();
    let row = list["items"].as_array().unwrap().iter().find(|t| t["id"] == first).unwrap().clone();
    assert_eq!((row["subject"].as_str(), row["custom_subject"].as_str()), (Some("sujet"), Some("Payer la facture")));
    let t = c.call("get_thread", json!({"thread_id": first})).unwrap();
    assert_eq!((t["subject"].as_str(), t["custom_subject"].as_str()), (Some("sujet"), Some("Payer la facture")));
    assert_eq!(t["messages"][0]["subject"], "sujet", "the mail keeps its subject");
    let hits = c.call("search", json!({"query": "facture"})).unwrap();
    assert_eq!(hits["items"][0]["thread_id"], first);
    assert_eq!(hits["items"][0]["custom_subject"], "Payer la facture");

    // Refused: two lines, an unknown thread, an unknown parameter.
    let err = c.call("rename_thread", json!({"thread_id": first, "title": "a\nb"})).unwrap_err();
    assert_eq!((err["code"].as_i64(), err["data"]["reason"].as_str()), (Some(-32602), Some("thread_title_invalid")));
    assert_eq!(c.call("rename_thread", json!({"thread_id": 9999, "title": "x"})).unwrap_err()["code"], 1001);
    assert!(c.call("rename_thread", json!({"thread_id": first, "subject": "x"})).is_err());

    // An AI agent reads the title but cannot give one.
    let mut agent = Client::connect_as(dir.path(), "mcp");
    let err = agent.call("rename_thread", json!({"thread_id": first, "title": "x"})).unwrap_err();
    assert_eq!((err["code"].as_i64(), err["data"]["reason"].as_str()), (Some(1007), Some("agent_cannot_file")));

    // `z`: the subject again.
    c.call("undo", json!({"token": token})).unwrap();
    let t = c.call("get_thread", json!({"thread_id": first})).unwrap();
    assert_eq!(t["custom_subject"], json!(null));
    // Taken away with no title.
    c.call("rename_thread", json!({"thread_id": first, "title": "Payer"})).unwrap();
    let r = c.call("rename_thread", json!({"thread_id": first})).unwrap();
    assert!(r["undo"].is_string());
    assert_eq!(c.call("get_thread", json!({"thread_id": first})).unwrap()["custom_subject"], json!(null));
}
