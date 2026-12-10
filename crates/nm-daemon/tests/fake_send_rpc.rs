//! Pretended sending (`NICEMAILER_FAKE_NETWORK`, `src/drafts.rs`): on a
//! base of archive accounts imported from mbox, without any server in
//! `accounts.toml`, a reply can be written and "sent": recorded in Sent as
//! after a real SMTP server, without any network. Without the variable, an
//! archive account cannot answer by itself: an account of `accounts.toml`
//! that can send answers for it.

mod common;

use std::path::Path;

use common::{Client, start, start_with};
use serde_json::json;

const MBOX: &str = "From a@x Tue Jun 23 19:20:56 2020
From: Alice <alice@a.example>
To: me@hey.example
Cc: bob@b.example
Subject: Devis
Message-ID: <m1@a.example>

Bonjour, voici le devis.
";

/// Imports the mbox into the archive account `hey` and waits for the end.
fn import(dir: &Path, c: &mut Client) {
    let mbox = dir.join("test.mbox");
    std::fs::write(&mbox, MBOX).unwrap();
    c.call("subscribe", json!({})).unwrap();
    c.call("import_mbox", json!({"path": mbox.to_str().unwrap(), "account": "hey", "address": "me@hey.example"})).unwrap();
    c.event("ImportFinished", 30);
}

