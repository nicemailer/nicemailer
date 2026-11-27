//! The scripted scenarios (`--script <file>`, `make tui-test`;
//! `specifications/tui.md`, section 11.2): a `.tuiscript` file is played
//! against a **real core** on a temporary database, but drawn into a
//! `TestBackend` — no real terminal, no key sent to a window the user may be
//! using. The exposed state is the JSON of [`state_json`], documented in
//! `docs/testing.md`.
//!
//! ```text
//! # open, go down, read
//! wait list.count >= 10
//! key j
//! key j
//! expect selected.index = 2
//! key enter
//! wait reader.loaded = true
//! expect reader.subject = "…"
//! snapshot reading
//! ```

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::Value;
use tokio::sync::mpsc;

use crate::app::{Runner, TICK};
use crate::keys::Key;
use crate::state::{Input, state_json};
use crate::view;

/// One line of a scenario.
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    /// `size 100 30`: the terminal the scenario plays on.
    Size(u16, u16),
    /// `key j`, `key alt-enter`, `key esc`…
    Key(Key),
    /// `wait <expr>`: pumps the loop until the expression holds, or fails
    /// after the timeout.
    Wait(Expr),
    /// `expect <expr>`: checks the state now.
    Expect(Expr),
    /// `snapshot <name>`: writes the screen to `<name>.txt`.
    Snapshot(String),
    /// `paste "text"`: text pasted in the terminal (bracketed paste); `\n`
    /// in the quotes is a line break.
    Paste(String),
}

/// `list.count >= 10`, `selected.subject = "Devis"`, `reader.loaded = true`.
#[derive(Debug, Clone, PartialEq)]
pub struct Expr {
    path: Vec<String>,
    op: Op,
    value: Value,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Op {
    Eq,
    Ne,
    Ge,
    Le,
    Gt,
    Lt,
}

/// Parses a scenario: one command per line, `#` starts a comment, blank
/// lines are skipped. Returns the line number of each command, for the
/// errors.
pub fn parse_script(text: &str) -> Result<Vec<(usize, Command)>, String> {
    let mut out = Vec::new();
    for (i, line) in text.lines().enumerate() {
        let line = strip_comment(line).trim();
        if line.is_empty() {
            continue;
        }
        let lineno = i + 1;
        let mut words = line.split_whitespace();
        let head = words.next().unwrap();
        let rest = line[head.len()..].trim_start();
        let command = match head {
            "size" => {
                let mut parts = rest.split_whitespace();
                let w = parts.next().and_then(|w| w.parse().ok()).ok_or_else(|| format!("line {lineno}: size needs <width> <height>"))?;
                let h = parts.next().and_then(|w| w.parse().ok()).ok_or_else(|| format!("line {lineno}: size needs <width> <height>"))?;
                Command::Size(w, h)
            }
            "key" => Command::Key(Key::parse(rest).ok_or_else(|| format!("line {lineno}: unknown key {rest:?}"))?),
            "wait" => Command::Wait(parse_expr(rest).ok_or_else(|| format!("line {lineno}: wait needs <expr>"))?),
            "expect" => Command::Expect(parse_expr(rest).ok_or_else(|| format!("line {lineno}: expect needs <expr>"))?),
            "snapshot" => Command::Snapshot(rest.to_string()),
            "paste" => {
                let text = rest.strip_prefix('"').and_then(|r| r.strip_suffix('"')).ok_or_else(|| format!("line {lineno}: paste needs \"text\""))?;
                Command::Paste(text.replace("\\n", "\n"))
            }
            other => return Err(format!("line {lineno}: unknown command {other:?}")),
        };
        out.push((lineno, command));
    }
    Ok(out)
}

/// A line without its comment: `#` starts one, except inside a "quoted
/// string" (`expect selected.subject = "Re: #42"`).
fn strip_comment(line: &str) -> &str {
    let mut quoted = false;
    for (i, c) in line.char_indices() {
        match c {
            '"' => quoted = !quoted,
            '#' if !quoted => return &line[..i],
            _ => {}
        }
    }
    line
}

/// Parses `list.count >= 10`: a dotted path, an operator, a value (a
/// `"quoted string"`, a number, `true`, `false`, `null`).
fn parse_expr(text: &str) -> Option<Expr> {
    let (path, rest) = text.split_once(' ')?;
    let rest = rest.trim_start();
    let op = [">=", "<=", "!=", "=", ">", "<"].iter().find_map(|o| rest.strip_prefix(o).map(|tail| (*o, tail)))?;
    let value_text = op.1.trim_start();
    let value = if let Some(s) = value_text.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
        Value::String(s.to_string())
    } else if value_text == "true" {
        Value::Bool(true)
    } else if value_text == "false" {
        Value::Bool(false)
    } else if value_text == "null" {
        Value::Null
    } else if let Ok(n) = value_text.parse::<i64>() {
        Value::from(n)
    } else if let Ok(n) = value_text.parse::<f64>() {
        Value::from(n)
    } else {
        return None;
    };
    Some(Expr { path: path.split('.').map(str::to_string).collect(), op: match op.0 {
        "=" => Op::Eq,
        "!=" => Op::Ne,
        ">=" => Op::Ge,
        "<=" => Op::Le,
        ">" => Op::Gt,
        "<" => Op::Lt,
        _ => unreachable!(),
    }, value })
}

