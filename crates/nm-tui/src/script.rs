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
//! screen_contains "…"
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
    /// `screen_contains "text"`: checks that the rendered screen contains text.
    ScreenContains(String),
    /// `snapshot <name>`: writes the screen to `<name>.txt`.
    Snapshot(String),
    /// `paste "text"`: text pasted in the terminal (bracketed paste); `\n`
    /// in the quotes is a line break.
    Paste(String),
}

/// `list.count >= 10`, `selected.subject = "Devis"`, `reader.loaded = true`,
/// `status contains "moved"`.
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
    Contains,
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
            "screen_contains" => {
                let text = unquote(rest).ok_or_else(|| format!("line {lineno}: screen_contains needs \"text\""))?;
                Command::ScreenContains(text)
            }
            "snapshot" => {
                if !is_safe_snapshot_name(rest) {
                    return Err(format!("line {lineno}: invalid snapshot name {rest:?}"));
                }
                Command::Snapshot(rest.to_string())
            }
            "paste" => {
                let text = unquote(rest).ok_or_else(|| format!("line {lineno}: paste needs \"text\""))?;
                Command::Paste(text)
            }
            other => return Err(format!("line {lineno}: unknown command {other:?}")),
        };
        out.push((lineno, command));
    }
    Ok(out)
}

/// Validates a snapshot name so scripts cannot write outside `snapshot_dir`.
fn is_safe_snapshot_name(name: &str) -> bool {
    !name.is_empty()
        && !name.contains('/')
        && !name.contains('\\')
        && !name.contains("..")
        && !name.starts_with('.')
        && name.chars().all(|c| !c.is_control() && !c.is_whitespace())
}

/// Unquotes `"…"` with `\n`, `\"`, and `\\` escape handling.
fn unquote(text: &str) -> Option<String> {
    let inner = text.strip_prefix('"')?.strip_suffix('"')?;
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('"') => out.push('"'),
                Some('\\') => out.push('\\'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => return None,
            }
        } else {
            out.push(c);
        }
    }
    Some(out)
}

/// A line without its comment: `#` starts one, except inside a "quoted
/// string" (`expect selected.subject = "Re: #42"`), respecting `\"` escapes.
fn strip_comment(line: &str) -> &str {
    let mut quoted = false;
    let mut escaped = false;
    for (i, c) in line.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match c {
            '\\' if quoted => escaped = true,
            '"' => quoted = !quoted,
            '#' if !quoted => return &line[..i],
            _ => {}
        }
    }
    line
}

/// Parses `list.count >= 10` or `status contains "moved"`: a dotted path, an
/// operator, a value (a `"quoted string"`, a number, `true`, `false`, `null`).
fn parse_expr(text: &str) -> Option<Expr> {
    let (path, rest) = text.split_once(' ')?;
    let rest = rest.trim_start();
    let (op, tail) = if let Some(tail) = rest.strip_prefix("contains").filter(|t| t.is_empty() || t.starts_with(char::is_whitespace)) {
        (Op::Contains, tail)
    } else {
        let (sym, tail) = [">=", "<=", "!=", "=", ">", "<"].iter().find_map(|o| rest.strip_prefix(o).map(|t| (*o, t)))?;
        let op = match sym {
            "=" => Op::Eq,
            "!=" => Op::Ne,
            ">=" => Op::Ge,
            "<=" => Op::Le,
            ">" => Op::Gt,
            "<" => Op::Lt,
            _ => unreachable!(),
        };
        (op, tail)
    };
    let value_text = tail.trim_start();
    let value = if value_text.starts_with('"') {
        Value::String(unquote(value_text)?)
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
    Some(Expr { path: path.split('.').map(str::to_string).collect(), op, value })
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
        Op::Contains => {
            let needle = expr.value.as_str()?;
            current.as_str()?.contains(needle)
        }
    })
}

/// How long a `wait` may run before the scenario fails.
const WAIT_TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Clone, Copy, PartialEq, Eq)]
enum PumpOutcome {
    Event,
    Timeout,
    Closed,
}