fn message(dir: &Path) -> i64 {
    let db = nm_store::rusqlite::Connection::open_with_flags(dir.join("nicemailer.db"), nm_store::rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    db.query_row("SELECT id FROM message WHERE message_id_hdr = 'm1@a.example'", [], |r| r.get(0)).unwrap()
}

#[test]
fn an_archive_account_cannot_answer_normally() {
    let dir = tempfile::tempdir().unwrap();
    let _core = start(dir.path());
    let mut c = Client::connect_as(dir.path(), "app");
    import(dir.path(), &mut c);
    let e = c.call("create_draft", json!({"reply_to": message(dir.path()), "quote_header": "x"})).unwrap_err();
    assert_eq!(e["code"], 1015, "{e}");
}

#[test]
fn with_the_fake_network_an_archive_account_pretends_to_send() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("config.toml"), "[compose]\nundo_send_seconds = 1\n").unwrap();
    let _core = start_with(dir.path(), &[("NICEMAILER_FAKE_NETWORK", "1")]);
    let mut c = Client::connect_as(dir.path(), "app");
    import(dir.path(), &mut c);
    let m = message(dir.path());
    let d = c.call("create_draft", json!({"reply_to": m, "quote_header": "On Jun 23, Alice wrote:"})).unwrap()["draft"].clone();
    // From the archive account's own address, to all.
    assert_eq!(d["from"]["addr"], "me@hey.example");
    assert_eq!(d["to"][0]["addr"], "alice@a.example");
    assert_eq!(d["cc"][0]["addr"], "bob@b.example");
    c.call("send_draft", json!({"id": d["id"], "revision": d["revision"], "body": "Merci !"})).unwrap();
    let sent = c.event("DraftSent", 15);
    assert_eq!(sent["draft_id"], d["id"]);
    // Recorded in Sent, in the conversation of the mail answered.
    let db = nm_store::rusqlite::Connection::open_with_flags(dir.path().join("nicemailer.db"), nm_store::rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let (role, same_thread): (String, bool) = db
        .query_row(
            "SELECT f.role, m.thread_id = (SELECT thread_id FROM message WHERE id = ?2)
               FROM message m JOIN folder f ON f.id = m.folder_id WHERE m.id = ?1",
            [sent["message_id"].as_i64().unwrap(), m],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(role, "sent");
    assert!(same_thread);
    assert_eq!(db.query_row("SELECT count(*) FROM draft", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
}

/// `send_draft` takes the filing chosen with `⇧⌘↩` (`reponse.md`, section
/// 8): one of the four choices, saved with the draft and given back by
/// `cancel_send`; anything else is refused before the draft is touched.
#[test]
fn the_filing_chosen_goes_through_the_socket() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("config.toml"), "[compose]\nundo_send_seconds = 30\n").unwrap();
    let _core = start_with(dir.path(), &[("NICEMAILER_FAKE_NETWORK", "1")]);
    let mut c = Client::connect_as(dir.path(), "app");
    import(dir.path(), &mut c);
    let d = c.call("create_draft", json!({"reply_to": message(dir.path()), "quote_header": "x"})).unwrap()["draft"].clone();
    assert!(d["after_send"].is_null());
    let e = c.call("send_draft", json!({"id": d["id"], "revision": d["revision"], "body": "Merci", "after_send": "inbox"})).unwrap_err();
    assert_eq!(e["code"], -32602, "{e}");
    c.call("send_draft", json!({"id": d["id"], "revision": d["revision"], "body": "Merci", "after_send": "stay"})).unwrap();
    let v = c.call("cancel_send", json!({"id": d["id"]})).unwrap();
    assert_eq!(v["after_send"], "stay");
    assert_eq!(v["state"], "editing");
    // Chosen before sending, on the line "Filing": `update_draft` saves it,
    // and refuses what is not a filing.
    let r = c.call("update_draft", json!({"id": d["id"], "revision": v["revision"], "after_send": "waiting"})).unwrap();
    let v = c.call("open_draft", json!({"id": d["id"]})).unwrap();
    assert_eq!(v["after_send"], "waiting");
    assert_eq!(v["revision"], r["revision"]);
    let e = c.call("update_draft", json!({"id": d["id"], "revision": r["revision"], "after_send": "inbox"})).unwrap_err();
    assert_eq!(e["code"], -32602, "{e}");
}

/// The recipient lines through the socket (`reponse.md`, section 6): a
/// text read into addresses, suggestions, and the edited headers saved.
#[test]
fn recipients_are_parsed_suggested_and_saved() {
    let dir = tempfile::tempdir().unwrap();
    let _core = start_with(dir.path(), &[("NICEMAILER_FAKE_NETWORK", "1")]);
    let mut c = Client::connect_as(dir.path(), "app");
    import(dir.path(), &mut c);
    let r = c.call("parse_addresses", json!({"text": "Bob <BOB@b.example>, nope; carol@c.example"})).unwrap();
    assert_eq!(r["addresses"], json!([{"addr": "bob@b.example", "name": "Bob"}, {"addr": "carol@c.example", "name": null}]));
    assert_eq!(r["invalid"], json!(["nope"]));
    // Alice wrote: she is suggested; the archive account's own address never.
    let s = c.call("suggest_recipients", json!({"query": "al"})).unwrap();
    assert_eq!(s["items"][0]["addr"], "alice@a.example");
    let s = c.call("suggest_recipients", json!({"query": "me@"})).unwrap();
    assert_eq!(s["items"], json!([]));
    let d = c.call("create_draft", json!({"reply_to": message(dir.path()), "quote_header": "x"})).unwrap()["draft"].clone();
    let r = c
        .call(
            "update_draft",
            json!({"id": d["id"], "revision": d["revision"], "subject": "Autre objet",
                   "bcc": [{"addr": "boss@b.example", "name": "Boss"}]}),
        )
        .unwrap();
    assert_eq!(r["revision"], d["revision"].as_i64().unwrap() + 1);
    let v = c.call("open_draft", json!({"id": d["id"]})).unwrap();
    assert_eq!(v["subject"], "Autre objet");
    assert_eq!(v["bcc"][0]["addr"], "boss@b.example");
    // The body was left out: kept.
    assert_eq!(v["body"], d["body"]);
    let e = c.call("update_draft", json!({"id": d["id"], "revision": r["revision"], "to": [{"addr": "nope", "name": null}]})).unwrap_err();
    assert_eq!(e["code"], -32602, "{e}");
}

/// Attachments through the socket (`brouillons.md`, section 7): the app
/// stages a file in `incoming.noindex`, the core takes it; the mail sent
/// carries it.
#[test]
fn a_staged_file_is_attached_and_sent() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("config.toml"), "[compose]\nundo_send_seconds = 1\n").unwrap();
    let _core = start_with(dir.path(), &[("NICEMAILER_FAKE_NETWORK", "1")]);
    let mut c = Client::connect_as(dir.path(), "app");
    import(dir.path(), &mut c);
    let d = c.call("create_draft", json!({"reply_to": message(dir.path()), "quote_header": "x"})).unwrap()["draft"].clone();
    std::fs::write(dir.path().join("incoming.noindex").join("A1B2"), b"%PDF devis").unwrap();
    let r = c
        .call("add_draft_attachment", json!({"id": d["id"], "revision": d["revision"], "staged": "A1B2", "filename": "devis.pdf", "mime_type": "application/pdf"}))
        .unwrap();
    assert_eq!(r["attachment"]["filename"], "devis.pdf");
    assert_eq!(r["attachment"]["size"], 10);
    assert!(r["warning"].is_null());
    // A path instead of a staged name: refused.
    let e = c
        .call("add_draft_attachment", json!({"id": d["id"], "revision": r["revision"], "staged": "../nicemailer.db", "filename": "x"}))
        .unwrap_err();
    assert_eq!(e["code"], -32602, "{e}");
    let v = c.call("open_draft", json!({"id": d["id"]})).unwrap();
    assert_eq!(v["attachments"][0]["mime_type"], "application/pdf");
    c.call("send_draft", json!({"id": d["id"], "revision": r["revision"], "body": "Ci-joint"})).unwrap();
    let sent = c.event("DraftSent", 15);
    let db = nm_store::rusqlite::Connection::open_with_flags(dir.path().join("nicemailer.db"), nm_store::rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let has: i64 = db.query_row("SELECT has_attachments FROM message WHERE id = ?1", [sent["message_id"].as_i64().unwrap()], |r| r.get(0)).unwrap();
    assert_eq!(has, 1);
}

