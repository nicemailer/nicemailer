//! `nicemailer keymap add | remove | reset` (`raccourcis.md`, section 9):
//! each sends one change of `keymap_set` to the core and says what it did.
//! The core is played by a thread of the test, which records the request
//! and answers as the real one does; `keymap_set` itself is tested against
//! the real core in `nm-daemon/tests/keymap_rpc.rs`.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::path::Path;
use std::process::Command;
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

/// A fake core on `dir`, answering `keymap_set` with `answer` (a result, or
/// an `error` object). Returns the params of the `keymap_set` received.
fn fake_core(dir: &Path, answer: Value) -> Arc<Mutex<Option<Value>>> {
    let listener = UnixListener::bind(dir.join("core.sock")).unwrap();
    let seen = Arc::new(Mutex::new(None));
    let record = seen.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            while reader.read_line(&mut line).unwrap_or(0) > 0 {
                let req: Value = serde_json::from_str(&line).unwrap();
                line.clear();
                let reply = if req["method"] == "hello" {
                    json!({"jsonrpc": "2.0", "id": req["id"], "result": {"protocol_version": 1, "core_version": "0"}})
                } else {
                    *record.lock().unwrap() = Some(req["params"].clone());
                    match answer.get("error") {
                        Some(e) => json!({"jsonrpc": "2.0", "id": req["id"], "error": e}),
                        None => json!({"jsonrpc": "2.0", "id": req["id"], "result": answer}),
                    }
                };
                writeln!(stream, "{reply}").unwrap();
            }
        }
    });
    seen
}

fn cli(dir: &Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_nicemailer")).arg("--data-dir").arg(dir).args(args).output().unwrap()
}

fn written(displaced: Value) -> Value {
    json!({
        "keymap": {"path": "/tmp/example/keymap.toml", "exists": true, "contexts": {}, "menus": [], "error": null, "warnings": []},
        "displaced": displaced,
        "undo": {"text": "", "expected": "0"},
    })
}

#[test]
fn add_sends_one_change_and_says_the_key_taken() {
    let dir = tempfile::tempdir().unwrap();
    let seen = fake_core(dir.path(), written(json!([{"table": "mail", "key": "d", "action": "mail.archive"}])));
    let out = cli(dir.path(), &["keymap", "add", "mail", "mail.delete", "d"]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(
        seen.lock().unwrap().clone().unwrap(),
        json!({"changes": [{"op": "add", "table": "mail", "action": "mail.delete", "key": "d"}]})
    );
    assert_eq!(stdout, "/tmp/example/keymap.toml: written\nd no longer runs mail.archive in [mail]\n");
}

#[test]
fn add_in_a_menu_sets_the_rows_key() {
    let dir = tempfile::tempdir().unwrap();
    let seen = fake_core(dir.path(), written(json!([])));
    let out = cli(dir.path(), &["keymap", "add", "menu.save", "save.text", "x"]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(
        seen.lock().unwrap().clone().unwrap(),
        json!({"changes": [{"op": "set_menu_key", "menu": "save", "action": "save.text", "key": "x"}]})
    );
}

#[test]
fn remove_and_reset_send_their_change() {
    for (args, change) in [
        (vec!["keymap", "remove", "mail", "list.down", "j"], json!({"op": "remove", "table": "mail", "action": "list.down", "key": "j"})),
        (vec!["keymap", "reset", "mail", "mail.archive"], json!({"op": "reset", "table": "mail", "action": "mail.archive"})),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let seen = fake_core(dir.path(), written(json!([])));
        let out = cli(dir.path(), &args);
        assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(seen.lock().unwrap().clone().unwrap(), json!({"changes": [change]}), "{args:?}");
    }
}

#[test]
fn a_refusal_is_said_with_status_1() {
    let dir = tempfile::tempdir().unwrap();
    let error = json!({"error": {
        "code": -32602,
        "message": "j types a character, and text is typed in [compose]: add ctrl- or cmd-, or use a named key",
        "data": {"reason": "key_types_character", "key": "j", "table": "compose"},
    }});
    fake_core(dir.path(), error);
    let out = cli(dir.path(), &["keymap", "add", "compose", "compose.send", "j"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("j types a character"), "{}", String::from_utf8_lossy(&out.stderr));
}
