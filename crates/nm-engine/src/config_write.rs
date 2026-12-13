//! Writing the settings files (`configuration.md`, sections 3 and 5):
//! creating them when they are missing, adding, renaming and removing an
//! account in `accounts.toml` for a command, and setting one key of
//! `config.toml` (`ui.theme`, `compose.format`) or the AI settings
//! (`[ai]`, [`set_ai`]) for a client.
//!
//! The files belong to the user, who may keep them in Git, with comments.
//! So:
//! - it is edited in place by `toml_edit`, which keeps comments, order and
//!   formatting: only the account's tables change;
//! - it is read again right before the change, so that an edit made by
//!   hand meanwhile is kept, and only the account's tables are touched;
//! - the result must be a valid file (`config::parse_accounts`), else
//!   nothing is written;
//! - it is written atomically: a temporary file next to it, then `rename`.
//!   A crash leaves the old file or the new one, never half of one.
//!
//! The core writes a file on its own only at its start: to create it when
//! it is missing ([`create_missing`]), and once, to keep the geek theme of
//! an install from before the themes ([`keep_geek_for_earlier_install`]).
//! Otherwise it changes an existing file only at a client's request.

use std::io::Write;
use std::path::{Path, PathBuf};

use toml_edit::{DocumentMut, Item, Table, value};

use crate::config::{self, Security};

/// The server of a new account, as the file says it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewAccount {
    pub key: String,
    pub email: String,
    pub display_name: Option<String>,
    pub host: String,
    pub port: u16,
    pub security: Security,
    pub username: String,
    pub ca_file: Option<String>,
    /// `read_only = true`: nothing is ever changed on the server.
    pub read_only: bool,
    /// `auth = "oauth2"` (`specifications/oauth2.md`): the account signs in
    /// with OAuth2 instead of a password. None: `password` (not written).
    pub auth: Option<String>,
    /// `[accounts.<key>.smtp]`; none: the account cannot send.
    pub smtp: Option<NewServer>,
    /// `config_sync = true` with this `config_sync_author`: the settings
    /// of the mailbox are shared with the other Macs
    /// (`synchronisation-configuration.md`). None: not written (off).
    pub config_sync_author: Option<String>,
}

/// The SMTP server of a new account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewServer {
    pub host: String,
    pub port: u16,
    pub security: Security,
    pub username: String,
    pub ca_file: Option<String>,
}

/// Process-wide write lock shared by [`update`], [`update_pair`], and
/// [`keep_geek_for_earlier_install`] so concurrent writes (e.g. App + CLI)
/// never clobber each other's edits.
static WRITE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// The name of the file the account commands write, for their messages.
const FILE: &str = config::ACCOUNTS_FILE;

fn doc(text: &str) -> Result<DocumentMut, String> {
    text.parse::<DocumentMut>().map_err(|e| format!("{FILE} cannot be read: {e}"))
}

/// The `[accounts]` table, created (implicit: no `[accounts]` header of its
/// own) if the file has none.
fn accounts(doc: &mut DocumentMut) -> Result<&mut Table, String> {
    if !doc.contains_key("accounts") {
        let mut t = Table::new();
        t.set_implicit(true);
        doc.insert("accounts", Item::Table(t));
    }
    doc["accounts"].as_table_mut().ok_or_else(|| format!("accounts is not a table in {FILE}"))
}

/// An account key: what the file and the Keychain item name can hold
/// without quoting surprises.
pub fn check_key(key: &str) -> Result<(), String> {
    if key.is_empty() || key.len() > 64 || !key.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_')) {
        return Err(format!("invalid account key {key:?}: letters, digits, - and _, 64 characters at most"));
    }
    Ok(())
}

/// The text of `accounts.toml` with a new account added at its end.
pub fn add_account(text: &str, a: &NewAccount) -> Result<String, String> {
    check_key(&a.key)?;
    let mut doc = doc(text)?;
    if accounts(&mut doc)?.contains_key(&a.key) {
        return Err(format!("{FILE} already has an account {}", a.key));
    }
    let mut t = Table::new();
    t["email"] = value(&a.email);
    if let Some(n) = &a.display_name {
        t["display_name"] = value(n);
    }
    if a.read_only {
        t["read_only"] = value(true);
    }
    if let Some(auth) = &a.auth {
        t["auth"] = value(auth.as_str());
    }
    if let Some(author) = &a.config_sync_author {
        t["config_sync"] = value(true);
        t["config_sync_author"] = value(author.as_str());
    }
    let imap = NewServer {
        host: a.host.clone(),
        port: a.port,
        security: a.security,
        username: a.username.clone(),
        ca_file: a.ca_file.clone(),
    };
    t.insert("imap", Item::Table(server_table(&imap, &a.email)));
    if let Some(smtp) = &a.smtp {
        t.insert("smtp", Item::Table(server_table(smtp, &a.email)));
    }
    // What follows the last table of the file (comments, or the whole file
    // when it holds only comments) is the document's "trailing" text in
    // `toml_edit`, written after every table, the new one included: it
    // would move below the new account. It goes before it instead.
    let trailing = doc.trailing().as_str().unwrap_or("").to_string();
    if !trailing.trim().is_empty() {
        let sep = if trailing.ends_with("\n\n") { "" } else { "\n" };
        t.decor_mut().set_prefix(format!("{trailing}{sep}"));
        doc.set_trailing("");
    }
    accounts(&mut doc)?.insert(&a.key, Item::Table(t));
    finish(doc)
}

/// `[accounts.<key>.imap]` or `.smtp`: no default value written.
fn server_table(s: &NewServer, email: &str) -> Table {
    let mut t = Table::new();
    t["host"] = value(&s.host);
    t["port"] = value(s.port as i64);
    t["security"] = value(match s.security {
        Security::Tls => "tls",
        Security::Starttls => "starttls",
        Security::None => "none",
    });
    // The user name only when it is not the address (the default).
    if s.username != email {
        t["username"] = value(&s.username);
    }
    if let Some(ca) = &s.ca_file {
        t["ca_file"] = value(ca);
    }
    t
}

/// The file with the account `from` renamed `to`, its tables where they
/// were. Also renames any commented-out `# [accounts.<from>.imap]` /
/// `# [accounts.<from>.smtp]` headers if the account is currently inactive.
pub fn rename_account(text: &str, from: &str, to: &str) -> Result<String, String> {
    check_key(to)?;
    let mut doc = doc(text)?;
    let accounts = accounts(&mut doc)?;
    if accounts.contains_key(to) {
        return Err(format!("{FILE} already has an account {to}"));
    }
    let item = accounts.remove(from).ok_or_else(|| format!("{FILE} has no account {from}"))?;
    // The tables keep their `position`: they are written back where they
    // were, under the new name.
    accounts.insert(to, item);
    let renamed = rename_commented_servers(&doc.to_string(), from, to);
    config::parse_accounts(&renamed).map_err(|p| format!("the file would be invalid: {p}"))?;
    Ok(renamed)
}

/// Sets or removes `display_name` on `[accounts.<key>]` in `accounts.toml`,
/// preserving comments and order. An empty or whitespace-only string removes
/// the key.
pub fn set_display_name(text: &str, key: &str, display_name: Option<&str>) -> Result<String, String> {
    let mut doc = doc(text)?;
    let accounts = accounts(&mut doc)?;
    let account = accounts
        .get_mut(key)
        .and_then(Item::as_table_like_mut)
        .ok_or_else(|| format!("{FILE} has no account {key}"))?;
    let trimmed = display_name.map(str::trim).filter(|s| !s.is_empty());
    match trimmed {
        Some(name) => {
            let mut new = toml_edit::Value::from(name);
            if let Some(old) = account.get("display_name").and_then(Item::as_value) {
                *new.decor_mut() = old.decor().clone();
            }
            account.insert("display_name", Item::Value(new));
        }
        None => {
            account.remove("display_name");
        }
    }
    finish(doc)
}

/// Sets (`Some("#RRGGBB")` / `Some("#RRGGBBAA")`) or removes (`None`, or
/// blank) `color` on `[accounts.<key>]`. Preserves inline comments when
/// replacing an existing color.
pub fn set_color(text: &str, key: &str, color: Option<&str>) -> Result<String, String> {
    let mut doc = doc(text)?;
    let accounts = accounts(&mut doc)?;
    let account = accounts
        .get_mut(key)
        .and_then(Item::as_table_like_mut)
        .ok_or_else(|| format!("{FILE} has no account {key}"))?;
    let trimmed = color.map(str::trim).filter(|s| !s.is_empty());
    match trimmed {
        Some(raw) => {
            let normalized = crate::theme::hex_color(raw).ok_or_else(|| format!("expected \"#RRGGBB\" or \"#RRGGBBAA\", got {raw:?}"))?;
            let mut new = toml_edit::Value::from(normalized);
            if let Some(old) = account.get("color").and_then(Item::as_value) {
                *new.decor_mut() = old.decor().clone();
            }
            account.insert("color", Item::Value(new));
        }
        None => {
            account.remove("color");
        }
    }
    finish(doc)
}

/// Toggles an account between active and inactive in `accounts.toml` by
/// commenting out (`active == false`) or uncommenting (`active == true`) its
/// `[accounts.<key>.imap]` and `[accounts.<key>.smtp]` sections.
///
/// Commenting prefixes every non-blank line from the section header through
/// the section's last non-comment line with `# `, leaving blank separator
/// lines and comments belonging to the next table untouched. Uncommenting
/// strips one leading `# ` (or `#`) from the commented header and its block,
/// making deactivate -> reactivate a lossless round-trip.
pub fn set_account_active(text: &str, key: &str, active: bool) -> Result<String, String> {
    let parsed = config::parse("", text).map_err(|p| format!("{FILE} cannot be read: {p}"))?;
    if !parsed.config.accounts.contains_key(key) && !parsed.config.inactive_accounts.contains_key(key) {
        return Err(format!("{FILE} has no account {key}"));
    }
    let already_active = parsed.config.accounts.contains_key(key);
    if already_active == active {
        return Ok(text.to_string());
    }
    let out = if active { uncomment_servers(text, key) } else { comment_servers(text, key) };
    let after = config::parse("", &out).map_err(|p| format!("the file would be invalid: {p}"))?;
    if active && !after.config.accounts.contains_key(key) {
        return Err(format!("{FILE} has no commented [accounts.{key}.imap] section to activate"));
    }
    if !active && !after.config.inactive_accounts.contains_key(key) {
        return Err(format!("could not deactivate {key} in {FILE}"));
    }
    Ok(out)
}

/// Shares the settings of the account with the other Macs (`Some(author)`:
/// `config_sync = true` and `config_sync_author`), or stops (`None`:
/// `config_sync = false`, the author kept for a later start). The other
/// keys and the comments stay as they are.
pub fn set_config_sync(text: &str, key: &str, author: Option<&str>) -> Result<String, String> {
    let mut doc = doc(text)?;
    let accounts = accounts(&mut doc)?;
    let account = accounts
        .get_mut(key)
        .and_then(Item::as_table_like_mut)
        .ok_or_else(|| format!("{FILE} has no account {key}"))?;
    let set_preserving_decor = |table: &mut dyn toml_edit::TableLike, field: &str, mut val: toml_edit::Value| {
        if let Some(old) = table.get(field).and_then(Item::as_value) {
            *val.decor_mut() = old.decor().clone();
        }
        table.insert(field, Item::Value(val));
    };
    set_preserving_decor(account, "config_sync", toml_edit::Value::from(author.is_some()));
    if let Some(author) = author {
        set_preserving_decor(account, "config_sync_author", toml_edit::Value::from(author));
    }
    finish(doc)
}

