//! `nicemailer ai …`: the AI assistance from the terminal
//! (`specifications/ia.md`, section 12). The CLI is the test bench of the
//! contract: everything here goes through the same commands as the app,
//! except `prompts export`, `prompts examples` and `prompts check`, which
//! work on the files directly, like `config check`.

use std::path::{Path, PathBuf};

use anyhow::{Context, bail};
use clap::Subcommand;
use nm_api::method;
use serde_json::{Value, json};

use crate::Client;

/// `nicemailer ai …`.
#[derive(Subcommand)]
pub enum AiAction {
    /// Whether the AI is on, the provider and model, and whether a run can
    /// start; the problems of your prompt files.
    Status {
        /// Also test the active provider (no call to a model): Claude Code's
        /// version and subscription, an API's key and chosen models, or
        /// Ollama's version and installed models.
        #[arg(long)]
        check: bool,
    },
    /// Choose the AI provider in use, and how it is reached.
    Provider {
        #[command(subcommand)]
        action: ProviderAction,
    },
    /// Choose the model of each level, for a provider.
    Model {
        #[command(subcommand)]
        action: ModelAction,
    },
    /// The models a provider offers, asked to it when it can be (an API
    /// whose key is saved); the one of each level marked.
    Models {
        /// claude, openai, gemini, mistral, ollama or openai-compatible; by
        /// default, the one in use.
        provider: Option<String>,
    },
    /// The API key of a provider, kept in the Keychain by the core.
    Key {
        #[command(subcommand)]
        action: KeyAction,
    },
    /// The prompts in use, built-in or yours.
    Prompts {
        #[command(subcommand)]
        action: PromptsAction,
    },
    /// Run a prompt on a draft and show what it proposes, the text as it
    /// comes. Nothing changes in the draft without --apply.
    Run {
        /// The prompt's id: proofread, rewrite, translate-reply, translate-draft, subject-ideas…
        prompt: String,
        /// The draft's id.
        #[arg(long)]
        draft: i64,
        /// The key of a variant, for a prompt that has some (rewrite: f, a,
        /// c, l, s; translate-draft: e English, f French, s Spanish, d German…,
        /// `nicemailer ai prompts list` shows them all).
        #[arg(long)]
        variant: Option<String>,
        /// The language of the answers that follow the app's (en, fr).
        #[arg(long, default_value = "en")]
        lang: String,
        /// Apply the proposal to the draft.
        #[arg(long)]
        apply: bool,
        /// With --apply, for a list of subjects: the number of the one to
        /// take, from 1.
        #[arg(long)]
        choice: Option<usize>,
    },
}

/// `nicemailer ai provider …`.
#[derive(Subcommand)]
pub enum ProviderAction {
    /// Make a provider the one in use: claude, openai (ChatGPT), gemini,
    /// mistral, ollama or openai-compatible. Its settings are kept, and so
    /// are the other providers'. Written in config.toml.
    Set {
        /// claude, openai, gemini, mistral, ollama or openai-compatible.
        provider: String,
        /// claude, openai, gemini: cli (your subscription, through the
        /// provider's own command-line tool) or api (an API key).
        #[arg(long)]
        access: Option<String>,
        /// With --access cli: the path of the provider's binary; "" to
        /// search it again.
        #[arg(long)]
        path: Option<String>,
        /// ollama, openai-compatible: the server's address; "" for the
        /// default.
        #[arg(long)]
        url: Option<String>,
        /// openai-compatible: the name shown for the server; "" for none.
        #[arg(long)]
        name: Option<String>,
    },
}

/// `nicemailer ai key …`.
#[derive(Subcommand)]
pub enum KeyAction {
    /// Save the API key of a provider in the Keychain, read without echo
    /// (or from a pipe), never as an argument: it would stay in the shell's
    /// history and be visible to the other processes. The key is never
    /// shown again, only its last four characters.
    Set {
        /// claude, openai, gemini, mistral or openai-compatible.
        provider: String,
    },
    /// Remove the API key of a provider from the Keychain.
    Remove {
        /// claude, openai, gemini, mistral or openai-compatible.
        provider: String,
    },
}