/// `R`, `f` and `c` through the socket: the kind of a draft, a new mail
/// from the default account, and a new mail left empty dropped at closing.
#[test]
fn the_kinds_of_draft_go_through_the_socket() {
    let dir = tempfile::tempdir().unwrap();
    let _core = start_with(dir.path(), &[("NICEMAILER_FAKE_NETWORK", "1")]);
    let mut c = Client::connect_as(dir.path(), "app");
    import(dir.path(), &mut c);
    let m = message(dir.path());
    let r = c.call("create_draft", json!({"kind": "reply_sender", "reply_to": m, "quote_header": "x"})).unwrap()["draft"].clone();
    assert_eq!(r["to"].as_array().unwrap().len(), 1);
    assert_eq!(r["cc"], json!([]));
    let f = c.call("create_draft", json!({"kind": "forward", "reply_to": m, "quote_header": "--- Forwarded ---"})).unwrap();
    assert_eq!(f["draft"]["kind"], "forward");
    assert_eq!(f["draft"]["subject"], "Fwd: Devis");
    let e = c.call("create_draft", json!({"kind": "forward"})).unwrap_err();
    assert_eq!(e["code"], -32602, "{e}");
    let n = c.call("create_draft", json!({"kind": "new"})).unwrap()["draft"].clone();
    assert_eq!((n["kind"].as_str(), n["from"]["addr"].as_str()), (Some("new"), Some("me@hey.example")));
    c.call("close_draft", json!({"id": n["id"]})).unwrap();
    let e = c.call("open_draft", json!({"id": n["id"]})).unwrap_err();
    assert_eq!(e["code"], 1001, "{e}");
}

/// An account of `accounts.toml` that can send (`[smtp]`), on servers that
/// do not answer: nothing is ever sent, only queued.
const WORK: &str = "[accounts.work]\nemail = \"me@work.example\"\ndisplay_name = \"Me at work\"\n\
                    [[accounts.work.identities]]\nemail = \"sales@work.example\"\nname = \"Sales\"\n\
                    [accounts.work.imap]\nhost = \"127.0.0.1\"\nport = 9\n\
                    [accounts.work.smtp]\nhost = \"127.0.0.1\"\nport = 9\n";

