//! `nm-tui`: the terminal interface of NiceMailer, a thin client of the
//! core's socket (`specifications/tui.md`). The binary `nicemailer-tui` is a
//! thin shell over this library, so that the tests (unit and scripted) link
//! the same code the terminal runs.
//!
//! Architecture (section 5.3): Elm-like — a pure [`state::update`] turns
//! [`state::Input`]s into [`state::Effect`]s, [`view::view`] draws the
//! [`state::State`], and [`app`] runs the loop over a [`core::Core`] (the
//! real core through `nm-client`, or `fake::FakeCore` in the tests).

pub mod app;
pub mod compose;
pub mod core;
pub mod fake;
pub mod filter;
pub mod keymap;
pub mod keys;
pub mod line;
pub mod osc;
pub mod script;
pub mod state;
pub mod strings;
pub mod terminal;
pub mod text;
pub mod view;

use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;
use nm_api::{KeymapView, method, paths};

/// Terminal interface of NiceMailer: the list of mails, reading, filing,
/// replying — in the terminal, over the same core as the app.
#[derive(Parser)]
#[command(name = "nicemailer-tui", version, about)]
struct Args {
    /// Data directory (database, socket).
    #[arg(long, global = true, env = "NICEMAILER_DATA_DIR")]
    data_dir: Option<PathBuf>,
    /// Start the core of the app (through launchd) when none answers, instead
    /// of waiting for one.
    #[arg(long)]
    start_core: bool,
    /// Print the keys in effect and exit (the keymap read from the core, see
    /// docs/tui.md).
    #[arg(long)]
    keys: bool,
    /// Write a journal (tracing) to this file; nothing is written to stderr
    /// while the screen is full-screen (specifications/tui.md, section 10).
    #[arg(long)]
    log: Option<PathBuf>,
    /// Play a scenario file (.tuiscript, docs/testing.md) against the core of
    /// --data-dir, drawn into a test backend: for the scripted tests, never
    /// an interactive terminal.
    #[arg(long)]
    script: Option<PathBuf>,
}

/// The entry point of the `nicemailer-tui` binary.
pub fn main() -> ExitCode {
    let args = Args::parse();
    if let Some(log) = &args.log {
        // The debug log can contain pasted text, draft bodies or mail metadata:
        // create it owner-only (0600) from the start rather than 0644.
        let file = match std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(log) {
            Ok(f) => f,
            Err(e) => {
                eprintln!("nicemailer-tui: cannot open log file {}: {e}", log.display());
                return ExitCode::from(1);
            }
        };
        tracing_subscriber::fmt().with_writer(std::sync::Mutex::new(file)).with_ansi(false).init();
    } else {
        tracing_subscriber::fmt().with_writer(std::io::sink).init();
    }
    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build().expect("tokio runtime");
    let data_dir = args.data_dir.clone().unwrap_or_else(paths::data_dir);
    let code = runtime.block_on(async {
        if args.keys {
            return run_keys(&data_dir).await;
        }
        if let Some(script) = &args.script {
            return match script::run_script(script, &data_dir, args.start_core).await {
                Ok(()) => 0,
                Err(e) => {
                    eprintln!("{e}");
                    1
                }
            };
        }
        match app::run_interactive(&data_dir, args.start_core).await {
            Ok(()) => 0,
            Err(e) => {
                eprintln!("nicemailer-tui: {e}");
                1
            }
        }
    });
    ExitCode::from(code)
}

/// `--keys`: reads the keymap from the core and prints the keys in effect
/// after translation for the terminal (`cmd-` → `alt-`, section 6.2), with
/// the collisions removed and the ambiguous keys marked, then exits — useful
/// for support and tests.
async fn run_keys(data_dir: &std::path::Path) -> u8 {
    let client = match nm_client::Client::connect_once(data_dir, "tui").await {
        Ok(c) => c,
        Err(e) => {
            eprintln!("nicemailer-tui: {e}");
            return 1;
        }
    };
    let keymap: KeymapView = match client.call(method::KEYMAP_GET, serde_json::json!({})).await {
        Ok(k) => k,
        Err(e) => {
            eprintln!("nicemailer-tui: keymap_get: {e}");
            return 1;
        }
    };
    let km = crate::keymap::Keymap::from_view(&keymap);
    for (context, bindings) in &km.contexts {
        println!("[{context}]");
        for binding in bindings {
            let modern = if binding.needs_modern_terminal { "  # needs a modern terminal" } else { "" };
            println!("{} = \"{}\"{}", binding.key.to_canonical(), binding.action, modern);
        }
        println!();
    }
    for menu in &km.menus {
        println!("[menu.{}]", menu.name);
        for entry in &menu.entries {
            let modern = if entry.needs_modern_terminal { "  # needs a modern terminal" } else { "" };
            println!("{} = \"{}\"{}", entry.key.to_canonical(), entry.action, modern);
        }
        println!();
    }
    if !km.collisions.is_empty() {
        println!("# collisions removed (the native key wins, section 6.2):");
        for (context, key, action) in &km.collisions {
            println!("#   [{context}] {key} = \"{action}\"");
        }
    }
    if let Some(error) = &km.error {
        eprintln!("keymap.toml refused: {error}");
    }
    0
}