/// An address of an account as Settings edits it (`configuration.md`,
/// section 6, "Identités" and "Signatures").
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdentityEdit {
    pub email: String,
    pub name: Option<String>,
    pub signature: Option<String>,
}

/// A string value for the file: a signature of several lines is written
/// between `"""` on lines of its own, as a person would type it, rather
/// than as one line full of `\n`.
fn text_value(s: &str) -> toml_edit::Value {
    if !s.contains('\n') {
        return toml_edit::Value::from(s);
    }
    // A basic multi-line string: `\` and `"""` must be escaped in it; the
    // first line break after the opening quotes is not part of the value.
    let escaped = s.replace('\\', "\\\\").replace("\"\"\"", "\"\"\\\"");
    let repr = format!("\"\"\"\n{escaped}\"\"\"");
    // Rust note: `parse::<Value>()` reads the text as TOML, so the value
    // keeps this exact form (its "repr") when the document is written.
    repr.parse::<toml_edit::Value>().unwrap_or_else(|_| toml_edit::Value::from(s))
}

/// Sets (`Some`) or removes (`None`, or blank) `signature` on
/// `[accounts.<key>]`: the signature of the main address.
pub fn set_signature(text: &str, key: &str, signature: Option<&str>) -> Result<String, String> {
    let mut doc = doc(text)?;
    let account = accounts(&mut doc)?
        .get_mut(key)
        .and_then(Item::as_table_like_mut)
        .ok_or_else(|| format!("{FILE} has no account {key}"))?;
    match signature.and_then(config::clean_signature) {
        Some(sig) => {
            // The comment written after the old value stays with the new one.
            let mut new = text_value(&sig);
            if let Some(old) = account.get("signature").and_then(Item::as_value) {
                *new.decor_mut() = old.decor().clone();
            }
            account.insert("signature", Item::Value(new));
        }
        None => {
            account.remove("signature");
        }
    }
    finish(doc)
}

/// Replaces the identities of `[accounts.<key>]` with `identities`, in
/// this order, written as `[[accounts.<key>.identities]]` tables right
/// after the account's other tables. An empty list removes them. The rest
/// of the account and of the file is kept as it was.
pub fn set_identities(text: &str, key: &str, identities: &[IdentityEdit]) -> Result<String, String> {
    let mut doc = doc(text)?;
    let account = accounts(&mut doc)?
        .get_mut(key)
        .and_then(Item::as_table_mut)
        .ok_or_else(|| format!("{FILE} has no account {key}"))?;
    // The comments written above the first identity are kept for the new
    // first one: a person may have explained their aliases there.
    let prefix = account
        .get("identities")
        .and_then(Item::as_array_of_tables)
        .and_then(|a| a.get(0))
        .and_then(|t| t.decor().prefix())
        .and_then(|p| p.as_str())
        .map(String::from);
    account.remove("identities");
    if identities.is_empty() {
        return finish(doc);
    }
    // The last place of the account's tables in the file: the identities go
    // there. Tables of equal place are written in the order of the
    // document, and `identities`, inserted last, comes after the others.
    let mut last = account.position();
    for (_, item) in account.iter() {
        if let Some(t) = item.as_table() {
            last = last.max(t.position());
        }
    }
    let mut aot = toml_edit::ArrayOfTables::new();
    for (i, id) in identities.iter().enumerate() {
        let mut t = Table::new();
        t["email"] = value(id.email.trim());
        if let Some(n) = id.name.as_deref().map(str::trim).filter(|n| !n.is_empty()) {
            t["name"] = value(n);
        }
        if let Some(sig) = id.signature.as_deref().and_then(config::clean_signature) {
            t.insert("signature", Item::Value(text_value(&sig)));
        }
        t.set_position(last);
        if i == 0
            && let Some(p) = &prefix
        {
            t.decor_mut().set_prefix(p.as_str());
        }
        aot.push(t);
    }
    account.insert("identities", Item::ArrayOfTables(aot));
    finish(doc)
}

/// Applies any combination of display-name change, key rename and active-state
/// toggle to `accounts.toml` in one atomic transformation.
pub fn update_account(
    text: &str,
    key: &str,
    display_name: Option<&str>,
    new_key: Option<&str>,
    active: Option<bool>,
) -> Result<String, String> {
    update_account_with(text, key, &AccountEdit { display_name, new_key, active, ..AccountEdit::default() })
}

/// What [`update_account_with`] changes: each field `None` leaves its part
/// of the account as it is.
#[derive(Debug, Default, Clone, Copy)]
pub struct AccountEdit<'a> {
    pub display_name: Option<&'a str>,
    pub new_key: Option<&'a str>,
    pub active: Option<bool>,
    /// The signature of the main address; `Some("")` removes it.
    pub signature: Option<&'a str>,
    /// The whole list of identities, in order; `Some(&[])` removes them.
    pub identities: Option<&'a [IdentityEdit]>,
    /// Optional hex color (`#RRGGBB` or `#RRGGBBAA`); `Some("")` removes it.
    pub color: Option<&'a str>,
}

/// [`update_account`] with the addresses too: the signature of the main
/// address and the identities, written before the rename so that each
/// step names the account by the key the file has at that moment.
pub fn update_account_with(text: &str, key: &str, e: &AccountEdit) -> Result<String, String> {
    let mut current = text.to_string();
    let mut cur_key = key.to_string();
    let (display_name, new_key, active) = (e.display_name, e.new_key, e.active);
    if let Some(sig) = e.signature {
        current = set_signature(&current, &cur_key, Some(sig))?;
    }
    if let Some(ids) = e.identities {
        current = set_identities(&current, &cur_key, ids)?;
    }
    if let Some(name) = display_name {
        current = set_display_name(&current, &cur_key, Some(name))?;
    }
    if let Some(color) = e.color {
        current = set_color(&current, &cur_key, Some(color))?;
    }
    if let Some(to) = new_key
        && to != cur_key
    {
        current = rename_account(&current, &cur_key, to)?;
        cur_key = to.to_string();
    }
    if let Some(want_active) = active {
        current = set_account_active(&current, &cur_key, want_active)?;
    }
    Ok(current)
}

/// Matches a TOML section header `[name]` (or `[[name]]`), ignoring leading
/// whitespace and trailing inline `# ...` comments.
fn table_header(line: &str) -> Option<&str> {
    let t = line.trim_start();
    if !t.starts_with('[') {
        return None;
    }
    let body = t.split('#').next().unwrap_or("").trim();
    body.strip_prefix("[[").and_then(|s| s.strip_suffix("]]")).or_else(|| body.strip_prefix('[').and_then(|s| s.strip_suffix(']')))
}

fn is_account_header(header: &str, key: &str) -> bool {
    header == format!("accounts.{key}") || header.starts_with(&format!("accounts.{key}."))
}

fn is_server_header(header: &str, key: &str) -> bool {
    header == format!("accounts.{key}.imap") || header == format!("accounts.{key}.smtp")
}

/// Whether `line` parses as a single TOML `key = value` entry (ignoring any
/// trailing comment). Used by [`uncomment_servers`] so prose comments right
/// after a commented server block are never accidentally uncommented.
fn is_toml_kv(line: &str) -> bool {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with('[') {
        return false;
    }
    let Ok(doc) = trimmed.parse::<DocumentMut>() else {
        return false;
    };
    let mut items = doc.as_table().iter();
    matches!((items.next(), items.next()), (Some((_, item)), None) if item.is_value())
}

/// Splits `text` into lines keeping each line's original line ending (`\n` or `\r\n`).
fn split_lines_keep_ending(text: &str) -> Vec<&str> {
    if text.is_empty() {
        return Vec::new();
    }
    text.split_inclusive('\n').collect()
}

/// Comments out `[accounts.<key>.imap]` and `[accounts.<key>.smtp]` sections.
/// Internal blank lines inside a server section become `#` (preserving the
/// contiguous commented block so keys after a blank line are never dropped
/// when reactivated).
fn comment_servers(text: &str, key: &str) -> String {
    let lines = split_lines_keep_ending(text);
    let mut comment = vec![false; lines.len()];
    let mut i = 0;
    while i < lines.len() {
        if let Some(h) = table_header(lines[i])
            && is_server_header(h, key)
        {
            // Find the end of this TOML table (next `[...]` header or EOF),
            // and stop at its last non-blank, non-comment line so any
            // comment block above the following table stays untouched.
            let mut end = i + 1;
            while end < lines.len() && table_header(lines[end]).is_none() {
                end += 1;
            }
            let mut last = i;
            for (idx, line) in lines.iter().enumerate().take(end).skip(i + 1) {
                let t = line.trim();
                if !t.is_empty() && !t.starts_with('#') {
                    last = idx;
                }
            }
            for flag in comment.iter_mut().take(last + 1).skip(i) {
                *flag = true;
            }
            i = end;
        } else {
            i += 1;
        }
    }
    let mut out = String::with_capacity(text.len() + 64);
    for (idx, line) in lines.iter().enumerate() {
        if comment[idx] {
            if line.trim().is_empty() {
                out.push('#');
            } else {
                out.push_str("# ");
            }
        }
        out.push_str(line);
    }
    out
}

/// Strips one `# ` (or `#`) prefix from a commented line, preserving its line ending.
fn strip_comment_once(line: &str) -> Option<String> {
    let leading_ws = line.len() - line.trim_start_matches([' ', '\t']).len();
    let rest = &line[leading_ws..];
    let after_hash = rest.strip_prefix('#')?;
    let after_space = after_hash.strip_prefix(' ').unwrap_or(after_hash);
    let mut out = String::with_capacity(line.len());
    out.push_str(&line[..leading_ws]);
    out.push_str(after_space);
    Some(out)
}

/// Uncomments `# [accounts.<key>.imap]` and `# [accounts.<key>.smtp]` sections
/// scoped strictly under a live `[accounts.<key>]` table (never touching the
/// commented-out `perso` example in `accounts_template()`), and stops before
/// trailing prose comments.
fn uncomment_servers(text: &str, key: &str) -> String {
    let lines = split_lines_keep_ending(text);
    let mut out = String::with_capacity(text.len());
    let mut in_live_account = false;
    let mut in_block = false;
    for line in lines {
        if let Some(uncommented) = strip_comment_once(line) {
            if !in_live_account {
                out.push_str(line);
                continue;
            }
            if let Some(h) = table_header(&uncommented) {
                if is_server_header(h, key) {
                    in_block = true;
                    out.push_str(&uncommented);
                    continue;
                } else {
                    in_block = false;
                }
            } else if in_block {
                // Uncomment only lines that belong to the commented server
                // table: valid TOML key-value pairs, double-commented lines
                // (`# # ...`, originally `# ...` inside the table), or `#`
                // internal blank lines. Stop before trailing prose comments.
                let trimmed = uncommented.trim();
                if trimmed.is_empty() || trimmed.starts_with('#') || is_toml_kv(&uncommented) {
                    out.push_str(&uncommented);
                    continue;
                }
                in_block = false;
            }
        } else {
            in_block = false;
            if let Some(h) = table_header(line) {
                in_live_account = is_account_header(h, key);
            }
        }
        out.push_str(line);
    }
    out
}