/// A mail of an archive account is answered from an account that can send
/// (`reponse.md`, section 4 ter), and the sender of any draft can be
/// chosen among the addresses of `list_senders`; an account that cannot
/// send, or an address that is not the account's, is refused.
#[test]
fn an_archive_mail_is_answered_from_an_account_that_can_send() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("config.toml"), "[compose]\nundo_send_seconds = 30\n").unwrap();
    std::fs::write(dir.path().join("accounts.toml"), WORK).unwrap();
    let _core = start(dir.path());
    let mut c = Client::connect_as(dir.path(), "app");
    import(dir.path(), &mut c);
    // Only `work` can send: the archive account is not offered.
    let senders = c.call("list_senders", json!({})).unwrap()["items"].clone();
    let work = senders[0]["account_id"].as_i64().unwrap();
    assert_eq!(
        senders,
        json!([
            {"account_id": work, "account": "work", "addr": "me@work.example", "name": "Me at work"},
            {"account_id": work, "account": "work", "addr": "sales@work.example", "name": "Sales"},
        ])
    );
    let m = message(dir.path());
    let d = c.call("create_draft", json!({"kind": "reply_sender", "reply_to": m, "quote_header": "x"})).unwrap()["draft"].clone();
    let hey = d["account_id"].as_i64().unwrap();
    assert_ne!(hey, work);
    assert_eq!(d["send_account_id"], work);
    assert_eq!(d["from"], json!({"addr": "me@work.example", "name": "Me at work"}));
    assert_eq!(d["to"][0]["addr"], "alice@a.example");
    // Another address of `work`: saved, with its name from the file.
    let r = c.call("update_draft", json!({"id": d["id"], "revision": d["revision"], "from": {"account_id": work, "addr": "SALES@work.example"}})).unwrap();
    let v = c.call("open_draft", json!({"id": d["id"]})).unwrap();
    assert_eq!(v["from"], json!({"addr": "sales@work.example", "name": "Sales"}));
    // Refused: the archive account, an address `work` does not have.
    let e = c.call("update_draft", json!({"id": d["id"], "revision": r["revision"], "from": {"account_id": hey, "addr": "me@hey.example"}})).unwrap_err();
    assert_eq!(e["code"], 1015, "{e}");
    let e = c.call("update_draft", json!({"id": d["id"], "revision": r["revision"], "from": {"account_id": work, "addr": "boss@work.example"}})).unwrap_err();
    assert_eq!(e["code"], -32602, "{e}");
    // Sent: queued on `work`, the account that sends.
    c.call("send_draft", json!({"id": d["id"], "revision": r["revision"], "body": "Merci"})).unwrap();
    let db = nm_store::rusqlite::Connection::open_with_flags(dir.path().join("nicemailer.db"), nm_store::rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let (account, from): (i64, String) = db
        .query_row("SELECT account_id, json_extract(payload, '$.from') FROM pending_action WHERE kind = 'send'", [], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap();
    assert_eq!((account, from.as_str()), (work, "sales@work.example"));
    let v = c.call("cancel_send", json!({"id": d["id"]})).unwrap();
    assert_eq!(v["state"], "editing");
    // A new mail asked from the archive account: from `work`.
    let n = c.call("create_draft", json!({"kind": "new", "account": hey})).unwrap()["draft"].clone();
    assert_eq!((n["account_id"].as_i64(), n["from"]["addr"].as_str()), (Some(work), Some("me@work.example")));
}

/// `prepare_draft` (`r`, `reponse.md`, section 5): the reply proposed
/// without writing anything, so without waiting for a write in progress
/// (here made slow, as the batches of an import are); `create_draft`
/// writes it at the first pause, with the text typed.
#[test]
fn a_reply_is_proposed_without_waiting_for_a_write() {
    use std::time::{Duration, Instant};
    let dir = tempfile::tempdir().unwrap();
    let _core = start_with(dir.path(), &[("NICEMAILER_FAKE_NETWORK", "1"), ("NICEMAILER_TEST_WRITE_DELAY_MS", "1500")]);
    let mut c = Client::connect_as(dir.path(), "app");
    import(dir.path(), &mut c);
    let m = message(dir.path());
    let write = c.send("set_address_screening", json!({"addr": "zed@z.example", "target": "inbox"}));
    let start = Instant::now();
    let prepare = c.send("prepare_draft", json!({"reply_to": m, "quote_header": "On Jun 23, Alice wrote:"}));
    let (id, r) = c.response();
    assert_eq!(id, prepare, "prepare_draft must not wait for the write");
    assert!(start.elapsed() < Duration::from_millis(1500), "{:?}", start.elapsed());
    let r = r.unwrap();
    let d = &r["draft"];
    assert_eq!((d["id"].as_i64(), d["revision"].as_i64(), r["reused"].as_bool()), (Some(0), Some(0), Some(false)));
    assert_eq!(d["to"][0]["addr"], "alice@a.example");
    assert!(d["body"].as_str().unwrap().contains("On Jun 23, Alice wrote:"));
    assert_eq!(c.response().0, write);
    let db = nm_store::rusqlite::Connection::open_with_flags(dir.path().join("nicemailer.db"), nm_store::rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    assert_eq!(db.query_row("SELECT count(*) FROM draft", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
    // The first pause: written with the text typed.
    let created = c.call("create_draft", json!({"reply_to": m, "quote_header": "x", "body": "Merci !"})).unwrap();
    assert_eq!(created["reused"], false);
    assert_eq!(created["draft"]["body"], "Merci !");
    assert_eq!(created["draft"]["to"], d["to"]);
    // `r` again: the draft written.
    let again = c.call("prepare_draft", json!({"reply_to": m, "quote_header": "x"})).unwrap();
    assert_eq!(again["reused"], true);
    assert_eq!(again["draft"]["id"], created["draft"]["id"]);
    // A new mail too is proposed without a row.
    let new = c.call("prepare_draft", json!({"kind": "new"})).unwrap();
    assert_eq!((new["draft"]["id"].as_i64(), new["draft"]["kind"].as_str()), (Some(0), Some("new")));
    // Agents may not prepare one either (sending is the user's, in v1).
    let mut agent = Client::connect_as(dir.path(), "mcp");
    assert_eq!(agent.call("prepare_draft", json!({"reply_to": m})).unwrap_err()["code"], 1007);
}

/// Signatures (`reponse.md`, section 4, "Signature"): a reply starts with
/// the signature of its sender above the quotation, a new mail with the
/// one of the main address; when the sender changes, `update_draft` gives
/// the change for the editor (not saved), in UTF-16 units of the text.
#[test]
fn drafts_start_with_the_signature_of_their_sender_and_the_change_follows_the_sender() {
    let dir = tempfile::tempdir().unwrap();
    let signed = "[accounts.work]\nemail = \"me@work.example\"\nsignature = \"Me\\nWork Ltd\"\n\
                  [[accounts.work.identities]]\nemail = \"sales@work.example\"\nsignature = \"Sales — Work Ltd\"\n\
                  [[accounts.work.identities]]\nemail = \"bare@work.example\"\n\
                  [accounts.work.imap]\nhost = \"127.0.0.1\"\nport = 9\n\
                  [accounts.work.smtp]\nhost = \"127.0.0.1\"\nport = 9\n";
    std::fs::write(dir.path().join("accounts.toml"), signed).unwrap();
    let _core = start(dir.path());
    let mut c = Client::connect_as(dir.path(), "app");
    import(dir.path(), &mut c);
    let work = c.call("list_senders", json!({})).unwrap()["items"][0]["account_id"].as_i64().unwrap();

    let d = c.call("create_draft", json!({"reply_to": message(dir.path()), "quote_header": "Alice wrote:"})).unwrap()["draft"].clone();
    let body = d["body"].as_str().unwrap();
    assert!(body.starts_with("\n\n-- \nMe\nWork Ltd\n\nAlice wrote:\n> Bonjour"), "{body:?}");

    // To an address with a signature: its signature in place of the old one.
    let r = c.call("update_draft", json!({"id": d["id"], "revision": d["revision"], "body": format!("Merci{body}"),
                                          "from": {"account_id": work, "addr": "sales@work.example"}})).unwrap();
    assert_eq!(r["signature"], json!({"start": 7, "end": 22, "text": "-- \nSales — Work Ltd"}), "{r}");
    let saved = c.call("open_draft", json!({"id": d["id"]})).unwrap();
    assert!(saved["body"].as_str().unwrap().contains("-- \nMe\nWork Ltd"), "the core saves nothing: the editor does");

    // The client applies it; then to an address without signature: removed.
    let applied = format!("Merci\n\n-- \nSales — Work Ltd{}", &body[2 + "-- \nMe\nWork Ltd".len()..]);
    let r = c.call("update_draft", json!({"id": d["id"], "revision": r["revision"], "body": applied,
                                          "from": {"account_id": work, "addr": "bare@work.example"}})).unwrap();
    // The block and the empty line under it (20 + 2 units).
    assert_eq!(r["signature"], json!({"start": 7, "end": 29, "text": ""}), "{r}");

    // Headers alone, or the same sender again: no change given.
    let r = c.call("update_draft", json!({"id": d["id"], "revision": r["revision"], "subject": "Re: Devis",
                                          "from": {"account_id": work, "addr": "bare@work.example"}})).unwrap();
    assert!(r.get("signature").is_none(), "{r}");

    // A new mail: the signature of the main address, after two empty lines.
    let n = c.call("create_draft", json!({"kind": "new", "account": work})).unwrap()["draft"].clone();
    assert_eq!(n["body"], "\n\n-- \nMe\nWork Ltd");
}
