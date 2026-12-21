//! NiceMailer CLI: a client of the core's socket, plus development tools.
//!
//! Unlike the core, the CLI is *synchronous*: it sends one request, waits
//! for the answer, prints it and exits. Plain blocking I/O from the standard
//! library is enough, no async runtime needed.
//!
//! The `///` comments on the `Cli` and `Command` items below are turned into
//! `--help` text by clap. Like everything the CLI prints, they are in English
//! (see CLAUDE.md, "Languages").

use std::fs::{self, File};
// `BufRead` and `Write` are traits: importing them makes `read_line` and
// `writeln!` available on the reader and the stream.
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

mod ai;
#[cfg(test)]
mod contract_doc;
mod core_agent;

use anyhow::{Context, bail};
use clap::{Parser, Subcommand};
use nm_api::{PROTOCOL_VERSION, Response, method, paths};
use nm_store::Store;
use nm_store::seed::{SeedOptions, seed};
// `json!` builds a JSON value with a JSON-like syntax.
use serde_json::{Value, json};

/// Top-level arguments. `global = true` makes `--data-dir` accepted after
/// any subcommand too.
#[derive(Parser)]
#[command(
    name = "nicemailer",
    version,
    about = "NiceMailer command-line client",
    after_help = "Exit status: 0 on success, 75 when the core is in maintenance (NiceMailer being updated, its database upgraded or unusable), 1 on any other error."
)]
struct Cli {
    /// Data directory (database, socket).
    #[arg(long, global = true, env = "NICEMAILER_DATA_DIR")]
    data_dir: Option<PathBuf>,
    /// While NiceMailer is being updated or upgrades its database, wait for
    /// it to finish instead of failing.
    #[arg(long, global = true)]
    wait: bool,
    #[command(subcommand)]
    command: Command,
}

/// Subcommands: each enum variant becomes a subcommand (`nicemailer seed`,
/// `nicemailer call`...), and its fields become its options.
#[derive(Subcommand)]
enum Command {
    /// Fill the database with fake mail (development). The core must be stopped.
    Seed {
        /// Number of conversations (about two mails each).
        #[arg(long, default_value_t = 2500)]
        threads: usize,
        /// Generator seed: the same seed produces the same database.
        #[arg(long, default_value_t = 1)]
        seed: u64,
        /// Delete the existing database before filling it.
        #[arg(long)]
        reset: bool,
    },
    /// Import a whole mailbox from an mbox file into an archive account.
    ///
    /// The core does the work and must be running. Messages sent from
    /// --address go to Sent, all others to Archive, all marked as read.
    /// Running the same import again only adds the messages that are missing.
    ImportMbox {
        /// The mbox file.
        file: PathBuf,
        /// Name of the archive account, created if needed (letters, digits, - _ .).
        #[arg(long)]
        account: String,
        /// Address of the archived mailbox.
        #[arg(long)]
        address: String,
        /// Do not give the "inbox" screening decision to the people you wrote to.
        #[arg(long)]
        no_correspondents: bool,
    },
    /// Show the running mbox import, or the last one.
    ImportStatus,
    /// Send a JSON-RPC request to the core and print the result.
    Call {
        method: String,
        /// JSON parameters, e.g. '{"folder_id": 1}'.
        params: Option<String>,
    },
    /// List the folders.
    Folders,
    /// Print the core's events as they happen.
    Watch,
    /// Screening decision on an address: where its next mails go. Taking or
    /// changing one also files the mails already received from it.
    Address {
        /// The address, e.g. news@example.com.
        addr: String,
        /// inbox, newsletter, paperwork, banned, or none to remove the decision.
        target: String,
    },
    /// Screening decision on a domain and its subdomains, for the addresses
    /// that have no decision of their own.
    Domain {
        /// The domain, e.g. example.com.
        domain: String,
        /// inbox, newsletter, paperwork, banned, or none to remove the decision.
        target: String,
    },
    /// Undo a move, a decision or a private title, from the token it printed.
    Undo { token: String },
    /// Act on a conversation.
    Thread {
        #[command(subcommand)]
        action: ThreadAction,
    },
    /// Stop or start the core of the app.
    Core {
        #[command(subcommand)]
        action: core_agent::CoreAction,
    },
    /// The settings files, config.toml and accounts.toml.
    Config {
        #[command(subcommand)]
        action: ConfigAction,
    },
    /// The keys of the app, keymap.toml (docs/keymap.md).
    Keymap {
        #[command(subcommand)]
        action: KeymapAction,
    },
    /// The themes of the app, the folder themes next to config.toml
    /// (docs/themes.md).
    Theme {
        #[command(subcommand)]
        action: ThemeAction,
    },
    /// Color palettes for themes, built in or dropped in the folder palettes
    /// next to config.toml (docs/themes.md).
    Palette {
        #[command(subcommand)]
        action: PaletteAction,
    },
    /// A mailbox folder (a data directory): what its database is, and
    /// upgrading it to this version. Works on the folder directly, without
    /// the core.
    Mailbox {
        #[command(subcommand)]
        action: MailboxAction,
    },
    /// List the accounts and their state, as the core sees them, in their
    /// display order.
    Accounts,
    /// Work on one account.
    Account {
        #[command(subcommand)]
        action: AccountAction,
    },
    /// Talk to an account's IMAP server.
    Imap {
        #[command(subcommand)]
        action: ImapAction,
    },
    /// The synchronization of the IMAP accounts.
    Sync {
        #[command(subcommand)]
        action: SyncAction,
    },
    /// The settings shared between Macs through the mailbox: decisions,
    /// roles, tags, groups, titles (docs/config-sync.md).
    ConfigSync {
        #[command(subcommand)]
        action: ConfigSyncAction,
    },
    /// The store of raw messages.
    Raw {
        #[command(subcommand)]
        action: RawAction,
    },
    /// The AI assistance: its state, the prompts, running one on a draft.
    Ai {
        #[command(subcommand)]
        action: ai::AiAction,
    },
}

/// `nicemailer raw …`.
#[derive(Subcommand)]
enum RawAction {
    /// Delete now the raw files no mail references any more, the temporary
    /// files left by a crash, and the orphan files (the core does it every
    /// hour anyway).
    Gc,
}