/// Rewrites commented `# [accounts.<from>.imap]` / `# [accounts.<from>.smtp]`
/// headers to `<to>` when renaming an inactive account, scoped strictly under
/// the live `[accounts.<to>]` table (which `rename_account` already renamed
/// in the `toml_edit` document), so the commented `perso` template is never
/// rewritten.
fn rename_commented_servers(text: &str, from: &str, to: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let from_imap = format!("[accounts.{from}.imap]");
    let to_imap = format!("[accounts.{to}.imap]");
    let from_smtp = format!("[accounts.{from}.smtp]");
    let to_smtp = format!("[accounts.{to}.smtp]");
    let mut in_live_account = false;
    for line in split_lines_keep_ending(text) {
        if let Some(uncommented) = strip_comment_once(line) {
            if in_live_account
                && let Some(h) = table_header(&uncommented)
            {
                if h == format!("accounts.{from}.imap") {
                    out.push_str(&line.replacen(&from_imap, &to_imap, 1));
                    continue;
                }
                if h == format!("accounts.{from}.smtp") {
                    out.push_str(&line.replacen(&from_smtp, &to_smtp, 1));
                    continue;
                }
            }
        } else if let Some(h) = table_header(line) {
            in_live_account = is_account_header(h, to);
        }
        out.push_str(line);
    }
    out
}

/// Removes commented `# [accounts.<key>.imap]` / `# [accounts.<key>.smtp]`
/// blocks scoped under a live `[accounts.<key>]` table when removing an
/// inactive account, leaving no orphaned commented server blocks behind.
fn remove_commented_servers(text: &str, key: &str) -> String {
    let lines = split_lines_keep_ending(text);
    let mut out = String::with_capacity(text.len());
    let mut in_live_account = false;
    let mut skipping = false;
    for line in lines {
        if let Some(uncommented) = strip_comment_once(line) {
            if !in_live_account {
                out.push_str(line);
                continue;
            }
            if let Some(h) = table_header(&uncommented) {
                if is_server_header(h, key) {
                    skipping = true;
                    continue;
                } else {
                    skipping = false;
                }
            } else if skipping {
                let trimmed = uncommented.trim();
                if trimmed.is_empty() || trimmed.starts_with('#') || is_toml_kv(&uncommented) {
                    continue;
                }
                skipping = false;
            }
        } else {
            skipping = false;
            if let Some(h) = table_header(line) {
                in_live_account = is_account_header(h, key);
            }
        }
        out.push_str(line);
    }
    out
}

/// The file without the account `key` (and without any commented server
/// sections under `[accounts.<key>]` if it was inactive).
pub fn remove_account(text: &str, key: &str) -> Result<String, String> {
    let cleaned = remove_commented_servers(text, key);
    let mut doc = doc(&cleaned)?;
    let accounts = accounts(&mut doc)?;
    let removed = accounts.remove(key).ok_or_else(|| format!("{FILE} has no account {key}"))?;
    // When removing the sole account in a file, `toml_edit` stores any
    // preceding file-level comments (such as the default template examples
    // moved there by `add_account`) on the table's prefix decor. Restore them
    // to the document trailing text so deleting the last account does not wipe
    // out the template or header comments.
    if accounts.is_empty()
        && let Some(t) = removed.as_table()
        && let Some(prefix) = t.decor().prefix().and_then(|p| p.as_str())
        && !prefix.trim().is_empty()
    {
        let existing = doc.trailing().as_str().unwrap_or("");
        doc.set_trailing(format!("{prefix}{existing}"));
    }
    finish(doc)
}

/// The file with the account `key` writable again: its `read_only` key
/// removed (the default is `false`), the rest of its table as it was. The
/// key is removed rather than set to `false`, so that the file reads as if
/// the account had been created writable; a comment on that line goes with
/// it.
pub fn clear_read_only(text: &str, key: &str) -> Result<String, String> {
    let mut doc = doc(text)?;
    let accounts = accounts(&mut doc)?;
    let account = accounts
        .get_mut(key)
        .and_then(Item::as_table_like_mut)
        .ok_or_else(|| format!("{FILE} has no account {key}"))?;
    account.remove("read_only");
    finish(doc)
}

/// `config.toml` with `ui.theme` set to `name`, the rest of the file kept
/// as it is, comments and order included (`themes.md`, section 8): the
/// Preferences and `v` `t` choose a theme with it. Switching themes also
/// clears any `[ui] palette` override so the newly selected theme opens with
/// its own colors. That the theme exists is the caller's to check.
pub fn set_theme(text: &str, name: &str) -> Result<String, String> {
    if !crate::theme::catalog::valid_name(name) {
        return Err(format!("{name:?} cannot name a theme"));
    }
    let with_theme = set_config_value(text, "ui", "theme", name)?;
    set_palette(&with_theme, None)
}

/// `config.toml` with `ui.palette` set to `palette` (a string when light and
/// dark match, or `{ light = "…", dark = "…" }` when they differ), or removed
/// when `None`. Preserves comments and formatting.
pub fn set_palette(text: &str, palette: Option<&crate::theme::palette::PaletteRef>) -> Result<String, String> {
    const FILE: &str = config::CONFIG_FILE;
    if let Err(p) = config::parse(text, "") {
        return Err(format!("{FILE} is refused, fix it first: {p}"));
    }
    let mut doc = text.parse::<DocumentMut>().map_err(|e| format!("{FILE} cannot be read: {e}"))?;
    match palette {
        None => {
            if let Some(ui) = doc.get_mut("ui").and_then(Item::as_table_like_mut) {
                ui.remove("palette");
            }
        }
        Some(pref) => {
            if !doc.contains_key("ui") {
                doc.insert("ui", Item::Table(Table::new()));
            }
            let t = doc["ui"].as_table_like_mut().ok_or_else(|| format!("{FILE}: ui is not a table"))?;
            let mut new = pref.to_toml_value();
            if let Some(old) = t.get("palette").and_then(Item::as_value) {
                *new.decor_mut() = old.decor().clone();
            }
            t.insert("palette", Item::Value(new));
        }
    }
    let out = doc.to_string();
    config::parse(&out, "").map_err(|p| format!("the change would make {FILE} invalid: {p}"))?;
    Ok(out)
}

/// Writes `ui.theme = to` in the `config.toml` at `path` when it names
/// `from`; returns whether it did. The rest of the file is kept. A theme
/// renamed, deleted or migrated (`themes.md`, sections 12.3, 12.4, 12.11)
/// stays the one in effect this way. A file the core refuses is left as
/// it is.
pub fn replace_theme(path: &Path, from: &str, to: &str) -> Result<bool, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    let Ok(doc) = text.parse::<DocumentMut>() else {
        return Ok(false);
    };
    let current = doc.get("ui").and_then(|ui| ui.get("theme")).and_then(Item::as_str);
    if current != Some(from) {
        return Ok(false);
    }
    update(path, |t| set_theme(t, to))?;
    Ok(true)
}

/// `config.toml` with `compose.format` set to `format` (`text` or `html`),
/// the rest of the file kept as it is: ⇧⌘T makes the mode it converts a
/// draft to the mode of the next mails (`edition.md`, section 3).
pub fn set_compose_format(text: &str, format: &str) -> Result<String, String> {
    if !matches!(format, "text" | "html") {
        return Err(format!("{format:?} is not a mode of the editor: text or html"));
    }
    set_config_value(text, "compose", "format", format)
}

/// One AI setting to write: its key under `[ai]` (`enabled`, `provider`,
/// `claude.access`, `ollama.models.fast`…) and its value; `None` goes back
/// to the default, which removes the key.
#[derive(Debug, Clone, PartialEq)]
pub struct AiChange {
    pub key: String,
    pub value: Option<AiValue>,
}

/// The value of an [`AiChange`].
#[derive(Debug, Clone, PartialEq)]
pub enum AiValue {
    Bool(bool),
    Int(i64),
    Str(String),
}

impl AiValue {
    fn toml(&self) -> toml_edit::Value {
        match self {
            AiValue::Bool(b) => toml_edit::Value::from(*b),
            AiValue::Int(i) => toml_edit::Value::from(*i),
            AiValue::Str(s) => toml_edit::Value::from(s.trim()),
        }
    }
}

/// The keys under `[ai]` that [`set_ai`] writes, and only them: a client
/// cannot write any other key of the file through it. Each: the dotted
/// path under `[ai]`, and its default as TOML text, `None` when the key
/// has none (it is then written or removed, never compared).
pub fn ai_keys() -> Vec<(String, Option<String>)> {
    use config::{AiAccess, AiProvider};
    let d = config::AiSettings::default();
    let mut keys = vec![
        ("enabled".to_string(), Some(d.enabled.to_string())),
        ("provider".to_string(), Some(format!("\"{}\"", d.provider.as_str()))),
    ];
    let quoted = |s: &str| toml_edit::Value::from(s).to_string();
    for p in AiProvider::ALL {
        let s = d.of(p);
        let name = p.as_str();
        if !p.accesses().is_empty() {
            keys.push((format!("{name}.access"), s.access.map(|a| quoted(a.as_str()))));
        }
        if p.accesses().contains(&AiAccess::Cli) {
            keys.push((format!("{name}.path"), None));
        }
        if p.has_url() {
            keys.push((format!("{name}.url"), s.url.as_deref().map(quoted)));
        }
        if p == AiProvider::OpenaiCompatible {
            keys.push((format!("{name}.name"), None));
        }
        if p == AiProvider::Ollama {
            keys.push((format!("{name}.context"), s.context.map(|c| c.to_string())));
        }
        keys.push((format!("{name}.models.fast"), s.models.fast.as_deref().map(quoted)));
        keys.push((format!("{name}.models.default"), s.models.default.as_deref().map(quoted)));
        keys.push((format!("{name}.models.high"), s.models.high.as_deref().map(quoted)));
    }
    keys
}