/// `nicemailer ai model …`.
#[derive(Subcommand)]
pub enum ModelAction {
    /// Give a level its model: fast (quick and cheap, to sort the
    /// Quarantine), default, or high (the most capable). `nicemailer ai status` shows the models.
    Set {
        /// fast, default or high.
        level: String,
        /// The model's id (claude-sonnet-5-5, qwen3:14b…); "" for the
        /// provider's default.
        model: String,
        /// The provider; by default, the one in use.
        #[arg(long)]
        provider: Option<String>,
    },
}

/// `nicemailer ai prompts …`.
#[derive(Subcommand)]
pub enum PromptsAction {
    /// The prompts of a screen's AI menu.
    List {
        /// compose (the whole text of a reply), compose-selection (a passage
        /// selected), mail (one mail), selection (several marked) or
        /// attachment.
        #[arg(long, default_value = "compose")]
        screen: String,
        /// The folder's role, for the mail and selection screens (quarantine…).
        #[arg(long)]
        folder: Option<String>,
        /// The language of the labels (en, fr).
        #[arg(long, default_value = "en")]
        lang: String,
        /// The compose screen of a new mail or a forward: leaves out the
        /// prompts of a reply (translate it into the language of the mail
        /// received).
        #[arg(long)]
        new_mail: bool,
    },
    /// Write a copy of built-in prompts to your prompts folder, to start
    /// from: a file with the same id replaces the built-in prompt. An
    /// existing file is never overwritten.
    Export {
        /// The ids to export; all of them if none.
        ids: Vec<String>,
        /// The folder to write to; by default the prompts folder next to
        /// config.toml.
        #[arg(long)]
        dir: Option<PathBuf>,
    },
    /// Write the example prompts in your prompts folder (accept or decline
    /// what a mail asks for), commented key by key, to adopt them and make
    /// others. An existing file is never overwritten.
    Examples {
        /// The folder to write to; by default the prompts folder next to
        /// config.toml.
        #[arg(long)]
        dir: Option<PathBuf>,
    },
    /// Check your prompt files without the core: each problem with its file
    /// and line. Exits with status 1 if a file is refused.
    Check {
        /// The folder to check; by default the prompts folder next to
        /// config.toml.
        dir: Option<PathBuf>,
    },
}

/// The prompts folder the core reads: `prompts/` next to `config.toml`.
fn prompts_dir() -> PathBuf {
    let config = nm_engine::config::default_path();
    config.parent().unwrap_or(Path::new(".")).join("prompts")
}