/// Plays a scenario file against the core of `data_dir`. Draws into a
/// `TestBackend`; snapshots go to `$NM_TUI_SNAPSHOT_DIR` or `./tui-snapshots`.
pub async fn run_script(script: &Path, data_dir: &Path, start_core: bool) -> anyhow::Result<()> {
    let text = std::fs::read_to_string(script).map_err(|e| anyhow::anyhow!("{}: {e}", script.display()))?;
    let commands = parse_script(&text).map_err(|e| anyhow::anyhow!("{}: {e}", script.display()))?;
    let (mut runner, mut mailbox) = Runner::new((80, 24), data_dir.to_path_buf(), start_core);
    // Script mode: the effects never touch the screen, Downloads or the
    // clipboard, they only report their message.
    runner.script = true;
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 24))?;
    let snapshot_dir = std::env::var_os("NM_TUI_SNAPSHOT_DIR").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("tui-snapshots"));
    std::fs::create_dir_all(&snapshot_dir)?;

    let mut tick = tokio::time::interval(TICK);
    async fn pump(runner: &mut Runner, mailbox: &mut mpsc::Receiver<Input>, tick: &mut tokio::time::Interval, timeout: Duration) -> PumpOutcome {
        tokio::select! {
            input = mailbox.recv() => {
                if let Some(input) = input {
                    runner.handle(input).await;
                    runner.settle_editors().await;
                    PumpOutcome::Event
                } else {
                    PumpOutcome::Closed
                }
            }
            _ = tick.tick() => {
                runner.handle(Input::Tick).await;
                PumpOutcome::Event
            }
            _ = tokio::time::sleep(timeout) => PumpOutcome::Timeout,
        }
    }

    fn draw(runner: &mut Runner, terminal: &mut ratatui::Terminal<ratatui::backend::TestBackend>, force: bool) {
        if force || runner.state.needs_draw {
            terminal.draw(|frame| view::view(&runner.state, frame)).unwrap();
            runner.state.needs_draw = false;
        }
    }

    for (lineno, command) in &commands {
        match command {
            Command::Size(w, h) => {
                terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(*w, *h))?;
                runner.handle(Input::Resize(*w, *h)).await;
                draw(&mut runner, &mut terminal, true);
            }
            Command::Key(key) => {
                runner.handle(Input::Key(*key)).await;
                // The editor a key asked for runs here, without a terminal
                // (the scenario points `EDITOR` at a fake one).
                runner.settle_editors().await;
                draw(&mut runner, &mut terminal, false);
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
                    if pump(&mut runner, &mut mailbox, &mut tick, Duration::from_millis(50)).await == PumpOutcome::Closed {
                        return Err(anyhow::anyhow!(
                            "{}: line {lineno}: mailbox closed while waiting for {} — state: {}",
                            script.display(),
                            expr_text(expr),
                            serde_json::to_string_pretty(&state_json(&runner.state)).unwrap()
                        ));
                    }
                    draw(&mut runner, &mut terminal, false);
                }
            }
            Command::Expect(expr) => {
                // Let the answers in flight arrive, without blocking forever.
                for _ in 0..20 {
                    if pump(&mut runner, &mut mailbox, &mut tick, Duration::from_millis(10)).await != PumpOutcome::Event {
                        break;
                    }
                }
                draw(&mut runner, &mut terminal, false);
                if eval(expr, &state_json(&runner.state)) != Some(true) {
                    return Err(anyhow::anyhow!(
                        "{}: line {lineno}: expect failed: {} — state: {}",
                        script.display(),
                        expr_text(expr),
                        serde_json::to_string_pretty(&state_json(&runner.state)).unwrap()
                    ));
                }
            }
            Command::ScreenContains(needle) => {
                for _ in 0..20 {
                    if pump(&mut runner, &mut mailbox, &mut tick, Duration::from_millis(10)).await != PumpOutcome::Event {
                        break;
                    }
                }
                draw(&mut runner, &mut terminal, true);
                let screen = view::buffer_to_string(terminal.backend().buffer());
                if !screen.contains(needle) {
                    return Err(anyhow::anyhow!(
                        "{}: line {lineno}: screen does not contain {:?}:\n{screen}",
                        script.display(),
                        needle,
                    ));
                }
            }
            Command::Paste(text) => {
                runner.handle(Input::Paste(text.clone())).await;
                draw(&mut runner, &mut terminal, false);
            }
            Command::Snapshot(name) => {
                draw(&mut runner, &mut terminal, true);
                let path = snapshot_dir.join(format!("{name}.txt"));
                std::fs::write(&path, view::buffer_to_string(terminal.backend().buffer()))?;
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
        Op::Contains => " contains ",
    };
    format!("{}{op}{}", expr.path.join("."), expr.value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_commands() {
        let script = "# comment\n\nsize 100 30\nkey j\nkey alt-shift-enter\nwait list.count >= 10\nexpect selected.subject = \"Devis toiture\"\nexpect reader.loaded = true\nscreen_contains \"Inbox\"\nsnapshot reading\n";
        let commands = parse_script(script).unwrap();
        assert_eq!(commands.len(), 8);
        assert_eq!(commands[0].1, Command::Size(100, 30));
        assert_eq!(commands[1].1, Command::Key(Key::parse("j").unwrap()));
        assert_eq!(commands[2].1, Command::Key(Key::parse("alt-shift-enter").unwrap()));
        assert!(matches!(&commands[3].1, Command::Wait(e) if e.path == ["list", "count"] && e.value == Value::from(10)));
        assert!(matches!(&commands[4].1, Command::Expect(e) if e.path == ["selected", "subject"] && e.value == Value::String("Devis toiture".into())));
        assert!(matches!(&commands[5].1, Command::Expect(e) if e.path == ["reader", "loaded"] && e.value == Value::Bool(true)));
        assert_eq!(commands[6].1, Command::ScreenContains("Inbox".into()));
        assert_eq!(commands[7].1, Command::Snapshot("reading".into()));
        assert!(parse_script("key \u{1b}").is_err());
        // A `#` inside a quoted value (even after an escaped quote) is not a comment.
        let commands = parse_script("expect selected.subject = \"Re: \\\"#42\\\"\" # the issue").unwrap();
        assert!(matches!(&commands[0].1, Command::Expect(e) if e.value == Value::String("Re: \"#42\"".into())));
        assert!(parse_script("frobnicate x").is_err());
        assert_eq!(
            parse_script("paste \"a@example.org,\\nb@example.com\"").unwrap()[0].1,
            Command::Paste("a@example.org,\nb@example.com".into())
        );
        // Unsafe snapshot names are rejected.
        assert!(parse_script("snapshot").is_err());
        assert!(parse_script("snapshot ../escape").is_err());
        assert!(parse_script("snapshot a/b").is_err());
    }

    #[test]
    fn evaluates_expressions() {
        let state = serde_json::json!({"list": {"count": 12}, "selected": {"subject": "Hi there"}, "reader": {"loaded": true}});
        let e = parse_expr("list.count >= 10").unwrap();
        assert_eq!(eval(&e, &state), Some(true));
        let e = parse_expr("list.count < 10").unwrap();
        assert_eq!(eval(&e, &state), Some(false));
        let e = parse_expr("selected.subject = \"Hi there\"").unwrap();
        assert_eq!(eval(&e, &state), Some(true));
        let e = parse_expr("selected.subject contains \"there\"").unwrap();
        assert_eq!(eval(&e, &state), Some(true));
        let e = parse_expr("selected.subject contains \"nope\"").unwrap();
        assert_eq!(eval(&e, &state), Some(false));
        let e = parse_expr("reader.loaded = true").unwrap();
        assert_eq!(eval(&e, &state), Some(true));
        // A missing path cannot be evaluated: None, not false.
        let e = parse_expr("reader.missing = null").unwrap();
        assert_eq!(eval(&e, &state), None);
    }
}
