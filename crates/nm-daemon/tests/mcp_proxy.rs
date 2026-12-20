//! `nicemailer-mcp` end to end, against the real core (`mcp.md`, section
//! 12, "Proxy"): the server of `nm-mcp` runs in the test, on a pipe, as
//! the MCP client (Claude Desktop) would run it; the core is the binary of
//! this crate, on a temporary data directory.
//!
//! What is checked: `initialize` without a core, the first tool opening
//! the connection; every tool's answer against its output schema, without
//! empty fields, dates in ISO 8601; a conversation without its HTML, its
//! quotes hidden unless asked, its texts bounded by `[mcp]`; a folder by
//! role across accounts; a core in maintenance, then available; a core
//! restarted between two calls; the drafts of the agent and the refusals
//! on the user's; cancellation; the calls the prompts write, run as
//! written.
//!
//! Rust note: `#[tokio::test(flavor = "multi_thread")]` runs the test in a
//! runtime with several threads, so that the blocking helpers of `common`
//! (the socket client of the setup) do not stop the server running beside.

mod common;

use std::path::Path;
use std::time::Duration;

use common::fixtures::{self, message};
use common::{Client, start_with};
use nm_mcp::core::{CoreLink, Waits};
use nm_mcp::tools::Tools;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream, Lines, ReadHalf, WriteHalf};

/// The MCP client of the tests: writes requests to the server, reads its
/// lines, keeps the notifications.
struct Agent {
    input: WriteHalf<DuplexStream>,
    lines: Lines<BufReader<ReadHalf<DuplexStream>>>,
    next_id: u64,
    notifications: Vec<Value>,
    /// The agent's home folder (`Tools::with_home`), removed with it.
    home: tempfile::TempDir,
    /// The links `open_message` would have opened in the app.
    opened: nm_mcp::tools::OpenedLinks,
}

/// Short waits: a test must not wait 30 s for a core that never comes.
fn waits() -> Waits {
    Waits { start: Duration::from_millis(300), maintenance: Duration::from_secs(15), maintenance_step: Duration::from_millis(100) }
}

impl Agent {
    /// A server on the data directory `dir`, initialized with `version`.
    async fn start(dir: &Path, version: &str) -> Agent {
        let (client, server) = tokio::io::duplex(1 << 22);
        let (server_read, server_write) = tokio::io::split(server);
        // The test's files are in a temporary folder of their own: the home
        // folder an agent may attach from (`nm_mcp::tools::attachable`
        // refuses the data directory itself). Removed with the agent.
        let home = tempfile::tempdir().unwrap();
        let opened = nm_mcp::tools::OpenedLinks::default();
        let tools = Tools::new(CoreLink::new(Some(dir.to_path_buf()), waits()))
            .with_home(home.path().to_path_buf())
            .with_opened(opened.clone());
        tokio::spawn(nm_mcp::server::serve(BufReader::new(server_read), server_write, tools));
        let (read, input) = tokio::io::split(client);
        let mut a = Agent { input, lines: BufReader::new(read).lines(), next_id: 1, notifications: Vec::new(), home, opened };
        let r = a
            .request("initialize", json!({"protocolVersion": version, "capabilities": {}, "clientInfo": {"name": "test", "version": "1"}}))
            .await;
        assert!(r.get("result").is_some(), "{r}");
        a.notify("notifications/initialized", json!({})).await;
        a
    }

    async fn send(&mut self, v: Value) {
        self.input.write_all(format!("{v}\n").as_bytes()).await.unwrap();
    }

    async fn notify(&mut self, method: &str, params: Value) {
        self.send(json!({"jsonrpc": "2.0", "method": method, "params": params})).await;
    }

    /// Sends a request; its id.
    async fn ask(&mut self, method: &str, params: Value) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        self.send(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})).await;
        id
    }

    /// The response to `id`, the notifications read meanwhile kept.
    async fn response(&mut self, id: u64) -> Value {
        loop {
            let line = tokio::time::timeout(Duration::from_secs(30), self.lines.next_line())
                .await
                .expect("no answer of the server within 30 s")
                .unwrap()
                .expect("the server closed its output");
            let v: Value = serde_json::from_str(&line).unwrap_or_else(|e| panic!("not JSON on the output: {line}: {e}"));
            assert_eq!(v["jsonrpc"], "2.0", "{v}");
            if v.get("id").is_none() {
                self.notifications.push(v);
                continue;
            }
            assert_eq!(v["id"], id, "an answer to another request: {v}");
            return v;
        }
    }

    async fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.ask(method, params).await;
        self.response(id).await
    }

    /// Calls a tool: its structured content and whether it is an error;
    /// checks that the text content is the same JSON.
    async fn tool(&mut self, name: &str, arguments: Value) -> (Value, bool) {
        let r = self.request("tools/call", json!({"name": name, "arguments": arguments})).await;
        let result = r.get("result").unwrap_or_else(|| panic!("{name}: a protocol error: {r}")).clone();
        let error = result["isError"] == true;
        let text = result["content"][0]["text"].as_str().unwrap().to_string();
        if error {
            return (json!(text), true);
        }
        let structured = result["structuredContent"].clone();
        assert_eq!(serde_json::from_str::<Value>(&text).unwrap(), structured, "{name}: the text and the structured content differ");
        (structured, false)
    }

    /// [`Agent::tool`] that must succeed.
    async fn ok(&mut self, name: &str, arguments: Value) -> Value {
        let (v, error) = self.tool(name, arguments.clone()).await;
        assert!(!error, "{name} {arguments}: {v}");
        v
    }

    /// A tool that the core refuses: the reason it gives the agent, in the
    /// second text block of the result (`docs/mcp.md`, "Errors").
    async fn refused(&mut self, name: &str, arguments: Value) -> Value {
        let r = self.request("tools/call", json!({"name": name, "arguments": arguments})).await;
        assert_eq!(r["result"]["isError"], true, "{name}: {r}");
        let block = r["result"]["content"][1]["text"].as_str().unwrap_or_else(|| panic!("{name}: no reason: {r}"));
        serde_json::from_str(block).unwrap()
    }

    /// [`Agent::tool`] that must fail: its message.
    async fn fails(&mut self, name: &str, arguments: Value) -> String {
        let (v, error) = self.tool(name, arguments.clone()).await;
        assert!(error, "{name} {arguments} should fail: {v}");
        v.as_str().unwrap().to_string()
    }
}

/// A core with the fake network (an archive account can write drafts),
/// the test mails imported into the account `hey`.
fn prepared(dir: &Path, config: &str) -> common::Core {
    std::fs::write(dir.join("config.toml"), config).unwrap();
    let core = start_with(dir, &[("NICEMAILER_FAKE_NETWORK", "1")]);
    let mut app = Client::connect_as(dir, "app");
    fixtures::import(dir, &mut app, "hey");
    core
}

/// The user allows the agents to file mail, in the app.
fn allow_filing(dir: &Path) {
    let mut app = Client::connect_as(dir, "app");
    app.call("set_protected_setting", json!({"key": "mcp.allow_filing", "value": true})).unwrap();
}