pub fn run(data_dir: &Path, action: AiAction) -> anyhow::Result<()> {
    match action {
        AiAction::Status { check } => {
            let mut c = Client::connect(data_dir)?;
            let s = c.call(method::AI_STATUS, json!({ "check": check }))?;
            print!("{}", status_text(&s));
            Ok(())
        }
        AiAction::Provider { action: ProviderAction::Set { provider, access, path, url, name } } => {
            let mut changes = vec![json!({"key": "provider", "value": provider})];
            for (key, value) in [("access", access), ("path", path), ("url", url), ("name", name)] {
                if let Some(v) = value {
                    changes.push(json!({"key": format!("{provider}.{key}"), "value": empty_is_default(v)}));
                }
            }
            let mut c = Client::connect(data_dir)?;
            let s = c.call(method::CONFIG_SET_AI, json!({ "changes": changes }))?;
            print!("{}", status_text(&s));
            Ok(())
        }
        AiAction::Models { provider } => {
            let mut c = Client::connect(data_dir)?;
            let status = c.call(method::AI_STATUS, json!({}))?;
            let provider = provider.unwrap_or_else(|| status["provider"].as_str().unwrap_or_default().to_string());
            let models = c.call(method::AI_MODELS, json!({ "provider": provider }))?;
            print!("{}", models_text(&models, &status, &provider));
            Ok(())
        }
        AiAction::Key { action: KeyAction::Set { provider } } => {
            // Validate the provider and reach the core before prompting for a secret.
            if !nm_engine::config::AiProvider::parse(&provider).is_some_and(|p| p.takes_key()) {
                bail!("{provider} is not an AI provider that takes an API key");
            }
            let mut c = Client::connect(data_dir)?;
            let key = crate::read_secret(&format!("API key for {provider}: "), "empty API key")?;
            let s = c.call(method::SET_AI_KEY, json!({ "provider": provider, "key": key }))?;
            println!("{}", key_text(&s, &provider));
            // Per `specifications/ia.md` section 12, test immediately when
            // saving the key of the active provider.
            if s["provider"].as_str() == Some(provider.as_str()) {
                let checked = c.call(method::AI_STATUS, json!({ "check": true }))?;
                print!("{}", status_text(&checked));
            }
            Ok(())
        }
        AiAction::Key { action: KeyAction::Remove { provider } } => {
            let mut c = Client::connect(data_dir)?;
            let s = c.call(method::SET_AI_KEY, json!({ "provider": provider, "key": null }))?;
            println!("{}", key_text(&s, &provider));
            Ok(())
        }
        AiAction::Model { action: ModelAction::Set { level, model, provider } } => {
            if !matches!(level.as_str(), "fast" | "default" | "high") {
                bail!("the level is fast, default or high, not {level:?}");
            }
            let mut c = Client::connect(data_dir)?;
            let provider = match provider {
                Some(p) => p,
                None => c.call(method::AI_STATUS, json!({}))?["provider"].as_str().unwrap_or_default().to_string(),
            };
            let change = json!({"key": format!("{provider}.models.{level}"), "value": empty_is_default(model)});
            let s = c.call(method::CONFIG_SET_AI, json!({ "changes": [change] }))?;
            print!("{}", status_text(&s));
            Ok(())
        }
        AiAction::Prompts { action: PromptsAction::List { screen, folder, lang, new_mail } } => {
            let mut c = Client::connect(data_dir)?;
            // Without --new-mail, every prompt (`reply` absent).
            let reply = if new_mail { Some(false) } else { None };
            let list = c.call(method::AI_LIST_PROMPTS, json!({ "screen": screen, "folder": folder, "lang": lang, "reply": reply }))?;
            print!("{}", prompts_text(&list));
            Ok(())
        }
        AiAction::Prompts { action: PromptsAction::Export { ids, dir } } => {
            let dir = dir.unwrap_or_else(prompts_dir);
            for line in export(&dir, &ids)? {
                println!("{line}");
            }
            Ok(())
        }
        AiAction::Prompts { action: PromptsAction::Examples { dir } } => {
            let dir = dir.unwrap_or_else(prompts_dir);
            for (path, written) in nm_ai::catalog::write_new(&dir, nm_ai::catalog::EXAMPLES).with_context(|| format!("{}", dir.display()))? {
                println!("{}: {}", path.display(), if written { "written" } else { "already there, kept" });
            }
            Ok(())
        }
        AiAction::Prompts { action: PromptsAction::Check { dir } } => {
            let dir = dir.unwrap_or_else(prompts_dir);
            let loaded = nm_ai::catalog::load_dir(&dir);
            for w in &loaded.warnings {
                println!("warning: {w}");
            }
            for p in &loaded.problems {
                println!("error: {p}");
            }
            let users = loaded.catalog.prompts().iter().filter(|p| matches!(p.source, nm_ai::prompt::Source::User(_))).count();
            println!("{}: {users} prompt{} of yours in use", dir.display(), if users == 1 { "" } else { "s" });
            if !loaded.problems.is_empty() {
                std::process::exit(1);
            }
            Ok(())
        }
        AiAction::Run { prompt, draft, variant, lang, apply, choice } => {
            run_prompt(data_dir, &prompt, draft, variant.as_deref(), &lang, apply, choice)
        }
    }
}