/// `config.toml` with the AI settings `changes` written (`ia.md`,
/// section 10, `config_set_ai`), the rest of the file kept as it is,
/// comments and order included.
///
/// - A value equal to its default removes the key, as `None` does
///   (`configuration.md`, section 5): the file then follows a later
///   default.
/// - The keys of before December 2026 (`ai.model`, `ai.claude_path`,
///   `ai.provider = "claude-code"`) are replaced by their new form at the
///   same time, so that the warnings about them go away with the first
///   change made in the Preferences (`ia.md`, section 13).
/// - The file must be valid before and after, as for [`set_theme`].
pub fn set_ai(text: &str, changes: &[AiChange]) -> Result<String, String> {
    const FILE: &str = config::CONFIG_FILE;
    let before = config::parse(text, "").map_err(|p| format!("{FILE} is refused, fix it first: {p}"))?;
    let keys = ai_keys();
    for c in changes {
        if !keys.iter().any(|(k, _)| *k == c.key) {
            return Err(format!("ai.{} is not an AI setting that can be written", c.key));
        }
    }
    let mut doc = text.parse::<DocumentMut>().map_err(|e| format!("{FILE} cannot be read: {e}"))?;
    let had_ai = doc.contains_key("ai");
    if !had_ai {
        doc.insert("ai", Item::Table(Table::new()));
    }
    let ai_is_inline = doc["ai"].is_inline_table();
    let ai = doc["ai"].as_table_like_mut().ok_or_else(|| format!("{FILE}: ai is not a table"))?;

    // The old keys, read by the parser as their new form: written in that
    // form, then removed.
    let resolved = &before.config.ai;
    let mut migrated: Vec<AiChange> = Vec::new();
    let old_provider = ai
        .get("provider")
        .and_then(Item::as_str)
        .map(str::trim)
        .is_some_and(|v| matches!(v, "claude-code" | "anthropic-api"));
    if old_provider {
        // Go through the normal change pipeline so the default provider
        // (`claude`) is removed rather than written redundantly.
        migrated.push(AiChange { key: "provider".into(), value: Some(AiValue::Str("claude".into())) });
        let access = resolved.providers.claude.access.unwrap_or(config::AiAccess::Cli);
        migrated.push(AiChange { key: "claude.access".into(), value: Some(AiValue::Str(access.as_str().into())) });
    }
    if ai.contains_key("model") {
        ai.remove("model");
        if let Some(m) = &resolved.providers.claude.models.default {
            migrated.push(AiChange { key: "claude.models.default".into(), value: Some(AiValue::Str(m.clone())) });
        }
    }
    if let Some(raw_path) = ai.remove("claude_path") {
        // Keep the raw string (e.g. `~/bin/claude`) rather than the parser's
        // expanded absolute path, unless `[ai.claude].path` is already set.
        let has_new_path = ai
            .get("claude")
            .and_then(Item::as_table_like)
            .is_some_and(|t| t.contains_key("path"));
        if !has_new_path {
            if let Some(raw) = raw_path.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                migrated.push(AiChange { key: "claude.path".into(), value: Some(AiValue::Str(raw.to_string())) });
            } else if let Some(path) = &resolved.providers.claude.path {
                migrated.push(AiChange {
                    key: "claude.path".into(),
                    value: Some(AiValue::Str(path.to_string_lossy().into_owned())),
                });
            }
        }
    }

    // The client's changes come last: they win over a migrated value.
    for c in migrated.iter().chain(changes) {
        let default = keys.iter().find(|(k, _)| *k == c.key).and_then(|(_, d)| d.clone());
        let new = c.value.as_ref().map(AiValue::toml).filter(|v| Some(v.to_string().trim().to_string()) != default);
        let mut parts: Vec<&str> = c.key.split('.').collect();
        let leaf = parts.pop().unwrap_or_default();
        let table = table_at(ai, &parts, new.is_some(), ai_is_inline)?;
        if let Some(table) = table {
            set_in(table, leaf, new);
        }
        // A `models` table left empty goes with its last model.
        if parts.len() == 2
            && let Some(provider) = ai.get_mut(parts[0]).and_then(Item::as_table_like_mut)
            && provider.get("models").and_then(Item::as_table_like).is_some_and(|m| m.is_empty())
        {
            provider.remove("models");
        }
    }
    if !had_ai && ai.is_empty() {
        doc.remove("ai");
    }

    let out = doc.to_string();
    config::parse(&out, "").map_err(|p| format!("the change would make {FILE} invalid: {p}"))?;
    Ok(out)
}

/// The table at `path` under `root`, created when `create` and missing: a
/// provider's table as `[ai.<provider>]`, its models inline
/// (`models = { fast = "…" }`), as the created file writes them. When the
/// parent is already an inline table (`ai = { ... }`), every created child
/// must also be an `InlineTable` (inserting a `Table` into an `InlineTable`
/// panics in `toml_edit`). `None` when missing and not created.
fn table_at<'a>(
    root: &'a mut dyn toml_edit::TableLike,
    path: &[&str],
    create: bool,
    parent_is_inline: bool,
) -> Result<Option<&'a mut dyn toml_edit::TableLike>, String> {
    let Some((first, rest)) = path.split_first() else { return Ok(Some(root)) };
    if !root.contains_key(first) {
        if !create {
            return Ok(None);
        }
        let item = if parent_is_inline || (rest.is_empty() && *first == "models") {
            Item::Value(toml_edit::Value::InlineTable(toml_edit::InlineTable::new()))
        } else {
            Item::Table(Table::new())
        };
        root.insert(first, item);
    }
    let child_is_inline = parent_is_inline || root.get(first).is_some_and(Item::is_inline_table);
    let next = root
        .get_mut(first)
        .and_then(Item::as_table_like_mut)
        .ok_or_else(|| format!("ai.{first} is not a table"))?;
    table_at(next, rest, create, child_is_inline)
}

/// `key = value` in `table`, or the key removed for `None`. The comment
/// after the old value (`access = "cli"   # for now`) is the user's: the
/// new value takes its decoration.
fn set_in(table: &mut dyn toml_edit::TableLike, key: &str, new: Option<toml_edit::Value>) {
    match new {
        None => {
            table.remove(key);
        }
        Some(mut new) => {
            if let Some(old) = table.get(key).and_then(Item::as_value) {
                *new.decor_mut() = old.decor().clone();
            }
            table.insert(key, Item::Value(new));
        }
    }
}

/// `config.toml` with `[table] key = value`. These are the only changes
/// the core makes to that file, each at a client's request and limited to
/// its key. A table is added when the file has none.
///
/// The file must be valid before and after: a file the core refuses is not
/// touched, so that the user's own edit in progress is not mixed with this
/// one.
fn set_config_value(text: &str, table: &str, key: &str, new_value: &str) -> Result<String, String> {
    const FILE: &str = config::CONFIG_FILE;
    if let Err(p) = config::parse(text, "") {
        return Err(format!("{FILE} is refused, fix it first: {p}"));
    }
    let mut doc = text.parse::<DocumentMut>().map_err(|e| format!("{FILE} cannot be read: {e}"))?;
    if !doc.contains_key(table) {
        doc.insert(table, Item::Table(Table::new()));
    }
    let t = doc[table].as_table_like_mut().ok_or_else(|| format!("{FILE}: {table} is not a table"))?;
    // The comment after the old value (`theme = "geek"   # for now`) is
    // the user's: the new value takes its decoration.
    let mut new = toml_edit::Value::from(new_value);
    if let Some(old) = t.get(key).and_then(Item::as_value) {
        *new.decor_mut() = old.decor().clone();
    }
    t.insert(key, Item::Value(new));
    let out = doc.to_string();
    config::parse(&out, "").map_err(|p| format!("the change would make {FILE} invalid: {p}"))?;
    Ok(out)
}

/// The new text, refused if the core would refuse it.
fn finish(doc: DocumentMut) -> Result<String, String> {
    let text = doc.to_string();
    config::parse_accounts(&text).map_err(|p| format!("the file would be invalid: {p}"))?;
    Ok(text)
}

/// Resolves a symlink chain (including a dangling symlink whose target does
/// not exist yet) so atomic writes create or update the symlink's target
/// instead of replacing and destroying a dotfiles symlink.
fn resolve_symlink_target(path: &Path) -> Result<PathBuf, String> {
    let mut cur = path.to_path_buf();
    for _ in 0..40 {
        match std::fs::symlink_metadata(&cur) {
            Ok(m) if m.file_type().is_symlink() => {
                let link = std::fs::read_link(&cur).map_err(|e| format!("{}: {e}", cur.display()))?;
                cur = if link.is_absolute() {
                    link
                } else {
                    cur.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new(".")).join(link)
                };
            }
            Ok(_) => return Ok(cur),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(cur),
            Err(e) => return Err(format!("{}: {e}", cur.display())),
        }
    }
    Err(format!("{}: too many levels of symbolic links", path.display()))
}

fn read_or_empty(target: &Path) -> Result<String, String> {
    match std::fs::read_to_string(target) {
        Ok(t) => Ok(t),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(format!("{}: {e}", target.display())),
    }
}

/// Applies `change` to the file at `path` as it is now (missing: empty),
/// and writes the result atomically. Returns the new text.
///
/// Serialized process-wide so concurrent writes (e.g. App + CLI hitting the
/// core at once) never lose each other's edits.
pub fn update(path: &Path, change: impl FnOnce(&str) -> Result<String, String>) -> Result<String, String> {
    let _guard = WRITE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let target = resolve_symlink_target(path)?;
    let current = read_or_empty(&target)?;
    let text = change(&current)?;
    write_atomic(&target, &text)?;
    Ok(text)
}

/// Validates and applies changes to two files (`path_a` and `path_b`) under
/// a single [`WRITE_LOCK`] acquisition so neither file is written if either
/// validation fails and no TOCTOU window exists between dry-run and write.
/// Returns `(wrote_a, wrote_b)`.
pub fn update_pair(
    path_a: &Path,
    change_a: impl FnOnce(&str) -> Result<String, String>,
    path_b: &Path,
    change_b: impl FnOnce(&str) -> Result<String, String>,
) -> Result<(bool, bool), String> {
    let _guard = WRITE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let target_a = resolve_symlink_target(path_a)?;
    let target_b = resolve_symlink_target(path_b)?;
    let cur_a = read_or_empty(&target_a)?;
    let cur_b = read_or_empty(&target_b)?;
    let next_a = change_a(&cur_a)?;
    let next_b = change_b(&cur_b)?;
    let wrote_a = next_a != cur_a;
    let wrote_b = next_b != cur_b;
    if wrote_a {
        write_atomic(&target_a, &next_a)?;
    }
    if wrote_b {
        write_atomic(&target_b, &next_b)?;
    }
    Ok((wrote_a, wrote_b))
}

/// Writes `text` to `path` through a temporary file in the same directory
/// and a `rename`, keeping the file's permissions.
pub(crate) fn write_atomic(path: &Path, text: &str) -> Result<(), String> {
    let dir = path.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let tmp = temp_path(dir, path);
    let result = (|| -> std::io::Result<()> {
        let mut f = std::fs::File::create(&tmp)?;
        if let Ok(meta) = std::fs::metadata(path) {
            f.set_permissions(meta.permissions())?;
        }
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
        std::fs::rename(&tmp, path)
    })();
    if let Err(e) = result {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("{}: {e}", path.display()));
    }
    Ok(())
}

/// A temporary file next to `path`, hidden, with a random suffix: two
/// writers never share one.
fn temp_path(dir: &Path, path: &Path) -> PathBuf {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    dir.join(format!(".{name}.{:016x}", rand::random::<u64>()))
}