/// `nicemailer sync …`.
#[derive(Subcommand)]
enum SyncAction {
    /// Show the state of the synchronization of each IMAP account, or of
    /// one: connection, last pass, folders, bodies left to download.
    Status {
        /// Account key, as in [accounts.<key>]; every account if omitted.
        key: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Synchronize now: every folder checked, without waiting for the next
    /// interval.
    Now {
        /// Account key; every account if omitted.
        key: Option<String>,
    },
    /// Compare the server and the database, folder by folder: UIDs, flags
    /// and the raw file of every complete message. Changes nothing. Exits
    /// with status 1 if they differ.
    Verify {
        /// Account key.
        key: String,
        /// Only check that each raw file exists, without reading it.
        #[arg(long)]
        skip_hash: bool,
        /// Set aside the raw files found corrupt or missing, and download
        /// their mails again from the server.
        #[arg(long)]
        repair: bool,
        #[arg(long)]
        json: bool,
    },
}

/// `nicemailer config-sync …`.
#[derive(Subcommand)]
enum ConfigSyncAction {
    /// Show the shared settings of each account that shares them, or of
    /// one: folder, problem, changes waiting, authors seen.
    Status {
        /// Account key; every account that shares its settings if omitted.
        key: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Refuse the changes of an author on this Mac, from the next read on.
    /// What they changed stays: `revert` puts it back.
    Refuse {
        /// Account key.
        key: String,
        /// The author's name, as `status` shows it.
        author: String,
    },
    /// Accept again the changes of a refused author: the folder is read
    /// again whole, and their changes apply.
    Accept {
        /// Account key.
        key: String,
        author: String,
    },
    /// Put back what an author's changes replaced, entry by entry, unless
    /// it changed since. The values put back are sent to the other Macs.
    Revert {
        /// Account key.
        key: String,
        author: String,
        /// Do not ask for confirmation.
        #[arg(long)]
        yes: bool,
    },
    /// Read the folder and send this Mac's changes now, whatever the delays
    /// (with a pass of the mail, as `sync now`).
    Push {
        /// Account key; every account if omitted.
        key: Option<String>,
    },
    /// Compare the folder on the server and the database, entry by entry,
    /// both ways. Changes nothing. Exits with status 1 on a difference
    /// nothing explains.
    Verify {
        /// Account key.
        key: String,
        #[arg(long)]
        json: bool,
    },
}

/// The report of `nicemailer config-sync status`, for a terminal.
fn print_config_sync_status(st: &nm_api::ConfigSyncStatus) {
    if st.accounts.is_empty() {
        println!("No account shares its settings. Turn it on with: nicemailer account set <key> --share");
        return;
    }
    for a in &st.accounts {
        println!("{} (as {}): folder {}", a.key, a.author, a.folder.as_deref().unwrap_or("not found or created yet"));
        if !a.read {
            println!("  not read yet");
        }
        if let Some(p) = &a.problem {
            let what = match p.as_str() {
                "folder_gone" => "the folder was deleted on the server: sharing stopped (turn it off then on to start again)",
                "clock_ahead" => "this Mac's clock is ahead of the server's: its changes wait",
                "format_newer" => "a newer NiceMailer wrote in the folder: no compaction until this one is updated",
                "stock_too_big" => "the stock would be too big: no compaction",
                other => other,
            };
            println!("  problem: {what}");
        }
        if a.outbox > 0 {
            println!("  {} changes waiting to leave, the first {}", a.outbox, when(a.outbox_since));
        }
        if a.pending > 0 {
            println!("  {} received entries waiting for their conversation, folder or group", a.pending);
        }
        if a.authors.is_empty() {
            println!("  no other author");
        }
        for au in &a.authors {
            match au.refused {
                Some(t) => println!("  author {}: refused {}", au.name, when(Some(t))),
                None => println!("  author {}: since {}", au.name, when(Some(au.first_seen))),
            }
        }
    }
}

/// The report of `nicemailer config-sync verify`, for a terminal.
fn print_config_sync_verify(r: &nm_api::ConfigSyncVerifyReport) {
    println!("{} entries on the server, {} choices of this Mac", r.server_entries, r.local_entries);
    let show = |v: &Option<serde_json::Value>, at: Option<i64>| match v {
        Some(v) => format!("{v} at {}", at.map_or("?".into(), |t| t.to_string())),
        None => "none".into(),
    };
    for d in &r.differences {
        let attr = if d.attribute.is_empty() { String::new() } else { format!(" {}", d.attribute) };
        let why = match d.why.as_str() {
            "outbox" => "waits to leave",
            "refused" => "of a refused author",
            "pending" => "waits for its target",
            "not_sent" => "NOT SENT: newer here, and nothing will send it",
            "not_applied" => "NOT APPLIED: newer on the server",
            other => other,
        };
        let author = d.server_author.as_deref().map(|a| format!(" by {a}")).unwrap_or_default();
        println!(
            "  {} {}{attr}: here {}, server {}{author}: {why}",
            d.section,
            d.key,
            show(&d.local, d.local_at),
            show(&d.server, d.server_at)
        );
    }
    if r.differences_count > r.differences.len() as u64 {
        println!("  … {} differences in all", r.differences_count);
    }
    println!("{} ({:.1} s)", if r.ok { "Nothing unexplained" } else { "Differences found" }, r.seconds);
}

/// A date of the core (Unix seconds), for a terminal: "12:04:31" today,
/// "2026-11-04 12:04" before.
fn when(t: Option<i64>) -> String {
    let Some(t) = t else { return "never".into() };
    let ago = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0) - t;
    match ago {
        i64::MIN..=-1 => format!("in {} s", -ago),
        0..=59 => format!("{ago} s ago"),
        60..=3599 => format!("{} min ago", ago / 60),
        3600..=86_399 => format!("{} h ago", ago / 3600),
        _ => format!("{} days ago", ago / 86_400),
    }
}

/// The report of `nicemailer sync status`, for a terminal.
fn print_sync_status(st: &nm_api::SyncStatus) {
    if st.accounts.is_empty() {
        println!("No IMAP account is synchronized (accounts.toml has none).");
    }
    for a in &st.accounts {
        // How the connection is kept, when the server forced a change:
        // "IDLE renewed every 23 s", "polled every 10 min".
        let hold = match a.hold.as_deref().and_then(|h| h.split_once(' ')) {
            Some(("renew", n)) => format!(", IDLE renewed every {n} s"),
            Some(("poll", n)) => format!(", polled every {} min", n.parse::<u64>().unwrap_or(0) / 60),
            _ => String::new(),
        };
        // Learnt from a block of the server (`docs/sync.md`, "Pace of the
        // connections").
        let limit = a.login_limit.map_or(String::new(), |l| format!(", at most {l} logins an hour"));
        print!("{} ({}{}{hold}{limit}): {}", a.key, a.mode.as_deref().unwrap_or("not connected yet"), if a.read_only { ", read-only" } else { "" }, a.state);
        if let Some(t) = a.next_retry {
            print!(", next attempt {}", when(Some(t)));
        }
        println!(", last pass {}", when(a.last_pass));
        if let Some(e) = &a.error {
            println!("  error: {e}");
        }
        println!("  changes to send to the server: {}", a.actions_pending);
        if let Some(state) = &a.initial_archive {
            match &a.initial_archive_error {
                Some(e) => println!("  initial archiving: {state} ({e})"),
                None => println!("  initial archiving: {state}"),
            }
        }
        match &a.authserv_id {
            Some(id) => println!("  trusted Authentication-Results: {id}"),
            None => println!("  trusted Authentication-Results: none found yet (every verdict is unknown)"),
        }
        println!("  bodies left to download: {}{}", a.bodies_missing, if a.bodies_size_differs > 0 {
            format!(", {} stored with a size other than announced", a.bodies_size_differs)
        } else {
            String::new()
        });
        println!("  disk usage: {}", format_bytes(a.disk_bytes));
        let width = a.folders.iter().map(|f| f.path.chars().count()).max().unwrap_or(0).clamp(6, 40);
        println!("  {:<width$}  {:<11}  {:>8}  {:>9}  {:>10}  last sync", "folder", "role", "messages", "no body", "on disk");
        for f in &a.folders {
            let last = if f.missing_on_server { "no longer on the server".to_string() } else { when(f.last_sync) };
            println!("  {:<width$}  {:<11}  {:>8}  {:>9}  {:>10}  {last}", f.path, f.role, f.messages, f.bodies_missing, format_bytes(f.disk_bytes));
        }
    }
}

/// Human-readable decimal byte count for CLI tables (`print_sync_status`).
fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1_000.0;
    const MB: f64 = 1_000_000.0;
    const GB: f64 = 1_000_000_000.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

/// The report of `nicemailer sync verify`, for a terminal.
fn print_verify(r: &nm_api::SyncVerifyReport) {
    for f in &r.folders {
        let mut problems = Vec::new();
        let list = |v: &[u32], n: u64| {
            let shown: Vec<String> = v.iter().map(u32::to_string).collect();
            format!("{n} ({}{})", shown.join(" "), if n as usize > v.len() { " …" } else { "" })
        };
        if let Some(uv) = f.uidvalidity_differs {
            problems.push(format!("UIDVALIDITY {uv} on the server"));
        }
        if f.missing_locally_count > 0 {
            problems.push(format!("not in the database: {}", list(&f.missing_locally, f.missing_locally_count)));
        }
        if f.extra_locally_count > 0 {
            problems.push(format!("no longer on the server: {}", list(&f.extra_locally, f.extra_locally_count)));
        }
        if f.flags_differ_count > 0 {
            problems.push(format!("other flags: {}", list(&f.flags_differ, f.flags_differ_count)));
        }
        for p in &f.raw_problems {
            problems.push(format!("raw file of UID {p}"));
        }
        let state = if problems.is_empty() { "ok".to_string() } else { problems.join("; ") };
        println!(
            "{:<20} {:>7} on the server, {:>7} here, {:>7} raw files checked, {:>6} bodies to come: {state}",
            f.path, f.server_messages, f.local_messages, f.bodies_checked, f.bodies_missing
        );
    }
    println!("{} ({:.1} s)", if r.ok { "Same on both sides" } else { "Differences found" }, r.seconds);
}

/// `nicemailer imap …`: through the core, which alone reads the password.
#[derive(Subcommand)]
enum ImapAction {
    /// Connect to the account's server and show what it offers: its
    /// capabilities before and after login, its folders, and the workflow
    /// role NiceMailer would propose for each. Changes nothing, on the
    /// server or in the database.
    Probe {
        /// Account key, as in [accounts.<key>].
        key: String,
        /// Print the report as JSON.
        #[arg(long)]
        json: bool,
    },
}

/// `nicemailer account …`.
#[derive(Subcommand)]
enum AccountAction {
    /// Save the IMAP password of an account in the Keychain, for the server
    /// accounts.toml names now. Asked without echo; read from the standard
    /// input when it is not a terminal (`printf %s "$PW" | nicemailer …`).
    Password {
        /// Account key, as in [accounts.<key>].
        key: String,
        /// Save the password of the SMTP server instead, when it differs
        /// from the IMAP one (by default, sending uses the IMAP password).
        #[arg(long)]
        smtp: bool,
    },
    /// Sign in again to an OAuth2 account (`auth = "oauth2"` in
    /// accounts.toml): starts the browser flow for the account and waits
    /// for it. On a password account, use `account password` instead.
    Login {
        /// Account key, as in [accounts.<key>].
        key: String,
        /// Print the sign-in URL without opening the browser (SSH: the
        /// redirection arrives on the loopback of the Mac that runs the
        /// core, open the page in a browser of that Mac).
        #[arg(long)]
        no_browser: bool,
    },
    /// Create an IMAP account: find its servers (unless --host is given),
    /// try them, show the folders and the roles proposed, then create the
    /// missing folders, archive the old mail of the Inbox on the server if
    /// asked, accept the people you wrote to, save the password and add the
    /// account to accounts.toml, with its SMTP server when one worked.
    /// Every step is printed. The password is asked without echo, or read
    /// from the standard input.
    Add {
        /// Key of the account, as in [accounts.<key>]. Default: the name of
        /// the domain for its first account (pierre.dupont@toto-mail.com:
        /// toto-mail), else the whole address (pierre_dupont_toto_mail_com).
        key: Option<String>,
        #[arg(long)]
        email: String,
        /// The IMAP server. Default: found from the address, in the
        /// database of mail providers (Thunderbird's and ours), else from
        /// the MX servers of its domain.
        #[arg(long)]
        host: Option<String>,
        /// With --host; default 993.
        #[arg(long, requires = "host")]
        port: Option<u16>,
        /// With --host: tls (default), starttls, or none (loopback only).
        #[arg(long, requires = "host")]
        security: Option<String>,
        /// With --host. Default: the email address.
        #[arg(long, requires = "host")]
        username: Option<String>,
        /// With --host: an authority to trust besides the system's
        /// (self-hosted server).
        #[arg(long, requires = "host")]
        ca_file: Option<PathBuf>,
        /// Do not look for an SMTP server: the account cannot send until
        /// [smtp] is added to accounts.toml.
        #[arg(long)]
        no_smtp: bool,
        #[arg(long)]
        display_name: Option<String>,
        /// The folder of a role, e.g. `--role sent="Sent Items"`; repeat it.
        /// Without: the proposal, else a new folder.
        #[arg(long = "role", value_name = "ROLE=FOLDER")]
        roles: Vec<String>,
        /// Archive the read mails of the Inbox received before this day
        /// (YYYY-MM-DD). Default when the Inbox is large: all of them.
        #[arg(long)]
        archive_read_before: Option<String>,
        /// Archive the unread mails received before this day. Default when
        /// the Inbox is large: those older than 30 days.
        #[arg(long)]
        archive_unread_before: Option<String>,
        /// Archive nothing: the Inbox stays as it is.
        #[arg(long)]
        no_archive: bool,
        /// Do not accept the people you wrote to.
        #[arg(long)]
        no_correspondents: bool,
        /// Never change anything on this server: no folder created, no
        /// archiving, new mail screened dry (where it would go is recorded,
        /// nothing moves), changes in NiceMailer refused. For a mailbox in
        /// production you want to look at only.
        #[arg(long)]
        read_only: bool,
        /// Share the settings of this mailbox (decisions, roles, tags,
        /// groups, titles) with the other Macs that use it. Always on when
        /// the mailbox shares them already.
        #[arg(long, conflicts_with = "read_only")]
        share: bool,
        /// The name the other Macs see for this one's changes. Default: the
        /// short name of the macOS user.
        #[arg(long, value_name = "NAME", conflicts_with = "read_only")]
        author: Option<String>,
        /// Do not ask for confirmation.
        #[arg(long)]
        yes: bool,
        /// With an OAuth2 account (the discovery said `oauth2`): print the
        /// sign-in URL without opening the browser.
        #[arg(long)]
        no_browser: bool,
    },
    /// Start organizing an account added with --read-only: create the
    /// folders of the workflow, archive the old mail of a large Inbox,
    /// accept the people you wrote to, then screen new mail for real.
    /// Mail that arrived meanwhile is not screened.
    Activate {
        key: String,
        /// The folder of a role, e.g. `--role sent="Sent Items"`; repeat it.
        /// Without: the proposal, else a new folder.
        #[arg(long = "role", value_name = "ROLE=FOLDER")]
        roles: Vec<String>,
        /// Archive nothing: the Inbox stays as it is.
        #[arg(long)]
        no_archive: bool,
        /// Do not accept the people you wrote to.
        #[arg(long)]
        no_correspondents: bool,
        /// Do not ask for confirmation.
        #[arg(long)]
        yes: bool,
    },
    /// Accept into the Inbox the people you have written to in this account's
    /// Sent folder who do not have a decision yet.
    Correspondents {
        /// Account key in accounts.toml (or archive account key).
        key: String,
    },
    /// Change the workflow role of folders, e.g. `todo=Todo archive=Archives`.
    Roles {
        key: String,
        #[arg(required = true, value_name = "ROLE=FOLDER")]
        roles: Vec<String>,
        /// Create on the server the folders named that do not exist.
        #[arg(long)]
        create_missing: bool,
    },
    /// Rename the key of an account in accounts.toml, keeping its mail, its
    /// history and its password.
    Rename { from: String, to: String },
    /// Update an account's display name, key and/or active state in accounts.toml.
    Set {
        /// Current account key in accounts.toml.
        key: String,
        /// Name shown in "From" (empty string to clear).
        #[arg(long)]
        name: Option<String>,
        /// Rename the account key in accounts.toml.
        #[arg(long)]
        rename: Option<String>,
        /// Activate the account (uncomment its IMAP and SMTP sections).
        #[arg(long, conflicts_with = "inactive")]
        active: bool,
        /// Deactivate the account (comment out its IMAP and SMTP sections).
        #[arg(long, conflicts_with = "active")]
        inactive: bool,
        /// Share the settings of the mailbox with the other Macs.
        #[arg(long, conflicts_with = "no_share")]
        share: bool,
        /// Stop sharing them on this Mac; the other Macs go on.
        #[arg(long, conflicts_with = "share")]
        no_share: bool,
        /// With --share: the name the other Macs see. Default: the one in
        /// accounts.toml, else the short name of the macOS user.
        #[arg(long, value_name = "NAME", requires = "share")]
        author: Option<String>,
        /// Color distinguishing this account (#RRGGBB or #RRGGBBAA).
        #[arg(long, value_name = "HEX", conflicts_with = "no_color")]
        color: Option<String>,
        /// Clear the color of the account.
        #[arg(long, conflicts_with = "color")]
        no_color: bool,
    },
    /// Delete an account: its mail in NiceMailer, its password, its table
    /// of accounts.toml. The mail on the server is not touched.
    Remove {
        key: String,
        /// Do not ask to type the key again.
        #[arg(long)]
        yes: bool,
    },
    /// Change the display order (account picker, sidebar): the accounts
    /// named come first, in this order, the others after them.
    Order {
        /// Account keys, e.g. `perso pro`.
        #[arg(required = true)]
        keys: Vec<String>,
    },
}

/// The report of `nicemailer imap probe`, for a terminal.
/// `host:port (security)`.
fn server_label(s: &nm_api::ImapParams) -> String {
    format!("{}:{} ({})", s.host, s.port, s.security)
}

/// Where a server comes from, in words.
fn origin_words(c: &nm_api::ServerCandidate, d: &nm_api::DiscoveryReport) -> String {
    let provider = d.by_domain.as_ref().or(d.by_mx.as_ref()).map(|p| p.name.as_str()).unwrap_or("the provider");
    match c.origin.as_str() {
        "given" => "given with --host".into(),
        "provider" => format!("from {provider}"),
        "smtp_name" => "the IMAP host with \"imap\" replaced by \"smtp\"".into(),
        "same_host" => "the IMAP host itself".into(),
        other => other.into(),
    }
}

/// Which database a provider comes from, in words.
fn source_words(p: &nm_api::ProviderMatch) -> &'static str {
    if p.source == "local" { "our own list, data/providers/local" } else { "Thunderbird's database" }
}

/// The steps of `discover_account`, one line each: what was looked up,
/// what was found, and what will be used.
fn discovery_lines(d: &nm_api::DiscoveryReport) -> Vec<String> {
    let mut out = Vec::new();
    match &d.by_domain {
        Some(p) => out.push(format!("{} is listed by {} ({}).", d.domain, p.name, source_words(p))),
        None => out.push(format!("{} is not in the database of mail providers.", d.domain)),
    }
    if d.mx_looked_up {
        match (&d.mx_error, d.mx.is_empty()) {
            (Some(e), _) => out.push(format!("MX of {}: lookup failed ({e}).", d.domain)),
            (None, true) => out.push(format!("MX of {}: none.", d.domain)),
            (None, false) => out.push(format!("MX of {}: {}.", d.domain, d.mx.join(", "))),
        }
        match &d.by_mx {
            Some(p) => out.push(format!(
                "{} is under {}, listed by {} ({}): the domain is hosted there.",
                p.mx_host.as_deref().unwrap_or("?"),
                p.matched,
                p.name,
                source_words(p)
            )),
            None if !d.mx.is_empty() => out.push("No MX server is under a domain of the database.".into()),
            None => {}
        }
    }
    if let Some(p) = d.by_domain.as_ref().or(d.by_mx.as_ref())
        && p.imap_unsupported
    {
        out.push(format!("{} only accepts OAuth2 sign-in; no application id is in effect (the app is not registered in Entra ID yet).", p.name));
    }
    if d.auth == "oauth2" {
        out.push(format!(
            "Sign-in: OAuth2 ({}), in the browser; no password will be asked.",
            d.oauth_provider.as_deref().unwrap_or("?")
        ));
    }
    match &d.imap {
        Some(c) => out.push(format!("IMAP: {}, {}.", server_label(&c.server), origin_words(c, d))),
        None => out.push("IMAP: no server found.".into()),
    }
    if !d.smtp.is_empty() {
        out.push("SMTP servers to try, in order:".into());
        for c in &d.smtp {
            out.push(format!("  {}, {}", server_label(&c.server), origin_words(c, d)));
        }
    }
    out
}

/// The key proposed by `discover_account`, and the rule that made it.
fn key_line(d: &nm_api::DiscoveryReport) -> String {
    let why = match (d.key_source.as_str(), &d.domain_account) {
        ("domain", _) => format!("the name of the domain: no account of {} yet", d.domain),
        (_, Some(other)) => format!("the whole address: {} has an account already, {other}", d.domain),
        _ => format!("the whole address: the key {} is another account's", d.domain_key),
    };
    format!("Account key: {} ({why}; give a key after `add` to choose another)", d.key)
}

/// One SMTP attempt of `test_smtp`, in words.
fn smtp_attempt_line(a: &nm_api::SmtpAttempt, key: &str) -> String {
    let what = match a.outcome.as_str() {
        "logged_in" => "logged in with the IMAP password.".to_string(),
        "reachable" => format!(
            "answers. The IMAP password was not tried: this server is not of the IMAP server's organization \
             (save its own password after the creation: nicemailer account password {key} --smtp)."
        ),
        "no_login" => "answers but offers no login: a relay, not a server to send from.".into(),
        "auth_refused" => format!(
            "refused the IMAP password ({}): it needs its own \
             (save it after the creation: nicemailer account password {key} --smtp).",
            a.detail.as_deref().unwrap_or("?")
        ),
        _ => format!("failed: {}.", a.detail.as_deref().unwrap_or("?")),
    };
    format!("{}: {what}", server_label(&a.candidate.server))
}

fn print_probe(r: &nm_api::ProbeReport) {
    println!(
        "Server {} ({}): connected in {} ms, logged in in {} ms, folders listed in {} ms",
        r.server, r.security, r.connect_ms, r.login_ms, r.list_ms
    );
    println!("Before login: {}", r.capabilities_before_login.join(" "));
    println!("After login:  {}", r.capabilities.join(" "));
    println!("Enabled:      {}", if r.enabled.is_empty() { "none".to_string() } else { r.enabled.join(" ") });
    if let Some(ns) = &r.namespace {
        println!("Namespace:    prefix {:?}, separator {}", ns.prefix, ns.delimiter.as_deref().unwrap_or("none"));
    }
    if let Some(q) = &r.quota {
        match q.limit_bytes {
            Some(limit) => println!("Quota:        {} / {} bytes", q.used_bytes, limit),
            None => println!("Quota:        {} bytes used", q.used_bytes),
        }
    }
    println!();
    let width = r.folders.iter().map(|f| f.name.chars().count()).max().unwrap_or(0).clamp(6, 40);
    let has_sizes = r.folders.iter().any(|f| f.size_bytes.is_some());
    if has_sizes {
        println!("{:<width$}  {:<24}  {:>8}  {:>7}  {:>12}  attributes", "folder", "proposed role", "messages", "unread", "bytes");
    } else {
        println!("{:<width$}  {:<24}  {:>8}  {:>7}  attributes", "folder", "proposed role", "messages", "unread");
    }
    for f in &r.folders {
        let role = match (&f.proposed_role, &f.role_from) {
            (Some(role), Some(from)) if from != "inbox" => format!("{role} ({from})"),
            (Some(role), _) => role.clone(),
            _ if !f.selectable => "(holds no mail)".to_string(),
            _ => "-".to_string(),
        };
        let n = |v: Option<u32>| v.map(|v| v.to_string()).unwrap_or_else(|| "-".into());
        if has_sizes {
            let sz = f.size_bytes.map(|v| v.to_string()).unwrap_or_else(|| "-".into());
            println!("{:<width$}  {:<24}  {:>8}  {:>7}  {:>12}  {}", f.name, role, n(f.messages), n(f.unseen), sz, f.attributes.join(" "));
        } else {
            println!("{:<width$}  {:<24}  {:>8}  {:>7}  {}", f.name, role, n(f.messages), n(f.unseen), f.attributes.join(" "));
        }
    }
}

