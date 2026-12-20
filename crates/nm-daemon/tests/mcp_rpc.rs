//! What the core lets an AI agent do, on the real core (`mcp.md`,
//! sections 4, 8 and 12): the client `mcp` reads, writes its own drafts,
//! and is refused everything else; `attachment_text` reads every kind of
//! file the core knows, one page at a time; `list_history` filters by
//! source and date.

mod common;

use common::fixtures::{self, attachments, draft_sources, message};
use common::{Client, start_with};
use serde_json::{Value, json};

const FORBIDDEN: i64 = 1007;

/// A core with the fake network (an archive account can then write
/// drafts, as in the UI tests), the test mails imported by the app.
fn prepared(dir: &std::path::Path) -> common::Core {
    let core = start_with(dir, &[("NICEMAILER_FAKE_NETWORK", "1")]);
    let mut app = Client::connect_as(dir, "app");
    fixtures::import(dir, &mut app, "hey");
    core
}

fn code(e: &Value) -> i64 {
    e["code"].as_i64().unwrap()
}

#[test]
fn an_agent_reads_and_is_refused_everything_else() {
    let dir = tempfile::tempdir().unwrap();
    let _core = prepared(dir.path());
    let (_, thread) = message(dir.path(), "hey", "m1@a.example");
    let mut agent = Client::connect_as(dir.path(), "mcp");
    // Reading.
    assert!(agent.call("list_folders", json!({})).is_ok());
    assert!(agent.call("get_thread", json!({"thread_id": thread})).is_ok());
    assert!(agent.call("search", json!({"query": "devis"})).is_ok());
    assert!(agent.call("list_history", json!({})).is_ok());
    // Everything that leaves the mailbox, files mail, or touches the
    // accounts and the settings.
    let refused = [
        ("set_password", json!({"account": "hey", "password": "x"})),
        // The decision on a sending is the user's, in the app.
        ("confirm_send", json!({"request_id": 1, "accept": true})),
        ("list_pending_confirmations", json!({})),
        ("cancel_send", json!({"id": 1})),
        ("move_thread", json!({"thread_id": thread, "target": "deleted"})),
        ("move_threads", json!({"threads": [{"thread_id": thread}], "target": "banned"})),
        ("delete_draft_copy", json!({"message_id": 1})),
        ("set_thread_seen", json!({"thread_id": thread, "seen": true})),
        ("set_thread_flagged", json!({"thread_id": thread, "flagged": true})),
        ("tag_thread", json!({"thread_id": thread, "name": "x"})),
        ("set_address_screening", json!({"addr": "alice@a.example", "target": "inbox"})),
        ("set_domain_screening", json!({"domain": "a.example", "target": "banned"})),
        ("unsubscribe", json!({"message_id": 1})),
        ("import_mbox", json!({"path": "/tmp/x.mbox", "account": "x", "address": "x@x.example"})),
        ("remove_account", json!({"account": "hey"})),
        ("sync_now", json!({})),
        ("raw_gc", json!({})),
        ("ai_run", json!({"prompt": "summarize-thread", "thread_id": thread, "lang": "en"})),
        ("export_message", json!({"message_id": 1, "format": "eml", "dir": "/tmp"})),
        ("prepare_draft", json!({"reply_to": 1})),
        // A group is deleted, or renamed by its name, in the app only.
        ("delete_group", json!({"name": "VIP"})),
        ("rename_group", json!({"name": "VIP", "new_name": "X"})),
    ];
    for (m, params) in refused {
        let e = agent.call(m, params).unwrap_err();
        assert_eq!(code(&e), FORBIDDEN, "{m}: {e}");
    }
    // A refusal says what to do instead.
    let e = agent.call("set_thread_flagged", json!({"thread_id": thread, "flagged": true})).unwrap_err();
    assert!(e["message"].as_str().unwrap().contains("Settings > AI"), "{e}");
    // Nothing of it ran: the thread is not flagged, still in Archive.
    let t = agent.call("get_thread", json!({"thread_id": thread})).unwrap();
    assert_eq!((t["messages"][0]["is_flagged"].clone(), t["messages"][0]["folder_role"].clone()), (json!(false), json!("archive")));
    // The app, on the same core, still can.
    let mut app = Client::connect_as(dir.path(), "app");
    assert!(app.call("set_thread_flagged", json!({"thread_id": thread, "flagged": true})).is_ok());
}