/// What `ai models` prints: one model per line, its name, and the level it
/// is chosen for.
fn models_text(m: &Value, status: &Value, provider: &str) -> String {
    let chosen = status["providers"].as_array().into_iter().flatten().find(|p| p["id"] == provider).map(|p| p["models"].clone()).unwrap_or_default();
    let mut out = String::new();
    if m["defaults"] == true {
        out.push_str(&format!("{provider} could not be asked: its models by default.\n"));
    }
    for model in m["models"].as_array().into_iter().flatten() {
        let id = model["id"].as_str().unwrap_or("");
        let levels: Vec<&str> = ["fast", "default", "high"].into_iter().filter(|l| chosen[*l].as_str() == Some(id)).collect();
        let name = model["name"].as_str().map(|n| format!("  {n}")).unwrap_or_default();
        let mark = if levels.is_empty() { String::new() } else { format!("  ← {}", levels.join(", ")) };
        out.push_str(&format!("{id}{name}{mark}\n"));
    }
    out
}

/// What `ai key` prints once done: whether a key is saved for `provider`,
/// and its last four characters.
fn key_text(s: &Value, provider: &str) -> String {
    let p = s["providers"].as_array().into_iter().flatten().find(|p| p["id"] == provider);
    match p {
        Some(p) if p["key_saved"] == true => match p["key_hint"].as_str() {
            Some(h) => format!("The key of {provider} is saved (…{h})."),
            None => format!("The key of {provider} is saved."),
        },
        _ => format!("{provider} has no key saved."),
    }
}

/// `""` given for a setting means "back to the default": `null` for
/// `config_set_ai`, which then removes the key from the file.
fn empty_is_default(v: String) -> Value {
    if v.trim().is_empty() { Value::Null } else { Value::String(v) }
}

/// What `ai status` prints: the switch, the provider and its access, the
/// models, whether a run can start, then the warnings and the problems of
/// the prompt files.
fn status_text(s: &Value) -> String {
    let mut out = String::new();
    let on = if s["enabled"] == true { "on" } else { "off" };
    let provider = s["provider"].as_str().unwrap_or("");
    let access = match s["access"].as_str() {
        Some("cli") => ", by your subscription",
        Some("api") => ", by an API key",
        _ => "",
    };
    out.push_str(&format!("AI: {on}, provider {provider}{access} ({})\n", s["route"].as_str().unwrap_or("")));
    let model = |level: &str| s["models"][level].as_str().unwrap_or("none chosen").to_string();
    out.push_str(&format!("Models: fast {}, default {}, high {}\n", model("fast"), model("default"), model("high")));
    if let Some(v) = s["version"].as_str() {
        if s["route"].as_str() == Some("claude-code") {
            let sub = s["subscription"].as_str().unwrap_or("no subscription named");
            out.push_str(&format!("claude {v}, {sub}\n"));
        } else {
            out.push_str(&format!("{v}\n"));
        }
    }
    match (s["ready"] == true, s["reason"].as_str()) {
        (true, _) => out.push_str("Ready.\n"),
        (false, Some(r)) => out.push_str(&format!("Not ready: {r}\n")),
        (false, None) => out.push_str("Not ready.\n"),
    }
    for w in s["warnings"].as_array().into_iter().flatten() {
        out.push_str(&format!("warning: {}\n", w.as_str().unwrap_or("")));
    }
    for p in s["prompt_problems"].as_array().into_iter().flatten() {
        out.push_str(&format!("prompt refused: {}\n", p.as_str().unwrap_or("")));
    }
    for p in s["prompt_warnings"].as_array().into_iter().flatten() {
        out.push_str(&format!("prompt warning: {}\n", p.as_str().unwrap_or("")));
    }
    out
}

fn prompts_text(list: &Value) -> String {
    let mut out = String::new();
    for p in list.as_array().into_iter().flatten() {
        let variants: Vec<String> = p["variants"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|v| format!("{} {}", v["key"].as_str().unwrap_or(""), v["label"].as_str().unwrap_or("")))
            .collect();
        out.push_str(&format!(
            "{}  {:<22} {:<28} {:<8}{}{}\n",
            p["key"].as_str().unwrap_or(" "),
            p["id"].as_str().unwrap_or(""),
            p["label"].as_str().unwrap_or(""),
            p["source"].as_str().unwrap_or(""),
            if p["available"] == true { "" } else { "  (not available yet)" },
            if variants.is_empty() { String::new() } else { format!("  [{}]", variants.join(", ")) },
        ));
    }
    out
}