/// The folder each workflow role will get, as `add_account` and
/// `activate_account` will set it: the plan of `test_account`, with the
/// roles given by `--role` in its place. A folder the server lacks is said
/// to be created (`dossiers.md`, "A la création du compte IMAP dans
/// niceMailer").
fn plan_lines(r: &nm_api::TestAccountReport, chosen: &serde_json::Map<String, Value>) -> Vec<String> {
    let mut lines = vec!["Folders of the workflow:".to_string()];
    let width = r.roles.iter().map(|p| p.role.as_str().len()).max().unwrap_or(0);
    for p in &r.roles {
        let path = chosen.get(p.role.as_str()).and_then(Value::as_str).unwrap_or(&p.path);
        let exists = r.probe.folders.iter().any(|f| f.name == path);
        let state = if exists { "" } else { "  (created)" };
        lines.push(format!("  {:<width$}  {path}{state}", p.role.as_str()));
    }
    lines
}

/// `nicemailer thread …`: what the CLI does on one conversation.
#[derive(Subcommand)]
enum ThreadAction {
    /// Give a conversation a private title, shown instead of its subject in
    /// the lists. The subject of the mails does not change, and the title is
    /// never written in a mail. An account that shares its settings sends it
    /// to the other Macs of the mailbox (docs/config-sync.md).
    #[command(group(clap::ArgGroup::new("what").required(true).args(["title", "clear"])))]
    Rename {
        /// The conversation (the id `nicemailer call list_threads` gives).
        thread_id: i64,
        /// The title: 200 characters at most, on one line.
        title: Option<String>,
        /// Take the title away: the lists show the subject again.
        #[arg(long)]
        clear: bool,
    },
}

/// `nicemailer mailbox …` (`docs/migrations.md`, "Choosing a mailbox").
/// Every action works on the data directory: the mailbox in use by
/// default, another folder only when `--data-dir` names it. The folder is
/// never a positional argument, so the common case needs no path at all.
#[derive(Subcommand)]
enum MailboxAction {
    /// Say what the database of the data directory (the mailbox in use, or
    /// the folder given by --data-dir) is: new, current, of an earlier
    /// version (upgradable), or one this version cannot open. Changes
    /// nothing.
    Check {
        /// Print JSON (what the app reads).
        #[arg(long)]
        json: bool,
    },
    /// Upgrade the database of the data directory (the mailbox in use, or
    /// the folder given by --data-dir) to this version. Cannot be undone:
    /// older versions of NiceMailer will refuse it. No core may be using
    /// the folder.
    Upgrade,
    /// Copy the database of the data directory (the mailbox in use, or the
    /// folder given by --data-dir) to DEST, consistent even while the core
    /// runs (`docs/backup.md`). Only nicemailer.db is copied: the bodies
    /// and the search index (nicemailer_body.db) are rebuilt from the raw
    /// files, which a file-level copy (rsync) of raw.noindex keeps.
    Backup {
        /// The file to write; must not exist.
        dest: PathBuf,
    },
}

/// `nicemailer config …`: works on the file directly, without the core.
#[derive(Subcommand)]
enum ConfigAction {
    /// Check config.toml and the accounts.toml next to it without applying
    /// them: errors (with their file and line) and warnings. Exits with
    /// status 1 if the core would refuse them.
    Check {
        /// config.toml to check (with the accounts.toml next to it); by
        /// default the one the core reads.
        file: Option<PathBuf>,
    },
    /// Print a complete config.toml: every key at its default value, with
    /// what it does in a comment.
    Defaults {
        /// Print the model of accounts.toml instead: an example account,
        /// commented out.
        #[arg(long)]
        accounts: bool,
    },
    /// Print the paths of the files: config.toml ($NICEMAILER_CONFIG, or
    /// ~/.config/nicemailer/config.toml), then accounts.toml, keymap.toml
    /// and the folder of the themes, next to it.
    Path,
    /// Print the protected settings, the rights of AI agents: they are not
    /// in the files, and only the Settings of NiceMailer.app change them.
    Protected {
        /// As JSON, as the core gives them.
        #[arg(long)]
        json: bool,
    },
}

/// `nicemailer keymap …`: `check`, `defaults` and `show` work on the file
/// directly, without the core; `add`, `remove` and `reset` ask the core to
/// change it (`keymap_set`), as Settings > Shortcuts does, so that the
/// file is written under its lock and applied at once.
#[derive(Subcommand)]
enum KeymapAction {
    /// Give an action one more key, in a table where it has default keys:
    /// `nicemailer keymap add mail mail.archive e`. In menu.save or
    /// menu.view, the key replaces the row's key. The key is taken from
    /// the action that had it there, which is said.
    Add {
        /// A context (mail, compose…) or menu.save, menu.view.
        table: String,
        /// The action, as `nicemailer keymap defaults` names it.
        action: String,
        /// The key, as keymap.toml writes it: e, ctrl-d, cmd-shift-s.
        key: String,
    },
    /// Take a key from an action: in a context, the key then does nothing
    /// there; in menu.save or menu.view, the row leaves the menu.
    Remove {
        /// A context (mail, compose…) or menu.save, menu.view.
        table: String,
        /// The action that has the key.
        action: String,
        /// The key, as keymap.toml writes it.
        key: String,
    },
    /// Give an action exactly its default keys back in a table; another
    /// action that had one of them loses it.
    Reset {
        /// A context (mail, compose…) or menu.save, menu.view.
        table: String,
        /// The action.
        action: String,
    },
    /// Check keymap.toml without applying it: the error that refuses it
    /// (with its line) and the warnings. Exits with status 1 if the core
    /// would refuse it.
    Check {
        /// keymap.toml to check; by default the one next to config.toml.
        file: Option<PathBuf>,
    },
    /// Print a complete keymap.toml: every default key, with what it does
    /// in a comment.
    Defaults,
    /// Print the keys in effect: the defaults with keymap.toml applied, by
    /// context and by menu.
    Show {
        /// keymap.toml to read; by default the one next to config.toml.
        file: Option<PathBuf>,
        /// The defaults alone, without any file.
        #[arg(long, conflicts_with = "file")]
        defaults: bool,
        /// As JSON: what the app embeds with --defaults
        /// (Resources/keymap-defaults.json).
        #[arg(long)]
        json: bool,
    },
}

/// `nicemailer theme …`: works on the files directly, without the core.
#[derive(Subcommand)]
enum ThemeAction {
    /// List the themes: the built-in ones, then the files of the folder
    /// themes, with what each extends and why a file is refused. The theme
    /// chosen in config.toml is marked with *.
    List,
    /// Check a theme without applying it: the error that refuses it (with
    /// its line) and the warnings, contrast included. Exits with status 1
    /// if the core would refuse it.
    Check {
        /// A theme of the folder themes, by name, or the path of a .toml
        /// file; by default the theme chosen in config.toml.
        theme: Option<String>,
    },
    /// Print a theme resolved: every key with its value, inheritance
    /// applied.
    Show {
        /// The theme; by default the one chosen in config.toml.
        theme: Option<String>,
        /// As JSON, as the app receives it (theme_get).
        #[arg(long)]
        json: bool,
        /// The four built-in themes as JSON, as the app embeds them
        /// (Resources/themes-builtin.json).
        #[arg(long, conflicts_with = "theme", requires = "json")]
        builtins: bool,
    },
    /// Print the complete file of a built-in theme: every key commented
    /// out at its value, with what it does. A built-in theme cannot be
    /// changed: create a theme from it with `theme new`.
    Defaults {
        /// geek, clean, regular or minimal.
        theme: String,
    },
    /// Create a theme that extends another one. Its file, in the folder
    /// themes, is named after it and lists every key commented out at the
    /// value of the theme it extends. Prints the name of the theme.
    New {
        /// The name shown in the app, 1 to 40 characters: "Sepia evening".
        display_name: String,
        /// The theme it extends: built in, or one of yours.
        #[arg(long, default_value = nm_engine::theme::catalog::DEFAULT_THEME)]
        extends: String,
    },
    /// Copy a theme under another name. A copy of a built-in theme extends
    /// it; a copy of one of yours has the same parent and the same values.
    Duplicate {
        /// The theme to copy, by the name of its file.
        theme: String,
        /// The name shown of the copy.
        display_name: String,
    },
    /// Give a key of one of your themes a value, written in its file.
    Set {
        /// The theme, by the name of its file.
        theme: String,
        /// The key: layout.row_height, colors.text…
        key: String,
        /// The value, written as in the file: 24, true, '"#F6F0E4"',
        /// '{ light = "#F6F0E4", dark = "#221E18" }', '["account", "help"]'.
        /// A word that is not TOML is taken as a string: Charter.
        value: String,
    },
    /// Bring keys of one of your themes back to the value of the theme it
    /// extends: their lines are commented out again.
    Unset {
        /// The theme, by the name of its file.
        theme: String,
        /// The keys: layout.row_height…
        #[arg(required = true)]
        keys: Vec<String>,
    },
    /// Set (or reset) the color palette of one of your themes. Changing the
    /// palette resets any manually customized colors on that theme.
    SetPalette {
        /// The theme, by the name of its file.
        theme: String,
        /// Palette name applied to both Light and Dark appearances.
        #[arg(conflicts_with_all = ["light", "dark", "reset"])]
        palette: Option<String>,
        /// Palette for Light appearance.
        #[arg(long, conflicts_with = "reset")]
        light: Option<String>,
        /// Palette for Dark appearance.
        #[arg(long, conflicts_with = "reset")]
        dark: Option<String>,
        /// Remove the palette reference so the theme inherits its parent's colors.
        #[arg(long)]
        reset: bool,
    },
    /// Rename one of your themes: the name shown, and its file. The themes
    /// that extend it, and ui.theme of config.toml, follow.
    Rename {
        /// The theme, by the name of its file.
        theme: String,
        /// Its new name shown.
        display_name: String,
    },
    /// Put the file of one of your themes in the Trash. Refused while
    /// another theme extends it; if it is the theme in effect, the theme it
    /// extends takes its place.
    Delete {
        /// The theme, by the name of its file.
        theme: String,
    },
    /// Print the file of a theme, to give it to someone.
    Export {
        /// The theme, by the name of its file.
        theme: String,
        /// For a theme that extends one of yours: a file that extends the
        /// built-in theme instead, with every value of the themes between.
        #[arg(long)]
        flatten: bool,
        /// Write the file there instead of printing it.
        #[arg(short, long)]
        output: Option<PathBuf>,
    },
    /// Add a theme from a file received. Prints the name it is given.
    Import {
        /// The .toml file.
        file: PathBuf,
    },
}

/// `nicemailer palette …`: list, check, inspect and apply color palettes.
#[derive(Subcommand)]
enum PaletteAction {
    /// List the available color palettes: built-in palettes and user files
    /// found in the folder palettes next to config.toml.
    List,
    /// Check a palette file without applying it: prints errors and contrast
    /// warnings, and exits with status 1 if refused.
    Check {
        /// Palette name in the folder palettes, or path to a .toml file.
        palette: String,
    },
    /// Print the colors of a palette (built-in or user file).
    Show {
        /// Palette name, e.g. catppuccin, nord, dracula.
        palette: String,
        /// Print as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Apply a color palette to the active theme (writes the user theme file,
    /// or ui.palette in config.toml for a built-in theme).
    Set {
        /// Palette name applied to both Light and Dark appearances.
        #[arg(conflicts_with_all = ["light", "dark", "reset"])]
        palette: Option<String>,
        /// Palette for Light appearance.
        #[arg(long, conflicts_with = "reset")]
        light: Option<String>,
        /// Palette for Dark appearance.
        #[arg(long, conflicts_with = "reset")]
        dark: Option<String>,
        /// Reset to the active theme's default colors.
        #[arg(long)]
        reset: bool,
    },
}

/// `none` removes the decision; anything else must be a screening target.
fn decision_target(target: &str) -> anyhow::Result<Value> {
    match target {
        "none" => Ok(Value::Null),
        t if nm_core::ScreeningTarget::parse(t).is_some() => Ok(json!(t)),
        t => bail!("unknown target {t}: inbox, newsletter, paperwork, banned or none"),
    }
}

/// Prints the result of a workflow command (`WorkflowResult`).
fn print_workflow(result: &Value) {
    if let Some(d) = result["decision"].as_object() {
        let name = |v: &Value| v.as_str().unwrap_or("none").to_string();
        println!("{} {}: {} -> {}", d["kind"].as_str().unwrap_or(""), name(&d["name"]), name(&d["before"]), name(&d["after"]));
    }
    println!("{} moved, {} other mails filed", result["moved"], result["filed"]);
    if let Some(t) = result["undo"].as_str() {
        println!("undo: nicemailer undo {t}");
    }
}

/// The exit status of a command refused because the core is in
/// maintenance (`mise-a-jour.md`, section 5): 75, `EX_TEMPFAIL` of
/// `sysexits.h`, "try again later", so that a script can tell it from a
/// failure.
const MAINTENANCE_EXIT: u8 = 75;

/// `--wait`, read by [`Client::connect`]. A process-wide switch rather
/// than one more parameter for each of the commands that connect.
///
/// Rust note: an `AtomicBool` can be read and written from anywhere
/// without a lock (and `static` items must be thread-safe).
static WAIT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The core refused the request because it is in maintenance: why, and
/// what to do, for the user.
#[derive(Debug)]
struct InMaintenance(nm_api::Maintenance);

impl std::fmt::Display for InMaintenance {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        use nm_api::MaintenanceReason as R;
        let m = &self.0;
        let n = |v: Option<i64>| v.unwrap_or(0);
        match m.reason {
            R::Update => write!(f, "NiceMailer is being updated; try again in a moment, or add --wait"),
            R::Migration => write!(
                f,
                "NiceMailer is upgrading its database (data format {} to {}, now at {}); try again in a moment, or add --wait",
                n(m.from),
                n(m.to),
                n(m.at)
            ),
            R::NewerSchema => write!(
                f,
                "this mailbox was written by a newer NiceMailer (data format {}, this one reads {}): install the newer NiceMailer, or choose another mailbox in the app",
                n(m.from),
                n(m.to)
            ),
            R::MigrationFailed => write!(
                f,
                "the upgrade of the database failed, and the database was put back as it was: {}. Details in core.log of the mailbox; the next start of the core tries again",
                m.message.as_deref().unwrap_or("unknown error")
            ),
        }
    }
}

impl std::error::Error for InMaintenance {}

/// The maintenance of a line from the core, if it is a refusal for one:
/// the answer to a request, or the line a connection gets when a
/// maintenance closes it (no id).
fn maintenance_of(error: &nm_api::RpcError) -> Option<InMaintenance> {
    if error.code != nm_api::error_code::MAINTENANCE {
        return None;
    }
    serde_json::from_value(error.data.clone()?).ok().map(InMaintenance)
}

