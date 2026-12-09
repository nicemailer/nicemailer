//! `accept_correspondents` over JSON-RPC (`docs/accounts.md`): lets a user
//! accept Sent recipients into the Inbox after creating or importing an
//! account without that option, idempotently, and refuses agents (`rights.rs`).

mod common;

use nm_api::{error_code, method};
use serde_json::json;

use common::{Client, start};

#[test]
fn accept_correspondents_accepts_sent_recipients_idempotently_and_refuses_mcp() {
    let dir = tempfile::tempdir().unwrap();
    let mbox = dir.path().join("archive.mbox");
    std::fs::write(
        &mbox,
        concat!(
            "From x Mon Nov 10 09:00:00 2026\n",
            "From: me@example.org\n",
            "To: Alice <alice@example.com>, me@example.org\n",
            "Cc: Bob <bob@example.com>\n",
            "Subject: Projet\n",
            "Message-ID: <sent1@example.org>\n\n",
            "Bonjour.\n\n",
            "From x Mon Nov 10 10:00:00 2026\n",
            "From: Stranger <stranger@example.net>\n",
            "To: me@example.org\n",
            "Subject: Offre\n",
            "Message-ID: <in1@example.net>\n\n",
            "Pub.\n",
        ),
    )
    .unwrap();

    let _core = start(dir.path());
    let mut c = Client::connect(dir.path());

    // Import with `mark_correspondents: false`, as when the user unchecks the option.
    c.call(
        method::IMPORT_MBOX,
        json!({
            "path": mbox.to_string_lossy(),
            "account": "old",
            "address": "me@example.org",
            "mark_correspondents": false,
        }),
    )
    .unwrap();
    loop {
        let st = c.call(method::IMPORT_STATUS, json!({})).unwrap();
        if st["running"] == false {
            assert_eq!(st["correspondents"], 0);
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }

    // Before running `accept_correspondents`, the account flag is false.
    let before = c.call(method::LIST_ACCOUNTS, json!({})).unwrap();
    assert_eq!(before["items"][0]["correspondents_accepted"], false);

    // First call: both Alice and Bob receive `inbox` (own address and stranger excluded),
    // and the account is marked `correspondents_accepted = true`.
    let first = c.call(method::ACCEPT_CORRESPONDENTS, json!({ "account": "old" })).unwrap();
    assert_eq!(first["correspondents"], 2);
    assert_eq!(first["total"], 2);
    let after = c.call(method::LIST_ACCOUNTS, json!({})).unwrap();
    assert_eq!(after["items"][0]["correspondents_accepted"], true);

    // Second call: idempotent (both already have decisions).
    let second = c.call(method::ACCEPT_CORRESPONDENTS, json!({ "account": "old" })).unwrap();
    assert_eq!(second["correspondents"], 0);
    assert_eq!(second["total"], 2);

    // An import with `mark_correspondents: true` marks the account right away.
    c.call(
        method::IMPORT_MBOX,
        json!({
            "path": mbox.to_string_lossy(),
            "account": "imported_yes",
            "address": "me@example.org",
            "mark_correspondents": true,
        }),
    )
    .unwrap();
    loop {
        let st = c.call(method::IMPORT_STATUS, json!({})).unwrap();
        if st["running"] == false {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let accounts = c.call(method::LIST_ACCOUNTS, json!({})).unwrap();
    let imported_yes = accounts["items"].as_array().unwrap().iter().find(|a| a["key"] == "imported_yes").unwrap();
    assert_eq!(imported_yes["correspondents_accepted"], true);

    // Unknown account: NOT_FOUND.
    let err = c.call(method::ACCEPT_CORRESPONDENTS, json!({ "account": "missing" })).unwrap_err();
    assert_eq!(err["code"], error_code::NOT_FOUND);

    // AI agent (`mcp`): refused with FORBIDDEN (`rights.rs`).
    let mut agent = Client::connect_as(dir.path(), "mcp");
    let refused = agent.call(method::ACCEPT_CORRESPONDENTS, json!({ "account": "old" })).unwrap_err();
    assert_eq!(refused["code"], error_code::FORBIDDEN);
}