/// Evaluates an expression against the state's JSON.
pub fn eval(expr: &Expr, state: &Value) -> Option<bool> {
    let mut current = state;
    for key in &expr.path {
        current = current.get(key)?;
    }
    let as_num = |v: &Value| v.as_f64();
    Some(match expr.op {
        Op::Eq => current == &expr.value,
        Op::Ne => current != &expr.value,
        Op::Ge => as_num(current)? >= as_num(&expr.value)?,
        Op::Le => as_num(current)? <= as_num(&expr.value)?,
        Op::Gt => as_num(current)? > as_num(&expr.value)?,
        Op::Lt => as_num(current)? < as_num(&expr.value)?,
    })
}

/// How long a `wait` may run before the scenario fails.
const WAIT_TIMEOUT: Duration = Duration::from_secs(15);

/// Plays a scenario file against the core of `data_dir`. Draws into a
/// `TestBackend`; snapshots go to `$NM_TUI_SNAPSHOT_DIR` or `./tui-snapshots`.
pub async fn run_script(script: &Path, data_dir: &Path, start_core: bool) -> anyhow::Result<()> {
    let text = std::fs::read_to_string(script).map_err(|e| anyhow::anyhow!("{}: {e}", script.display()))?;
    let commands = parse_script(&text).map_err(|e| anyhow::anyhow!("{}: {e}", script.display()))?;
    let (mut runner, mut mailbox) = Runner::new((80, 24), data_dir.to_path_buf(), start_core);
    // Script mode: the effects never touch the screen, Downloads or the
    // clipboard, they only report their message.
    runner.script = true;
    let mut size = (80u16, 24u16);
    let mut backend = ratatui::backend::TestBackend::new(size.0, size.1);
    let mut terminal = ratatui::Terminal::new(backend.clone())?;
    let snapshot_dir = std::env::var_os("NM_TUI_SNAPSHOT_DIR").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("tui-snapshots"));
    std::fs::create_dir_all(&snapshot_dir)?;

    let mut tick = tokio::time::interval(TICK);
    // Pumps the loop: one input from the mailbox, or the tick. Returns false
    // on timeout.
    async fn pump(runner: &mut Runner, mailbox: &mut mpsc::Receiver<Input>, tick: &mut tokio::time::Interval, timeout: Duration) -> bool {
        tokio::select! {
            input = mailbox.recv() => {
                if let Some(input) = input {
                    runner.handle(input).await;
                    runner.settle_editors().await;
                    true
                } else {
                    false
                }
            }
            _ = tick.tick() => {
                runner.handle(Input::Tick).await;
                true
            }
            _ = tokio::time::sleep(timeout) => false,
        }
    }

    fn draw(runner: &Runner, terminal: &mut ratatui::Terminal<ratatui::backend::TestBackend>) {
        if runner.state.needs_draw {
            terminal.draw(|frame| view::view(&runner.state, frame)).unwrap();
        }
    }

    for (lineno, command) in &commands {
        match command {
            Command::Size(w, h) => {
                size = (*w, *h);
                backend = ratatui::backend::TestBackend::new(size.0, size.1);
                terminal = ratatui::Terminal::new(backend.clone())?;
                runner.handle(Input::Resize(*w, *h)).await;
                draw(&runner, &mut terminal);
            }
            Command::Key(key) => {
                runner.handle(Input::Key(*key)).await;
                // The editor a key asked for runs here, without a terminal
                // (the scenario points `EDITOR` at a fake one).
                runner.settle_editors().await;
                draw(&runner, &mut terminal);
            }
            Command::Wait(expr) => {
                let deadline = Instant::now() + WAIT_TIMEOUT;
                loop {
                    if eval(expr, &state_json(&runner.state)) == Some(true) {
                        break;
                    }
                    if Instant::now() > deadline {
                        return Err(anyhow::anyhow!(
                            "{}: line {lineno}: wait timed out: {} — state: {}",
                            script.display(),
                            expr_text(expr),
                            serde_json::to_string_pretty(&state_json(&runner.state)).unwrap()
                        ));
                    }
                    pump(&mut runner, &mut mailbox, &mut tick, Duration::from_millis(50)).await;
                    draw(&runner, &mut terminal);
                }
            }
            Command::Expect(expr) => {
                // Let the answers in flight arrive, without blocking forever.
                for _ in 0..20 {
                    if !pump(&mut runner, &mut mailbox, &mut tick, Duration::from_millis(10)).await {
                        break;
                    }
                }
                draw(&runner, &mut terminal);
                if eval(expr, &state_json(&runner.state)) != Some(true) {
                    return Err(anyhow::anyhow!(
                        "{}: line {lineno}: expect failed: {} — state: {}",
                        script.display(),
                        expr_text(expr),
                        serde_json::to_string_pretty(&state_json(&runner.state)).unwrap()
                    ));
                }
            }
            Command::Paste(text) => {
                runner.handle(Input::Paste(text.clone())).await;
                draw(&runner, &mut terminal);
            }
            Command::Snapshot(name) => {
                draw(&runner, &mut terminal);
                let path = snapshot_dir.join(format!("{name}.txt"));
                std::fs::write(&path, view::render_to_string(&runner.state, size.0, size.1))?;
                println!("snapshot {name} -> {}", path.display());
            }
        }
        if runner.state.quit {
            break;
        }
    }
    Ok(())
}