/// Runs the command; the exit status says how it went (`--help`): 75 for
/// a core in maintenance, which a script may want to try again later.
fn main() -> std::process::ExitCode {
    match run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            // `{:?}` on an `anyhow::Error` prints it with its causes, as
            // `fn main() -> anyhow::Result<()>` did.
            eprintln!("Error: {e:?}");
            if e.chain().any(|c| c.is::<InMaintenance>()) {
                std::process::ExitCode::from(MAINTENANCE_EXIT)
            } else {
                std::process::ExitCode::FAILURE
            }
        }
    }
}

fn run() -> anyhow::Result<()> {
    let cli = Cli::parse();
    WAIT.store(cli.wait, std::sync::atomic::Ordering::Relaxed);
    let data_dir = cli.data_dir.unwrap_or_else(paths::data_dir);
    // Matching on an enum variant with fields extracts them: `seed: s`
    // renames the `seed` field to `s`, to avoid shadowing the `seed` function.
    match cli.command {
        Command::Seed { threads, seed: s, reset } => run_seed(&data_dir, threads, s, reset),
        Command::ImportMbox { file, account, address, no_correspondents } => {
            run_import(&data_dir, &file, &account, &address, !no_correspondents)
        }
        Command::ImportStatus => {
            let mut client = Client::connect(&data_dir)?;
            let status = client.call(method::IMPORT_STATUS, Value::Null)?;
            if status.is_null() {
                println!("No import since the core started.");
            } else {
                print_status(&status);
            }
            Ok(())
        }
        Command::Call { method, params } => {
            let params: Value = match params {
                Some(p) => serde_json::from_str(&p).context("invalid JSON parameters")?,
                None => Value::Null,
            };
            let mut client = Client::connect(&data_dir)?;
            let result = client.call(&method, params)?;
            println!("{}", serde_json::to_string_pretty(&result)?);
            Ok(())
        }
        Command::Folders => {
            let mut client = Client::connect(&data_dir)?;
            let result = client.call(method::LIST_FOLDERS, Value::Null)?;
            // `as_array()` returns `Option<&Vec<Value>>`; `into_iter().flatten()`
            // iterates over the elements, or over nothing if it is `None`.
            // `{:>3}` right-aligns on 3 characters, `{:<12}` left-aligns on 12.
            for f in result["items"].as_array().into_iter().flatten() {
                println!(
                    "{:>3}  {:<8} {}  {:<12} {:>6} mails {:>6} unread",
                    f["id"],
                    f["account_name"].as_str().unwrap_or(""),
                    f["letter"].as_str().unwrap_or(" "),
                    f["name"].as_str().unwrap_or(""),
                    f["total_count"],
                    f["unread_count"],
                );
            }
            Ok(())
        }
        Command::Address { addr, target } => {
            let mut client = Client::connect(&data_dir)?;
            let result = client.call(method::SET_ADDRESS_SCREENING, json!({ "addr": addr, "target": decision_target(&target)? }))?;
            print_workflow(&result);
            Ok(())
        }
        Command::Domain { domain, target } => {
            let mut client = Client::connect(&data_dir)?;
            let result =
                client.call(method::SET_DOMAIN_SCREENING, json!({ "domain": domain, "target": decision_target(&target)? }))?;
            print_workflow(&result);
            Ok(())
        }
        Command::Undo { token } => {
            let mut client = Client::connect(&data_dir)?;
            let result = client.call(method::UNDO, json!({ "token": token }))?;
            print_workflow(&result);
            Ok(())
        }
        Command::Thread { action: ThreadAction::Rename { thread_id, title, clear } } => {
            let mut client = Client::connect(&data_dir)?;
            // `--clear` sends no title: the core takes it away. The group
            // above makes clap refuse both, or neither.
            let title = if clear { None } else { title };
            let result = client.call(method::RENAME_THREAD, json!({ "thread_id": thread_id, "title": title }))?;
            match result["undo"].as_str() {
                Some(t) => {
                    println!("{}", if clear { "private title removed" } else { "private title set" });
                    println!("undo: nicemailer undo {t}");
                }
                None => println!("no change"),
            }
            Ok(())
        }
        Command::Core { action } => core_agent::run(&data_dir, action),
        // The protected settings are the core's (in the database), unlike
        // the rest of `config`, which reads the files itself.
        Command::Config { action: ConfigAction::Protected { json } } => {
            let mut client = Client::connect(&data_dir)?;
            let status = client.call(method::CONFIG_STATUS, json!({}))?;
            let protected = &status["protected"];
            if json {
                println!("{}", serde_json::to_string_pretty(protected)?);
            } else {
                print!("{}", protected_lines(protected));
            }
            Ok(())
        }
        Command::Config { action } => run_config(action),
        Command::Keymap { action } => run_keymap(&data_dir, action),
        Command::Theme { action } => run_theme(&data_dir, action),
        Command::Palette { action } => run_palette(&data_dir, action),
        Command::Ai { action } => ai::run(&data_dir, action),
        Command::Mailbox { action } => run_mailbox(&data_dir, action),
        Command::Account { action: AccountAction::Password { key, smtp } } => {
            // Connect first: no point asking for a password the core
            // cannot receive.
            let mut client = Client::connect(&data_dir)?;
            let what = if smtp { "SMTP" } else { "IMAP" };
            let password = read_password(&format!("{what} password of {key}: "))?;
            client.call(method::SET_PASSWORD, json!({ "account": key, "password": password, "smtp": smtp }))?;
            let result = client.call(method::LIST_ACCOUNTS, Value::Null)?;
            let account = result["items"].as_array().into_iter().flatten().find(|a| a["key"] == key.as_str());
            match account.and_then(|a| a["error"].as_str()) {
                Some(e) => println!("Saved, but the account still has an error: {e}"),
                None => println!("Saved in the Keychain."),
            }
            Ok(())
        }
        Command::Account { action: AccountAction::Login { key, no_browser } } => {
            let mut client = Client::connect(&data_dir)?;
            let accounts = client.call(method::LIST_ACCOUNTS, Value::Null)?["items"].as_array().cloned().unwrap_or_default();
            if !accounts.iter().any(|a| a["key"].as_str() == Some(key.as_str())) {
                bail!("no account {key} in accounts.toml");
            }
            oauth_sign_in(&mut client, &data_dir, json!({ "account": key }), no_browser)?;
            println!("Signed in; the synchronization of {key} restarts.");
            Ok(())
        }
        Command::Account {
            action:
                AccountAction::Add {
                    key,
                    email,
                    host,
                    port,
                    security,
                    username,
                    ca_file,
                    display_name,
                    roles,
                    archive_read_before,
                    archive_unread_before,
                    no_archive,
                    no_correspondents,
                    read_only,
                    share,
                    author,
                    no_smtp,
                    yes,
                    no_browser,
                },
        } => {
            let mut client = Client::connect(&data_dir)?;
            let roles = parse_roles(&roles)?;
            let given = host.map(|host| nm_api::ImapParams {
                host,
                port: port.unwrap_or(993),
                security: security.unwrap_or_else(|| "tls".into()),
                username,
                ca_file: ca_file.map(|p| std::path::absolute(&p).unwrap_or(p).display().to_string()),
            });

            // Where the servers come from, before any password is asked.
            let d: nm_api::DiscoveryReport =
                serde_json::from_value(client.call(method::DISCOVER_ACCOUNT, json!({ "email": email, "imap": given }))?)?;
            println!("Finding the servers of {email}");
            let key = match key {
                Some(k) => k,
                None => {
                    println!("  {}", key_line(&d));
                    d.key.clone()
                }
            };
            let accounts = client.call(method::LIST_ACCOUNTS, Value::Null)?["items"].as_array().cloned().unwrap_or_default();
            if accounts.iter().any(|a| a["key"].as_str() == Some(key.as_str())) {
                bail!("an account {key} exists already: give another key after `add`");
            }
            for line in discovery_lines(&d) {
                println!("  {line}");
            }
            let Some(imap_candidate) = d.imap.clone() else {
                if let Some(p) = d.by_domain.as_ref().or(d.by_mx.as_ref()).filter(|p| p.imap_unsupported) {
                    bail!("{} needs OAuth2 sign-in, but no application id is in effect (the app is not registered in Entra ID yet): the account cannot be added", p.name);
                }
                bail!("no IMAP server found for {email}: give it with --host (and --port, --security if needed)");
            };
            let imap = imap_candidate.server.clone();
            let host = imap.host.clone();
            println!();

            // OAuth2 (the discovery said so): no password is asked — the
            // sign-in happens in the browser, and the finished flow's tokens
            // take the password's place in every call below
            // (`specifications/oauth2.md`, section 8).
            let oauth = if d.auth == "oauth2" {
                let flow = oauth_sign_in(&mut client, &data_dir, json!({ "email": email }), no_browser)?;
                println!("Signed in as {email}; no password is needed.");
                println!();
                Some(flow)
            } else {
                None
            };
            let oauth_json = || match &oauth {
                Some(f) => json!({ "flow": f }),
                None => Value::Null,
            };
            let password = if oauth.is_some() { String::new() } else { read_password(&format!("IMAP password of {email}: "))? };
            eprintln!("Trying {host}…");
            let r: nm_api::TestAccountReport = serde_json::from_value(client.call(
                method::TEST_ACCOUNT,
                json!({ "email": email, "imap": imap, "password": password, "oauth": oauth_json() }),
            )?)?;
            print_probe(&r.probe);
            println!();
            // A mailbox shared already is shared from this Mac too
            // (`synchronisation-configuration.md`, section 7, "Ajout d'un
            // compte"): its settings come first.
            let shared = r.shared.is_some() && !read_only;
            let author = (share || shared).then(|| author.clone().unwrap_or_else(default_author));
            if let (Some(sh), Some(a)) = (&r.shared, &author) {
                if sh.authors.is_empty() {
                    println!("The settings of this mailbox are shared between Macs.");
                } else {
                    println!("The settings of this mailbox are shared between Macs, by {}.", sh.authors.join(", "));
                }
                println!("This Mac will share them too, as {a} (--author to choose another name).");
                println!();
            } else if let Some(a) = &author {
                println!("The settings will be shared with the other Macs, as {a}.");
                println!();
            }
            if !read_only {
                for line in plan_lines(&r, &roles) {
                    println!("{line}");
                }
                println!();
            }
            println!("Inbox: {} mails, {} unread.", r.inbox_messages, r.inbox_unseen);
            let (read_before, unread_before) = if no_archive || read_only {
                (None, None)
            } else if archive_read_before.is_some() || archive_unread_before.is_some() {
                (archive_read_before, archive_unread_before)
            } else if r.offer_archive {
                (Some(r.read_before.clone()), Some(r.unread_before.clone()))
            } else {
                (None, None)
            };
            if read_before.is_some() || unread_before.is_some() {
                let n: nm_api::ArchiveCount = serde_json::from_value(client.call(
                    method::COUNT_ARCHIVE,
                    json!({ "email": email, "imap": imap, "password": password, "oauth": oauth_json(), "uidnext": r.inbox_uidnext,
                            "read_before": read_before, "unread_before": unread_before }),
                )?)?;
                println!(
                    "To archive on the server: {} read mails before {}, {} unread mails before {} (flagged mails stay).",
                    n.read,
                    read_before.as_deref().unwrap_or("-"),
                    n.unread,
                    unread_before.as_deref().unwrap_or("-")
                );
                println!("{} mails will stay in the Inbox.", r.inbox_messages.saturating_sub(n.read + n.unread));
            } else {
                println!("Nothing archived: the Inbox stays as it is.");
            }
            if no_correspondents {
                println!("The people you wrote to ({}) are not accepted: their next mail goes to Quarantine.", r.correspondents);
            } else {
                println!("The people you wrote to ({}) will go straight to the Inbox.", r.correspondents);
            }
            if read_only {
                println!("Read-only: no folder is created and nothing changes on the server; new mail is screened dry.");
            } else {
                println!("The other senders go through the Quarantine with their next mail.");
            }

            // The SMTP server: tried now, so that the summary says exactly
            // what accounts.toml will hold.
            println!();
            let smtp = if read_only {
                println!("SMTP: not looked for, a read-only account does not send.");
                None
            } else if no_smtp {
                println!("SMTP: not looked for (--no-smtp); the account cannot send until [smtp] is added to accounts.toml.");
                None
            } else if d.smtp.is_empty() {
                println!("SMTP: no server to try; the account cannot send until [smtp] is added to accounts.toml.");
                None
            } else {
                println!("Trying the SMTP servers, in order (the first that works is kept):");
                eprintln!("  …");
                let t: nm_api::SmtpTestReport = serde_json::from_value(client.call(
                    method::TEST_SMTP,
                    json!({ "email": email, "imap": imap, "password": password, "oauth": oauth_json(), "candidates": d.smtp }),
                )?)?;
                for (i, a) in t.attempts.iter().enumerate() {
                    println!("  {}{}", smtp_attempt_line(a, &key), if t.chosen == Some(i) { " Kept." } else { "" });
                }
                let left = d.smtp.len() - t.attempts.len();
                if t.chosen.is_some() && left > 0 {
                    println!("  ({left} other candidate{} not tried.)", if left > 1 { "s" } else { "" });
                }
                match t.chosen.map(|i| &t.attempts[i]) {
                    Some(a) => {
                        println!(
                            "SMTP: {} will be written to [accounts.{key}.smtp]{}.",
                            server_label(&a.candidate.server),
                            if a.outcome == "logged_in" { ", sending with the IMAP password" } else { "" }
                        );
                        // Second: whether it needs its own password.
                        Some((a.candidate.server.clone(), a.outcome == "reachable"))
                    }
                    // None worked, but one refused the password: the
                    // right server, short of its own password. Kept, like
                    // a server of another organization.
                    None => match t.refused.map(|i| &t.attempts[i]) {
                        Some(a) => {
                            println!(
                                "SMTP: {} will be written to [accounts.{key}.smtp]; it needs its own password.",
                                server_label(&a.candidate.server)
                            );
                            Some((a.candidate.server.clone(), true))
                        }
                        None => {
                            println!("SMTP: no server worked; the account is created without [smtp] and cannot send until one is added to accounts.toml.");
                            None
                        }
                    },
                }
            };
            if !yes && !confirm("Create the account? [y/N] ")? {
                bail!("nothing created");
            }
            let res: nm_api::AddAccountResult = serde_json::from_value(client.call(
                method::ADD_ACCOUNT,
                json!({ "key": key, "email": email, "display_name": display_name, "imap": imap, "password": password,
                        "oauth": oauth_json(),
                        "roles": roles, "uidnext": r.inbox_uidnext, "archive_read_before": read_before,
                        "archive_unread_before": unread_before, "correspondents": !no_correspondents, "read_only": read_only,
                        "smtp": smtp.as_ref().map(|s| &s.0), "config_sync": share, "config_sync_author": author }),
            )?)?;
            if !res.created.is_empty() {
                println!("Folders created on the server: {}", res.created.join(", "));
            }
            println!("Account {key} created; {} correspondents accepted.", res.correspondents);
            if res.shared_applied > 0 {
                println!("{} shared settings applied.", res.shared_applied);
            }
            if smtp.as_ref().is_some_and(|s| s.1) {
                println!("Save the password of its SMTP server with: nicemailer account password {key} --smtp");
            }
            println!("Follow the import with: nicemailer sync status {key}");
            Ok(())
        }
        Command::Account { action: AccountAction::Activate { key, roles, no_archive, no_correspondents, yes } } => {
            let mut client = Client::connect(&data_dir)?;
            let roles = parse_roles(&roles)?;
            eprintln!("Connecting to the server of {key}…");
            let r: nm_api::TestAccountReport = serde_json::from_value(client.call(method::PREPARE_ACTIVATION, json!({ "account": key }))?)?;
            for line in plan_lines(&r, &roles) {
                println!("{line}");
            }
            println!();
            println!("Inbox: {} mails, {} unread.", r.inbox_messages, r.inbox_unseen);
            // The defaults of the import screen only: their count is the
            // exact one `prepare_activation` made.
            let archive = r.offer_archive && !no_archive;
            if archive {
                println!(
                    "To archive on the server: {} read mails before {}, {} unread mails before {} (flagged mails stay).",
                    r.archive_read, r.read_before, r.archive_unread, r.unread_before
                );
                println!("{} mails will stay in the Inbox.", r.inbox_messages.saturating_sub(r.archive_read + r.archive_unread));
            } else {
                println!("Nothing archived: the Inbox stays as it is.");
            }
            if no_correspondents {
                println!("The people you wrote to ({}) are not accepted: their next mail goes to Quarantine.", r.correspondents);
            } else {
                println!("The people you wrote to ({}) will go straight to the Inbox.", r.correspondents);
            }
            println!("The mail there now is not screened; the other senders go through the Quarantine with their next mail.");
            if !yes && !confirm("Start organizing this account? [y/N] ")? {
                bail!("nothing changed");
            }
            let res: nm_api::ActivateAccountResult = serde_json::from_value(client.call(
                method::ACTIVATE_ACCOUNT,
                json!({ "account": key, "roles": roles, "uidnext": r.inbox_uidnext,
                        "archive_read_before": archive.then_some(&r.read_before),
                        "archive_unread_before": archive.then_some(&r.unread_before),
                        "correspondents": !no_correspondents }),
            )?)?;
            if !res.created.is_empty() {
                println!("Folders created on the server: {}", res.created.join(", "));
            }
            println!("Account {key} is no longer read-only; {} correspondents accepted.", res.correspondents);
            println!("Follow the archiving with: nicemailer sync status {key}");
            Ok(())
        }
        Command::Account { action: AccountAction::Correspondents { key } } => {
            let mut client = Client::connect(&data_dir)?;
            let res: nm_api::AcceptCorrespondentsResult =
                serde_json::from_value(client.call(method::ACCEPT_CORRESPONDENTS, json!({ "account": key }))?)?;
            if res.correspondents > 0 {
                println!("{} correspondents from {key} now arrive straight in the Inbox ({} in Sent).", res.correspondents, res.total);
            } else if res.total > 0 {
                println!("All {} correspondents from {key} already have a decision.", res.total);
            } else {
                println!("No correspondents found in Sent for {key}.");
            }
            Ok(())
        }
        Command::Account { action: AccountAction::Roles { key, roles, create_missing } } => {
            let mut client = Client::connect(&data_dir)?;
            let roles = parse_roles(&roles)?;
            let created = client.call(method::SET_FOLDER_ROLES, json!({ "account": key, "roles": roles, "create_missing": create_missing }))?;
            for c in created.as_array().into_iter().flatten() {
                println!("Created on the server: {}", c.as_str().unwrap_or_default());
            }
            println!("Roles set.");
            Ok(())
        }
        Command::Account { action: AccountAction::Rename { from, to } } => {
            let mut client = Client::connect(&data_dir)?;
            client.call(method::RENAME_ACCOUNT, json!({ "from": from, "to": to }))?;
            println!("Account {from} is now {to}.");
            Ok(())
        }
        Command::Account { action: AccountAction::Set { key, name, rename, active, inactive, share, no_share, author, color, no_color } } => {
            let state = if active {
                Some(true)
            } else if inactive {
                Some(false)
            } else {
                None
            };
            let sharing = if share {
                Some(true)
            } else if no_share {
                Some(false)
            } else {
                None
            };
            let color_param = if no_color { Some(String::new()) } else { color };
            if name.is_none() && rename.is_none() && state.is_none() && sharing.is_none() && color_param.is_none() {
                bail!("nothing to change: pass --name, --rename, --active, --inactive, --share, --no-share, --color or --no-color");
            }
            let mut client = Client::connect(&data_dir)?;
            // The name of the file first; the macOS user's only if it has none.
            let author = match (share, author) {
                (true, None) => {
                    let list = client.call(method::LIST_ACCOUNTS, json!({}))?;
                    let has = list["items"].as_array().is_some_and(|a| a.iter().any(|a| a["key"] == key.as_str() && a["config_sync_author"].is_string()));
                    (!has).then(default_author)
                }
                (_, given) => given,
            };
            let res: nm_api::UpdateAccountResult = serde_json::from_value(client.call(
                method::UPDATE_ACCOUNT,
                json!({
                    "account": key,
                    "display_name": name,
                    "new_key": rename,
                    "active": state,
                    "config_sync": sharing,
                    "config_sync_author": author,
                    "color": color_param,
                }),
            )?)?;
            let shared = if res.config_sync { ", settings shared" } else { "" };
            println!("Account {} updated ({}{shared}).", res.key, if res.active { "active" } else { "inactive" });
            Ok(())
        }
        Command::Account { action: AccountAction::Remove { key, yes } } => {
            let mut client = Client::connect(&data_dir)?;
            if !yes {
                eprint!("This deletes the mail of {key} in NiceMailer (not on the server) and its password. Type {key} to confirm: ");
                std::io::stderr().flush()?;
                let mut line = String::new();
                std::io::stdin().read_line(&mut line)?;
                if line.trim() != key {
                    bail!("nothing deleted");
                }
            }
            client.call(method::REMOVE_ACCOUNT, json!({ "account": key }))?;
            println!("Account {key} deleted.");
            Ok(())
        }
        Command::Account { action: AccountAction::Order { keys } } => {
            let mut client = Client::connect(&data_dir)?;
            let items = client.call(method::LIST_ACCOUNTS, Value::Null)?["items"].as_array().cloned().unwrap_or_default();
            let mut ids = Vec::new();
            for k in &keys {
                match items.iter().find(|a| a["key"].as_str() == Some(k.as_str())) {
                    Some(a) => ids.push(a["id"].clone()),
                    None => bail!("no account {k} (see `nicemailer accounts`)"),
                }
            }
            client.call(method::SET_ACCOUNT_ORDER, json!({ "account_ids": ids }))?;
            for (i, k) in keys.iter().enumerate() {
                println!("{}. {k}", i + 1);
            }
            Ok(())
        }
        Command::Raw { action: RawAction::Gc } => {
            let mut client = Client::connect(&data_dir)?;
            let r: nm_api::RawGcResult = serde_json::from_value(client.call(method::RAW_GC, Value::Null)?)?;
            println!(
                "{} raw files no mail referenced, {} temporary files, {} orphans, {} attachment folders deleted.",
                r.blobs, r.temporary, r.orphans, r.attachment_dirs
            );
            Ok(())
        }
        Command::Sync { action } => {
            let mut client = Client::connect(&data_dir)?;
            match action {
                SyncAction::Status { key, json } => {
                    let r = client.call(method::SYNC_STATUS, json!({ "account": key }))?;
                    if json {
                        println!("{}", serde_json::to_string_pretty(&r)?);
                    } else {
                        print_sync_status(&serde_json::from_value(r)?);
                    }
                }
                SyncAction::Now { key } => {
                    client.call(method::SYNC_NOW, json!({ "account": key }))?;
                    println!("Synchronization asked; follow it with: nicemailer sync status");
                }
                SyncAction::Verify { key, skip_hash, repair, json } => {
                    let r = client.call(method::SYNC_VERIFY, json!({ "account": key, "skip_hash": skip_hash, "repair": repair }))?;
                    let report: nm_api::SyncVerifyReport = serde_json::from_value(r.clone())?;
                    if json {
                        println!("{}", serde_json::to_string_pretty(&r)?);
                    } else {
                        print_verify(&report);
                    }
                    if report.repaired > 0 {
                        println!("{} mails set to download again (damaged raw files set aside).", report.repaired);
                    }
                    if !report.ok {
                        std::process::exit(1);
                    }
                }
            }
            Ok(())
        }
        Command::ConfigSync { action } => {
            let mut client = Client::connect(&data_dir)?;
            match action {
                ConfigSyncAction::Status { key, json } => {
                    let r = client.call(method::CONFIG_SYNC_STATUS, json!({ "account": key }))?;
                    if json {
                        println!("{}", serde_json::to_string_pretty(&r)?);
                    } else {
                        print_config_sync_status(&serde_json::from_value(r)?);
                    }
                }
                ConfigSyncAction::Refuse { key, author } => {
                    let r = client.call(method::SET_SYNC_AUTHOR_REFUSED, json!({ "account": key, "author": author, "refused": true }))?;
                    if r["changed"].as_bool() == Some(true) {
                        println!("The changes of {author} are refused on this Mac from the next read. What they changed stays: `nicemailer config-sync revert {key} {author}` puts it back.");
                    } else {
                        println!("The changes of {author} were refused already.");
                    }
                }
                ConfigSyncAction::Accept { key, author } => {
                    let r = client.call(method::SET_SYNC_AUTHOR_REFUSED, json!({ "account": key, "author": author, "refused": false }))?;
                    if r["changed"].as_bool() == Some(true) {
                        println!("The changes of {author} are accepted again: the folder is being read again.");
                    } else {
                        println!("The changes of {author} were accepted already.");
                    }
                }
                ConfigSyncAction::Revert { key, author, yes } => {
                    if !yes && !confirm(&format!("Put back what {author} changed on {key}, unless it changed since? [y/N] "))? {
                        return Ok(());
                    }
                    let r = client.call(method::REVERT_SYNC_AUTHOR, json!({ "account": key, "author": author }))?;
                    println!("{} entries put back; they leave for the other Macs with the next send.", r["reverted"].as_u64().unwrap_or(0));
                }
                ConfigSyncAction::Push { key } => {
                    client.call(method::SYNC_NOW, json!({ "account": key }))?;
                    println!("Read and send asked; follow them with: nicemailer config-sync status");
                }
                ConfigSyncAction::Verify { key, json } => {
                    let r = client.call(method::CONFIG_SYNC_VERIFY, json!({ "account": key }))?;
                    let report: nm_api::ConfigSyncVerifyReport = serde_json::from_value(r.clone())?;
                    if json {
                        println!("{}", serde_json::to_string_pretty(&r)?);
                    } else {
                        print_config_sync_verify(&report);
                    }
                    if !report.ok {
                        std::process::exit(1);
                    }
                }
            }
            Ok(())
        }
        Command::Imap { action: ImapAction::Probe { key, json } } => {
            let mut client = Client::connect(&data_dir)?;
            let report = client.call(method::PROBE_ACCOUNT, json!({ "account": key }))?;
            if json {
                println!("{}", serde_json::to_string_pretty(&report)?);
            } else {
                let r: nm_api::ProbeReport = serde_json::from_value(report)?;
                print_probe(&r);
            }
            Ok(())
        }
        Command::Accounts => {
            let mut client = Client::connect(&data_dir)?;
            let result = client.call(method::LIST_ACCOUNTS, Value::Null)?;
            let items = result["items"].as_array().cloned().unwrap_or_default();
            if items.is_empty() {
                println!(
                    "No account. Add one with `nicemailer account add`, or declare one in {}.",
                    nm_engine::config::accounts_path(&nm_engine::config::default_path()).display()
                );
            }
            for a in items {
                let state = match (a["enabled"].as_bool(), a["error"].as_str()) {
                    (Some(false), _) => "disabled (no longer in accounts.toml, mail kept)".to_string(),
                    (_, Some(e)) => format!("error: {e}"),
                    _ => "ok".to_string(),
                };
                println!(
                    "{:>3}  {:<12} {:<8} {:<30} {state}",
                    a["id"],
                    a["key"].as_str().unwrap_or(""),
                    a["kind"].as_str().unwrap_or(""),
                    a["email"].as_str().unwrap_or("-"),
                );
            }
            Ok(())
        }
        Command::Watch => {
            let mut client = Client::connect(&data_dir)?;
            let pos = client.call(method::SUBSCRIBE, json!({}))?;
            eprintln!("subscribed from {pos}");
            // Print every line pushed by the core, until it closes the
            // connection (then `read_line` returns an error and `?` exits).
            loop {
                let line = client.read_line()?;
                println!("{line}");
            }
        }
    }
}