#[test]
fn an_agent_writes_its_own_drafts_and_only_reads_the_users() {
    let dir = tempfile::tempdir().unwrap();
    let _core = prepared(dir.path());
    let (first, _) = message(dir.path(), "hey", "m1@a.example");
    let (second, _) = message(dir.path(), "hey", "m2@a.example");
    let mut app = Client::connect_as(dir.path(), "app");
    let mut agent = Client::connect_as(dir.path(), "mcp");

    // The user's reply to the first mail.
    let user = app.call("create_draft", json!({"reply_to": first, "quote_header": "Alice a écrit :"})).unwrap()["draft"].clone();
    let (id, revision) = (user["id"].clone(), user["revision"].clone());
    // Readable by the agent...
    let read = agent.call("open_draft", json!({"id": id})).unwrap();
    assert_eq!(read["id"], id);
    // ...never changed by it.
    for (m, params) in [
        ("update_draft", json!({"id": id, "revision": revision, "body": "pwned"})),
        ("add_draft_attachment", json!({"id": id, "revision": revision, "staged": "x", "filename": "x"})),
        ("remove_draft_attachment", json!({"id": id, "revision": revision, "attachment_id": 1})),
        ("close_draft", json!({"id": id})),
        ("discard_draft", json!({"id": id})),
        // Nor sent: its sending is asked for its own drafts only.
        ("send_draft", json!({"id": id, "revision": revision, "body": "pwned"})),
    ] {
        let e = agent.call(m, params).unwrap_err();
        assert_eq!(code(&e), FORBIDDEN, "{m}: {e}");
        assert!(e["message"].as_str().unwrap().contains("written by the user"), "{e}");
    }
    // Asking for a reply to the same mail gives back the user's: refused.
    let e = agent.call("create_draft", json!({"reply_to": first, "quote_header": "x"})).unwrap_err();
    assert_eq!(code(&e), FORBIDDEN, "{e}");
    assert!(e["message"].as_str().unwrap().contains("already started a reply"), "{e}");
    assert_eq!(app.call("open_draft", json!({"id": id})).unwrap()["body"], user["body"]);

    // Its own reply, to the second mail: written, changed, closed.
    let mine = agent.call("create_draft", json!({"reply_to": second, "quote_header": "Alice wrote:"})).unwrap()["draft"].clone();
    let mine_id = mine["id"].as_i64().unwrap();
    assert_eq!(draft_sources(dir.path(), mine_id), ("mcp".into(), "mcp".into()));
    let body = format!("Oui, jeudi.\n\n{}", mine["body"].as_str().unwrap());
    let r = agent.call("update_draft", json!({"id": mine_id, "revision": mine["revision"], "body": body})).unwrap();
    assert!(agent.call("close_draft", json!({"id": mine_id})).is_ok());
    // Asked again, the same draft comes back, and it is the agent's.
    let again = agent.call("create_draft", json!({"reply_to": second, "quote_header": "x"})).unwrap();
    assert_eq!((again["draft"]["id"].as_i64(), again["reused"].clone()), (Some(mine_id), json!(true)));
    // A stale revision fails rather than overwrite.
    let e = agent.call("update_draft", json!({"id": mine_id, "revision": mine["revision"], "body": "old"})).unwrap_err();
    assert_eq!(code(&e), 1012, "{e}");
    // The user may change what the agent wrote (it is their mailbox).
    let rev = r["revision"].clone();
    assert!(app.call("update_draft", json!({"id": mine_id, "revision": rev, "body": "Oui, jeudi 10 h."})).is_ok());
    assert_eq!(draft_sources(dir.path(), mine_id), ("mcp".into(), "app".into()));

    // A new mail of its own, then discarded.
    let new = agent.call("create_draft", json!({"kind": "new", "body": "Bonjour"})).unwrap()["draft"].clone();
    assert_eq!(draft_sources(dir.path(), new["id"].as_i64().unwrap()).0, "mcp");
    assert!(agent.call("discard_draft", json!({"id": new["id"]})).is_ok());
    assert_eq!(code(&agent.call("open_draft", json!({"id": new["id"]})).unwrap_err()), 1001);
}

