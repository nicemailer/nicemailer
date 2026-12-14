//! `get_thread` and the mails the user sent, through the socket: the
//! `sent_by_me` of a message in Sent, filed elsewhere, or spoofed
//! (`nm_store::sent_by_me`, `docs/thread-display.md`).

mod common;

use common::{Client, start};
use nm_store::Store;
use serde_json::{Value, json};

/// The same From on both mails. The second was delivered by a server: only
/// its header tells.
const MBOX: &str = "From me@example.com Mon Nov 30 18:00:00 2026
From: Me <me@example.com>
To: alice@example.org
Subject: Screenshot
Message-ID: <sent@example.com>

Here it is.

From me@example.com Mon Nov 30 19:00:00 2026
Received: from mail.example.net by mx.example.com; Mon, 30 Nov 2026 19:00:00 +0000
From: Me <me@example.com>
To: me@example.com
Subject: Your invoice
Message-ID: <spoofed@example.net>

Open the file.
";

/// The only message of the conversation `subject`, as `get_thread` gives it.
fn message(c: &mut Client, subject: &str) -> Value {
    let page = c.call("list_threads", json!({"everything": {}})).unwrap();
    let id = page["items"].as_array().unwrap().iter().find(|t| t["subject"] == subject).unwrap()["id"].clone();
    c.call("get_thread", json!({"thread_id": id})).unwrap()["messages"][0].clone()
}

#[test]
fn a_mail_sent_by_the_user_is_known_outside_sent_but_not_a_spoofed_one() {
    let dir = tempfile::tempdir().unwrap();
    let mbox = dir.path().join("test.mbox");
    std::fs::write(&mbox, MBOX).unwrap();
    let _core = start(dir.path());
    let mut c = Client::connect(dir.path());
    c.call("subscribe", json!({})).unwrap();
    c.call("import_mbox", json!({"path": mbox.to_str().unwrap(), "account": "me", "address": "me@example.com"})).unwrap();
    c.event("ImportFinished", 30);

    assert_eq!(message(&mut c, "Screenshot")["sent_by_me"], true);

    // Both moved behind the core's back to a folder where only the header
    // can tell them apart.
    let store = Store::open(&dir.path().join("nicemailer.db")).unwrap();
    let file = |role: &str| {
        let n = store.conn().execute("UPDATE message SET folder_id = (SELECT id FROM folder WHERE role = ?1)", [role]).unwrap();
        assert_eq!(n, 2);
    };
    file("archive");
    let sent = message(&mut c, "Screenshot");
    assert_eq!((&sent["folder_role"], &sent["sent_by_me"]), (&json!("archive"), &json!(true)));
    assert_eq!(message(&mut c, "Your invoice")["sent_by_me"], false);
}