/// The English sentence of an event's `why` (`{"reason": …, …values}`):
/// the reason by name, the values filled in its template.
fn why_message(why: &Value) -> String {
    let name = why["reason"].as_str().unwrap_or("");
    let Some(r) = nm_api::reason::named(name) else { return why.to_string() };
    let mut w = nm_api::Why::from(r);
    for (k, v) in why.as_object().into_iter().flatten() {
        if k != "reason" {
            w = w.with(k, v.clone());
        }
    }
    w.message()
}

static SIGINT_SEEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
extern "C" fn on_sigint(_sig: libc::c_int) {
    SIGINT_SEEN.store(true, std::sync::atomic::Ordering::SeqCst);
}

/// `oauth_begin` with `params` (`{email}` or `{account}`), then the wait for
/// the flow's `OAuthFinished`: the URL is printed and opened in the default
/// browser (unless `no_browser`), and Ctrl-C cancels the flow with
/// `oauth_cancel` sent from another connection — the signal handler itself
/// only sets a flag. Returns the flow id when the sign-in succeeded
/// (`specifications/oauth2.md`, sections 5 and 8).
fn oauth_sign_in(client: &mut Client, data_dir: &Path, params: Value, no_browser: bool) -> anyhow::Result<String> {
    use std::sync::atomic::Ordering;
    // Subscribe first, so no event of the flow can be missed.
    client.call(method::SUBSCRIBE, json!({}))?;
    let begin = client.call(method::OAUTH_BEGIN, params)?;
    let flow = begin["flow"].as_str().unwrap_or_default().to_string();
    let url = begin["url"].as_str().unwrap_or_default().to_string();
    println!("Sign in on this page: {url}");
    if no_browser {
        println!("(--no-browser: open it yourself, in a browser of the Mac that runs the core)");
    } else {
        let _ = std::process::Command::new("open").arg(&url).status();
    }
    eprintln!("Waiting for sign-in in your browser…");
    unsafe { libc::signal(libc::SIGINT, on_sigint as *const () as libc::sighandler_t) };
    let watcher = std::thread::spawn({
        let data_dir = data_dir.to_path_buf();
        let flow = flow.clone();
        move || {
            while !SIGINT_SEEN.load(Ordering::SeqCst) {
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            if let Ok(mut c) = Client::connect(&data_dir) {
                let _ = c.call(method::OAUTH_CANCEL, json!({ "flow": flow }));
            }
        }
    });
    let waited = loop {
        let line = client.read_line()?;
        let v: Value = serde_json::from_str(&line)?;
        if let Some(e) = Client::closing(&v) {
            break Err(e);
        }
        if v.get("id").is_some() {
            continue; // a late answer, not an event
        }
        if v["method"] == "OAuthFinished" && v["params"]["flow"].as_str() == Some(flow.as_str()) {
            let p = &v["params"];
            if p["ok"].as_bool() == Some(true) {
                break Ok(flow.clone());
            }
            break Err(anyhow::anyhow!("the sign-in failed: {}", why_message(&p["why"])));
        }
    };
    unsafe { libc::signal(libc::SIGINT, libc::SIG_DFL) };
    SIGINT_SEEN.store(false, Ordering::SeqCst);
    let _ = watcher.join();
    waited
}

/// The author name proposed when the settings are shared: the short name
/// of the macOS user (`$USER`, what `whoami` prints;
/// `synchronisation-configuration.md`, section 7, "Ajout d'un compte").
fn default_author() -> String {
    std::env::var("USER").ok().map(|u| u.trim().to_string()).filter(|u| !u.is_empty()).unwrap_or_else(|| "mac".to_string())
}

/// Reads a password: from the terminal without echo, or a line of the
/// standard input when it is not a terminal (a script, a pipe).
///
/// Turning echo off is done by hand with the C library (`termios`): the
/// terminal's settings are read, the `ECHO` flag removed, and the old
/// settings put back after the line is read, even when reading fails.
/// `role=folder` pairs, the role a workflow role (`sent`, `todo`…).
fn parse_roles(pairs: &[String]) -> anyhow::Result<serde_json::Map<String, Value>> {
    let mut out = serde_json::Map::new();
    for p in pairs {
        let Some((role, folder)) = p.split_once('=') else { bail!("{p:?}: ROLE=FOLDER expected") };
        let role = role.trim().to_lowercase();
        if nm_core::FolderRole::parse(&role).is_none() {
            bail!("{role:?} is not a workflow role (inbox, todo, waiting, archive, sent, drafts, newsletter, paperwork, quarantine, deleted, junk, banned)");
        }
        out.insert(role, Value::String(folder.trim().to_string()));
    }
    Ok(out)
}

/// Asks a yes or no question on the terminal; `false` without one.
fn confirm(question: &str) -> anyhow::Result<bool> {
    use std::io::IsTerminal;
    if !std::io::stdin().is_terminal() {
        bail!("no terminal to confirm: add --yes");
    }
    eprint!("{question}");
    std::io::stderr().flush()?;
    let mut line = String::new();
    std::io::stdin().read_line(&mut line)?;
    Ok(matches!(line.trim().to_lowercase().as_str(), "y" | "yes"))
}

/// Saved terminal attributes for restoring echo if Ctrl-C (SIGINT) interrupts
/// a password or API-key prompt.
static SAVED_TERMIOS_ACTIVE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static mut SAVED_TERMIOS: libc::termios = unsafe { std::mem::zeroed() };

extern "C" fn restore_termios_on_sigint(_sig: libc::c_int) {
    if SAVED_TERMIOS_ACTIVE.swap(false, std::sync::atomic::Ordering::SeqCst) {
        // SAFETY: `tcsetattr` and `_exit` are async-signal-safe POSIX functions;
        // `SAVED_TERMIOS` was written before `SAVED_TERMIOS_ACTIVE` became true.
        unsafe {
            let t = std::ptr::addr_of!(SAVED_TERMIOS);
            libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, t);
            let nl = b"\n";
            libc::write(libc::STDERR_FILENO, nl.as_ptr().cast(), nl.len());
        }
    }
    unsafe {
        libc::_exit(130);
    }
}