#[test]
fn the_text_of_every_kind_of_attachment_is_read_in_pages() {
    let dir = tempfile::tempdir().unwrap();
    let _core = prepared(dir.path());
    let (_, thread) = message(dir.path(), "hey", "f1@b.example");
    let mut agent = Client::connect_as(dir.path(), "mcp");
    let files = attachments(&mut agent, thread);
    let read = |c: &mut Client, name: &str, offset: u64, limit: u64| {
        c.call("attachment_text", json!({"attachment_id": files[name]["id"], "offset": offset, "limit": limit})).unwrap()
    };
    let pdf = read(&mut agent, "facture.pdf", 0, 1_000);
    assert_eq!((pdf["kind"].clone(), pdf["text"].clone()), (json!("pdf"), json!("Facture 2026-114 : 1 200 EUR")));
    assert!(pdf["path"].as_str().unwrap().contains("attachments.noindex"), "{pdf}");
    assert!(pdf.get("next_offset").is_none() && pdf.get("cut").is_none(), "{pdf}");
    let docx = read(&mut agent, "devis.docx", 0, 1_000);
    assert_eq!((docx["kind"].clone(), docx["text"].clone()), (json!("docx"), json!("Devis 42 : peinture du salon")));
    // HTML: the text, not the markup, nor the script.
    let html = read(&mut agent, "page.html", 0, 1_000);
    assert_eq!(html["kind"], "html");
    let text = html["text"].as_str().unwrap();
    assert!(text.contains("Bonjour Alice") && !text.contains('<') && !text.contains("alert"), "{text}");
    let eml = read(&mut agent, "planning.eml", 0, 1_000);
    assert_eq!(eml["kind"], "mail");
    assert!(eml["text"].as_str().unwrap().contains("Réunion lundi à 10 h."), "{eml}");
    // An image: no text, said, with the path to open it.
    let png = read(&mut agent, "logo.png", 0, 1_000);
    assert!(png.get("text").is_none() && png.get("kind").is_none(), "{png}");
    assert!(png["unreadable"].as_str().unwrap().contains("no text"), "{png}");
    assert!(png["path"].as_str().unwrap().ends_with("logo.png"), "{png}");
    // A long text, in pages of 7,000 characters: every character once.
    let long = fixtures::long_text();
    let (mut joined, mut offset, mut pages) = (String::new(), 0, 0);
    loop {
        let p = read(&mut agent, "long.txt", offset, 7_000);
        assert_eq!(p["offset"], offset);
        joined.push_str(p["text"].as_str().unwrap());
        pages += 1;
        match p["next_offset"].as_u64() {
            Some(n) => offset = n,
            None => {
                assert_eq!(p["total_chars"].as_u64(), Some(long.trim_end().chars().count() as u64));
                break;
            }
        }
    }
    assert_eq!(joined, long.trim_end());
    assert_eq!(pages, 6);
    // An unknown attachment.
    assert_eq!(code(&agent.call("attachment_text", json!({"attachment_id": 999_999})).unwrap_err()), 1001);
}

#[test]
fn the_history_is_filtered_by_source_and_date() {
    let dir = tempfile::tempdir().unwrap();
    let _core = prepared(dir.path());
    let (_, thread) = message(dir.path(), "hey", "m1@a.example");
    let mut app = Client::connect_as(dir.path(), "app");
    app.call("move_thread", json!({"thread_id": thread, "target": "todo"})).unwrap();
    let all = app.call("list_history", json!({})).unwrap();
    assert!(all["items"].as_array().unwrap().iter().any(|e| e["source"] == "app" && e["action"] == "move"), "{all}");
    // The agent did nothing that is logged.
    let agent = app.call("list_history", json!({"sources": ["mcp"]})).unwrap();
    assert_eq!(agent["items"], json!([]));
    let mine = app.call("list_history", json!({"sources": ["app"]})).unwrap();
    assert!(mine["items"].as_array().unwrap().iter().all(|e| e["source"] == "app"));
    // Since: in the future, nothing.
    let later = app.call("list_history", json!({"since": 4_000_000_000_i64})).unwrap();
    assert_eq!(later["items"], json!([]));
    assert_eq!(code(&app.call("list_history", json!({"sources": ["robot"]})).unwrap_err()), -32602);
}