/// Writes the built-in prompts `ids` (all if empty) to `dir`; returns one
/// line per prompt saying what was done. An existing file is kept.
fn export(dir: &Path, ids: &[String]) -> anyhow::Result<Vec<String>> {
    let builtin = nm_ai::catalog::BUILTIN;
    for id in ids {
        if !builtin.iter().any(|(name, _)| name.trim_end_matches(".toml") == id) {
            let known: Vec<&str> = builtin.iter().map(|(n, _)| n.trim_end_matches(".toml")).collect();
            bail!("no built-in prompt {id}; they are: {}", known.join(", "));
        }
    }
    std::fs::create_dir_all(dir).with_context(|| format!("{}", dir.display()))?;
    let mut out = Vec::new();
    for (name, text) in builtin {
        let id = name.trim_end_matches(".toml");
        if !ids.is_empty() && !ids.iter().any(|i| i == id) {
            continue;
        }
        let path = dir.join(name);
        // `create_new` fails if the file exists: a file of the user's is
        // never overwritten, even between the check and the write.
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut f) => {
                use std::io::Write;
                f.write_all(text.as_bytes()).with_context(|| format!("{}", path.display()))?;
                out.push(format!("{}: written", path.display()));
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                out.push(format!("{}: already there, kept", path.display()));
            }
            Err(e) => return Err(e).with_context(|| format!("{}", path.display())),
        }
    }
    Ok(out)
}

/// The proposal of a run, for the terminal: a replacement as a word diff in
/// the `wdiff` style, `[-removed-]{+added+}`, readable without colours.
fn proposal_text(p: &Value) -> String {
    match p["kind"].as_str() {
        Some("replace") if p["unchanged"] == true => "No change proposed.\n".into(),
        Some("replace") => {
            let mut out = String::new();
            for (i, s) in p["segments"].as_array().into_iter().flatten().enumerate() {
                if i > 0 {
                    out.push_str("\n---\n");
                }
                for piece in s["diff"].as_array().into_iter().flatten() {
                    let t = piece["text"].as_str().unwrap_or("");
                    match piece["kind"].as_str() {
                        Some("removed") => out.push_str(&format!("[-{t}-]")),
                        Some("added") => out.push_str(&format!("{{+{t}+}}")),
                        _ => out.push_str(t),
                    }
                }
                out.push('\n');
            }
            out
        }
        Some("subjects") | Some("choices") => p["items"]
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
            .map(|(i, s)| format!("{}. {}\n", i + 1, s.as_str().unwrap_or("")))
            .collect(),
        _ => format!("{p}\n"),
    }
}

fn run_prompt(
    data_dir: &Path,
    prompt: &str,
    draft: i64,
    variant: Option<&str>,
    lang: &str,
    apply: bool,
    choice: Option<usize>,
) -> anyhow::Result<()> {
    let mut c = Client::connect(data_dir)?;
    // Subscribe before starting, so that no fragment and no end is missed.
    c.call(method::SUBSCRIBE, json!({}))?;
    // The draft's revision, as the app has it; opened and closed again as
    // the app does around an edit.
    let d = c.call(method::OPEN_DRAFT, json!({ "id": draft }))?;
    let revision = d["revision"].as_i64().unwrap_or_default();
    let result = start_and_follow(&mut c, prompt, draft, revision, variant, lang, apply, choice);
    let _ = c.call(method::CLOSE_DRAFT, json!({ "id": draft }));
    result
}