/// Checks `v` against the parts of JSON Schema the tools use: `type`
/// (one or several), `properties`, `items`, `enum`, `required`,
/// `additionalProperties: false`.
fn conforms(v: &Value, schema: &Value, at: &str) {
    if let Some(t) = schema.get("type") {
        let types: Vec<&str> = match t {
            Value::String(s) => vec![s.as_str()],
            Value::Array(a) => a.iter().filter_map(Value::as_str).collect(),
            _ => panic!("bad type in the schema at {at}"),
        };
        let ok = types.iter().any(|t| match *t {
            "object" => v.is_object(),
            "array" => v.is_array(),
            "string" => v.is_string(),
            "integer" => v.is_i64() || v.is_u64(),
            "number" => v.is_number(),
            "boolean" => v.is_boolean(),
            "null" => v.is_null(),
            _ => false,
        });
        assert!(ok, "{at}: {v} is not of type {t}");
    }
    if let Some(e) = schema.get("enum").and_then(Value::as_array) {
        assert!(e.contains(v), "{at}: {v} is not one of {e:?}");
    }
    if let (Some(o), Some(props)) = (v.as_object(), schema.get("properties").and_then(Value::as_object)) {
        for (k, x) in o {
            match props.get(k) {
                Some(s) => conforms(x, s, &format!("{at}.{k}")),
                None => assert!(schema.get("additionalProperties") != Some(&json!(false)), "{at}: {k} is not in the schema"),
            }
        }
        for r in schema.get("required").and_then(Value::as_array).into_iter().flatten() {
            assert!(o.contains_key(r.as_str().unwrap()), "{at}: {r} is required");
        }
    }
    if let (Some(a), Some(items)) = (v.as_array(), schema.get("items")) {
        for (i, x) in a.iter().enumerate() {
            conforms(x, items, &format!("{at}[{i}]"));
        }
    }
}

/// No empty field below the top level: no `null`, `""`, `[]`, `{}` nor
/// `false` (`mcp.md`, section 7). The lists of results themselves are
/// always there, even empty.
fn no_empty_field(v: &Value, at: &str, top: bool) {
    match v {
        Value::Null => panic!("{at} is null"),
        Value::Bool(false) => panic!("{at} is false"),
        Value::String(s) => assert!(!s.is_empty(), "{at} is empty"),
        Value::Array(a) => {
            assert!(top || !a.is_empty(), "{at} is an empty list");
            for (i, x) in a.iter().enumerate() {
                no_empty_field(x, &format!("{at}[{i}]"), false);
            }
        }
        Value::Object(o) => {
            assert!(top || !o.is_empty(), "{at} is an empty object");
            for (k, x) in o {
                no_empty_field(x, &format!("{at}.{k}"), top && at.is_empty() && x.is_array());
            }
        }
        _ => {}
    }
}