/// The History screen reads the log in groups, with the words it needs; an
/// AI agent keeps its own method, and is refused this one.
#[test]
fn the_history_screen_reads_the_log_in_groups() {
    let dir = tempfile::tempdir().unwrap();
    let _core = prepared(dir.path());
    let (_, thread) = message(dir.path(), "hey", "m1@a.example");
    let mut app = Client::connect_as(dir.path(), "app");
    app.call("move_thread", json!({"thread_id": thread, "target": "todo"})).unwrap();
    let page = app.call("list_history_groups", json!({"limit": 10})).unwrap();
    let group = page["items"].as_array().unwrap().iter().find(|g| g["kind"] == "move").cloned().expect("the move");
    // The conversation holds two mails: one action, one group.
    assert_eq!((group["source"].as_str(), group["value"].as_str(), group["count"].as_i64()), (Some("app"), Some("todo"), Some(2)));
    // Its detail: each mail on its own.
    let detail = app
        .call("list_history_groups", json!({"first_id": group["first_id"], "last_id": group["last_id"]}))
        .unwrap();
    assert_eq!(detail["items"].as_array().unwrap().len(), 2);
    // Who did it: the app's move, and nothing from the terminal.
    let mine = app.call("list_history_groups", json!({"sources": ["app"]})).unwrap();
    assert!(mine["items"].as_array().unwrap().iter().all(|g| g["source"] == "app"));
    assert!(mine["items"].as_array().unwrap().iter().any(|g| g["kind"] == "move"));
    let terminal = app.call("list_history_groups", json!({"sources": ["cli", "tui"]})).unwrap();
    assert_eq!(terminal["items"].as_array().unwrap().len(), 0);
    assert_eq!(code(&app.call("list_history_groups", json!({"sources": ["robot"]})).unwrap_err()), -32602);
    let mut agent = Client::connect_as(dir.path(), "mcp");
    assert_eq!(code(&agent.call("list_history_groups", json!({})).unwrap_err()), 1007);
}


/// The contact groups, opened to the agent without a protected setting
/// (`mcp.md`, sections 4 and 12): it creates, changes, fills and empties a
/// group, never deletes one; each change carries `mcp` and a line of the
/// history; `create: false` toward an unknown group creates nothing.
#[test]
fn an_agent_keeps_the_groups_and_never_deletes_one() {
    let dir = tempfile::tempdir().unwrap();
    let _core = prepared(dir.path());
    let mut agent = Client::connect_as(dir.path(), "mcp");
    let g = agent.call("create_group", json!({"name": "VIP", "color": "#ff0000"})).unwrap();
    let id = g["group_id"].as_i64().unwrap();
    let r = agent
        .call("set_group_member", json!({"group": "vip", "addrs": ["alice@a.example", "bob@b.example"], "create": false}))
        .unwrap();
    assert_eq!(r["members"].as_array().unwrap().len(), 2);
    assert!(agent.call("update_group", json!({"group_id": id, "name": "Proches"})).is_ok());
    let members = agent.call("list_group_members", json!({"group_id": id})).unwrap();
    assert_eq!(members["items"].as_array().unwrap().len(), 2);
    assert_eq!(agent.call("list_groups", json!({})).unwrap()["items"][0]["name"], "Proches");
    // Toward an unknown group without `create`: not found, nothing made.
    let e = agent.call("set_group_member", json!({"group": "Famile", "addr": "carol@c.example", "create": false})).unwrap_err();
    assert_eq!(code(&e), 1001, "{e}");
    assert_eq!(agent.call("list_groups", json!({})).unwrap()["items"].as_array().unwrap().len(), 1);
    // Never deleted by the agent.
    assert_eq!(code(&agent.call("delete_group", json!({"name": "Proches"})).unwrap_err()), FORBIDDEN);
    // Its changes, in the history of the source `mcp`.
    let h = agent.call("list_history", json!({"sources": ["mcp"]})).unwrap();
    let actions: Vec<&str> = h["items"].as_array().unwrap().iter().map(|x| x["action"].as_str().unwrap()).collect();
    assert_eq!(actions, ["update", "add_member", "add_member", "create"], "{h}");
}