#[allow(clippy::too_many_arguments)]
fn start_and_follow(
    c: &mut Client,
    prompt: &str,
    draft: i64,
    revision: i64,
    variant: Option<&str>,
    lang: &str,
    apply: bool,
    choice: Option<usize>,
) -> anyhow::Result<()> {
    let (started, early) = c.call_keeping_events(
        method::AI_RUN,
        json!({ "prompt": prompt, "variant": variant, "draft_id": draft, "revision": revision, "lang": lang }),
    )?;
    let run_id = started["run_id"].as_i64().unwrap_or_default();
    let streamed = started["streamed"] == true;
    eprintln!("Run {run_id} (Ctrl-C stops following; `nicemailer call ai_cancel '{{\"run_id\": {run_id}}}'` stops the run)");
    // Events that came before the answer of `ai_run`, then the next ones.
    let mut queue: std::collections::VecDeque<Value> = early.into();
    loop {
        let v = match queue.pop_front() {
            Some(v) => v,
            None => serde_json::from_str(&c.read_line()?)?,
        };
        let p = &v["params"];
        if p["run_id"].as_i64() != Some(run_id) {
            continue;
        }
        match v["method"].as_str() {
            Some("AiDelta") if streamed => {
                use std::io::Write;
                eprint!("{}", p["text"].as_str().unwrap_or(""));
                let _ = std::io::stderr().flush();
            }
            Some("AiFailed") => bail!("{} ({})", p["message"].as_str().unwrap_or(""), p["code"].as_str().unwrap_or("")),
            Some("AiDone") => break,
            _ => {}
        }
    }
    if streamed {
        eprintln!();
    }
    let view = c.call(method::AI_GET_RUN, json!({ "run_id": run_id }))?;
    let proposal = &view["proposal"];
    print!("{}", proposal_text(proposal));
    if !apply {
        let _ = c.call(method::AI_DISMISS, json!({ "run_id": run_id }));
        eprintln!("Not applied (--apply to apply it).");
        return Ok(());
    }
    if proposal["unchanged"] == true {
        let _ = c.call(method::AI_DISMISS, json!({ "run_id": run_id }));
        return Ok(());
    }
    let choice = match (proposal["kind"].as_str(), choice) {
        (Some("subjects"), None) => bail!("choose a subject with --choice N"),
        (Some("choices"), None) => bail!("choose a proposal with --choice N"),
        (_, Some(0)) => bail!("--choice counts from 1"),
        (_, c) => c.map(|n| n - 1),
    };
    let applied = c.call(method::AI_APPLY, json!({ "run_id": run_id, "revision": revision, "choice": choice }))?;
    eprintln!("Applied: the draft is at revision {}.", applied["draft"]["revision"]);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_replacement_reads_as_a_word_diff() {
        let p = json!({"kind": "replace", "unchanged": false, "body": "", "segments": [
            {"start": 0, "end": 3, "old": "", "new": "", "diff": [
                {"kind": "removed", "text": "teh "}, {"kind": "added", "text": "The "}, {"kind": "same", "text": "text"}]},
            {"start": 9, "end": 10, "old": "", "new": "", "diff": [{"kind": "same", "text": "Yes."}]}]});
        assert_eq!(proposal_text(&p), "[-teh -]{+The +}text\n\n---\nYes.\n");
        assert_eq!(proposal_text(&json!({"kind": "replace", "unchanged": true})), "No change proposed.\n");
        assert_eq!(proposal_text(&json!({"kind": "subjects", "items": ["A", "B"]})), "1. A\n2. B\n");
        assert_eq!(proposal_text(&json!({"kind": "choices", "items": ["Yes, glad to.", "Count me in."], "then": "insert"})), "1. Yes, glad to.\n2. Count me in.\n");
    }

    #[test]
    fn export_writes_the_builtin_prompts_and_keeps_existing_files() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("proofread.toml"), "mine").unwrap();
        let lines = export(dir.path(), &["proofread".into(), "rewrite".into()]).unwrap();
        assert_eq!(lines.len(), 2);
        assert!(lines[0].ends_with("proofread.toml: already there, kept"), "{lines:?}");
        assert!(lines[1].ends_with("rewrite.toml: written"), "{lines:?}");
        assert_eq!(std::fs::read_to_string(dir.path().join("proofread.toml")).unwrap(), "mine");
        // What is written loads as the built-in prompt it replaces, unchanged.
        let loaded = nm_ai::catalog::load_dir(dir.path());
        assert!(loaded.problems.iter().all(|p| p.file.ends_with("proofread.toml")), "{:?}", loaded.problems);
        let builtin = nm_ai::catalog::load(&[]);
        let rewrite = loaded.catalog.get("rewrite").unwrap();
        assert!(matches!(rewrite.source, nm_ai::prompt::Source::User(_)));
        assert_eq!(rewrite.hash, builtin.catalog.get("rewrite").unwrap().hash);
        // All, and an unknown id refused.
        let all = tempfile::tempdir().unwrap();
        assert_eq!(export(all.path(), &[]).unwrap().len(), nm_ai::catalog::BUILTIN.len());
        assert!(export(all.path(), &["nothing".into()]).is_err());
    }

    #[test]
    fn status_and_prompts_read_well() {
        let s = json!({"enabled": true, "provider": "claude", "access": "cli", "route": "claude-code", "model": "claude-sonnet-5-5",
                       "models": {"fast": "claude-haiku-5-5", "default": "claude-sonnet-5-5", "high": "claude-opus-5-5"}, "ready": true,
                       "version": "2.1.325", "subscription": "Claude Pro", "warnings": [],
                       "prompt_problems": ["p.toml, line 3: x"], "prompt_warnings": []});
        assert_eq!(
            status_text(&s),
            "AI: on, provider claude, by your subscription (claude-code)\nModels: fast claude-haiku-5-5, default claude-sonnet-5-5, high claude-opus-5-5\n\
             claude 2.1.325, Claude Pro\nReady.\nprompt refused: p.toml, line 3: x\n"
        );
        // Ollama with --check prints its own version, never prefixed with "claude".
        let s = json!({"enabled": true, "provider": "ollama", "route": "ollama", "models": {"fast": "qwen3", "default": "qwen3", "high": "qwen3"},
                       "ready": true, "version": "Ollama 0.12.3", "warnings": []});
        assert_eq!(
            status_text(&s),
            "AI: on, provider ollama (ollama)\nModels: fast qwen3, default qwen3, high qwen3\nOllama 0.12.3\nReady.\n"
        );
        // Ollama without a model, at an address in clear text.
        let s = json!({"enabled": true, "provider": "ollama", "route": "ollama", "models": {"fast": null, "default": null, "high": null},
                       "ready": false, "reason": "no model is chosen for Ollama", "warnings": ["ai.ollama.url is http"]});
        assert_eq!(
            status_text(&s),
            "AI: on, provider ollama (ollama)\nModels: fast none chosen, default none chosen, high none chosen\n\
             Not ready: no model is chosen for Ollama\nwarning: ai.ollama.url is http\n"
        );
        assert_eq!(empty_is_default(" ".into()), Value::Null);
        let s = json!({"providers": [{"id": "openai", "key_saved": true, "key_hint": "a1b2"},
                                     {"id": "mistral", "key_saved": true, "key_hint": null},
                                     {"id": "gemini", "key_saved": false, "key_hint": null}]});
        assert_eq!(key_text(&s, "openai"), "The key of openai is saved (…a1b2).");
        assert_eq!(key_text(&s, "mistral"), "The key of mistral is saved.");
        assert_eq!(key_text(&s, "gemini"), "gemini has no key saved.");
        let status = json!({"providers": [{"id": "claude", "models": {"fast": "claude-haiku-5-5", "default": "claude-sonnet-5-5"}}]});
        let m = json!({"defaults": false, "models": [{"id": "claude-sonnet-5-5", "name": "Claude Sonnet 5.5"}, {"id": "claude-haiku-5-5", "name": null}, {"id": "claude-opus-5-5", "name": null}]});
        assert_eq!(models_text(&m, &status, "claude"), "claude-sonnet-5-5  Claude Sonnet 5.5  ← default\nclaude-haiku-5-5  ← fast\nclaude-opus-5-5\n");
        assert!(models_text(&json!({"defaults": true, "models": []}), &status, "mistral").starts_with("mistral could not be asked"));
        assert_eq!(empty_is_default("qwen3:14b".into()), json!("qwen3:14b"));
        let l = json!([{"key": "r", "id": "rewrite", "label": "Rewrite", "source": "builtin", "available": true,
                         "variants": [{"key": "c", "label": "Shorter"}]},
                        {"key": "w", "id": "write-from-notes", "label": "Write", "source": "builtin", "available": false, "variants": []}]);
        let t = prompts_text(&l);
        assert!(t.contains("[c Shorter]") && t.contains("write-from-notes") && t.contains("(not available yet)"), "{t}");
    }
}