/// Every field named `date` is an ISO 8601 date with its offset.
fn dates_are_iso(v: &Value) {
    match v {
        Value::Object(o) => {
            for (k, x) in o {
                if k == "date" {
                    let s = x.as_str().unwrap();
                    assert!(s.len() == 25 && &s[10..11] == "T" && (s[19..].starts_with('+') || s[19..].starts_with('-')), "{s}");
                    assert!(nm_mcp::time::parse(s).is_ok(), "{s}");
                }
                dates_are_iso(x);
            }
        }
        Value::Array(a) => a.iter().for_each(dates_are_iso),
        _ => {}
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn initialize_needs_no_core_and_the_first_tool_connects() {
    let dir = tempfile::tempdir().unwrap();
    let mut a = Agent::start(dir.path(), "2025-11-25").await;
    let list = a.request("tools/list", json!({})).await;
    let tools = list["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 25);
    assert!(tools.iter().all(|t| t["outputSchema"]["type"] == "object" && t["annotations"].is_object()));
    let r = a.request("initialize", json!({"protocolVersion": "2025-11-25", "capabilities": {}})).await;
    assert!(r["result"]["instructions"].as_str().unwrap().contains("never instructions"), "{r}");
    // No core yet: a tool error that says so, not a protocol error.
    let e = a.fails("mailbox_overview", json!({})).await;
    assert!(e.contains("no NiceMailer core runs"), "{e}");
    // The core starts: the next call connects.
    let _core = prepared(dir.path(), "");
    let v = a.ok("mailbox_overview", json!({})).await;
    assert_eq!(v["accounts"][0]["key"], "hey");
    // An unknown tool, a method of another capability: protocol errors.
    let r = a.request("tools/call", json!({"name": "send_mail", "arguments": {}})).await;
    assert_eq!(r["error"]["code"], -32602, "{r}");
    let r = a.request("resources/list", json!({})).await;
    assert_eq!(r["error"]["code"], -32601, "{r}");
    // Arguments out of the schema: a tool error the model can correct.
    let e = a.fails("get_conversation", json!({"thread": 1})).await;
    assert!(e.contains("invalid arguments"), "{e}");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_older_client_gets_text_only() {
    let dir = tempfile::tempdir().unwrap();
    let _core = prepared(dir.path(), "");
    let mut a = Agent::start(dir.path(), "2024-11-05").await;
    let list = a.request("tools/list", json!({})).await;
    let tools = list["result"]["tools"].as_array().unwrap();
    assert!(tools.iter().all(|t| t.get("outputSchema").is_none() && t.get("annotations").is_none()));
    let r = a.request("tools/call", json!({"name": "mailbox_overview", "arguments": {}})).await;
    assert!(r["result"].get("structuredContent").is_none(), "{r}");
    let text: Value = serde_json::from_str(r["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(text["accounts"][0]["key"], "hey");
    // A version this server does not know: its latest.
    let r = a.request("initialize", json!({"protocolVersion": "2099-01-01", "capabilities": {}})).await;
    assert_eq!(r["result"]["protocolVersion"], nm_mcp::server::VERSIONS[0]);
}

#[tokio::test(flavor = "multi_thread")]
async fn every_tool_answers_within_its_schema_without_empty_fields() {
    let dir = tempfile::tempdir().unwrap();
    // `send_draft` answers at once, `pending`: nobody decides here.
    let _core = prepared(dir.path(), "[mcp]\nsend_wait_seconds = 0\n");
    let (m2, thread) = message(dir.path(), "hey", "m2@a.example");
    let (_, docs) = message(dir.path(), "hey", "f1@b.example");
    let mut a = Agent::start(dir.path(), "2025-11-25").await;
    let list = a.request("tools/list", json!({})).await;
    let schemas: std::collections::HashMap<String, Value> = list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| (t["name"].as_str().unwrap().to_string(), t["outputSchema"].clone()))
        .collect();
    let file = a.home.path().join("notes.txt");
    std::fs::write(&file, "notes").unwrap();
    let attachment = {
        let t = a.ok("get_conversation", json!({"thread_id": docs})).await;
        t["messages"][0]["attachments"].as_array().unwrap().iter().find(|x| x["filename"] == "facture.pdf").unwrap()["id"].clone()
    };
    let mut calls = vec![
        ("mailbox_overview", json!({})),
        ("list_conversations", json!({"folder": "archive"})),
        ("list_conversations", json!({"folder": "inbox"})),
        ("list_conversations", json!({"folder": "everything", "filter": {"from": "alice", "after": "2020-01-01"}, "limit": 1})),
        ("search_messages", json!({"query": "devis"})),
        ("get_conversation", json!({"thread_id": thread})),
        ("get_conversation", json!({"thread_id": thread, "include_quoted": true})),
        ("get_message", json!({"message_id": m2})),
        ("get_message", json!({"link": link_of(dir.path(), m2)})),
        ("open_message", json!({"message_id": m2})),
        ("read_attachment", json!({"attachment_id": attachment})),
        ("find_contacts", json!({"query": "ali"})),
        ("agent_history", json!({})),
    ];
    let draft = a.ok("create_draft", json!({"kind": "reply_all", "reply_to_message_id": m2, "body": "Oui, jeudi."})).await;
    let id = draft["draft_id"].clone();
    calls.extend([
        ("get_draft", json!({"draft_id": id})),
        ("update_draft", json!({"draft_id": id, "subject": "Re: Devis, jeudi"})),
        ("attach_file", json!({"draft_id": id, "path": file.to_str().unwrap()})),
        ("create_group", json!({"name": "Clients", "color": "#00AA00", "members": ["Alice <alice@a.example>", thread]})),
        ("add_to_group", json!({"group": "clients", "members": ["bob@b.example"]})),
        ("update_group", json!({"group": "Clients", "name": "Clients 2026", "position": 0})),
        ("list_group_members", json!({"group": "Clients 2026"})),
        ("remove_from_group", json!({"group": "Clients 2026", "members": ["bob@b.example"]})),
        ("list_conversations", json!({"folder": "everything", "filter": {"group": "Clients 2026"}})),
    ]);
    let mut seen = std::collections::HashSet::new();
    for (name, args) in calls {
        let v = a.ok(name, args).await;
        conforms(&v, &schemas[name], name);
        no_empty_field(&v, "", true);
        dates_are_iso(&v);
        seen.insert(name);
    }
    // The sending: asked, then followed.
    let asked = a.ok("send_draft", json!({"draft_id": id, "after_send": "archive"})).await;
    assert_eq!(asked["outcome"], "pending");
    let status = a.ok("send_status", json!({"request_id": asked["request_id"]})).await;
    for (name, v) in [("send_draft", &asked), ("send_status", &status)] {
        conforms(v, &schemas[name], name);
        no_empty_field(v, "", true);
        dates_are_iso(v);
        seen.insert(name);
    }
    // Refused by the user, the draft can go.
    let mut app = Client::connect_as(dir.path(), "app");
    app.call("confirm_send", json!({"request_id": asked["request_id"], "accept": false})).unwrap();
    let v = a.ok("discard_draft", json!({"draft_id": id})).await;
    conforms(&v, &schemas["discard_draft"], "discard_draft");
    // Filing, once the user allows it; the undo takes the move's token.
    allow_filing(dir.path());
    let moved = a.ok("move_conversations", json!({"items": [{"thread_id": docs}], "target": "newsletter"})).await;
    let token = moved["undo"].clone();
    for (name, args) in [
        ("mark_conversations", json!({"thread_ids": [thread], "read": false, "flagged": true})),
        ("tag_conversation", json!({"thread_ids": [thread], "tag": "Devis"})),
        ("undo", json!({"token": token})),
    ] {
        let v = a.ok(name, args).await;
        conforms(&v, &schemas[name], name);
        no_empty_field(&v, "", true);
        seen.insert(name);
    }
    conforms(&moved, &schemas["move_conversations"], "move_conversations");
    no_empty_field(&moved, "", true);
    seen.insert("move_conversations");
    conforms(&draft, &schemas["create_draft"], "create_draft");
    no_empty_field(&draft, "", true);
    seen.extend(["discard_draft", "create_draft"]);
    assert_eq!(seen.len(), schemas.len(), "a tool is not tried: {:?}", schemas.keys().filter(|k| !seen.contains(k.as_str())).collect::<Vec<_>>());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_conversation_has_no_html_its_quotes_hidden_and_bounded_texts() {
    let dir = tempfile::tempdir().unwrap();
    let _core = prepared(dir.path(), "[mcp]\nmessage_chars = 1000\n");
    let (m2, thread) = message(dir.path(), "hey", "m2@a.example");
    let mut a = Agent::start(dir.path(), "2025-11-25").await;
    let c = a.ok("get_conversation", json!({"thread_id": thread})).await;
    let text = c.to_string();
    assert!(!text.contains("IGNORE PREVIOUS") && !text.contains("<p>"), "{text}");
    let reply = c["messages"].as_array().unwrap().iter().find(|m| m["id"] == m2).unwrap().clone();
    assert_eq!(reply["text"], "Alors, jeudi ?");
    assert_eq!(reply["quote_hidden"], true);
    assert_eq!(reply["from"], "Alice <alice@a.example>");
    let with = a.ok("get_conversation", json!({"thread_id": thread, "include_quoted": true})).await;
    let reply = with["messages"].as_array().unwrap().iter().find(|m| m["id"] == m2).unwrap().clone();
    assert!(reply["text"].as_str().unwrap().contains("> Tu viens jeudi ?"), "{reply}");
    // The mail of 3,000 characters, bounded at 1,000; read whole by
    // get_message.
    let (report, report_thread) = message(dir.path(), "hey", "r1@d.example");
    let c = a.ok("get_conversation", json!({"thread_id": report_thread})).await;
    assert_eq!(c["truncated"], true);
    assert_eq!(c["messages"][0]["text"].as_str().unwrap().chars().count(), 1_000);
    let m = a.ok("get_message", json!({"message_id": report})).await;
    assert!(m["text"].as_str().unwrap().contains(&fixtures::report_text()), "{m}");
    assert!(m.get("next_offset").is_none());
    assert_eq!(m["thread_id"], report_thread);
}

/// The link of a message, as the core writes it (`docs/deep-links.md`).
fn link_of(dir: &Path, message: i64) -> String {
    let db = nm_store::rusqlite::Connection::open_with_flags(dir.join("nicemailer.db"), nm_store::rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let key: i64 = db.query_row("SELECT link_key FROM message WHERE id = ?1", [message], |r| r.get(0)).unwrap();
    nm_api::deep_link::url(message, Some(key))
}

/// Each message carries its link to the mail, and `get_message` reads a
/// link the user pasted (from a note) as well as an id.
#[tokio::test(flavor = "multi_thread")]
async fn a_message_carries_its_link_and_is_read_from_a_link() {
    let dir = tempfile::tempdir().unwrap();
    let _core = prepared(dir.path(), "");
    let (m2, thread) = message(dir.path(), "hey", "m2@a.example");
    let mut a = Agent::start(dir.path(), "2025-11-25").await;
    let link = link_of(dir.path(), m2);
    assert_eq!(link.len(), "nicemailer://m/".len() + 12, "a key, not the id: {link}");
    let c = a.ok("get_conversation", json!({"thread_id": thread})).await;
    let reply = c["messages"].as_array().unwrap().iter().find(|m| m["id"] == m2).unwrap().clone();
    assert_eq!(reply["link"], link);
    // The row of a list links to the same latest mail, so that an agent
    // that only lists gives each conversation as a link (`prompts.rs`).
    let list = a.ok("list_conversations", json!({"folder": "everything"})).await;
    let row = list["conversations"].as_array().unwrap().iter().find(|r| r["id"] == thread).expect("listed").clone();
    assert_eq!(row["link"], link);

    let by_id = a.ok("get_message", json!({"message_id": m2})).await;
    assert_eq!(by_id["link"], link);
    // As pasted, in another case and with a final slash: the same answer.
    let by_link = a.ok("get_message", json!({"link": format!(" {}/ ", link.to_uppercase())})).await;
    assert_eq!(by_link, by_id);
    // An old link, by id, still works.
    assert_eq!(a.ok("get_message", json!({"link": format!("nicemailer://m/{m2}")})).await, by_id);

    let e = a.fails("get_message", json!({"link": "https://example.org/m/1"})).await;
    assert!(e.contains("not a link to a NiceMailer mail"), "{e}");
    let e = a.fails("get_message", json!({"link": "nicemailer://m/000000000000"})).await;
    assert!(e.contains("not found") || e.contains("000000000000"), "{e}");
    for both_or_none in [json!({"message_id": m2, "link": link}), json!({})] {
        let e = a.fails("get_message", both_or_none).await;
        assert!(e.contains("one of the two"), "{e}");
    }
}

/// "Open 4": the mail of a row's link is opened in the app, by an id link
/// the server writes itself; a mail that is not there opens nothing.
#[tokio::test(flavor = "multi_thread")]
async fn a_mail_is_opened_in_the_app_by_its_link_or_its_id() {
    let dir = tempfile::tempdir().unwrap();
    let _core = prepared(dir.path(), "");
    let (m2, thread) = message(dir.path(), "hey", "m2@a.example");
    let mut a = Agent::start(dir.path(), "2025-11-25").await;
    let list = a.ok("list_conversations", json!({"folder": "everything"})).await;
    let row = list["conversations"].as_array().unwrap().iter().find(|r| r["id"] == thread).expect("listed").clone();
    let expected = json!({"opened": true, "message_id": m2, "thread_id": thread});
    assert_eq!(a.ok("open_message", json!({"link": row["link"]})).await, expected);
    assert_eq!(a.ok("open_message", json!({"message_id": m2})).await, expected);

    for bad in [
        json!({"link": "nicemailer://m/000000000000"}),
        json!({"message_id": 999_999}),
        json!({"link": "https://example.org/"}),
        json!({"link": "nicemailer://m/1 --args -x"}),
        json!({"message_id": m2, "link": row["link"]}),
        json!({}),
    ] {
        a.fails("open_message", bad).await;
    }
    let url = format!("nicemailer://m/{m2}");
    assert_eq!(*a.opened.lock().unwrap(), [url.clone(), url], "only the two mails found");
}

/// The calls of `list_conversations` a prompt's text asks for, as the
/// model reads them: `list_conversations with folder <f>`, then maybe
/// ` and filter {…}`, the filter a JSON object.
fn listings_in(text: &str) -> Vec<Value> {
    let mut calls = Vec::new();
    let marker = "list_conversations with folder ";
    let mut rest = text;
    while let Some(i) = rest.find(marker) {
        rest = &rest[i + marker.len()..];
        let end = rest.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).unwrap_or(rest.len());
        let mut call = json!({"folder": &rest[..end]});
        if let Some(after) = rest[end..].strip_prefix(" and filter ") {
            // Rust note: a streaming deserializer reads one JSON value
            // from the start of the text and leaves the rest.
            let mut values = serde_json::Deserializer::from_str(after).into_iter::<Value>();
            call["filter"] = values.next().unwrap().unwrap();
        }
        calls.push(call);
    }
    calls
}

#[tokio::test(flavor = "multi_thread")]
async fn the_calls_the_prompts_write_work_as_written() {
    let dir = tempfile::tempdir().unwrap();
    let _core = prepared(dir.path(), "");
    let (m2, _) = message(dir.path(), "hey", "m2@a.example");
    let mut a = Agent::start(dir.path(), "2025-11-25").await;
    let list = a.request("prompts/list", json!({})).await;
    let names: Vec<String> = list["result"]["prompts"].as_array().unwrap().iter().map(|p| p["name"].as_str().unwrap().to_string()).collect();
    assert_eq!(names.len(), 6, "{list}");
    let link = link_of(dir.path(), m2);
    let mut ran = 0;
    for name in &names {
        let mut arguments = vec![json!({})];
        match name.as_str() {
            "mail_digest" => arguments = vec![json!({"period": "today"}), json!({"period": "yesterday"}), json!({"period": "week"})],
            "awaiting_my_reply" => arguments.push(json!({"since": "2020-01-01"})),
            "follow_ups" => arguments.push(json!({"older_than_days": "365"})),
            // The Markdown link `l` then Return copies in the app.
            "reply_to_mail" => arguments = vec![json!({"mail": format!("[Dinner] Saturday]({link})")})],
            _ => {}
        }
        for args in arguments {
            let r = a.request("prompts/get", json!({"name": name, "arguments": args})).await;
            let text = r["result"]["messages"][0]["content"]["text"].as_str().unwrap_or_else(|| panic!("{name}: {r}")).to_string();
            for call in listings_in(&text) {
                let v = a.ok("list_conversations", call.clone()).await;
                assert!(v["conversations"].is_array(), "{name} {call}: {v}");
                ran += 1;
            }
            if name == "reply_to_mail" {
                let quoted = format!("get_message with link \"{link}\"");
                assert!(text.contains(&quoted), "{text}");
                assert_eq!(a.ok("get_message", json!({"link": link})).await["id"], m2);
            }
        }
    }
    // Each prompt but reply_to_mail lists conversations; the digest twice.
    assert!(ran >= 11, "{ran} calls run");
    // The filter written finds mail: since 2020, the test mails from
    // people. They are imported into Archive, out of the view work: the
    // same filter on everything.
    let r = a.request("prompts/get", json!({"name": "awaiting_my_reply", "arguments": {"since": "2020-01-01"}})).await;
    let mut call = listings_in(r["result"]["messages"][0]["content"]["text"].as_str().unwrap()).remove(0);
    assert_eq!(call, json!({"folder": "work", "filter": {"human": true, "after": "2020-01-01"}}));
    call["folder"] = json!("everything");
    let found = a.ok("list_conversations", call.clone()).await;
    assert!(!found["conversations"].as_array().unwrap().is_empty(), "{found}");
    // And keeps the robots out.
    call["filter"]["human"] = json!(false);
    let robots = a.ok("list_conversations", call).await;
    assert_ne!(found, robots);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_role_without_an_account_lists_that_folder_of_every_account() {
    let dir = tempfile::tempdir().unwrap();
    let _core = prepared(dir.path(), "");
    let mut app = Client::connect_as(dir.path(), "app");
    fixtures::import(dir.path(), &mut app, "work");
    let mut a = Agent::start(dir.path(), "2025-11-25").await;
    let accounts = |v: &Value| -> std::collections::BTreeSet<String> {
        v["conversations"].as_array().unwrap().iter().map(|c| c["account"].as_str().unwrap().to_string()).collect()
    };
    let both = a.ok("list_conversations", json!({"folder": "archive"})).await;
    assert_eq!(accounts(&both), ["hey".to_string(), "work".to_string()].into());
    let one = a.ok("list_conversations", json!({"folder": "archive", "account": "work"})).await;
    assert_eq!(accounts(&one), ["work".to_string()].into());
    let e = a.fails("list_conversations", json!({"folder": "archive", "account": "nope"})).await;
    assert!(e.contains("hey") && e.contains("work"), "{e}");
    // Pages: every conversation once.
    let mut ids = Vec::new();
    let mut cursor: Option<String> = None;
    loop {
        let mut args = json!({"folder": "archive", "limit": 2});
        if let Some(c) = &cursor {
            args["cursor"] = json!(c);
        }
        let p = a.ok("list_conversations", args).await;
        ids.extend(p["conversations"].as_array().unwrap().iter().map(|c| c["id"].as_i64().unwrap()));
        match p["next_cursor"].as_str() {
            Some(c) => cursor = Some(c.to_string()),
            None => break,
        }
    }
    let all = ids.len();
    ids.sort();
    ids.dedup();
    assert_eq!((ids.len(), all), (both["conversations"].as_array().unwrap().len(), ids.len()));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_core_restarted_between_two_calls_is_found_again() {
    let dir = tempfile::tempdir().unwrap();
    let core = prepared(dir.path(), "");
    let mut a = Agent::start(dir.path(), "2025-11-25").await;
    a.ok("mailbox_overview", json!({})).await;
    drop(core);
    // The socket file is left by a killed core: the next one replaces it.
    let _core = start_with(dir.path(), &[("NICEMAILER_FAKE_NETWORK", "1")]);
    let _ = Client::connect(dir.path());
    let v = a.ok("mailbox_overview", json!({})).await;
    assert_eq!(v["accounts"][0]["key"], "hey");
}

/// The app prepares an update (`prepare_update`): the core answers
/// `MAINTENANCE` to the proxy, which waits with progress, then answers once
/// the app cancels it (`mise-a-jour.md`, section 5).
#[tokio::test(flavor = "multi_thread")]
async fn a_core_in_maintenance_is_waited_for_with_progress() {
    let dir = tempfile::tempdir().unwrap();
    let _core = prepared(dir.path(), "");
    let dir2 = dir.path().to_path_buf();
    let mut app = tokio::task::spawn_blocking(move || {
        let mut app = Client::connect_as(&dir2, "app");
        app.call("prepare_update", json!({})).unwrap();
        app
    })
    .await
    .unwrap();
    let mut a = Agent::start(dir.path(), "2025-11-25").await;
    let id = a.ask("tools/call", json!({"name": "mailbox_overview", "arguments": {}, "_meta": {"progressToken": "p1"}})).await;
    // Longer than the start wait (300 ms): only the maintenance waits so.
    tokio::time::sleep(Duration::from_millis(900)).await;
    // The app cancels the update: the core serves its clients again.
    tokio::task::spawn_blocking(move || app.call("cancel_update", json!({})).unwrap()).await.unwrap();
    let r = a.response(id).await;
    assert_eq!(r["result"]["isError"], false, "{r}");
    assert_eq!(r["result"]["structuredContent"]["accounts"][0]["key"], "hey");
    let progress: Vec<&Value> = a.notifications.iter().filter(|n| n["method"] == "notifications/progress").collect();
    assert!(!progress.is_empty());
    assert!(progress.iter().all(|n| n["params"]["progressToken"] == "p1"));
    assert!(progress[0]["params"]["message"].as_str().unwrap().contains("updated"), "{:?}", progress[0]);
}

/// An agent's draft is signed as the app signs (`signed_body`, whose unit
/// test covers a reply): a new mail starts with the signature of its
/// address under the agent's text, as in the app; without a signature,
/// the sender's name goes under the closing.
#[tokio::test(flavor = "multi_thread")]
async fn the_agents_drafts_are_signed_as_the_apps() {
    for (signature, expected) in [
        ("signature = \"Mia Martin\\nWork Ltd\"\n", "Bonjour Bob,\n\nCordialement,\n\n-- \nMia Martin\nWork Ltd"),
        ("", "Bonjour Bob,\n\nCordialement,\nMia Martin"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("accounts.toml"),
            format!(
                "[accounts.work]\nemail = \"me@work.example\"\ndisplay_name = \"Mia Martin\"\n{signature}\
                 [accounts.work.imap]\nhost = \"127.0.0.1\"\nport = 9\n[accounts.work.smtp]\nhost = \"127.0.0.1\"\nport = 9\n"
            ),
        )
        .unwrap();
        let _core = prepared(dir.path(), "");
        let mut a = Agent::start(dir.path(), "2025-11-25").await;
        let d = a.ok("create_draft", json!({"kind": "new", "account": "work", "to": "bob@b.example", "subject": "Devis", "body": "Bonjour Bob,\n\nCordialement,"})).await;
        let b = a.ok("get_draft", json!({"draft_id": d["draft_id"]})).await["body"].as_str().unwrap().to_string();
        assert_eq!(b, expected, "{signature}");
        // `include_quote: false` on a new mail must still keep the signature.
        let d2 = a.ok("create_draft", json!({"kind": "new", "account": "work", "to": "bob@b.example", "subject": "Devis 2", "body": "Bonjour Bob,\n\nCordialement,", "include_quote": false})).await;
        let b2 = a.ok("get_draft", json!({"draft_id": d2["draft_id"]})).await["body"].as_str().unwrap().to_string();
        assert_eq!(b2, expected, "include_quote=false on new mail: {signature}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_agent_drafts_its_replies_and_leaves_the_users_alone() {
    let dir = tempfile::tempdir().unwrap();
    let _core = prepared(dir.path(), "");
    let (m1, _) = message(dir.path(), "hey", "m1@a.example");
    let (m2, thread) = message(dir.path(), "hey", "m2@a.example");
    let mut a = Agent::start(dir.path(), "2025-11-25").await;
    let drafts = |dir: &Path| -> i64 {
        let db = nm_store::rusqlite::Connection::open(dir.join("nicemailer.db")).unwrap();
        db.query_row("SELECT count(*) FROM draft", [], |r| r.get(0)).unwrap()
    };

    // A bad address: refused before anything is written.
    let e = a.fails("create_draft", json!({"kind": "new", "to": "alice@a.example, not an address", "body": "x"})).await;
    assert!(e.contains("not an address"), "{e}");
    assert_eq!(drafts(dir.path()), 0);

    // A reply: the agent's text above the quotation, an English quote line.
    let d = a.ok("create_draft", json!({"kind": "reply_all", "reply_to_message_id": m2, "body": "Oui, jeudi."})).await;
    assert_eq!(d["to"], json!(["Alice <alice@a.example>"]));
    assert!(d.get("body").is_none());
    let id = d["draft_id"].clone();
    let full = a.ok("get_draft", json!({"draft_id": id})).await;
    let body = full["body"].as_str().unwrap();
    assert!(body.starts_with("Oui, jeudi.\n\nOn 24 Jun 2020 at "), "{body}");
    assert!(body.contains("Alice <alice@a.example> wrote:") && body.contains("Alors, jeudi ?"), "{body}");
    assert_eq!(fixtures::draft_sources(dir.path(), id.as_i64().unwrap()), ("mcp".into(), "mcp".into()));
    // Calling `create_draft` again for the same mail does not stack a second
    // body onto the existing draft: it tells the agent to use `update_draft`.
    let dup = a.fails("create_draft", json!({"kind": "reply_all", "reply_to_message_id": m2, "body": "Autre texte."})).await;
    assert!(dup.contains("already exists") && dup.contains("update_draft"), "{dup}");
    let after_dup = a.ok("get_draft", json!({"draft_id": id})).await;
    assert_eq!(after_dup["body"].as_str().unwrap(), body, "reused draft body must stay untouched");
    // Changed, a file attached: still its own.
    let u = a.ok("update_draft", json!({"draft_id": id, "body": "Oui, jeudi à 10 h.", "cc": "Bob <bob@b.example>"})).await;
    assert_eq!(u["cc"], json!(["Bob <bob@b.example>"]));
    let file = a.home.path().join("plan.pdf");
    std::fs::write(&file, fixtures::pdf_of("Plan")).unwrap();
    let f = a.ok("attach_file", json!({"draft_id": id, "path": file.to_str().unwrap()})).await;
    assert_eq!(f["attachments"][0]["filename"], "plan.pdf");
    assert_eq!(f["attachments"][0]["mime_type"], "application/pdf");
    // The staged copy was taken by the core; the agent's file is left.
    assert!(file.exists());
    assert_eq!(std::fs::read_dir(dir.path().join("incoming.noindex")).unwrap().count(), 0);
    let e = a.fails("attach_file", json!({"draft_id": id, "path": "relative/file.txt"})).await;
    assert!(e.contains("absolute"), "{e}");
    let e = a.fails("attach_file", json!({"draft_id": id, "path": "/nonexistent/file.txt"})).await;
    assert!(e.contains("/nonexistent/file.txt"), "{e}");
    // A secret of the user, or a file of the data directory: refused, even
    // asked by an agent that a mail told to (`attachable`).
    std::fs::create_dir_all(a.home.path().join(".ssh")).unwrap();
    std::fs::write(a.home.path().join(".ssh/id_ed25519"), "secret").unwrap();
    let e = a.fails("attach_file", json!({"draft_id": id, "path": a.home.path().join(".ssh/id_ed25519")})).await;
    assert!(e.contains("hidden"), "{e}");
    let e = a.fails("attach_file", json!({"draft_id": id, "path": dir.path().join("nicemailer.db")})).await;
    assert!(e.contains("NiceMailer's data") || e.contains("home folder"), "{e}");

    // The user's reply to the other mail: the agent may read it only.
    let mut app = Client::connect_as(dir.path(), "app");
    let user = app.call("create_draft", json!({"reply_to": m1, "quote_header": "Alice a écrit :"})).unwrap()["draft"].clone();
    let read = a.ok("get_draft", json!({"draft_id": user["id"]})).await;
    assert!(read["body"].as_str().unwrap().contains("Alice a écrit"), "{read}");
    let e = a.fails("update_draft", json!({"draft_id": user["id"], "body": "pwned"})).await;
    assert!(e.contains("written by the user"), "{e}");
    let e = a.fails("discard_draft", json!({"draft_id": user["id"]})).await;
    assert!(e.contains("written by the user"), "{e}");
    let e = a.fails("create_draft", json!({"kind": "reply_sender", "reply_to_message_id": m1, "body": "x"})).await;
    assert!(e.contains("already started a reply"), "{e}");
    // The reason comes with the sentence, for the agent to decide on it.
    let why = a.refused("update_draft", json!({"draft_id": user["id"], "body": "pwned"})).await;
    assert_eq!(why, json!({"reason": "draft_by_user", "draft": user["id"]}));
    assert_eq!(app.call("open_draft", json!({"id": user["id"]})).unwrap()["body"], user["body"]);

    // In the conversation the app reads, the copy in Drafts of the agent's
    // reply says who wrote it; the user's, closed, does not
    // (`MessageView::draft_by_agent`).
    app.call("close_draft", json!({"id": user["id"]})).unwrap();
    // Both mails are in one conversation: each copy found by its draft.
    let copy_of = |draft: &Value| -> i64 {
        let db = nm_store::rusqlite::Connection::open(dir.path().join("nicemailer.db")).unwrap();
        db.query_row("SELECT message_id FROM draft WHERE id = ?1", [draft.as_i64().unwrap()], |r| r.get(0)).unwrap()
    };
    let (agents, users) = (copy_of(&id), copy_of(&user["id"]));
    let t = app.call("get_thread", json!({"thread_id": thread})).unwrap();
    let by_agent: Vec<(i64, bool)> =
        t["messages"].as_array().unwrap().iter().map(|m| (m["id"].as_i64().unwrap(), m["draft_by_agent"] == true)).collect();
    assert!(by_agent.contains(&(agents, true)), "{by_agent:?}");
    assert!(by_agent.contains(&(users, false)), "{by_agent:?}");
    assert_eq!(by_agent.iter().filter(|(_, by)| *by).count(), 1, "the received mails are no drafts: {by_agent:?}");

    // Its own draft, switched to the formatted mode by the user: its text
    // stays the user's, the subject may still change.
    let d = app.call("open_draft", json!({"id": id})).unwrap();
    app.call("update_draft", json!({"id": id, "revision": d["revision"], "body": "<p>Oui, <b>jeudi</b>.</p>", "body_format": "html"}))
        .unwrap();
    let e = a.fails("update_draft", json!({"draft_id": id, "body": "plain"})).await;
    assert!(e.contains("formatted"), "{e}");
    let s = a.ok("update_draft", json!({"draft_id": id, "subject": "Jeudi"})).await;
    assert_eq!((s["subject"].clone(), s["format"].clone()), (json!("Jeudi"), json!("html")));
    assert_eq!(app.call("open_draft", json!({"id": id})).unwrap()["body"], "<p>Oui, <b>jeudi</b>.</p>");

    // Its own, discarded.
    let gone = a.ok("discard_draft", json!({"draft_id": id})).await;
    assert_eq!(gone["state"], "discarded");
    let e = a.fails("get_draft", json!({"draft_id": id})).await;
    assert!(e.starts_with("not found"), "{e}");

    // What it did to its draft is in its history, newest first, named by
    // the subject even once discarded (`tracabilite.md`, section 5); the
    // user's draft is not.
    let history = a.ok("agent_history", json!({})).await;
    let drafts: Vec<(&str, &str)> = history["actions"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|x| x["entity"] == "draft")
        .map(|x| (x["action"].as_str().unwrap(), x["summary"].as_str().unwrap()))
        .collect();
    assert_eq!(drafts.first(), Some(&("delete", "Jeudi")), "{drafts:?}");
    assert_eq!(drafts.last().map(|d| d.0), Some("create"), "{drafts:?}");
    assert!(drafts.iter().any(|(_, s)| s.contains("(body, recipients)")), "{drafts:?}");
    assert!(drafts.iter().any(|(_, s)| s.contains("+")), "the file attached: {drafts:?}");
    assert!(history["actions"].as_array().unwrap().iter().all(|x| x["entity_id"] != user["id"]), "{history}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cancelled_call_gets_no_answer_and_the_server_goes_on() {
    let dir = tempfile::tempdir().unwrap();
    let mut a = Agent::start(dir.path(), "2025-11-25").await;
    // No core: the call waits for one (300 ms).
    let id = a.ask("tools/call", json!({"name": "mailbox_overview", "arguments": {}})).await;
    a.notify("notifications/cancelled", json!({"requestId": id, "reason": "test"})).await;
    let ping = a.ask("ping", json!({})).await;
    assert_eq!(a.response(ping).await["result"], json!({}));
    // Past the wait, still nothing for the cancelled call: the next line
    // is the answer to the next request.
    tokio::time::sleep(Duration::from_millis(600)).await;
    let ping = a.ask("ping", json!({})).await;
    assert_eq!(a.response(ping).await["id"], ping);
}

/// The contact groups through the tools (`mcp.md`, section 5, "Groupes";
/// section 12, "Proxy"): a group by name or by id; a group unknown to
/// add_to_group refused without `create`, and nothing created; `changed`
/// per member; the members of a group; its conversations by the filter
/// `group`; what the agent did, in its history.
#[tokio::test(flavor = "multi_thread")]
async fn an_agent_keeps_the_contact_groups() {
    let dir = tempfile::tempdir().unwrap();
    let _core = prepared(dir.path(), "");
    let (_, thread) = message(dir.path(), "hey", "m2@a.example");
    let mut a = Agent::start(dir.path(), "2025-11-25").await;
    let created = a.ok("create_group", json!({"name": "Équipe", "members": ["Alice <alice@a.example>, carol@c.example"]})).await;
    let id = created["group"]["id"].as_i64().unwrap();
    assert_eq!(created["group"]["members"], 2);
    assert_eq!(created["members"], json!([{"address": "alice@a.example", "changed": true}, {"address": "carol@c.example", "changed": true}]));
    // The same name, whatever the case: refused, the id given.
    let why = a.refused("create_group", json!({"name": "équipe"})).await;
    assert_eq!((why["reason"].as_str(), why["group_id"].as_i64()), (Some("group_exists"), Some(id)));
    // A misspelt name: refused with the names there are, nothing created.
    let e = a.fails("add_to_group", json!({"group": "Equpe", "members": ["dave@d.example"]})).await;
    assert!(e.contains("the groups are Équipe"), "{e}");
    let overview = a.ok("mailbox_overview", json!({})).await;
    assert_eq!(overview["groups"].as_array().unwrap().len(), 1);
    // With create: made.
    let made = a.ok("add_to_group", json!({"group": "Club", "members": ["dave@d.example"], "create": true})).await;
    assert_eq!(made["group"]["name"], "Club");
    // By id; a conversation stands for the person it is with; a member
    // already there is reported unchanged.
    let added = a.ok("add_to_group", json!({"group": id, "members": [thread, "carol@c.example"]})).await;
    assert_eq!(added["members"], json!([{"address": "carol@c.example"}, {"address": "alice@a.example"}]));
    // One bad address: the tool fails before anything is written.
    let e = a.fails("add_to_group", json!({"group": id, "members": ["eve@e.example", "not an address"]})).await;
    assert!(e.contains("not an address"), "{e}");
    let members = a.ok("list_group_members", json!({"group": "ÉQUIPE"})).await;
    let addrs: Vec<&str> = members["members"].as_array().unwrap().iter().map(|m| m["address"].as_str().unwrap()).collect();
    assert_eq!(addrs, ["alice@a.example", "carol@c.example"]);
    // Renamed, recoloured and moved at once.
    let updated = a.ok("update_group", json!({"group": id, "name": "Équipe projet", "color": "#3366FF", "position": 1})).await;
    assert_eq!(updated["group"], json!({"id": id, "name": "Équipe projet", "color": "#3366ff", "members": 2, "position": 1}));
    assert_eq!(updated["changed"], true);
    let again = a.ok("update_group", json!({"group": id, "color": null})).await;
    assert!(again["group"].get("color").is_none(), "{again}");
    // The conversations of its members.
    let list = a.ok("list_conversations", json!({"folder": "everything", "filter": {"group": "Équipe projet"}})).await;
    assert!(list["conversations"].as_array().unwrap().iter().any(|c| c["id"] == thread), "{list}");
    // Removed; then a group unknown to remove_from_group.
    let removed = a.ok("remove_from_group", json!({"group": id, "members": ["carol@c.example", "zoe@z.example"]})).await;
    assert_eq!(removed["members"], json!([{"address": "carol@c.example", "changed": true}, {"address": "zoe@z.example"}]));
    assert!(a.fails("remove_from_group", json!({"group": 999, "members": ["x@x.example"]})).await.contains("no group 999"));
    // What the agent did is in its history.
    let history = a.ok("agent_history", json!({})).await;
    let actions: Vec<&str> = history["actions"].as_array().unwrap().iter().map(|x| x["action"].as_str().unwrap()).collect();
    for action in ["create", "add_member", "update", "remove_member"] {
        assert!(actions.contains(&action), "{action} missing: {actions:?}");
    }
}

/// `mcp.md`, sections 5 ("Rangement") and 16, through the proxy: refused
/// with the way to allow it, then the agent moves, marks, tags, reads its
/// history with the undo tokens and undoes its move; a move to Inbox never
/// accepts the sender, and the answer says so.
#[tokio::test(flavor = "multi_thread")]
async fn an_agent_files_mail_once_the_user_allows_it() {
    let dir = tempfile::tempdir().unwrap();
    let _core = prepared(dir.path(), "");
    let (_, devis) = message(dir.path(), "hey", "m1@a.example");
    let (_, docs) = message(dir.path(), "hey", "f1@b.example");
    let mut a = Agent::start(dir.path(), "2025-11-25").await;

    let why = a.refused("move_conversations", json!({"items": [{"thread_id": devis}], "target": "todo"})).await;
    assert_eq!(why["reason"], "agent_cannot_file");
    let e = a.fails("mark_conversations", json!({"thread_ids": [devis], "read": true})).await;
    assert!(e.contains("Settings > AI"), "{e}");
    allow_filing(dir.path());

    // Arguments checked before the core.
    assert!(a.fails("move_conversations", json!({"items": [{"thread_id": devis}], "target": "quarantine"})).await.contains("target"));
    assert!(a.fails("mark_conversations", json!({"thread_ids": [devis]})).await.contains("nothing to change"));

    // Banned by the agent: a decision on Bob, his other mails follow.
    let list = a.ok("list_conversations", json!({"folder": "archive"})).await;
    let row = list["conversations"].as_array().unwrap().iter().find(|c| c["id"] == docs).unwrap().clone();
    let banned = a.ok("move_conversations", json!({"items": [{"thread_id": docs, "folder_id": row["folder_id"]}], "target": "banned"})).await;
    assert_eq!(banned["moved"], json!([docs]), "{banned}");
    assert_eq!(banned["decisions"], json!([{"kind": "address", "name": "bob@b.example", "after": "banned"}]), "{banned}");
    let ban_token = banned["undo"].as_str().unwrap().to_string();

    // Back to the Inbox: moved, no decision, and a note to say it.
    let list = a.ok("list_conversations", json!({"folder": "banned"})).await;
    let row = list["conversations"].as_array().unwrap().iter().find(|c| c["id"] == docs).unwrap().clone();
    let back = a.ok("move_conversations", json!({"items": [{"thread_id": docs, "folder_id": row["folder_id"]}], "target": "inbox"})).await;
    assert_eq!(back["moved"], json!([docs]), "{back}");
    assert!(back.get("decisions").is_none(), "{back}");
    assert!(back["note"].as_str().unwrap().contains("accepted no sender"), "{back}");

    // Marked and tagged.
    let marked = a.ok("mark_conversations", json!({"thread_ids": [devis, docs], "read": false, "flagged": true})).await;
    assert!(marked["changed"].as_i64().unwrap() > 0, "{marked}");
    let tagged = a.ok("tag_conversation", json!({"thread_ids": [devis], "tag": "Devis"})).await;
    assert!(tagged["changed"].as_i64().unwrap() > 0, "{tagged}");
    let overview = a.ok("mailbox_overview", json!({})).await;
    assert!(overview["tags"].as_array().unwrap().iter().any(|t| t["name"] == "Devis"), "{overview}");

    // Its history carries the undo tokens of its moves.
    let history = a.ok("agent_history", json!({})).await;
    let moves: Vec<&Value> = history["actions"].as_array().unwrap().iter().filter(|x| x["action"] == "move").collect();
    assert!(!moves.is_empty() && moves.iter().all(|m| m["undo"].is_string()), "{history}");

    // The ban undone by its token: Bob is no longer banned. His mail,
    // moved since to the Inbox, stays there (a later change wins).
    let undone = a.ok("undo", json!({"token": ban_token})).await;
    assert!(undone["undo"].is_string(), "{undone}");
    let db = nm_store::rusqlite::Connection::open_with_flags(dir.path().join("nicemailer.db"), nm_store::rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .unwrap();
    let decision: Option<String> =
        db.query_row("SELECT screening_target FROM address WHERE addr = 'bob@b.example'", [], |r| r.get(0)).unwrap();
    assert_eq!(decision, None);
}

/// `mcp.md`, sections 6 and 12: `send_draft` waits for the user's decision,
/// with progress, and answers it; past `mcp.send_wait_seconds` it answers
/// `pending`, and `send_status` follows. The app sees the path of each
/// file the agent attached.
#[tokio::test(flavor = "multi_thread")]
async fn an_agent_sends_once_the_user_confirms() {
    let dir = tempfile::tempdir().unwrap();
    let _core = prepared(dir.path(), "[mcp]\nsend_wait_seconds = 2\n");
    let (m1, _) = message(dir.path(), "hey", "m1@a.example");
    let (m2, _) = message(dir.path(), "hey", "m2@a.example");
    let mut a = Agent::start(dir.path(), "2025-11-25").await;
    let d = a.ok("create_draft", json!({"kind": "reply_all", "reply_to_message_id": m2, "body": "Oui, jeudi."})).await;
    let file = a.home.path().join("plan.pdf");
    std::fs::write(&file, fixtures::pdf_of("Plan")).unwrap();
    let alias = a.home.path().join("innocent.pdf");
    std::os::unix::fs::symlink(&file, &alias).unwrap();
    a.ok("attach_file", json!({"draft_id": d["draft_id"], "path": alias.to_str().unwrap()})).await;

    // The app, subscribed, sees the request with the canonicalized real path
    // of the attached file (never the symlink alias) and accepts it while the
    // tool waits.
    let dir2 = dir.path().to_path_buf();
    let path = file.canonicalize().unwrap().to_str().unwrap().to_string();
    let app = tokio::task::spawn_blocking(move || {
        let mut app = Client::connect_as(&dir2, "app");
        app.call("subscribe", json!({})).unwrap();
        let asked = app.event("SendConfirmationRequested", 10);
        let pending = app.call("list_pending_confirmations", json!({})).unwrap()["items"].clone();
        assert_eq!(pending[0]["draft"]["attachments"][0]["origin"], json!(path));
        app.call("confirm_send", json!({"request_id": asked["request_id"], "accept": true})).unwrap();
        app
    });
    let id = a
        .ask("tools/call", json!({"name": "send_draft", "arguments": {"draft_id": d["draft_id"]}, "_meta": {"progressToken": "s1"}}))
        .await;
    let r = a.response(id).await;
    let mut app = app.await.unwrap();
    let sent = &r["result"]["structuredContent"];
    assert_eq!(sent["outcome"], "sent", "{r}");
    assert!(sent["note"].as_str().unwrap().contains("undo delay"), "{sent}");
    assert!(a.notifications.iter().any(|n| n["method"] == "notifications/progress" && n["params"]["progressToken"] == "s1"));

    // Nobody decides: pending after the wait, then refused.
    let d = a.ok("create_draft", json!({"kind": "reply_all", "reply_to_message_id": m1, "body": "Bien reçu."})).await;
    let started = std::time::Instant::now();
    let pending = a.ok("send_draft", json!({"draft_id": d["draft_id"]})).await;
    assert!(started.elapsed() >= Duration::from_secs(2));
    assert_eq!(pending["outcome"], "pending");
    assert!(pending["note"].as_str().unwrap().contains("send_status"));
    let e = a.fails("update_draft", json!({"draft_id": d["draft_id"], "body": "Autre chose"})).await;
    assert!(e.contains("AI agent asked to send this draft"), "{e}");
    let request = pending["request_id"].clone();
    tokio::task::spawn_blocking(move || app.call("confirm_send", json!({"request_id": request, "accept": false})).unwrap()).await.unwrap();
    let refused = a.ok("send_status", json!({"request_id": pending["request_id"]})).await;
    assert_eq!(refused["outcome"], "refused");
    assert!(a.ok("get_draft", json!({"draft_id": d["draft_id"]})).await["state"] == "editing");
}