/// A password read from the terminal without echo, or from a pipe.
pub(crate) fn read_password(prompt: &str) -> anyhow::Result<String> {
    read_secret(prompt, "empty password")
}

/// A secret read from the terminal without echo, or from a pipe: a
/// password, or an API key (`ai key set`). Restores terminal echo on normal
/// return and on Ctrl-C (`SIGINT`).
pub(crate) fn read_secret(prompt: &str, empty_msg: &str) -> anyhow::Result<String> {
    use std::io::IsTerminal;
    let stdin = std::io::stdin();
    let mut line = String::new();
    if !stdin.is_terminal() {
        stdin.lock().read_line(&mut line)?;
    } else {
        eprint!("{prompt}");
        std::io::stderr().flush()?;
        // Rust note: `unsafe` marks calls the compiler cannot check, here
        // functions of the C library. `mem::zeroed` makes a blank
        // `termios` struct for `tcgetattr` to fill.
        let fd = libc::STDIN_FILENO;
        let mut old: libc::termios = unsafe { std::mem::zeroed() };
        if unsafe { libc::tcgetattr(fd, &mut old) } != 0 {
            bail!("cannot read the terminal settings");
        }
        let mut quiet = old;
        quiet.c_lflag &= !libc::ECHO;
        let prev_handler = unsafe {
            SAVED_TERMIOS = old;
            SAVED_TERMIOS_ACTIVE.store(true, std::sync::atomic::Ordering::SeqCst);
            libc::signal(libc::SIGINT, restore_termios_on_sigint as *const () as libc::sighandler_t)
        };
        unsafe { libc::tcsetattr(fd, libc::TCSANOW, &quiet) };
        let read = stdin.lock().read_line(&mut line);
        unsafe {
            SAVED_TERMIOS_ACTIVE.store(false, std::sync::atomic::Ordering::SeqCst);
            libc::tcsetattr(fd, libc::TCSANOW, &old);
            libc::signal(libc::SIGINT, prev_handler);
        }
        // The Enter key was not echoed either.
        eprintln!();
        read?;
    }
    // Only the line ending is removed: spaces may be part of a password.
    let secret = line.trim_end_matches(['\n', '\r']).to_string();
    if secret.is_empty() {
        bail!("{empty_msg}");
    }
    Ok(secret)
}

/// The protected settings, one `key = value` line each, in the order of
/// the catalog (`nm_store::protected::KEYS`), then where they are changed.
fn protected_lines(protected: &Value) -> String {
    let mut out = String::new();
    for (key, default) in nm_store::protected::KEYS {
        let (section, name) = key.split_once('.').unwrap_or(("", key));
        let value = protected[section][name].as_bool().unwrap_or(*default);
        out.push_str(&format!("{key} = {value}\n"));
    }
    out.push_str("Changed in NiceMailer.app only: Settings > AI.\n");
    out
}

/// `nicemailer config check | defaults | path` (`protected` asks the core).
fn run_config(action: ConfigAction) -> anyhow::Result<()> {
    use nm_engine::config;
    match action {
        ConfigAction::Path => {
            let path = config::default_path();
            println!("{}", path.display());
            println!("{}", config::accounts_path(&path).display());
            println!("{}", nm_engine::keymap::path(&path).display());
            println!("{}", nm_engine::theme::dir(&path).display());
            println!("{}", nm_engine::theme::palette::dir(&path).display());
        }
        ConfigAction::Protected { .. } => unreachable!("answered by the core, in main"),
        ConfigAction::Defaults { accounts: false } => print!("{}", config::defaults_file()),
        ConfigAction::Defaults { accounts: true } => print!("{}", config::accounts_template()),
        ConfigAction::Check { file } => {
            let path = file.unwrap_or_else(config::default_path);
            let dir = path.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
            // Each problem names its file; the directory says where both are.
            let (settings, accounts) = match config::read_both(&path) {
                Ok(texts) => texts,
                Err(p) => bail!("{}: {p}", dir.display()),
            };
            for (text, name) in [(&settings, path.display().to_string()), (&accounts, config::accounts_path(&path).display().to_string())] {
                if text.is_none() {
                    println!("{name}: no file (the core creates it at its start)");
                }
            }
            match config::parse(settings.as_deref().unwrap_or(""), accounts.as_deref().unwrap_or("")) {
                Ok(parsed) => {
                    for w in &parsed.warnings {
                        println!("{}: warning: {w}", dir.display());
                    }
                    let n = parsed.config.accounts.len();
                    println!("{}: valid, {n} account{}", dir.display(), if n == 1 { "" } else { "s" });
                }
                // `std::process::exit` rather than an error: the message is
                // the whole output, without anyhow's "Error:" prefix, and
                // the status says "refused" to scripts.
                Err(p) => {
                    println!("{}: refused: {p}", dir.display());
                    std::process::exit(1);
                }
            }
        }
    }
    Ok(())
}

/// `nicemailer keymap add | remove | reset`: one change of `keymap_set`,
/// then what it did, in the words of the file.
fn keymap_set(data_dir: &Path, change: Value) -> anyhow::Result<()> {
    let mut client = Client::connect(data_dir)?;
    let result = client.call(method::KEYMAP_SET, json!({ "changes": [change] }))?;
    let path = result["keymap"]["path"].as_str().unwrap_or("keymap.toml");
    println!("{path}: written");
    for d in result["displaced"].as_array().into_iter().flatten() {
        let (table, key, action) = (&d["table"], &d["key"], &d["action"]);
        println!("{} no longer runs {} in [{}]", key.as_str().unwrap_or("?"), action.as_str().unwrap_or("?"), table.as_str().unwrap_or("?"));
    }
    Ok(())
}

/// `nicemailer keymap check | defaults | show | add | remove | reset`.
fn run_keymap(data_dir: &Path, action: KeymapAction) -> anyhow::Result<()> {
    use nm_engine::{config, keymap};
    // The file to read: given, or next to the config.toml the core reads.
    let file = |f: Option<PathBuf>| f.unwrap_or_else(|| keymap::path(&config::default_path()));
    // Reads and parses it; a refused file ends the command with status 1.
    let parsed = |path: &Path| -> anyhow::Result<keymap::Parsed> {
        let text = match config::read(path, keymap::KEYMAP_FILE) {
            Ok(t) => t,
            Err(p) => bail!("{}: {p}", path.display()),
        };
        if text.is_none() {
            println!("{}: no file (the core creates it at its start); the defaults", path.display());
        }
        match keymap::parse(text.as_deref().unwrap_or("")) {
            Ok(p) => Ok(p),
            Err(p) => {
                println!("{}: refused: {p}", path.display());
                std::process::exit(1);
            }
        }
    };
    match action {
        // A row of a menu has one key: "add" sets it.
        KeymapAction::Add { table, action, key } => match table.strip_prefix("menu.") {
            Some(menu) => return keymap_set(data_dir, json!({ "op": "set_menu_key", "menu": menu, "action": action, "key": key })),
            None => return keymap_set(data_dir, json!({ "op": "add", "table": table, "action": action, "key": key })),
        },
        KeymapAction::Remove { table, action, key } => {
            return keymap_set(data_dir, json!({ "op": "remove", "table": table, "action": action, "key": key }));
        }
        KeymapAction::Reset { table, action } => {
            return keymap_set(data_dir, json!({ "op": "reset", "table": table, "action": action }));
        }
        KeymapAction::Defaults => print!("{}", keymap::defaults_file()),
        KeymapAction::Check { file: f } => {
            let path = file(f);
            let p = parsed(&path)?;
            for w in &p.warnings {
                println!("{}: warning: {w}", path.display());
            }
            println!("{}: valid", path.display());
        }
        KeymapAction::Show { defaults: true, json: true, .. } => print!("{}", keymap::defaults_json()),
        KeymapAction::Show { file: f, defaults, json } => {
            let k = if defaults {
                keymap::defaults().clone()
            } else {
                let path = file(f);
                let p = parsed(&path)?;
                for w in &p.warnings {
                    eprintln!("{}: warning: {w}", path.display());
                }
                p.keymap
            };
            let (contexts, menus) = keymap::view(&k);
            if json {
                println!("{}", serde_json::to_string_pretty(&json!({ "contexts": contexts, "menus": menus }))?);
            } else {
                // One block per table, as the file is written; the width
                // of the keys aligned within a block.
                let print = |title: String, rows: &[nm_api::KeyBinding]| {
                    let width = rows.iter().map(|b| b.key.chars().count()).max().unwrap_or(0);
                    println!("[{title}]");
                    for b in rows {
                        println!("  {:width$}  {}", b.key, b.action);
                    }
                    println!();
                };
                for (name, rows) in &contexts {
                    print(name.clone(), rows);
                }
                for m in &menus {
                    print(format!("menu.{}", m.name), &m.entries);
                }
            }
        }
    }
    Ok(())
}