/// The screening decision recorded on `addr`, read in the database.
fn decision(dir: &std::path::Path, addr: &str) -> Option<String> {
    let db = nm_store::rusqlite::Connection::open_with_flags(dir.join("nicemailer.db"), nm_store::rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .unwrap();
    db.query_row("SELECT screening_target FROM address WHERE addr = ?1", [addr], |r| r.get(0)).unwrap()
}

fn allow_filing(dir: &std::path::Path, on: bool) {
    let mut app = Client::connect_as(dir, "app");
    app.call("set_protected_setting", json!({"key": "mcp.allow_filing", "value": on})).unwrap();
}

/// `mcp.md`, sections 4, 5 ("Rangement") and 16: filing is refused until
/// the user allows it in the app, and refused again when the user turns it
/// off; allowed, the agent moves, marks, flags, tags and undoes its own
/// commands, but never accepts a sender into the Inbox nor undoes the
/// user's.
#[test]
fn an_agent_files_mail_once_the_user_allows_it() {
    let dir = tempfile::tempdir().unwrap();
    let _core = prepared(dir.path());
    let (_, devis) = message(dir.path(), "hey", "m1@a.example");
    let (_, docs) = message(dir.path(), "hey", "f1@b.example");
    let mut agent = Client::connect_as(dir.path(), "mcp");
    let archive_move = json!({"threads": [{"thread_id": devis}], "target": "todo"});

    // Off by default: the refusal says where to turn it on.
    let e = agent.call("move_threads", archive_move.clone()).unwrap_err();
    assert_eq!((code(&e), e["data"]["reason"].as_str()), (FORBIDDEN, Some("agent_cannot_file")), "{e}");
    assert!(e["message"].as_str().unwrap().contains("Settings > AI"), "{e}");

    // Allowed in the app: the next command goes, on the same connection.
    allow_filing(dir.path(), true);
    let r = agent.call("move_threads", archive_move).unwrap();
    assert_eq!(r["moved_threads"], json!([devis]), "{r}");
    let mine = r["undo"].as_str().unwrap().to_string();
    assert!(agent.call("set_thread_seen", json!({"thread_ids": [devis, docs], "seen": false})).is_ok());
    assert!(agent.call("set_thread_flagged", json!({"thread_id": devis, "flagged": true})).is_ok());
    assert!(agent.call("tag_thread", json!({"thread_id": devis, "name": "Devis"})).is_ok());
    let t = agent.call("get_thread", json!({"thread_id": devis})).unwrap();
    assert_eq!(t["messages"][0]["folder_role"], "todo", "{t}");
    assert!(t["messages"].as_array().unwrap().iter().any(|m| m["is_flagged"] == true), "{t}");
    // Its changes are its own in the history.
    let h = agent.call("list_history", json!({"sources": ["mcp"]})).unwrap();
    assert!(h["items"].as_array().unwrap().iter().any(|x| x["action"] == "move"), "{h}");

    // Still refused whatever the setting: the private title, the
    // decisions without a mail.
    let e = agent.call("rename_thread", json!({"thread_id": devis, "title": "x"})).unwrap_err();
    assert_eq!((code(&e), e["data"]["reason"].as_str()), (FORBIDDEN, Some("agent_not_allowed")), "{e}");
    for (m, p) in [
        ("set_address_screening", json!({"addr": "bob@b.example", "target": "inbox"})),
        ("set_domain_screening", json!({"domain": "b.example", "target": "inbox"})),
    ] {
        assert_eq!(code(&agent.call(m, p).unwrap_err()), FORBIDDEN, "{m}");
    }

    // The user bans Bob; the agent brings his mail back to the Inbox, but
    // he stays banned: no decision, even with `confirm_suspect`.
    let mut app = Client::connect_as(dir.path(), "app");
    let ban = app.call("move_threads", json!({"threads": [{"thread_id": docs}], "target": "banned"})).unwrap();
    let users = ban["undo"].as_str().unwrap().to_string();
    assert_eq!(decision(dir.path(), "bob@b.example").as_deref(), Some("banned"));
    let banned = agent.call("list_folders", json!({})).unwrap()["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["role"] == "banned")
        .unwrap()["id"]
        .clone();
    let r = agent
        .call("move_threads", json!({"threads": [{"thread_id": docs, "from_folder_id": banned}], "target": "inbox", "confirm_suspect": true}))
        .unwrap();
    assert_eq!((r["moved_threads"].clone(), r["decisions"].clone()), (json!([docs]), json!([])), "{r}");
    assert_eq!(decision(dir.path(), "bob@b.example").as_deref(), Some("banned"));

    // The user's token, undone by the agent: nothing of the user's.
    let e = agent.call("undo", json!({"token": users})).unwrap_err();
    assert_eq!(code(&e), 1001, "{e}");
    assert_eq!(decision(dir.path(), "bob@b.example").as_deref(), Some("banned"));
    // Its own: undone.
    let r = agent.call("undo", json!({"token": mine})).unwrap();
    assert_eq!(r["moved"], 2, "both mails of the thread go back: {r}");

    // Turned off: refused at once.
    allow_filing(dir.path(), false);
    let e = agent.call("set_thread_seen", json!({"thread_id": devis, "seen": true})).unwrap_err();
    assert_eq!(e["data"]["reason"], "agent_cannot_file", "{e}");
}

/// `mcp.md`, section 4: the agent's filing has budgets of its own, and
/// at most 100 conversations a command; a refusal says when to try again.
#[test]
fn an_agent_files_within_its_budgets() {
    let dir = tempfile::tempdir().unwrap();
    let _core = start_with(
        dir.path(),
        &[("NICEMAILER_FAKE_NETWORK", "1"), ("NICEMAILER_TEST_AGENT_BIN_PER_HOUR", "1"), ("NICEMAILER_TEST_AGENT_FILING_PER_MINUTE", "2")],
    );
    let mut app = Client::connect_as(dir.path(), "app");
    fixtures::import(dir.path(), &mut app, "hey");
    allow_filing(dir.path(), true);
    let (_, devis) = message(dir.path(), "hey", "m1@a.example");
    let (_, docs) = message(dir.path(), "hey", "f1@b.example");
    let mut agent = Client::connect_as(dir.path(), "mcp");

    let too_many: Vec<Value> = (1..=101).map(|id| json!({"thread_id": id})).collect();
    let e = agent.call("move_threads", json!({"threads": too_many, "target": "todo"})).unwrap_err();
    assert_eq!(code(&e), -32602, "{e}");

    // Two conversations to Junk where the budget holds one.
    let e = agent
        .call("move_threads", json!({"threads": [{"thread_id": devis}, {"thread_id": docs}], "target": "junk"}))
        .unwrap_err();
    assert_eq!((code(&e), e["data"]["reason"].as_str()), (1019, Some("agent_rate_limited")), "{e}");
    assert!(e["data"]["retry_after"].as_u64().unwrap() >= 1, "{e}");
    assert!(agent.call("move_thread", json!({"thread_id": devis, "target": "junk"})).is_ok());

    // Other commands: two a minute here.
    assert!(agent.call("set_thread_seen", json!({"thread_id": docs, "seen": true})).is_ok());
    assert!(agent.call("set_thread_flagged", json!({"thread_id": docs, "flagged": true})).is_ok());
    let e = agent.call("tag_thread", json!({"thread_id": docs, "name": "x"})).unwrap_err();
    assert_eq!(e["data"]["reason"], "agent_rate_limited", "{e}");
    assert!(e["message"].as_str().unwrap().contains("2 filing commands per minute"), "{e}");
    // The app is never limited.
    assert!(app.call("tag_thread", json!({"thread_id": docs, "name": "x"})).is_ok());
}

const DRAFT_SENDING: i64 = 1013;
const RATE_LIMITED: i64 = 1019;

/// The agent's reply to `message_id_hdr`, written and ready: its id, revision
/// and body.
fn agent_reply(dir: &std::path::Path, agent: &mut Client, message_id_hdr: &str) -> (i64, Value, Value) {
    let (mail, _) = message(dir, "hey", message_id_hdr);
    let d = agent.call("create_draft", json!({"reply_to": mail, "quote_header": "Alice wrote:"})).unwrap()["draft"].clone();
    (d["id"].as_i64().unwrap(), d["revision"].clone(), json!(format!("Oui, jeudi.\n\n{}", d["body"].as_str().unwrap())))
}

/// `mcp.md`, sections 6 and 17: an agent's `send_draft` sends nothing. The
/// draft waits, frozen, for the user's decision in the app, which alone may
/// give it; accepted, it is sent as the app sends it, undo delay included.
#[test]
fn an_agent_sends_only_once_the_user_confirms() {
    let dir = tempfile::tempdir().unwrap();
    let _core = prepared(dir.path());
    let mut agent = Client::connect_as(dir.path(), "mcp");
    let mut app = Client::connect_as(dir.path(), "app");
    app.call("subscribe", json!({})).unwrap();

    // Asked: a request, no time of sending, an event for the app.
    let (id, revision, body) = agent_reply(dir.path(), &mut agent, "m1@a.example");
    let asked = agent.call("send_draft", json!({"id": id, "revision": revision, "body": body, "after_send": "archive"})).unwrap();
    assert!(asked.get("send_at").is_none(), "{asked}");
    let request = asked["request_id"].as_i64().unwrap();
    assert_eq!(app.event("SendConfirmationRequested", 5)["request_id"], request);
    assert_eq!(agent.call("get_send_request", json!({"request_id": request})).unwrap()["outcome"], "pending");

    // Frozen: neither the agent nor the user may change it meanwhile.
    let open = agent.call("open_draft", json!({"id": id})).unwrap();
    assert_eq!(open["state"], "awaiting_confirmation");
    for client in [&mut agent, &mut app] {
        let e = client.call("update_draft", json!({"id": id, "revision": open["revision"], "body": "Autre"})).unwrap_err();
        assert_eq!((code(&e), e["data"]["reason"].as_str()), (DRAFT_SENDING, Some("draft_awaiting_confirmation")), "{e}");
    }
    // The decision is the app's: not the CLI's, a program of the user.
    let mut cli = Client::connect_as(dir.path(), "cli");
    let e = cli.call("confirm_send", json!({"request_id": request, "accept": true})).unwrap_err();
    assert_eq!(code(&e), FORBIDDEN, "{e}");

    // What the app shows.
    let pending = app.call("list_pending_confirmations", json!({})).unwrap()["items"].clone();
    assert_eq!(pending.as_array().unwrap().len(), 1);
    assert_eq!((pending[0]["request_id"].as_i64(), pending[0]["account"].as_str()), (Some(request), Some("hey")));
    assert!(pending[0]["draft"]["body"].as_str().unwrap().starts_with("Oui, jeudi."));
    assert_eq!(pending[0]["never_written"], json!(["alice@a.example"]));

    // Accepted: sent after the undo delay, which the user may still use.
    app.clear_events();
    let decided = app.call("confirm_send", json!({"request_id": request, "accept": true})).unwrap();
    assert_eq!(decided["outcome"], "sent");
    let resolved = app.event("SendConfirmationResolved", 5);
    assert_eq!((resolved["request_id"].as_i64(), resolved["outcome"].as_str()), (Some(request), Some("sent")));
    assert_eq!(agent.call("open_draft", json!({"id": id})).unwrap()["state"], "sending");
    // Decided once.
    let e = app.call("confirm_send", json!({"request_id": request, "accept": false})).unwrap_err();
    assert_eq!(e["data"]["reason"], "send_request_closed", "{e}");
    // Cancelling stays a person's.
    assert_eq!(code(&agent.call("cancel_send", json!({"id": id})).unwrap_err()), FORBIDDEN);
    app.call("cancel_send", json!({"id": id})).unwrap();
    assert_eq!(agent.call("get_send_request", json!({"request_id": request})).unwrap()["outcome"], "cancelled");

    // Refused: back in Drafts, editable, the text kept.
    let d = agent.call("open_draft", json!({"id": id})).unwrap();
    let again = agent.call("send_draft", json!({"id": id, "revision": d["revision"], "body": d["body"]})).unwrap()["request_id"].clone();
    let refused = app.call("confirm_send", json!({"request_id": again, "accept": false})).unwrap();
    assert_eq!(refused["outcome"], "refused");
    let d = agent.call("open_draft", json!({"id": id})).unwrap();
    assert_eq!(d["state"], "editing");
    assert!(d["body"].as_str().unwrap().starts_with("Oui, jeudi."));

    // Each step is in the History, on the draft.
    let db = nm_store::rusqlite::Connection::open_with_flags(dir.path().join("nicemailer.db"), nm_store::rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .unwrap();
    let actions: Vec<String> = db
        .prepare("SELECT created_by || ':' || action FROM audit_log WHERE entity = 'draft' AND entity_id = ?1 AND action LIKE 'send_%' ORDER BY id")
        .unwrap()
        .query_map([id], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(actions, ["mcp:send_request", "app:send_confirm", "mcp:send_request", "app:send_refuse"]);
}

/// `mcp.md`, sections 4 and 6: a request the user does not answer expires,
/// the draft back in Drafts; an agent asks at most 3 at once and 10 an hour
/// (lowered here), and its refusals are in the History.
#[test]
fn an_agent_sending_expires_and_has_limits() {
    let dir = tempfile::tempdir().unwrap();
    let _core = start_with(
        dir.path(),
        &[
            ("NICEMAILER_FAKE_NETWORK", "1"),
            ("NICEMAILER_TEST_CONFIRM_TIMEOUT_SECS", "1"),
            ("NICEMAILER_TEST_EXPIRY_TICK_MS", "200"),
            ("NICEMAILER_TEST_AGENT_SENDS_PER_HOUR", "2"),
        ],
    );
    let mut app = Client::connect_as(dir.path(), "app");
    fixtures::import(dir.path(), &mut app, "hey");
    let mut agent = Client::connect_as(dir.path(), "mcp");

    let (id, revision, body) = agent_reply(dir.path(), &mut agent, "m1@a.example");
    let request = agent.call("send_draft", json!({"id": id, "revision": revision, "body": body})).unwrap()["request_id"].clone();
    let resolved = app.event("SendConfirmationResolved", 5);
    assert_eq!((&resolved["request_id"], resolved["outcome"].as_str()), (&request, Some("expired")));
    assert_eq!(agent.call("get_send_request", json!({"request_id": request})).unwrap()["outcome"], "expired");
    let d = agent.call("open_draft", json!({"id": id})).unwrap();
    assert_eq!(d["state"], "editing");

    // The second of the hour passes; the third is refused, and logged.
    agent.call("send_draft", json!({"id": id, "revision": d["revision"], "body": d["body"]})).unwrap();
    app.event("SendConfirmationResolved", 5);
    let d = agent.call("open_draft", json!({"id": id})).unwrap();
    let e = agent.call("send_draft", json!({"id": id, "revision": d["revision"], "body": d["body"]})).unwrap_err();
    assert_eq!((code(&e), e["data"]["reason"].as_str()), (RATE_LIMITED, Some("agent_rate_limited")), "{e}");
    assert_eq!(e["data"]["limit"], "2 requests to send per hour");
    let db = nm_store::rusqlite::Connection::open_with_flags(dir.path().join("nicemailer.db"), nm_store::rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .unwrap();
    let logged: i64 = db
        .query_row("SELECT count(*) FROM audit_log WHERE entity = 'draft' AND entity_id = ?1 AND action = 'send_rate_limited'", [id], |r| r.get(0))
        .unwrap();
    assert_eq!(logged, 1);
}

/// `mcp.md`, sections 6 and 12: a request survives a restart of the core,
/// waiting in the database until its decision or its time; the limit of 3
/// waiting is counted there too.
#[test]
fn an_agent_sending_survives_a_restart_of_the_core() {
    let dir = tempfile::tempdir().unwrap();
    let core = prepared(dir.path());
    let mut agent = Client::connect_as(dir.path(), "mcp");
    let mut requests = Vec::new();
    for m in ["m1@a.example", "m2@a.example", "r1@d.example"] {
        let (id, revision, body) = agent_reply(dir.path(), &mut agent, m);
        requests.push(agent.call("send_draft", json!({"id": id, "revision": revision, "body": body})).unwrap()["request_id"].clone());
    }
    drop(agent);
    drop(core);
    let _core = start_with(dir.path(), &[("NICEMAILER_FAKE_NETWORK", "1")]);
    let mut app = Client::connect_until_served(dir.path(), "app");
    let pending = app.call("list_pending_confirmations", json!({})).unwrap()["items"].clone();
    let ids: Vec<Value> = pending.as_array().unwrap().iter().map(|p| p["request_id"].clone()).collect();
    assert_eq!(ids, requests);
    // Still 3 waiting: a fourth is refused, without waiting for the hour.
    let mut agent = Client::connect_as(dir.path(), "mcp");
    let (id, revision, body) = agent_reply(dir.path(), &mut agent, "f1@b.example");
    let e = agent.call("send_draft", json!({"id": id, "revision": revision, "body": body})).unwrap_err();
    assert_eq!((code(&e), e["data"]["reason"].as_str()), (RATE_LIMITED, Some("agent_sends_waiting")), "{e}");
    // Decided after the restart.
    assert_eq!(app.call("confirm_send", json!({"request_id": requests[0], "accept": false})).unwrap()["outcome"], "refused");
    assert!(agent.call("send_draft", json!({"id": id, "revision": revision, "body": body})).is_ok());
}