/// Creates `config.toml` at `config_path`, and `accounts.toml` and
/// `keymap.toml` next to it, from their templates (`config::config_template`,
/// `config::accounts_template`, `keymap::template`), when they are missing. Returns the files
/// created. Called once, at the start of the core
/// (`configuration.md`, section 3): even a user who changes nothing finds
/// every setting listed, with its default and its role.
///
/// - **An existing file is never touched**, even empty or invalid: it is
///   the user's. A symbolic link counts as existing even if its target is
///   missing (a dotfiles repository not cloned yet): creating a file in
///   its place would hide the link's intent.
/// - **The file appears complete or not at all.** It is written to a
///   temporary file, then given its name by `hard_link`, which, unlike
///   `rename`, fails if the name is taken: a file created meanwhile by the
///   user (or another core) is kept, and a reader never sees half a file.
/// - Only at the start: a file the user deletes while the core runs stays
///   deleted (meaning "the defaults", or "no account") until the next one.
pub fn create_missing(config_path: &Path) -> Result<Vec<PathBuf>, String> {
    let accounts_path = config::accounts_path(config_path);
    let mut created = Vec::new();
    let keymap_path = crate::keymap::path(config_path);
    for (path, template) in [
        (config_path.to_path_buf(), config::config_template()),
        (accounts_path, config::accounts_template()),
        (keymap_path, crate::keymap::template()),
    ] {
        if create_if_missing(&path, &template)? {
            created.push(path);
        }
    }
    // The directory of the themes, empty (`themes.md`, section 3): the
    // built-in themes are models, no file modifies them any more, and
    // `nicemailer theme defaults` prints what each one sets. The
    // directory is still created at every start: it is how
    // [`keep_geek_for_earlier_install`] tells an install from before the
    // themes.
    let themes = crate::theme::dir(config_path);
    if std::fs::symlink_metadata(&themes).is_err() {
        std::fs::create_dir_all(&themes).map_err(|e| format!("{}: {e}", themes.display()))?;
        created.push(themes);
    }
    let palettes = crate::theme::palette::dir(config_path);
    if std::fs::symlink_metadata(&palettes).is_err() {
        std::fs::create_dir_all(&palettes).map_err(|e| format!("{}: {e}", palettes.display()))?;
        created.push(palettes);
    }
    Ok(created)
}

/// The theme that users of an install from before the themes keep:
/// the look the app had then.
pub const EARLIER_INSTALL_THEME: &str = "geek";

/// Writes `ui.theme = "geek"` into the `config.toml` of an install made
/// before the themes existed, so that the update does not change its look;
/// returns whether it did (`themes.md`, "The default theme").
///
/// The default theme is clean, for new installs. A user of NiceMailer 0.2
/// or earlier has always seen the geek look, never chose it (there was
/// nothing to choose), and their `config.toml` has no `ui.theme`: without
/// this, the update would switch them to clean.
///
/// How such an install is recognized: `config.toml` exists but the folder
/// `themes/` does not. The core creates that folder at every start
/// ([`create_missing`]) since the version that brought the themes, so the
/// pair means "written by an earlier version", and is true at one start
/// only. Hence the order: **call it before `create_missing`**, which
/// creates the folder. A new install has neither, and gets the default.
///
/// The file stays the user's ([`set_config_value`] keeps its comments):
/// - a `ui.theme` already written, even to geek, is a choice: left alone;
/// - a file the core refuses is not touched: the user fixes it first,
///   and meanwhile the defaults apply, as for any refused file;
/// - a symbolic link (a dotfiles repository) is followed, and the file it
///   points to is written, so the link stays a link; a link that points
///   nowhere is left alone, as `create_missing` does.
pub fn keep_geek_for_earlier_install(config_path: &Path) -> Result<bool, String> {
    let _guard = WRITE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let themes = crate::theme::dir(config_path);
    // `symlink_metadata` describes a link itself, so a dangling link
    // still counts as there.
    if std::fs::symlink_metadata(config_path).is_err() || std::fs::symlink_metadata(&themes).is_ok() {
        return Ok(false);
    }
    // The file to write: the target of a link. `canonicalize` fails for a
    // dangling link, which is left alone.
    let Ok(target) = std::fs::canonicalize(config_path) else { return Ok(false) };
    let text = std::fs::read_to_string(&target).map_err(|e| format!("{}: {e}", target.display()))?;
    let Ok(doc) = text.parse::<DocumentMut>() else { return Ok(false) };
    let chosen = doc.get("ui").and_then(Item::as_table_like).is_some_and(|ui| ui.contains_key("theme"));
    if chosen || config::parse(&text, "").is_err() {
        return Ok(false);
    }
    let out = set_config_value(&text, "ui", "theme", EARLIER_INSTALL_THEME)?;
    write_atomic(&target, &out)?;
    Ok(true)
}