/// `nicemailer theme …`. `list`, `check`, `show` and `defaults` read the
/// files themselves, without the core; the commands that change a theme
/// ask the core, which writes the files (`themes.md`, section 12.10).
fn run_theme(data_dir: &Path, action: ThemeAction) -> anyhow::Result<()> {
    use nm_engine::{config, theme};
    let action = match action {
        ThemeAction::New { display_name, extends } => {
            let mut client = Client::connect(data_dir)?;
            let r = client.call(method::THEME_CREATE, json!({ "display_name": display_name, "extends": extends }))?;
            let name = r["name"].as_str().unwrap_or_default();
            println!("{name}");
            eprintln!("Choose it with theme = \"{name}\" in the [ui] table of config.toml, or in Settings > Appearance");
            return Ok(());
        }
        ThemeAction::Duplicate { theme, display_name } => {
            let mut client = Client::connect(data_dir)?;
            let r = client.call(method::THEME_DUPLICATE, json!({ "name": theme, "display_name": display_name }))?;
            println!("{}", r["name"].as_str().unwrap_or_default());
            return Ok(());
        }
        ThemeAction::Set { theme, key, value } => {
            // As in the file; a bare word (a font) is a string.
            let value = theme::edit::toml_text_to_json(&value).unwrap_or(Value::String(value));
            let mut client = Client::connect(data_dir)?;
            client.call(method::THEME_SET, json!({ "name": theme, "values": [{ "key": key, "value": value }] }))?;
            return Ok(());
        }
        ThemeAction::Unset { theme, keys } => {
            let mut client = Client::connect(data_dir)?;
            client.call(method::THEME_UNSET, json!({ "name": theme, "keys": keys }))?;
            return Ok(());
        }
        ThemeAction::SetPalette { theme, palette, light, dark, reset } => {
            let params = if reset {
                json!({ "name": theme })
            } else if let Some(p) = palette {
                json!({ "name": theme, "light": p, "dark": p })
            } else if light.is_some() || dark.is_some() {
                json!({ "name": theme, "light": light, "dark": dark })
            } else {
                bail!("pass a palette name, --light/--dark, or --reset");
            };
            let mut client = Client::connect(data_dir)?;
            client.call(method::THEME_SET_PALETTE, params)?;
            return Ok(());
        }
        ThemeAction::Rename { theme, display_name } => {
            let mut client = Client::connect(data_dir)?;
            let r = client.call(method::THEME_RENAME, json!({ "name": theme, "display_name": display_name }))?;
            println!("{}", r["name"].as_str().unwrap_or_default());
            return Ok(());
        }
        ThemeAction::Delete { theme } => {
            let mut client = Client::connect(data_dir)?;
            client.call(method::THEME_DELETE, json!({ "name": theme }))?;
            println!("{theme}: put in the Trash");
            return Ok(());
        }
        ThemeAction::Export { theme, flatten, output } => {
            let mut client = Client::connect(data_dir)?;
            let r = client.call(method::THEME_EXPORT, json!({ "name": theme, "flatten": flatten }))?;
            let text = r["text"].as_str().unwrap_or_default();
            match output {
                Some(path) => {
                    std::fs::write(&path, text).with_context(|| path.display().to_string())?;
                    eprintln!("{}", path.display());
                }
                None => print!("{text}"),
            }
            return Ok(());
        }
        ThemeAction::Import { file } => {
            let text = std::fs::read_to_string(&file).with_context(|| file.display().to_string())?;
            let file_name = file.file_name().and_then(|n| n.to_str()).unwrap_or("theme.toml").to_string();
            let mut client = Client::connect(data_dir)?;
            let r = client.call(method::THEME_IMPORT, json!({ "text": text, "file_name": file_name }))?;
            println!("{}", r["name"].as_str().unwrap_or_default());
            return Ok(());
        }
        other => other,
    };
    let config_path = config::default_path();
    let dir = theme::dir(&config_path);
    // The theme chosen: `ui.theme` of config.toml, the default when the file is
    // missing or refused (`config check` says why).
    let selected = config::read_both(&config_path)
        .ok()
        .and_then(|(s, a)| config::parse(s.as_deref().unwrap_or(""), a.as_deref().unwrap_or("")).ok())
        .map(|p| p.config.ui.theme)
        .unwrap_or_else(|| theme::catalog::DEFAULT_THEME.to_string());
    let mut set = theme::ThemeSet::new(dir.clone(), &selected);
    set.reload(true);
    match action {
        ThemeAction::List => {
            for t in set.list().themes {
                let mark = if t.name == selected { "*" } else { " " };
                let what = match (t.origin.as_str(), &t.parent) {
                    ("builtin", _) => "built in".to_string(),
                    (_, Some(parent)) => format!("extends {parent}"),
                    (_, None) => "refused".to_string(),
                };
                println!("{mark} {:16} {:24} {what}", t.name, t.display_name);
                if let Some(e) = t.error {
                    println!("  {:16} refused: {}, line {}: {}", "", e.file, e.line.map_or("-".into(), |l| l.to_string()), e.message);
                }
            }
        }
        ThemeAction::Check { theme: arg } => {
            // A path (`./sepia.toml`) or a name (`sepia`).
            let arg = arg.unwrap_or_else(|| selected.clone());
            let (name, path) = if arg.ends_with(".toml") || arg.contains('/') {
                let path = PathBuf::from(&arg);
                let name = path.file_stem().and_then(|s| s.to_str()).unwrap_or("").to_string();
                (name, path)
            } else {
                (arg.clone(), dir.join(format!("{arg}.toml")))
            };
            if !theme::catalog::valid_name(&name) {
                println!("{}: refused: a theme file is named by lowercase letters, digits and hyphens", path.display());
                std::process::exit(1);
            }
            let text = match std::fs::read_to_string(&path) {
                Ok(t) => t,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound && theme::is_builtin(&name) => {
                    println!("{}: no file; the built-in theme {name}", path.display());
                    String::new()
                }
                Err(e) => bail!("{}: {e}", path.display()),
            };
            match set.check(&name, &text) {
                Ok((resolved, warnings)) => {
                    for w in &warnings {
                        println!("{}: warning: {w}", path.display());
                    }
                    println!("{}: valid, {}", path.display(), resolved.chain.join(" -> "));
                }
                Err(p) => {
                    println!("{}: refused: {p}", path.display());
                    std::process::exit(1);
                }
            }
        }
        ThemeAction::Show { builtins: true, .. } => print!("{}", theme::builtins_json()),
        ThemeAction::Show { theme: name, json, .. } => {
            let name = name.unwrap_or_else(|| selected.clone());
            let resolved = set.resolve(&name).map_err(|p| anyhow::anyhow!("{p}"))?;
            let warnings = theme::contrast_warnings(&name, &resolved.values);
            let view = set.view_of(&name).map_err(|p| anyhow::anyhow!("{p}"))?;
            if json {
                println!("{}", serde_json::to_string_pretty(&view)?);
            } else {
                // As the file is written: one table after the other.
                println!("# {}", resolved.chain.join(" -> "));
                let value = serde_json::to_value(&view)?;
                for table in theme::catalog::TABLES {
                    println!("\n[{table}]");
                    for key in theme::catalog::KEYS.iter().filter(|k| k.table == *table) {
                        println!("{} = {}", key.name, value[*table][key.name]);
                    }
                }
                for w in warnings {
                    eprintln!("warning: {w}");
                }
            }
        }
        ThemeAction::Defaults { theme: name } => match theme::template(&name) {
            Some(text) => print!("{text}"),
            None => bail!("{name} is not a built-in theme; they are {}", theme::catalog::BUILTINS.join(", ")),
        },
        ThemeAction::New { .. }
        | ThemeAction::Duplicate { .. }
        | ThemeAction::Set { .. }
        | ThemeAction::Unset { .. }
        | ThemeAction::SetPalette { .. }
        | ThemeAction::Rename { .. }
        | ThemeAction::Delete { .. }
        | ThemeAction::Export { .. }
        | ThemeAction::Import { .. } => unreachable!("asked of the core above"),
    }
    Ok(())
}