fn expr_text(expr: &Expr) -> String {
    let op = match expr.op {
        Op::Eq => "=",
        Op::Ne => "!=",
        Op::Ge => ">=",
        Op::Le => "<=",
        Op::Gt => ">",
        Op::Lt => "<",
    };
    format!("{}{op}{}", expr.path.join("."), expr.value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_commands() {
        let script = "# comment\n\nsize 100 30\nkey j\nkey alt-shift-enter\nwait list.count >= 10\nexpect selected.subject = \"Devis toiture\"\nexpect reader.loaded = true\nsnapshot reading\n";
        let commands = parse_script(script).unwrap();
        assert_eq!(commands.len(), 7);
        assert_eq!(commands[0].1, Command::Size(100, 30));
        assert_eq!(commands[1].1, Command::Key(Key::parse("j").unwrap()));
        assert_eq!(commands[2].1, Command::Key(Key::parse("alt-shift-enter").unwrap()));
        assert!(matches!(&commands[3].1, Command::Wait(e) if e.path == ["list", "count"] && e.value == Value::from(10)));
        assert!(matches!(&commands[4].1, Command::Expect(e) if e.path == ["selected", "subject"] && e.value == Value::String("Devis toiture".into())));
        assert!(matches!(&commands[5].1, Command::Expect(e) if e.path == ["reader", "loaded"] && e.value == Value::Bool(true)));
        assert_eq!(commands[6].1, Command::Snapshot("reading".into()));
        assert!(parse_script("key \u{1b}").is_err());
        // A `#` inside a quoted value is not a comment.
        let commands = parse_script("expect selected.subject = \"Re: #42\" # the issue").unwrap();
        assert!(matches!(&commands[0].1, Command::Expect(e) if e.value == Value::String("Re: #42".into())));
        assert!(parse_script("frobnicate x").is_err());
        assert_eq!(parse_script("paste \"a@x.fr,\\nb@y.fr\"").unwrap()[0].1, Command::Paste("a@x.fr,\nb@y.fr".into()));
    }

    #[test]
    fn evaluates_expressions() {
        let state = serde_json::json!({"list": {"count": 12}, "selected": {"subject": "Hi"}, "reader": {"loaded": true}});
        let e = parse_expr("list.count >= 10").unwrap();
        assert_eq!(eval(&e, &state), Some(true));
        let e = parse_expr("list.count < 10").unwrap();
        assert_eq!(eval(&e, &state), Some(false));
        let e = parse_expr("selected.subject = \"Hi\"").unwrap();
        assert_eq!(eval(&e, &state), Some(true));
        let e = parse_expr("reader.loaded = true").unwrap();
        assert_eq!(eval(&e, &state), Some(true));
        // A missing path cannot be evaluated: None, not false.
        let e = parse_expr("reader.missing = null").unwrap();
        assert_eq!(eval(&e, &state), None);
    }
}