/// Creates `path` with `text` unless something is already there; returns
/// whether it did.
pub(crate) fn create_if_missing(path: &Path, text: &str) -> Result<bool, String> {
    // `symlink_metadata` looks at the link itself, not at its target.
    match std::fs::symlink_metadata(path) {
        Ok(_) => return Ok(false),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("{}: {e}", path.display())),
    }
    let dir = path.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let tmp = temp_path(dir, path);
    let result = (|| -> std::io::Result<bool> {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
        match std::fs::hard_link(&tmp, path) {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
            Err(e) => Err(e),
        }
    })();
    // The temporary name goes in every case; on success the file stays
    // under its real name.
    let _ = std::fs::remove_file(&tmp);
    result.map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = "# My accounts, in Git.\nversion = 1\n\n\
# The personal account.\n[accounts.perso]\nemail = \"me@example.org\"\n[accounts.perso.imap]\nhost = \"imap.example.org\"\n\
port = 993\nsecurity = \"tls\"\n\n# Work.\n[accounts.pro]\nemail = \"me@work.example\"\n[accounts.pro.imap]\nhost = \"imap.work.example\"\n\
port = 993\nsecurity = \"tls\"\n";

    fn new(key: &str) -> NewAccount {
        NewAccount {
            key: key.into(),
            email: "bob@example.org".into(),
            display_name: Some("Bob".into()),
            host: "imap.example.org".into(),
            port: 993,
            security: Security::Tls,
            username: "bob".into(),
            ca_file: None,
            read_only: false,
            auth: None,
            smtp: None,
            config_sync_author: None,
        }
    }

    #[test]
    fn sharing_the_settings_writes_both_keys_and_stopping_keeps_the_author() {
        let mut a = new("bob");
        a.config_sync_author = Some("Bob Martin".into());
        let out = add_account(TEXT, &a).unwrap();
        let parsed = config::parse("", &out).unwrap().config;
        assert!(parsed.accounts["bob"].config_sync);
        assert_eq!(parsed.accounts["bob"].config_sync_author.as_deref(), Some("Bob Martin"));

        let off = set_config_sync(&out, "bob", None).unwrap();
        let parsed = config::parse("", &off).unwrap().config;
        assert!(!parsed.accounts["bob"].config_sync);
        assert!(off.contains("config_sync_author = \"Bob Martin\""), "kept for a later start: {off}");
        assert!(off.contains("# My accounts, in Git."), "comments kept");

        let on = set_config_sync(TEXT, "perso", Some("alice")).unwrap();
        let parsed = config::parse("", &on).unwrap().config;
        assert!(parsed.accounts["perso"].config_sync);
        assert!(set_config_sync(TEXT, "nobody", Some("alice")).is_err());
        assert!(set_config_sync(TEXT, "perso", Some("two\nlines")).is_err(), "the author is checked as the file is read");
    }

    #[test]
    fn the_smtp_server_gets_its_table() {
        let mut a = new("bob");
        a.smtp = Some(NewServer {
            host: "smtp.example.org".into(),
            port: 587,
            security: Security::Starttls,
            username: "bob@example.org".into(),
            ca_file: None,
        });
        let out = add_account("", &a).unwrap();
        assert!(
            out.contains("[accounts.bob.smtp]\nhost = \"smtp.example.org\"\nport = 587\nsecurity = \"starttls\"\n"),
            "the address as user name is the default, not written: {out}"
        );
        let parsed = config::parse_accounts(&out).unwrap();
        let smtp = parsed["bob"].smtp.as_ref().unwrap();
        assert_eq!((smtp.host.as_str(), smtp.port, smtp.username.as_str()), ("smtp.example.org", 587, "bob@example.org"));
    }

    #[test]
    fn adding_keeps_comments_and_order_and_writes_no_default() {
        let out = add_account(TEXT, &new("bob")).unwrap();
        assert!(out.starts_with(TEXT.trim_end()), "the existing text is untouched:\n{out}");
        assert!(out.contains("[accounts.bob]\nemail = \"bob@example.org\"\ndisplay_name = \"Bob\""), "{out}");
        assert!(out.contains("[accounts.bob.imap]\nhost = \"imap.example.org\"\nport = 993\nsecurity = \"tls\"\nusername = \"bob\""), "{out}");
        assert_eq!(config::parse_accounts(&out).unwrap().len(), 3);
        // A file of comments only keeps them on top.
        let out = add_account("# My settings.\n", &new("bob")).unwrap();
        assert!(out.starts_with("# My settings.\n\n[accounts.bob]"), "{out}");
        let out = add_account(&format!("{TEXT}\n# The end.\n"), &new("bob")).unwrap();
        assert!(out.find("# The end.").unwrap() < out.find("[accounts.bob]").unwrap(), "{out}");
        // Into an empty file, too.
        let out = add_account("", &new("bob")).unwrap();
        assert!(!out.contains("[accounts]\n"), "no empty [accounts] header: {out}");
        assert!(add_account(&out, &new("bob")).is_err(), "a key used already");
        assert!(add_account("", &new("a b")).is_err(), "a key with a space");
    }

    #[test]
    fn renaming_keeps_the_tables_where_they_were() {
        let out = rename_account(TEXT, "perso", "home").unwrap();
        assert!(out.contains("# The personal account.\n[accounts.home]\nemail = \"me@example.org\"\n[accounts.home.imap]"), "{out}");
        assert!(out.find("[accounts.home]").unwrap() < out.find("[accounts.pro]").unwrap());
        assert!(out.contains("# My accounts, in Git.\nversion = 1\n"));
        assert!(rename_account(TEXT, "perso", "pro").is_err());
        assert!(rename_account(TEXT, "nobody", "x").is_err());
    }

    #[test]
    fn removing_takes_only_the_account() {
        let out = remove_account(TEXT, "pro").unwrap();
        assert!(!out.contains("accounts.pro"));
        assert!(out.contains("[accounts.perso.imap]") && out.contains("# My accounts, in Git."));
        assert_eq!(config::parse_accounts(&out).unwrap().len(), 1);
    }

    #[test]
    fn clearing_read_only_takes_only_that_key() {
        let mut a = new("bob");
        a.read_only = true;
        let text = add_account(TEXT, &a).unwrap();
        assert!(config::parse_accounts(&text).unwrap()["bob"].read_only);
        let out = clear_read_only(&text, "bob").unwrap();
        assert!(!out.contains("read_only"), "{out}");
        assert!(!config::parse_accounts(&out).unwrap()["bob"].read_only);
        // Exactly the file of an account created writable.
        assert_eq!(out, add_account(TEXT, &new("bob")).unwrap());
        // Already writable: the file unchanged.
        assert_eq!(clear_read_only(TEXT, "perso").unwrap(), TEXT);
        assert!(clear_read_only(TEXT, "nobody").is_err());
    }

    #[test]
    fn the_file_is_written_atomically_and_read_again_first() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("accounts.toml");
        std::fs::write(&path, TEXT).unwrap();
        // An edit by hand after the core last read the file is kept.
        std::fs::write(&path, format!("{TEXT}\n# added by hand\n")).unwrap();
        update(&path, |t| add_account(t, &new("bob"))).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("# added by hand") && text.contains("[accounts.bob]"));
        // A change that would make the file invalid writes nothing.
        let before = std::fs::read_to_string(&path).unwrap();
        assert!(update(&path, |_| Err("refused".into())).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), before);
        // No temporary file is left.
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn setting_the_theme_keeps_the_rest_of_the_file() {
        // The file the core creates: every key commented out.
        let template = config::config_template();
        let out = set_theme(&template, "clean").unwrap();
        assert_eq!(config::parse(&out, "").unwrap().config.ui.theme, "clean");
        // Only one line more: the comments are all kept.
        assert_eq!(out.lines().count(), template.lines().count() + 1, "{out}");
        assert!(out.contains("[ui]\ntheme = \"clean\"\n"), "{out}");
        // Again: the value is replaced, not written twice.
        let again = set_theme(&out, "regular").unwrap();
        assert_eq!(again.lines().count(), out.lines().count());
        assert_eq!(config::parse(&again, "").unwrap().config.ui.theme, "regular");

        // A hand-written file: its comments, order and other keys stay.
        let mine = "# mine\n[ui]\ntext_size = 14 # my eyes\ntheme = \"geek\"   # for now\n\n[sync]\npoll_interval_secs = 120\n";
        let out = set_theme(mine, "clean").unwrap();
        assert_eq!(out, mine.replace("theme = \"geek\"", "theme = \"clean\""));

        // No [ui] table: one is added.
        let out = set_theme("[sync]\npoll_interval_secs = 120\n", "clean").unwrap();
        assert_eq!(config::parse(&out, "").unwrap().config.ui.theme, "clean");
        assert_eq!(config::parse(&out, "").unwrap().config.sync.poll_interval_secs, 120);
        assert_eq!(set_theme("", "clean").unwrap(), "[ui]\ntheme = \"clean\"\n");
    }

    #[test]
    fn setting_the_compose_format_keeps_the_rest_of_the_file() {
        // The file the core creates: every key commented out. The value
        // goes under `[compose]`, the comments are all kept.
        let template = config::config_template();
        let out = set_compose_format(&template, "html").unwrap();
        assert_eq!(config::parse(&out, "").unwrap().config.compose.format, "html");
        assert_eq!(out.lines().count(), template.lines().count() + 1, "{out}");
        assert!(out.contains("[compose]\nformat = \"html\"\n"), "{out}");
        // Again: the value is replaced, not written twice.
        let back = set_compose_format(&out, "text").unwrap();
        assert_eq!(back.lines().count(), out.lines().count());
        assert_eq!(config::parse(&back, "").unwrap().config.compose.format, "text");

        // A hand-written file: its comments and other keys stay.
        let mine = "[compose]\nundo_send_seconds = 5\nformat = \"text\" # mine\n\n[ui]\ntheme = \"clean\"\n";
        let out = set_compose_format(mine, "html").unwrap();
        assert_eq!(out, mine.replace("format = \"text\"", "format = \"html\""));

        // No [compose] table: one is added, the rest kept.
        let out = set_compose_format("[ui]\ntheme = \"clean\"\n", "html").unwrap();
        let c = config::parse(&out, "").unwrap().config;
        assert_eq!((c.compose.format, c.ui.theme.as_str()), ("html", "clean"));
    }

    #[test]
    fn a_refused_compose_format_is_not_written() {
        assert!(set_compose_format("", "rtf").unwrap_err().contains("text or html"));
        assert!(set_compose_format("[sync]\npoll_interval_secs = 1\n", "html").unwrap_err().contains("fix it first"));
        assert!(set_compose_format("compose = 3\n", "html").is_err());
    }

    #[test]
    fn a_refused_file_or_name_is_not_written() {
        assert!(set_theme("[sync]\npoll_interval_secs = 1\n", "clean").unwrap_err().contains("fix it first"));
        assert!(set_theme("", "../evil").unwrap_err().contains("cannot name a theme"));
        assert!(set_theme("ui = 3\n", "clean").is_err());
    }

    #[test]
    fn missing_files_are_created_from_the_templates() {
        let dir = tempfile::tempdir().unwrap();
        // A directory that does not exist yet, like ~/.config/nicemailer
        // on a new Mac.
        let path = dir.path().join("nicemailer/config.toml");
        let created = create_missing(&path).unwrap();
        let themes = dir.path().join("nicemailer/themes");
        let palettes = dir.path().join("nicemailer/palettes");
        assert_eq!(
            created,
            vec![
                path.clone(),
                dir.path().join("nicemailer/accounts.toml"),
                dir.path().join("nicemailer/keymap.toml"),
                themes.clone(),
                palettes.clone(),
            ]
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), config::config_template());
        assert_eq!(std::fs::read_to_string(&created[1]).unwrap(), config::accounts_template());
        assert_eq!(std::fs::read_to_string(&created[2]).unwrap(), crate::keymap::template());
        // No temporary file is left: three files and the directories of themes
        // and palettes, both empty (`themes.md`, section 3).
        assert_eq!(std::fs::read_dir(path.parent().unwrap()).unwrap().count(), 5);
        assert_eq!(std::fs::read_dir(&themes).unwrap().count(), 0);
        assert_eq!(std::fs::read_dir(&palettes).unwrap().count(), 0);
        // The created files give the defaults and no account.
        let parsed = config::parse(&config::config_template(), &config::accounts_template()).unwrap();
        assert_eq!(parsed.config, config::Config::default());
        // Once there, nothing is created again.
        assert!(create_missing(&path).unwrap().is_empty());
    }

    #[test]
    fn an_account_added_to_the_created_file_goes_after_its_comments() {
        // The `accounts.toml` the core creates ends with the commented
        // example: the new account comes after it, not inside it.
        let template = config::accounts_template();
        let out = add_account(&template, &new("bob")).unwrap();
        assert!(out.starts_with(template.trim_end()), "the template is kept whole:\n{out}");
        assert!(out.find("# poll_interval_secs = 600").unwrap() < out.find("[accounts.bob]").unwrap(), "{out}");
        assert!(!out.contains("[accounts]\n"), "no empty [accounts] header: {out}");
        assert_eq!(config::parse_accounts(&out).unwrap().len(), 1);
    }

    #[test]
    fn an_existing_file_is_never_touched() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        // Empty, or invalid: still the user's.
        std::fs::write(&path, "").unwrap();
        std::fs::write(dir.path().join("accounts.toml"), "not toml [").unwrap();
        std::fs::write(dir.path().join("keymap.toml"), "").unwrap();
        std::fs::create_dir(dir.path().join("themes")).unwrap();
        std::fs::create_dir(dir.path().join("palettes")).unwrap();
        for name in ["geek", "clean", "regular", "minimal"] {
            std::fs::write(dir.path().join(format!("themes/{name}.toml")), "").unwrap();
        }
        assert!(create_missing(&path).unwrap().is_empty());
        assert_eq!(std::fs::read_to_string(dir.path().join("themes/clean.toml")).unwrap(), "");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "");
        assert_eq!(std::fs::read_to_string(dir.path().join("accounts.toml")).unwrap(), "not toml [");
        // Only the missing one of the two is created.
        std::fs::remove_file(dir.path().join("accounts.toml")).unwrap();
        assert_eq!(create_missing(&path).unwrap(), vec![dir.path().join("accounts.toml")]);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "");
    }

    /// The `ui.theme` the file in `path` gives, and whether it writes one.
    fn theme_of(path: &Path) -> (String, bool) {
        let text = std::fs::read_to_string(path).unwrap();
        let written = text.parse::<DocumentMut>().unwrap().get("ui").and_then(Item::as_table_like).is_some_and(|t| t.contains_key("theme"));
        (config::parse(&text, "").unwrap().config.ui.theme, written)
    }

    #[test]
    fn a_new_install_gets_the_default_theme_clean() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nicemailer/config.toml");
        // The order of the core's start: nothing there yet.
        assert!(!keep_geek_for_earlier_install(&path).unwrap());
        create_missing(&path).unwrap();
        assert_eq!(theme_of(&path), ("clean".to_string(), false), "the template leaves it commented");
        // At the next start, themes/ is there: nothing is written.
        assert!(!keep_geek_for_earlier_install(&path).unwrap());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), config::config_template());
    }

    #[test]
    fn an_install_from_before_the_themes_keeps_geek() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        // A config.toml of 0.2, edited by its user: no ui.theme, no themes/.
        let before = "version = 1\n\n[ui]\n# my size\ntext_size = 14\n";
        std::fs::write(&path, before).unwrap();
        assert!(keep_geek_for_earlier_install(&path).unwrap());
        assert_eq!(theme_of(&path), ("geek".to_string(), true));
        let after = std::fs::read_to_string(&path).unwrap();
        assert!(after.starts_with(before), "the user's text is kept whole:\n{after}");
        // Then the start goes on: themes/ is created, and it never runs again,
        // even after the user removes the line to get the default.
        create_missing(&path).unwrap();
        std::fs::write(&path, before).unwrap();
        assert!(!keep_geek_for_earlier_install(&path).unwrap());
        assert_eq!(theme_of(&path), ("clean".to_string(), false));
    }

    #[test]
    fn a_file_without_a_ui_table_gets_one() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, "").unwrap();
        assert!(keep_geek_for_earlier_install(&path).unwrap());
        assert_eq!(theme_of(&path), ("geek".to_string(), true));
    }

    #[test]
    fn a_theme_already_written_is_a_choice() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        for text in ["[ui]\ntheme = \"regular\"\n", "[ui]\ntheme = \"clean\"\n"] {
            std::fs::write(&path, text).unwrap();
            assert!(!keep_geek_for_earlier_install(&path).unwrap());
            assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
        }
    }

    #[test]
    fn a_refused_file_is_not_touched() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        for text in ["not toml [", "[ui]\ntext_size = \"big\"\n"] {
            std::fs::write(&path, text).unwrap();
            assert!(!keep_geek_for_earlier_install(&path).unwrap());
            assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
        }
    }

    #[test]
    fn a_linked_file_is_written_through_its_link() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let target = dir.path().join("dotfiles.toml");
        std::fs::write(&target, "[ui]\ntext_size = 14\n").unwrap();
        std::os::unix::fs::symlink(&target, &path).unwrap();
        assert!(keep_geek_for_earlier_install(&path).unwrap());
        assert!(std::fs::symlink_metadata(&path).unwrap().file_type().is_symlink(), "still a link");
        assert_eq!(theme_of(&target), ("geek".to_string(), true));
        // A link that points nowhere is left alone.
        let dangling = dir.path().join("other/config.toml");
        std::fs::create_dir(dir.path().join("other")).unwrap();
        std::os::unix::fs::symlink(dir.path().join("missing.toml"), &dangling).unwrap();
        assert!(!keep_geek_for_earlier_install(&dangling).unwrap());
        assert!(!dir.path().join("missing.toml").exists());
    }

    #[test]
    fn a_dangling_link_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        // A dotfiles repository not cloned yet: the link points nowhere.
        std::os::unix::fs::symlink(dir.path().join("dotfiles/config.toml"), &path).unwrap();
        let created = create_missing(&path).unwrap();
        assert_eq!(created[..2], [dir.path().join("accounts.toml"), dir.path().join("keymap.toml")]);
        assert_eq!(created.len(), 4, "and the directories of themes and palettes: {created:?}");
        assert!(std::fs::symlink_metadata(&path).unwrap().file_type().is_symlink());
        assert!(!dir.path().join("dotfiles").exists());
    }

    #[test]
    fn setting_display_name_edits_only_that_key_and_clears_when_empty() {
        let out = set_display_name(TEXT, "perso", Some("Pierre Dupont")).unwrap();
        assert_eq!(config::parse_accounts(&out).unwrap()["perso"].display_name.as_deref(), Some("Pierre Dupont"));
        assert!(out.contains("# My accounts, in Git.\nversion = 1\n"));
        // Updating preserves inline comments on display_name.
        let with_comment = out.replace("display_name = \"Pierre Dupont\"", "display_name = \"Pierre Dupont\" # shown in From");
        let renamed = set_display_name(&with_comment, "perso", Some("Pierre D.")).unwrap();
        assert!(renamed.contains("display_name = \"Pierre D.\" # shown in From"), "{renamed}");
        // Blank name removes the key.
        let cleared = set_display_name(&renamed, "perso", Some("   ")).unwrap();
        assert!(!cleared.contains("display_name"), "{cleared}");
        assert_eq!(config::parse_accounts(&cleared).unwrap()["perso"].display_name, None);
        assert!(set_display_name(TEXT, "nobody", Some("X")).is_err());
    }

    #[test]
    fn deactivating_comments_out_imap_and_smtp_and_reactivating_restores_them() {
        let mut bob = new("bob");
        bob.smtp = Some(NewServer {
            host: "smtp.example.org".into(),
            port: 465,
            security: Security::Tls,
            username: "bob@example.org".into(),
            ca_file: None,
        });
        let with_bob = add_account(TEXT, &bob).unwrap();
        let before = format!("{with_bob}\n# Trailing comment.\n");

        // Deactivate `perso` (middle of file, followed by `# Work.`): `# Work.` stays uncommented.
        let deactivated = set_account_active(&before, "perso", false).unwrap();
        assert!(deactivated.contains("[accounts.perso]\nemail = \"me@example.org\"\n"), "{deactivated}");
        assert!(deactivated.contains("# [accounts.perso.imap]\n# host = \"imap.example.org\"\n"), "{deactivated}");
        assert!(deactivated.contains("\n# Work.\n[accounts.pro]\n"), "comment above next table stays untouched:\n{deactivated}");
        let parsed = config::parse("", &deactivated).unwrap().config;
        assert!(!parsed.accounts.contains_key("perso"));
        assert_eq!(parsed.inactive_accounts["perso"].email, "me@example.org");
        assert!(parsed.accounts.contains_key("pro"));
        assert!(parsed.accounts.contains_key("bob"));

        // Reactivate `perso`: exact round-trip back to the original file.
        let reactivated = set_account_active(&deactivated, "perso", true).unwrap();
        assert_eq!(reactivated, before);

        // Deactivate `bob` (has both IMAP and SMTP, followed by `# Trailing comment.`):
        let bob_off = set_account_active(&before, "bob", false).unwrap();
        assert!(bob_off.contains("# [accounts.bob.imap]\n"), "{bob_off}");
        assert!(bob_off.contains("# [accounts.bob.smtp]\n"), "{bob_off}");
        assert!(bob_off.ends_with("\n# Trailing comment.\n"), "trailing comment stays untouched:\n{bob_off}");
        let parsed_bob = config::parse("", &bob_off).unwrap().config;
        assert!(!parsed_bob.accounts.contains_key("bob"));
        assert_eq!(parsed_bob.inactive_accounts["bob"].display_name.as_deref(), Some("Bob"));

        // Reactivate `bob`: exact round-trip including both IMAP and SMTP.
        let bob_on = set_account_active(&bob_off, "bob", true).unwrap();
        assert_eq!(bob_on, before);

        // Idempotent when already in the requested state.
        assert_eq!(set_account_active(&before, "bob", true).unwrap(), before);
        assert_eq!(set_account_active(&bob_off, "bob", false).unwrap(), bob_off);
        assert!(set_account_active(&before, "nobody", false).is_err());
    }

    #[test]
    fn renaming_an_inactive_account_rewrites_its_commented_server_headers() {
        let mut bob = new("bob");
        bob.smtp = Some(NewServer {
            host: "smtp.example.org".into(),
            port: 465,
            security: Security::Tls,
            username: "bob@example.org".into(),
            ca_file: None,
        });
        let text = add_account(TEXT, &bob).unwrap();
        let off = set_account_active(&text, "bob", false).unwrap();
        let renamed = rename_account(&off, "bob", "robert").unwrap();
        assert!(renamed.contains("[accounts.robert]\n"), "{renamed}");
        assert!(renamed.contains("# [accounts.robert.imap]\n"), "{renamed}");
        assert!(renamed.contains("# [accounts.robert.smtp]\n"), "{renamed}");
        assert!(!renamed.contains("accounts.bob"), "{renamed}");
        let on = set_account_active(&renamed, "robert", true).unwrap();
        let parsed = config::parse_accounts(&on).unwrap();
        assert_eq!(parsed["robert"].email, "bob@example.org");
        assert_eq!(parsed["robert"].smtp.as_ref().unwrap().host, "smtp.example.org");
    }

    #[test]
    fn update_account_combines_name_rename_and_active_toggle() {
        let out = update_account(TEXT, "perso", Some("Me Personal"), Some("home"), Some(false)).unwrap();
        let parsed = config::parse("", &out).unwrap().config;
        assert!(!parsed.accounts.contains_key("perso") && !parsed.accounts.contains_key("home"));
        assert_eq!(parsed.inactive_accounts["home"].display_name.as_deref(), Some("Me Personal"));
        assert!(out.contains("# [accounts.home.imap]\n"), "{out}");

        let back = update_account(&out, "home", Some("Me Home"), Some("perso"), Some(true)).unwrap();
        let parsed_back = config::parse("", &back).unwrap().config;
        assert_eq!(parsed_back.accounts["perso"].display_name.as_deref(), Some("Me Home"));
        assert!(parsed_back.inactive_accounts.is_empty());
    }

    fn ai(key: &str, value: Option<AiValue>) -> AiChange {
        AiChange { key: key.into(), value }
    }

    fn s(v: &str) -> Option<AiValue> {
        Some(AiValue::Str(v.into()))
    }

    /// `config_set_ai` (`ia.md`, section 10): the keys asked for, and only
    /// them; the rest of the file as it was.
    #[test]
    fn setting_the_ai_keeps_the_rest_of_the_file() {
        use config::{AiLevel, AiProvider, AiRoute};
        // The file the core creates: the values go under their tables, the
        // comments are all kept.
        let template = config::config_template();
        let out = set_ai(
            &template,
            &[ai("enabled", Some(AiValue::Bool(true))), ai("provider", s("ollama")), ai("ollama.models.default", s("qwen3:14b"))],
        )
        .unwrap();
        let a = config::parse(&out, "").unwrap().config.ai;
        assert!(a.enabled);
        assert_eq!(a.route(), AiRoute::Ollama);
        assert_eq!(a.model(AiLevel::Default), Some("qwen3:14b"));
        assert_eq!(out.lines().count(), template.lines().count() + 3, "{out}");
        assert!(out.contains("[ai.ollama]\nmodels = { default = \"qwen3:14b\" }\n"), "{out}");

        // A hand-written file: its comments, order and other keys stay; a
        // value takes the comment of the one it replaces.
        let mine = "# mine\n[ai]\nprovider = \"gemini\"   # for now\ntimeout_secs = 60\n\n[ai.gemini]\naccess = \"api\" # key\n";
        let out = set_ai(mine, &[ai("provider", s("mistral")), ai("gemini.access", s("cli"))]).unwrap();
        assert_eq!(out, "# mine\n[ai]\nprovider = \"mistral\"   # for now\ntimeout_secs = 60\n\n[ai.gemini]\naccess = \"cli\" # key\n");

        // Nothing: the tables are added.
        let out = set_ai("", &[ai("openai-compatible.url", s("http://localhost:1234/v1")), ai("openai-compatible.name", s("LM Studio"))]).unwrap();
        let a = config::parse(&out, "").unwrap().config.ai;
        let c = a.of(AiProvider::OpenaiCompatible);
        assert_eq!((c.url.as_deref(), c.name.as_deref()), (Some("http://localhost:1234/v1"), Some("LM Studio")));
    }

    /// A value set to its default, or `None`, removes the key
    /// (`configuration.md`, section 5): the file then follows a later
    /// default. A `models` left empty goes too.
    #[test]
    fn an_ai_setting_back_to_its_default_is_removed() {
        let mine = "[ai]\nenabled = true\nprovider = \"mistral\"\n\n[ai.claude]\naccess = \"api\"\nmodels = { fast = \"claude-opus-5-5\" }\n";
        let out = set_ai(
            mine,
            &[
                ai("enabled", Some(AiValue::Bool(false))),
                ai("provider", s("claude")),
                ai("claude.access", s("cli")),
                ai("claude.models.fast", None),
            ],
        )
        .unwrap();
        assert_eq!(out, "[ai]\n\n[ai.claude]\n");
        assert_eq!(config::parse(&out, "").unwrap().config.ai, config::AiSettings::default());
        // The default of Ollama's address and context on an empty file is a no-op.
        let out = set_ai("", &[ai("ollama.url", s(config::OLLAMA_URL)), ai("ollama.context", Some(AiValue::Int(32_768)))]).unwrap();
        assert_eq!(out, "");
    }

    /// Only the AI settings can be written, and only valid values: the
    /// file is then left as it was.
    #[test]
    fn an_ai_setting_that_cannot_be_written_is_refused() {
        let mine = "[ai]\nenabled = true\n";
        for (change, why) in [
            (ai("claude.key", s("sk-example")), "not an AI setting"),
            (ai("timeout_secs", Some(AiValue::Int(30))), "not an AI setting"),
            (ai("claude.url", s("http://localhost")), "not an AI setting"),
            (ai("provider", s("chatgpt")), "invalid"),
            (ai("mistral.access", s("cli")), "invalid"),
            (ai("ollama.url", s("ftp://nas.example")), "invalid"),
            (ai("openai-compatible.url", s("https://me:secret@llm.example/v1")), "invalid"),
            (ai("claude.models.default", s("claude sonnet")), "invalid"),
            (ai("ollama.context", Some(AiValue::Int(100))), "invalid"),
        ] {
            let e = set_ai(mine, std::slice::from_ref(&change)).unwrap_err();
            assert!(e.contains(why), "{change:?}: {e}");
        }
        // A file the core refuses is not touched.
        assert!(set_ai("[ai]\nenabled = \"yes\"\n", &[ai("enabled", Some(AiValue::Bool(true)))]).unwrap_err().contains("fix it first"));
    }

    /// The keys of before December 2026 are replaced by their new form at
    /// the first change (`ia.md`, section 13), and the warnings go.
    #[test]
    fn the_first_ai_change_replaces_the_keys_of_before() {
        use config::{AiLevel, AiRoute};
        let old = "[ai]\nenabled = true\nprovider = \" anthropic-api \"\nmodel = \"claude-opus-5-5\"\nclaude_path = \"~/bin/claude\"\n";
        assert_eq!(config::parse(old, "").unwrap().warnings.len(), 3);
        let out = set_ai(old, &[ai("enabled", Some(AiValue::Bool(true)))]).unwrap();
        assert!(out.contains("path = \"~/bin/claude\""), "portable ~/ path preserved: {out}");
        assert!(!out.contains("provider ="), "default provider omitted on migration: {out}");
        let p = config::parse(&out, "").unwrap();
        assert!(p.warnings.is_empty(), "{:?}\n{out}", p.warnings);
        let a = p.config.ai;
        assert_eq!(a.route(), AiRoute::AnthropicApi);
        assert_eq!(a.model(AiLevel::Default), Some("claude-opus-5-5"));
        assert!(a.active().path.as_deref().is_some_and(|p| p.ends_with("bin/claude")));
        // The client's change wins over a migrated value.
        let out = set_ai(old, &[ai("claude.access", s("cli"))]).unwrap();
        assert_eq!(config::parse(&out, "").unwrap().config.ai.route(), AiRoute::ClaudeCode);
        // `claude-code`, the default provider and access: both default keys are stripped.
        let out = set_ai("[ai]\nprovider = \"claude-code\"\n", &[]).unwrap();
        assert_eq!(out, "[ai]\n");
    }

    #[test]
    fn update_preserves_symlinks() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("real-config.toml");
        let link = dir.path().join("config.toml");
        std::fs::write(&target, "[ai]\nenabled = false\n").unwrap();
        std::os::unix::fs::symlink(&target, &link).unwrap();
        update(&link, |s| set_ai(s, &[ai("enabled", Some(AiValue::Bool(true)))])).unwrap();
        assert!(std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink(), "symlink kept");
        assert!(std::fs::read_to_string(&target).unwrap().contains("enabled = true"));
    }

    #[test]
    fn perso_account_with_default_template_deactivates_reactivates_and_renames_cleanly() {
        let base = add_account(&config::accounts_template(), &new("perso")).unwrap();
        // Deactivate -> reactivate does not touch the commented template block.
        let off = set_account_active(&base, "perso", false).unwrap();
        let parsed = config::parse("", &off).unwrap().config;
        assert!(parsed.accounts.is_empty());
        assert!(parsed.inactive_accounts.contains_key("perso"));
        let on = set_account_active(&off, "perso", true).unwrap();
        let parsed = config::parse("", &on).unwrap().config;
        assert!(parsed.accounts.contains_key("perso"));
        assert!(on.contains("# [accounts.perso.imap]"), "template example stays commented");

        // Renaming inactive `perso` leaves the template untouched and rewrites
        // only the live account's commented server header.
        let renamed = rename_account(&off, "perso", "home").unwrap();
        assert!(renamed.contains("# [accounts.perso.imap]"), "template stays perso");
        assert!(renamed.contains("# [accounts.home.imap]"), "real account renamed");
        let on_home = set_account_active(&renamed, "home", true).unwrap();
        assert!(config::parse("", &on_home).unwrap().config.accounts.contains_key("home"));

        // Removing an inactive account removes its commented server blocks too.
        let removed = remove_account(&renamed, "home").unwrap();
        assert!(!removed.contains("accounts.home"), "no orphaned commented blocks: {removed}");
        assert!(removed.contains("# [accounts.perso.imap]"), "template still intact");

        // Forgetting `[accounts.perso.imap]` under the template is NOT mistaken
        // for an inactive account.
        let broken = format!("{}\n[accounts.perso]\nemail = \"me@example.org\"\n", config::accounts_template());
        assert!(!config::has_commented_imap(&broken, "perso"));
        assert!(config::parse("", &broken).is_err());
    }

    #[test]
    fn set_ai_on_inline_ai_table_does_not_panic() {
        let out = set_ai("ai = { enabled = true }\n", &[ai("claude.access", s("api"))]).unwrap();
        let cfg = config::parse(&out, "").unwrap().config;
        assert!(cfg.ai.enabled);
        assert_eq!(cfg.ai.providers.claude.access, Some(config::AiAccess::Api));
    }

    #[test]
    fn comment_and_uncomment_preserve_blank_lines_and_trailing_prose() {
        let text = "version = 1\n\n[accounts.a]\nemail = \"a@example.org\"\n\n[accounts.a.imap]\nhost = \"imap.example.org\"\n\n# internal note\nport = 993\n# trailing note for next section\n\n[accounts.b]\nemail = \"b@example.org\"\n[accounts.b.imap]\nhost = \"imap.b.example\"\n";
        let off = set_account_active(text, "a", false).unwrap();
        let on = set_account_active(&off, "a", true).unwrap();
        assert_eq!(on, text, "lossless round-trip with blank line and trailing prose");
    }

    #[test]
    fn update_preserves_dangling_symlinks() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("dotfiles-config.toml");
        let link = dir.path().join("config.toml");
        // Target does not exist yet (dangling symlink).
        std::os::unix::fs::symlink(&target, &link).unwrap();
        update(&link, |s| set_ai(s, &[ai("enabled", Some(AiValue::Bool(true)))])).unwrap();
        assert!(std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink(), "dangling symlink preserved");
        assert!(std::fs::read_to_string(&target).unwrap().contains("enabled = true"));
    }

    fn id(email: &str, name: Option<&str>, signature: Option<&str>) -> IdentityEdit {
        IdentityEdit { email: email.into(), name: name.map(Into::into), signature: signature.map(Into::into) }
    }

    #[test]
    fn identities_are_written_after_the_account_and_read_back() {
        let ids = [id("sales@work.example", Some("Sales"), Some("Sales team\nWork Ltd")), id("billing@work.example", None, None)];
        let out = set_identities(TEXT, "perso", &ids).unwrap();
        let parsed = config::parse("", &out).unwrap().config;
        let got = &parsed.accounts["perso"].identities;
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].email, "sales@work.example");
        assert_eq!(got[0].name.as_deref(), Some("Sales"));
        assert_eq!(got[0].signature.as_deref(), Some("Sales team\nWork Ltd"));
        assert_eq!(got[1].name, None);
        assert_eq!(got[1].signature, None);
        // Right after the account, before the next one, and readable.
        let first = out.find("[[accounts.perso.identities]]").unwrap();
        assert!(first > out.find("[accounts.perso.imap]").unwrap());
        assert!(first < out.find("# Work.").unwrap(), "{out}");
        assert!(out.contains("signature = \"\"\"\nSales team\nWork Ltd\"\"\""), "a signature reads as typed: {out}");
        assert!(out.contains("# My accounts, in Git."), "comments kept");
        assert!(parsed.accounts["pro"].identities.is_empty(), "the other account untouched");
    }

    #[test]
    fn identities_are_replaced_as_a_whole_and_removed_by_an_empty_list() {
        let two = set_identities(TEXT, "pro", &[id("a@work.example", None, None), id("b@work.example", None, None)]).unwrap();
        let one = set_identities(&two, "pro", &[id("b@work.example", Some("B"), None)]).unwrap();
        let parsed = config::parse("", &one).unwrap().config;
        assert_eq!(parsed.accounts["pro"].identities.len(), 1);
        assert_eq!(parsed.accounts["pro"].identities[0].email, "b@work.example");
        let none = set_identities(&one, "pro", &[]).unwrap();
        assert!(!none.contains("identities"), "{none}");
        assert_eq!(none, TEXT, "adding then removing gives the file back");
    }

    #[test]
    fn inline_identities_become_tables_and_keep_their_comment() {
        let text = "[accounts.a]\nemail = \"a@b.example\"\n\n# My aliases.\n[[accounts.a.identities]]\nemail = \"x@b.example\"\n\
                    [accounts.a.imap]\nhost = \"h.example\"\n";
        let out = set_identities(text, "a", &[id("y@b.example", None, None)]).unwrap();
        assert!(out.contains("# My aliases.\n[[accounts.a.identities]]\nemail = \"y@b.example\""), "{out}");
        let inline = "[accounts.a]\nemail = \"a@b.example\"\nidentities = [{ email = \"x@b.example\" }]\n[accounts.a.imap]\nhost = \"h.example\"\n";
        let out = set_identities(inline, "a", &[id("y@b.example", None, None)]).unwrap();
        assert_eq!(config::parse("", &out).unwrap().config.accounts["a"].identities[0].email, "y@b.example");
        assert!(set_identities(TEXT, "nobody", &[]).is_err());
    }

    #[test]
    fn an_identity_the_file_cannot_hold_is_refused_and_nothing_written() {
        assert!(set_identities(TEXT, "perso", &[id("not an address", None, None)]).is_err());
        let long = "x".repeat(config::SIGNATURE_MAX_CHARS + 1);
        assert!(set_identities(TEXT, "perso", &[id("a@b.example", None, Some(&long))]).is_err());
        assert!(set_signature(TEXT, "perso", Some(&long)).is_err());
    }

    #[test]
    fn the_main_signature_is_set_kept_escaped_and_removed() {
        let sig = "Alice Martin\nC:\\ \"\"\" quotes\n\tindented";
        let out = set_signature(TEXT, "perso", Some(sig)).unwrap();
        let parsed = config::parse("", &out).unwrap().config;
        assert_eq!(parsed.accounts["perso"].signature.as_deref(), Some(sig), "{out}");
        let one_line = set_signature(&out, "perso", Some("Alice")).unwrap();
        assert!(one_line.contains("signature = \"Alice\""), "{one_line}");
        let removed = set_signature(&one_line, "perso", Some("  \n ")).unwrap();
        assert_eq!(removed, TEXT, "a blank signature is none");
    }

    #[test]
    fn update_account_writes_the_addresses_before_renaming() {
        let ids = [id("sales@work.example", None, Some("Sales"))];
        let e = AccountEdit { new_key: Some("main"), signature: Some("Me"), identities: Some(&ids), ..AccountEdit::default() };
        let out = update_account_with(TEXT, "perso", &e).unwrap();
        let parsed = config::parse("", &out).unwrap().config;
        let a = &parsed.accounts["main"];
        assert_eq!(a.signature.as_deref(), Some("Me"));
        assert_eq!(a.identities[0].signature.as_deref(), Some("Sales"));
        assert!(out.contains("[[accounts.main.identities]]"), "{out}");
    }

    #[test]
    fn account_color_is_set_normalized_validated_and_removed() {
        let with_hex = set_color(TEXT, "perso", Some("#3b82f680")).unwrap();
        let parsed = config::parse("", &with_hex).unwrap().config;
        assert_eq!(parsed.accounts["perso"].color.as_deref(), Some("#3B82F680"), "{with_hex}");
        assert!(with_hex.contains("color = \"#3B82F680\""), "{with_hex}");

        // Invalid color is refused without mutating.
        assert!(set_color(TEXT, "perso", Some("blue")).is_err());
        assert!(set_color(TEXT, "perso", Some("#123")).is_err());

        // Blank string removes `color`, returning the file to its original state.
        let cleared = set_color(&with_hex, "perso", Some("   ")).unwrap();
        assert_eq!(cleared, TEXT);

        // Combined with rename in `update_account_with`.
        let e = AccountEdit { new_key: Some("home"), color: Some("#10b981"), ..AccountEdit::default() };
        let renamed = update_account_with(TEXT, "perso", &e).unwrap();
        let parsed = config::parse("", &renamed).unwrap().config;
        assert_eq!(parsed.accounts["home"].color.as_deref(), Some("#10B981"));
    }
}