/// `nicemailer palette …`: list, check, inspect and apply color palettes.
fn run_palette(data_dir: &Path, action: PaletteAction) -> anyhow::Result<()> {
    use nm_engine::{config, theme};
    match action {
        PaletteAction::List => {
            let mut client = Client::connect(data_dir)?;
            let r = client.call(method::PALETTE_LIST, json!({}))?;
            let list: nm_api::PaletteListView = serde_json::from_value(r)?;
            for p in list.palettes {
                let what = if p.error.is_some() {
                    "refused"
                } else if p.origin == "builtin" {
                    "built in"
                } else {
                    "user"
                };
                println!("  {:16} {:24} {what}", p.name, p.display_name);
                if let Some(e) = p.error {
                    println!("  {:16} refused: {}, line {}: {}", "", e.file, e.line.map_or("-".into(), |l| l.to_string()), e.message);
                }
            }
        }
        PaletteAction::Set { palette, light, dark, reset } => {
            let params = if reset {
                json!({})
            } else if let Some(p) = palette {
                json!({ "light": p, "dark": p })
            } else if light.is_some() || dark.is_some() {
                json!({ "light": light, "dark": dark })
            } else {
                bail!("pass a palette name, --light/--dark, or --reset");
            };
            let mut client = Client::connect(data_dir)?;
            let r = client.call(method::CONFIG_SET_PALETTE, params)?;
            let view: nm_api::ThemeView = serde_json::from_value(r)?;
            match view.palette {
                Some(p) if p.light == p.dark => println!("{}: palette {}", view.name, p.light),
                Some(p) => println!("{}: palette light={} dark={}", view.name, p.light, p.dark),
                None => println!("{}: theme default colors", view.name),
            }
        }
        PaletteAction::Check { palette: arg } => {
            let config_path = config::default_path();
            let dir = theme::palette::dir(&config_path);
            let (name, path) = if arg.ends_with(".toml") || arg.contains('/') {
                let path = PathBuf::from(&arg);
                let name = path.file_stem().and_then(|s| s.to_str()).unwrap_or("").to_string();
                (name, path)
            } else {
                (arg.clone(), dir.join(format!("{arg}.toml")))
            };
            if !theme::catalog::valid_name(&name) {
                println!("{}: refused: a palette file is named by lowercase letters, digits and hyphens", path.display());
                std::process::exit(1);
            }
            let text = std::fs::read_to_string(&path).with_context(|| path.display().to_string())?;
            let set = theme::palette::PaletteSet::new(dir);
            match set.check(&name, &text) {
                Ok((p, warnings)) => {
                    for w in &warnings {
                        println!("{}: warning: {w}", path.display());
                    }
                    println!("{}: valid ({})", path.display(), p.display_name);
                }
                Err(p) => {
                    println!("{}: refused: {p}", path.display());
                    std::process::exit(1);
                }
            }
        }
        PaletteAction::Show { palette: name, json } => {
            let config_path = config::default_path();
            let mut set = theme::palette::PaletteSet::new(theme::palette::dir(&config_path));
            set.reload(true);
            let Some(p) = set.get(&name) else {
                bail!("no palette named {name}");
            };
            if json {
                let map: serde_json::Map<String, Value> = p
                    .colors
                    .iter()
                    .map(|(k, c)| {
                        let v = match c {
                            theme::Color::System(s) => json!({ "system": s }),
                            theme::Color::Pair { light, dark } => json!({ "light": light, "dark": dark }),
                        };
                        (k.clone(), v)
                    })
                    .collect();
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "name": p.name,
                        "display_name": p.display_name,
                        "colors": map,
                    }))?
                );
            } else {
                println!("# {} ({})", p.display_name, p.name);
                println!("\n[colors]");
                for (k, c) in &p.colors {
                    let key_name = k.strip_prefix("colors.").unwrap_or(k);
                    match c {
                        theme::Color::System(s) => println!("{key_name} = \"system.{s}\""),
                        theme::Color::Pair { light, dark } if light == dark => println!("{key_name} = \"{light}\""),
                        theme::Color::Pair { light, dark } => {
                            println!("{key_name} = {{ light = \"{light}\", dark = \"{dark}\" }}")
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

/// What `mailbox check --json` prints: the folder, its database's state,
/// and whether a core holds the folder.
fn mailbox_report(dir: &Path) -> Value {
    let state = nm_store::inspect::inspect(&dir.join(paths::DATABASE));
    let mut report = serde_json::to_value(&state).expect("plain enum");
    report["path"] = json!(dir.display().to_string());
    report["in_use"] = json!(in_use(dir));
    report
}

/// Whether a core holds the single-instance lock of `dir`. The lock file is
/// not created if missing: checking changes nothing.
fn in_use(dir: &Path) -> bool {
    match fs::OpenOptions::new().write(true).open(dir.join("lock")) {
        // `try_lock` fails if another process holds it; ours is released
        // when `f` is dropped, at the end of this function.
        Ok(f) => f.try_lock().is_err(),
        Err(_) => false,
    }
}

/// `nicemailer mailbox check | upgrade | backup`, on `data_dir`: the
/// mailbox in use, or the folder `--data-dir` names (the app passes it
/// for a folder chosen with "Change Mailbox…").
fn run_mailbox(data_dir: &Path, action: MailboxAction) -> anyhow::Result<()> {
    use nm_store::inspect::DatabaseState as S;
    let dir = data_dir;
    match action {
        MailboxAction::Check { json } => {
            let report = mailbox_report(dir);
            if json {
                println!("{report}");
                return Ok(());
            }
            let state = nm_store::inspect::inspect(&dir.join(paths::DATABASE));
            let what = match state {
                S::New => "no database yet: a new mailbox".to_string(),
                S::Current => format!("current (schema version {})", nm_store::SCHEMA_VERSION),
                S::Upgradable { from, to } => {
                    format!("schema version {from}, upgradable to {to}: nicemailer mailbox upgrade --data-dir {}", dir.display())
                }
                S::Outdated { missing } => format!("an early development database ({missing} missing): it cannot be upgraded"),
                S::TooNew { found, expected } => {
                    format!("schema version {found}, written by a newer NiceMailer (this one reads {expected})")
                }
                S::Unreadable { message } => format!("unreadable: {message}"),
            };
            let busy = if report["in_use"] == true { " (in use by a core)" } else { "" };
            println!("{}: {what}{busy}", dir.display());
            Ok(())
        }
        MailboxAction::Upgrade => {
            let db = dir.join(paths::DATABASE);
            let from = match nm_store::inspect::inspect(&db) {
                S::Upgradable { from, .. } => from,
                S::Current => {
                    println!("{}: already current, nothing to do", dir.display());
                    return Ok(());
                }
                S::New => bail!("{}: no database to upgrade", dir.display()),
                S::Outdated { missing } => {
                    bail!("{}: an early development database ({missing} missing): it cannot be upgraded", dir.display())
                }
                S::TooNew { found, expected } => {
                    bail!("{}: schema version {found} is newer than this NiceMailer's ({expected})", dir.display())
                }
                S::Unreadable { message } => bail!("{}: {message}", dir.display()),
            };
            // The core is the only owner of a database it uses: take its lock
            // for the time of the upgrade, as `seed` does.
            let lock = File::create(dir.join("lock"))?;
            if lock.try_lock().is_err() {
                bail!("a core is using {}: choose this mailbox in the app, or stop that core first", dir.display());
            }
            let start = Instant::now();
            // As the core does at its start (`mise-a-jour.md`, section 4):
            // the database is copied first (`nicemailer.db.bak-v<from>`),
            // migrated one version per transaction, and put back as it was
            // if a version fails (`nm_store::upgrade`).
            let (store, _) = nm_store::upgrade::migrate(&db, from, &|v| eprintln!("  version {v} reached"))
                .with_context(|| format!("upgrading {}", db.display()))?;
            drop(store);
            println!(
                "{}: upgraded to schema version {} in {:.1} s",
                dir.display(),
                nm_store::SCHEMA_VERSION,
                start.elapsed().as_secs_f64()
            );
            Ok(())
        }
        MailboxAction::Backup { dest } => {
            let db = dir.join(paths::DATABASE);
            if !db.exists() {
                bail!("{}: no database in this folder", dir.display());
            }
            if dest.exists() {
                bail!("{}: already exists, give a new file", dest.display());
            }
            let start = Instant::now();
            // `VACUUM INTO` writes a consistent copy from one read
            // transaction: the core can go on writing meanwhile (WAL), and
            // the copy is compact. Copying the file itself would miss the
            // writes still in `nicemailer.db-wal`.
            let conn = nm_store::rusqlite::Connection::open_with_flags(&db, nm_store::rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE)?;
            conn.execute_batch("PRAGMA busy_timeout = 5000;")?;
            conn.execute("VACUUM main INTO ?1", [dest.to_string_lossy().as_ref()])?;
            let size = fs::metadata(&dest)?.len();
            println!(
                "{} -> {} ({:.1} MB) in {:.1} s. Also copy {} (rsync); nicemailer_body.db is rebuilt from it.",
                db.display(),
                dest.display(),
                size as f64 / 1e6,
                start.elapsed().as_secs_f64(),
                dir.join("raw.noindex").display()
            );
            Ok(())
        }
    }
}

/// `nicemailer seed`: fills the database with fake mail, directly through
/// the store (not through the core).
fn run_seed(data_dir: &Path, threads: usize, s: u64, reset: bool) -> anyhow::Result<()> {
    fs::create_dir_all(data_dir)?;
    // The core is the only owner of the database: take its lock, so seeding
    // is impossible while the core runs (it would not see the new data, and
    // deleting the file under it would break it).
    let lock = File::create(data_dir.join("lock"))?;
    if lock.try_lock().is_err() {
        bail!("the core is running and holds the database. Stop it (`nicemailer core stop`, or Ctrl-C in its terminal), then run seed again");
    }
    let db = data_dir.join(paths::DATABASE);
    if reset {
        // In WAL mode SQLite uses two companion files next to the database:
        // `-wal` (pending writes) and `-shm` (shared index). All three must
        // go, or the new database could pick up stale pages.
        // The body file goes too (`nicemailer_body.db`): it holds the
        // bodies of the mails of the old database.
        for file in [db.clone(), nm_store::body_path(&db)] {
            for suffix in ["", "-wal", "-shm"] {
                let p = PathBuf::from(format!("{}{suffix}", file.display()));
                if p.exists() {
                    fs::remove_file(&p)?;
                }
            }
        }
    }
    let mut store = Store::open(&db)?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs() as i64;
    let started = std::time::Instant::now();
    let report = seed(&mut store, &SeedOptions { threads, seed: s, now })
        .context("use --reset to replace the existing database")?;
    println!(
        "{}: {} threads, {} mails, {} addresses in {:.1} s",
        db.display(),
        report.threads,
        report.messages,
        report.addresses,
        started.elapsed().as_secs_f64()
    );
    // `lock` is dropped here, at the end of the function, which releases it.
    Ok(())
}

/// `nicemailer import-mbox`: asks the core to import the file, then follows
/// the import's events and prints its progress until it ends.
///
/// The import runs in the core: interrupting this command (Ctrl-C) does not
/// stop it. `nicemailer import-status` shows where it is.
fn run_import(data_dir: &Path, file: &Path, account: &str, address: &str, correspondents: bool) -> anyhow::Result<()> {
    // The core has its own working directory, so it needs an absolute path.
    let path = fs::canonicalize(file).with_context(|| format!("{}", file.display()))?;
    let mut client = Client::connect(data_dir)?;
    // Subscribe *before* starting, so no event of this import can be missed.
    client.call(method::SUBSCRIBE, json!({}))?;
    let started = client.call(
        method::IMPORT_MBOX,
        json!({
            "path": path.to_string_lossy(),
            "account": account,
            "address": address,
            "mark_correspondents": correspondents,
        }),
    )?;
    let job_id = started["job_id"].as_u64().unwrap_or_default();
    eprintln!("Importing {} into the archive account \"{account}\" (Ctrl-C stops following, not the import)", path.display());
    let clock = Instant::now();
    loop {
        let line = client.read_line()?;
        let v: Value = serde_json::from_str(&line)?;
        let params = &v["params"];
        match v["method"].as_str() {
            Some("ImportProgress") if params["job_id"].as_u64() == Some(job_id) => {
                let read = params["bytes_read"].as_u64().unwrap_or(0) as f64;
                let total = params["total_bytes"].as_u64().unwrap_or(0).max(1) as f64;
                let secs = clock.elapsed().as_secs_f64().max(0.001);
                // `\r` returns to the start of the line, so the progress line
                // is rewritten in place instead of scrolling.
                eprint!(
                    "\r{:5.1} %  {:.2} / {:.2} GB  {} imported  {} already present  {:.0} MB/s   ",
                    100.0 * read / total,
                    read / 1e9,
                    total / 1e9,
                    params["imported"],
                    params["skipped"],
                    read / 1e6 / secs
                );
            }
            Some("ImportFinished") if params["job_id"].as_u64() == Some(job_id) => {
                eprintln!();
                print_status(params);
                if let Some(e) = params["error"].as_str() {
                    bail!("import failed: {e}");
                }
                return Ok(());
            }
            // Missed events (this client fell behind): ask for the state.
            Some("ResyncRequired") => {
                let status = client.call(method::IMPORT_STATUS, Value::Null)?;
                if status["job_id"].as_u64() == Some(job_id) && status["running"] == false {
                    print_status(&status);
                    return Ok(());
                }
            }
            _ => {}
        }
    }
}

/// Prints an import status (`ImportStatus` in nm-api).
fn print_status(s: &Value) {
    let state = if s["running"] == true {
        "running"
    } else if s["error"].is_string() {
        "failed"
    } else {
        "finished"
    };
    println!("Import {} ({state}): {}", s["job_id"], s["path"].as_str().unwrap_or(""));
    println!(
        "  {} imported ({} to Sent, {} to Archive), {} already present, {} not parsed",
        s["imported"], s["sent"], s["archived"], s["skipped"], s["parse_errors"]
    );
    if s["running"] == false && s["error"].is_null() {
        println!("  {} correspondents now go straight to the Inbox; {:.1} s", s["correspondents"], s["seconds"].as_f64().unwrap_or(0.0));
    }
    if let Some(e) = s["error"].as_str() {
        println!("  error: {e}");
    }
}

/// Minimal synchronous JSON-RPC client.
struct Client {
    /// Writing side of the socket.
    stream: UnixStream,
    /// Reading side, buffered to read line by line. It wraps a clone of the
    /// same socket (`try_clone` duplicates the file descriptor).
    reader: BufReader<UnixStream>,
    /// Id of the next request.
    next_id: u64,
}

impl Client {
    /// Connects to the core and performs the `hello` handshake. A core in
    /// maintenance refuses it ([`InMaintenance`]); with `--wait`, an update
    /// or a migration is waited for, trying again every second
    /// (`mise-a-jour.md`, section 5), and a maintenance that only the user
    /// can end fails at once.
    fn connect(data_dir: &std::path::Path) -> anyhow::Result<Client> {
        let mut told = false;
        loop {
            match Self::connect_once(data_dir) {
                Err(e) if WAIT.load(std::sync::atomic::Ordering::Relaxed) => {
                    let Some(m) = e.downcast_ref::<InMaintenance>().filter(|m| m.0.is_transient()) else { return Err(e) };
                    if !told {
                        told = true;
                        eprintln!("Waiting: {}…", m.to_string().split(';').next().unwrap_or_default());
                    }
                    std::thread::sleep(std::time::Duration::from_secs(1));
                }
                other => return other,
            }
        }
    }

    fn connect_once(data_dir: &std::path::Path) -> anyhow::Result<Client> {
        let path = data_dir.join(paths::SOCKET);
        let stream = UnixStream::connect(&path)
            .with_context(|| format!("cannot connect to {}: is the core running? (make core)", path.display()))?;
        // The program at the other end must be our core, verified by its
        // code signature before anything is sent: a password, a draft
        // (`architecture.md`, section 9; `nm-signing`). A few milliseconds;
        // nothing is checked in a development build.
        {
            use std::os::unix::io::AsRawFd;
            let token = nm_signing::peer_audit_token(stream.as_raw_fd()).with_context(|| format!("{}: no audit token", path.display()))?;
            nm_signing::verify_core(&token)
                .map_err(|why| anyhow::anyhow!("{} is not served by NiceMailer's core ({why}): refused", path.display()))?;
        }
        let reader = BufReader::new(stream.try_clone()?);
        let mut client = Client { stream, reader, next_id: 1 };
        client.call(method::HELLO, json!({"protocol_version": PROTOCOL_VERSION, "client": "cli"}))?;
        Ok(client)
    }

    /// The error of a response, turned into an error of the command: a
    /// maintenance as [`InMaintenance`], anything else with its code.
    fn failure(e: nm_api::RpcError) -> anyhow::Error {
        match maintenance_of(&e) {
            Some(m) => m.into(),
            None => anyhow::anyhow!("error {}: {}", e.code, e.message),
        }
    }

    /// A line without an id that says the core closed the connection for a
    /// maintenance (`update.rs` of the core): that error, else None.
    fn closing(v: &Value) -> Option<anyhow::Error> {
        if !v.get("id").is_some_and(Value::is_null) {
            return None;
        }
        let e: nm_api::RpcError = serde_json::from_value(v.get("error")?.clone()).ok()?;
        maintenance_of(&e).map(Into::into)
    }

    /// Reads one line from the core, without the trailing newline.
    fn read_line(&mut self) -> anyhow::Result<String> {
        let mut line = String::new();
        // `read_line` returns the number of bytes read; 0 means end of stream.
        if self.reader.read_line(&mut line)? == 0 {
            bail!("connection closed by the core");
        }
        Ok(line.trim_end().to_string())
    }

    /// Like [`Client::call`], but keeps the events received while waiting
    /// for the response instead of dropping them: an event caused by the
    /// request (the first fragment of an AI run) may come before it.
    fn call_keeping_events(&mut self, method: &str, params: Value) -> anyhow::Result<(Value, Vec<Value>)> {
        let id = self.next_id;
        self.next_id += 1;
        writeln!(self.stream, "{}", json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))?;
        let mut events = Vec::new();
        loop {
            let v: Value = serde_json::from_str(&self.read_line()?)?;
            if let Some(e) = Self::closing(&v) {
                return Err(e);
            }
            match v.get("id").and_then(Value::as_u64) {
                Some(i) if i == id => {
                    let r: Response = serde_json::from_value(v)?;
                    if let Some(e) = r.error {
                        return Err(Self::failure(e));
                    }
                    return Ok((r.result.unwrap_or(Value::Null), events));
                }
                Some(_) => {}
                None => events.push(v),
            }
        }
    }

    /// Sends a request and waits for its response, returning its `result`
    /// or turning its `error` into an error.
    fn call(&mut self, method: &str, params: Value) -> anyhow::Result<Value> {
        let id = self.next_id;
        self.next_id += 1;
        let req = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        // `writeln!` writes the request followed by a newline: one request
        // per line, as the protocol requires.
        writeln!(self.stream, "{req}")?;
        loop {
            let line = self.read_line()?;
            let v: Value = serde_json::from_str(&line)?;
            if let Some(e) = Self::closing(&v) {
                return Err(e);
            }
            // Skip lines that are not the response to this request: these are
            // event notifications, which can arrive at any time after
            // `subscribe`.
            if v.get("id").and_then(Value::as_u64) != Some(id) {
                continue;
            }
            let r: Response = serde_json::from_value(v)?;
            if let Some(e) = r.error {
                return Err(Self::failure(e));
            }
            return Ok(r.result.unwrap_or(Value::Null));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server(host: &str, port: u16, security: &str) -> nm_api::ImapParams {
        nm_api::ImapParams { host: host.into(), port, security: security.into(), username: None, ca_file: None }
    }

    fn candidate(host: &str, port: u16, security: &str, origin: &str) -> nm_api::ServerCandidate {
        nm_api::ServerCandidate { server: server(host, port, security), origin: origin.into() }
    }

    fn google(mx_host: Option<&str>) -> nm_api::ProviderMatch {
        nm_api::ProviderMatch {
            id: "googlemail.com".into(),
            name: "Google Mail".into(),
            source: "thunderbird".into(),
            matched: if mx_host.is_some() { "google.com".into() } else { "gmail.com".into() },
            mx_host: mx_host.map(Into::into),
            imap_unsupported: false,
        }
    }

    fn report() -> nm_api::DiscoveryReport {
        nm_api::DiscoveryReport {
            key: "my-company".into(),
            key_source: "domain".into(),
            domain_key: "my-company".into(),
            domain_account: None,
            domain: "my-company.fr".into(),
            by_domain: None,
            mx: vec!["aspmx.l.google.com".into()],
            mx_looked_up: true,
            mx_error: None,
            by_mx: Some(google(Some("aspmx.l.google.com"))),
            imap: Some(candidate("imap.gmail.com", 993, "tls", "provider")),
            smtp: vec![candidate("smtp.gmail.com", 465, "tls", "provider")],
            auth: "password".into(),
            oauth_provider: None,
        }
    }

    /// Every step is said: the domain not listed, the MX, the provider
    /// found through it and from which database, the servers and where
    /// they come from.
    #[test]
    fn the_discovery_says_each_step() {
        assert_eq!(
            discovery_lines(&report()),
            [
                "my-company.fr is not in the database of mail providers.",
                "MX of my-company.fr: aspmx.l.google.com.",
                "aspmx.l.google.com is under google.com, listed by Google Mail (Thunderbird's database): the domain is hosted there.",
                "IMAP: imap.gmail.com:993 (tls), from Google Mail.",
                "SMTP servers to try, in order:",
                "  smtp.gmail.com:465 (tls), from Google Mail",
            ]
        );
    }

    #[test]
    fn a_listed_domain_skips_the_mx_and_a_failed_lookup_is_said() {
        let mut d = report();
        d.by_domain = Some(google(None));
        d.by_mx = None;
        d.mx = vec![];
        d.mx_looked_up = false;
        let lines = discovery_lines(&d);
        assert_eq!(lines[0], "my-company.fr is listed by Google Mail (Thunderbird's database).");
        assert!(lines.iter().all(|l| !l.starts_with("MX")), "{lines:?}");

        let mut d = report();
        d.by_mx = None;
        d.mx = vec![];
        d.mx_error = Some("the domain my-company.fr does not exist".into());
        d.imap = Some(candidate("imap.my-company.fr", 993, "tls", "given"));
        d.smtp = vec![candidate("smtp.my-company.fr", 465, "tls", "smtp_name"), candidate("imap.my-company.fr", 587, "starttls", "same_host")];
        let lines = discovery_lines(&d);
        assert!(lines.contains(&"MX of my-company.fr: lookup failed (the domain my-company.fr does not exist).".to_string()));
        assert!(lines.contains(&"IMAP: imap.my-company.fr:993 (tls), given with --host.".to_string()));
        assert!(lines.contains(&"  smtp.my-company.fr:465 (tls), the IMAP host with \"imap\" replaced by \"smtp\"".to_string()));
        assert!(lines.contains(&"  imap.my-company.fr:587 (starttls), the IMAP host itself".to_string()));
    }

    #[test]
    fn the_key_says_its_rule() {
        let mut d = report();
        assert_eq!(
            key_line(&d),
            "Account key: my-company (the name of the domain: no account of my-company.fr yet; give a key after `add` to choose another)"
        );
        d.key = "me_my_company_fr".into();
        d.key_source = "address".into();
        d.domain_account = Some("work".into());
        assert!(key_line(&d).contains("(the whole address: my-company.fr has an account already, work;"));
        d.domain_account = None;
        assert!(key_line(&d).contains("(the whole address: the key my-company is another account's;"));
    }

    #[test]
    fn each_smtp_outcome_is_explained() {
        let a = |outcome: &str, detail: Option<&str>| nm_api::SmtpAttempt {
            candidate: candidate("smtp.x.fr", 465, "tls", "provider"),
            outcome: outcome.into(),
            detail: detail.map(Into::into),
        };
        assert_eq!(smtp_attempt_line(&a("logged_in", None), "k"), "smtp.x.fr:465 (tls): logged in with the IMAP password.");
        assert!(smtp_attempt_line(&a("reachable", None), "k").contains("nicemailer account password k --smtp"));
        assert!(smtp_attempt_line(&a("no_login", None), "k").contains("offers no login"));
        let refused = smtp_attempt_line(&a("auth_refused", Some("the server refused the login: 535 bad")), "k");
        assert!(refused.contains("refused the IMAP password (the server refused the login: 535 bad)"), "{refused}");
        assert!(refused.contains("nicemailer account password k --smtp"), "{refused}");
        assert_eq!(smtp_attempt_line(&a("failed", Some("cannot connect to smtp.x.fr")), "k"), "smtp.x.fr:465 (tls): failed: cannot connect to smtp.x.fr.");
    }

    /// `nicemailer config protected`: each setting of the catalog, the
    /// default for one an older core does not give, and where to change it.
    #[test]
    fn the_protected_settings_are_printed_with_where_to_change_them() {
        assert_eq!(
            protected_lines(&json!({"mcp": {"allow_filing": true}})),
            "mcp.allow_filing = true\nChanged in NiceMailer.app only: Settings > AI.\n"
        );
        assert!(protected_lines(&json!(null)).starts_with("mcp.allow_filing = false\n"));
    }
}
