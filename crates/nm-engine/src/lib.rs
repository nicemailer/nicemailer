//! Mail engine of the core: everything that is neither storage (`nm-store`)
//! nor the socket of the clients (`nm-daemon`).
//!
//! It depends on no client and no interface (`architecture.md`, principle
//! 1): the daemon drives it and turns what it reports into events. Phase 1
//! of `specifications/plan-imap.md` brings its foundations:
//!
//! - `config.rs`: reading and validating `config.toml` and `accounts.toml`,
//! - `config_write.rs`: creating them when missing, and changing accounts,
//! - `keymap/`: `keymap.toml`, the keys of the app redefined by the user,
//! - `watch.rs`: watching the files to apply them without a restart,
//! - `secrets.rs`: the secrets of the accounts, bound to their server,
//! - `keychain.rs`: the macOS Keychain, where they are kept,
//! - `folders.rs`: the workflow role proposed for each server folder,
//! - `probe.rs`: what an account's server offers (`probe_account`),
//! - `providers.rs`, `discover.rs`: the servers of an address, from the
//!   database of mail providers and the MX of its domain, before an account
//!   is added,
//! - [`Engine`] (this file): the settings applied, and the accounts they
//!   declare, kept in line with the database.
//!
//! - `sync/`: the synchronization of the IMAP accounts (phase 4).
//!
//! The IMAP client itself is in `nm-proto`.

pub mod config;
pub mod config_write;
pub mod discover;
pub mod folder_settings;
pub mod folders;
pub mod keychain;
pub mod keymap;
pub mod oauth2;
pub mod probe;
pub mod providers;
pub mod secrets;
pub mod setup;
pub mod sync;
pub mod theme;
pub(crate) mod toml_lines;
pub mod watch;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use nm_api::{AccountView, ConfigProblem, Event};
use nm_store::accounts::AccountRow;
use nm_core::Source;
use nm_store::{Store, StoreError};

use config::{Config, Problem};
use secrets::Secrets;

/// The settings applied, and the state of the accounts they declare.
///
/// There is one `Engine` in the core, behind a mutex. Its methods are
/// synchronous and short (reading a small file, a few rows): they run on a
/// blocking thread of the daemon, with the store's lock held, so the events
/// they return are emitted in the order of the writes.
pub struct Engine {
    /// `config.toml`; `accounts.toml` is next to it.
    path: PathBuf,
    /// Shared with the daemon, which saves passwords without holding the
    /// engine's lock (the Keychain may be slow).
    secrets: Arc<dyn Secrets>,
    /// Settings applied: the last valid file, or the defaults.
    config: Config,
    /// Texts of the last files read, valid or not (`None`: no file), as
    /// `(config.toml, accounts.toml)`. Used to ignore events that changed
    /// neither file.
    last_text: Option<(Option<String>, Option<String>)>,
    /// Why the current file is refused; `None` when it is the one applied.
    error: Option<Problem>,
    /// Warnings about the file applied.
    warnings: Vec<Problem>,
    /// Id of the account of each key of the file.
    ids: BTreeMap<String, i64>,
    /// Why an account cannot connect, by account id.
    account_errors: BTreeMap<i64, nm_api::Why>,
    /// Why a worker cannot connect its account, by account id, as it last
    /// announced it (`AccountError`): a refused login, an OAuth2 refresh
    /// token refused at run time (`oauth2.md`, section 6), a server that
    /// does not answer or locks the account. The static check above cannot
    /// see these (the Keychain item is there), so the worker reports them
    /// through [`Engine::set_worker_error`], and `list_accounts` gives them:
    /// without it, the Preferences showed a refused account as connected
    /// while the window's bar said it could not connect. An error only a
    /// person can mend ([`WorkerError::needs_person`]) is forgotten at the
    /// next check of the accounts (a new sign-in, a password saved, the
    /// file changed): the new credential has not been refused yet. The
    /// others stay until the worker connects again.
    worker_errors: BTreeMap<i64, WorkerError>,
}

/// Why a worker cannot connect its account, as it reports it to the
/// engine ([`Engine::set_worker_error`]).
#[derive(Clone, Debug, PartialEq)]
pub struct WorkerError {
    /// The reason, as `AccountError` carries it.
    pub why: nm_api::Why,
    /// Whether the worker stopped trying until a person acts (a refused
    /// password or refresh token, IMAP disabled for the mailbox), rather
    /// than trying again on its own (a server out of reach, a lock for too
    /// many logins).
    pub needs_person: bool,
}

impl Engine {
    /// An engine with the default settings and no account, until
    /// [`Engine::reload`] reads the `config.toml` at `path` and the
    /// `accounts.toml` next to it.
    pub fn new(path: PathBuf, secrets: Arc<dyn Secrets>) -> Engine {
        Engine {
            path,
            secrets,
            config: Config::default(),
            last_text: None,
            error: None,
            warnings: Vec::new(),
            ids: BTreeMap::new(),
            account_errors: BTreeMap::new(),
            worker_errors: BTreeMap::new(),
        }
    }

    /// Path of `config.toml`.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Path of `accounts.toml`, the file the account commands write.
    pub fn accounts_path(&self) -> PathBuf {
        config::accounts_path(&self.path)
    }

    /// Id of the account of the file `key`, if it has one.
    pub fn account_id(&self, key: &str) -> Option<i64> {
        self.ids.get(key).copied()
    }

    pub fn secrets(&self) -> Arc<dyn Secrets> {
        self.secrets.clone()
    }

    /// Settings applied.
    pub fn config(&self) -> &Config {
        &self.config
    }

    /// Why the current file is refused, if it is.
    pub fn error(&self) -> Option<&Problem> {
        self.error.as_ref()
    }

    pub fn warnings(&self) -> &[Problem] {
        &self.warnings
    }

    /// Reads the files again and applies them if they are valid; returns the
    /// events to emit, in order. `startup` is true for the first read: it
    /// is not recorded as a change (there is nothing to compare it with)
    /// and announces nothing but a refusal.
    ///
    /// An invalid file is refused whole, with the other one, and the
    /// settings applied stay (`configuration.md`, section 4). Reading the
    /// same texts again does nothing, so the several events of one save
    /// cost one parse.
    pub fn reload(&mut self, store: &mut Store, startup: bool) -> Result<Vec<Event>, StoreError> {
        let text = match config::read_both(&self.path) {
            Ok(t) => t,
            Err(p) => {
                // Forget the last text: once the file is readable again,
                // even unchanged, it must be parsed to clear the error.
                self.last_text = None;
                return Ok(self.refuse(p));
            }
        };
        if self.last_text.as_ref() == Some(&text) {
            return Ok(Vec::new());
        }
        let (config_text, accounts_text) = &text;
        let parsed = match config::parse(config_text.as_deref().unwrap_or(""), accounts_text.as_deref().unwrap_or("")) {
            Ok(p) => p,
            Err(p) => {
                self.last_text = Some(text);
                return Ok(self.refuse(p));
            }
        };

        // Run every fallible `Store` call BEFORE mutating `self.last_text`,
        // `self.config`, `self.warnings`, or `self.error`: a database error
        // leaves `Engine` completely unchanged so a later reload retries and
        // `self.ids` never diverges from `self.config.accounts`.
        let keys = config::changed_keys(&self.config, &parsed.config);
        if !startup && !keys.is_empty() {
            store.record_config_reload(&keys)?;
        }
        let names: Vec<&str> = parsed.config.accounts.keys().map(String::as_str).collect();
        let sync = store.sync_config_accounts(&names)?;

        // Also locate database ids of inactive accounts whose settings changed
        // (e.g. `display_name` edited while deactivated) so `AccountChanged`
        // is emitted for them too.
        let mut inactive_changed: BTreeSet<i64> = BTreeSet::new();
        let changed_inactive_keys: BTreeSet<&str> = parsed
            .config
            .inactive_accounts
            .keys()
            .filter(|key| {
                let prefix = format!("inactive_accounts.{key}.");
                keys.iter().any(|k| k.starts_with(&prefix))
            })
            .map(String::as_str)
            .collect();
        if !changed_inactive_keys.is_empty() {
            for row in store.list_account_rows()? {
                if row.kind == "imap" && changed_inactive_keys.contains(row.config_key.as_str()) {
                    inactive_changed.insert(row.id);
                }
            }
        }

        // The user's addresses cannot be members of a group (`groupes.md`,
        // "Adresses de l'utilisateur"): active and inactive accounts alike,
        // including their identities.
        let own: Vec<String> = parsed
            .config
            .accounts
            .values()
            .flat_map(|a| std::iter::once(a.email.to_lowercase()).chain(a.identities.iter().map(|i| i.email.to_lowercase())))
            .chain(
                parsed
                    .config
                    .inactive_accounts
                    .values()
                    .flat_map(|a| std::iter::once(a.email.to_lowercase()).chain(a.identities.iter().map(|i| i.email.to_lowercase()))),
            )
            .collect();
        store.remove_own_from_groups(&own, Source::ConfigSync)?;

        // All fallible store calls succeeded: commit state atomically.
        self.last_text = Some(text);
        let had_error = self.error.take().is_some();
        self.config = parsed.config;
        self.warnings = parsed.warnings;
        self.warnings.extend(sync.clashes.iter().map(|k| Problem {
            file: config::ACCOUNTS_FILE.into(),
            line: None,
            key: Some(format!("accounts.{k}")),
            message: "this name is already used by an archive account: this account is ignored until one of \
                      the two is renamed"
                .into(),
        }));

        let mut events = Vec::new();
        if !startup && (!keys.is_empty() || had_error) {
            events.push(Event::ConfigChanged { keys: keys.clone() });
        }

        // Accounts whose own settings changed.
        let mut changed: BTreeSet<i64> = inactive_changed;
        for (key, id) in &sync.ids {
            let prefix = format!("accounts.{key}.");
            if keys.iter().any(|k| k.starts_with(&prefix)) {
                changed.insert(*id);
            }
        }
        changed.extend(sync.created.iter().chain(&sync.enabled).chain(&sync.disabled));

        let (errored, cleared) = self.account_errors_for(&sync.ids);
        changed.extend(cleared);
        events.extend(changed.iter().map(|id| Event::AccountChanged { account_id: *id }));
        events.extend(errored);
        self.ids = sync.ids;
        Ok(events)
    }

    /// Keeps the previous settings and reports `problem`, once: the same
    /// problem found again (another event on the same broken file) is not
    /// announced twice.
    fn refuse(&mut self, problem: Problem) -> Vec<Event> {
        if self.error.as_ref() == Some(&problem) {
            return Vec::new();
        }
        self.error = Some(problem.clone());
        vec![Event::ConfigError {
            file: problem.file,
            line: problem.line,
            key: problem.key,
            message: problem.message,
        }]
    }

    /// Checks again whether each account could log in, after a password
    /// was saved: `AccountChanged` for the accounts whose error went away,
    /// `AccountError` for the new errors.
    pub fn recheck_accounts(&mut self) -> Vec<Event> {
        let ids = self.ids.clone();
        let (errored, cleared) = self.account_errors_for(&ids);
        let mut events: Vec<Event> = cleared.into_iter().map(|id| Event::AccountChanged { account_id: id }).collect();
        events.extend(errored);
        events
    }

    /// Works out the error of each account of `ids` (key to id), records
    /// them, and returns the `AccountError` events of the new or changed
    /// errors, and the ids whose error went away. Reads no secret
    /// (`secrets::check`): safe with the locks held.
    fn account_errors_for(&mut self, ids: &BTreeMap<String, i64>) -> (Vec<Event>, Vec<i64>) {
        let mut errors = BTreeMap::new();
        // The workers' verdicts that wait for a person are about the old
        // credential: dropped, and announced as gone (`AccountChanged`)
        // unless the static check finds an error of its own; the worker
        // says it again if the new one is refused too. The others (a
        // server out of reach) do not depend on the credential: they stay
        // until the worker connects. The errors of accounts no longer
        // active go silently: their `AccountChanged` comes with the change.
        let stale: Vec<i64> = ids.values().filter(|id| self.worker_errors.get(id).is_some_and(|e| e.needs_person)).copied().collect();
        for id in &stale {
            self.worker_errors.remove(id);
        }
        self.worker_errors.retain(|id, _| ids.values().any(|v| v == id));
        for (key, id) in ids {
            let Some(account) = self.config.accounts.get(key) else { continue };
            if let Err(refusal) = secrets::check(self.secrets.as_ref(), key, account) {
                errors.insert(*id, refusal.why(key, account));
            }
        }
        let errored = errors
            .iter()
            .filter(|(id, m)| self.account_errors.get(*id) != Some(*m))
            .map(|(id, w)| Event::AccountError { account_id: *id, error: w.message(), why: w.data() })
            .collect();
        let cleared = self
            .account_errors
            .keys()
            .filter(|id| !errors.contains_key(*id) && ids.values().any(|v| v == *id))
            .copied()
            .chain(stale.into_iter().filter(|id| !errors.contains_key(id)))
            .collect::<BTreeSet<i64>>()
            .into_iter()
            .collect();
        self.account_errors = errors;
        (errored, cleared)
    }

    /// Records (`Some`) or forgets (`None`, the worker connects) why the
    /// worker of `account_id` cannot connect. Returns whether it changed:
    /// the worker announces it again then, even with the same text, since
    /// a check of the accounts may have dropped it meanwhile. An account
    /// that is not active (any more) has no worker: what a stopping worker
    /// reports late is ignored.
    pub fn set_worker_error(&mut self, account_id: i64, error: Option<WorkerError>) -> bool {
        match error {
            Some(_) if !self.ids.values().any(|id| *id == account_id) => false,
            Some(e) => self.worker_errors.insert(account_id, e.clone()).as_ref() != Some(&e),
            None => self.worker_errors.remove(&account_id).is_some(),
        }
    }

    /// The error `list_accounts` gives for an account: the static check's
    /// first (no credential, wrong binding), else the worker's.
    fn account_error(&self, id: i64) -> Option<&nm_api::Why> {
        self.account_errors.get(&id).or_else(|| self.worker_errors.get(&id).map(|e| &e.why))
    }

    /// Optional hex color configured for `config_key` in `accounts.toml`
    /// (active or inactive). Used to enrich `list_folders` with account colors.
    pub fn account_color(&self, config_key: &str) -> Option<String> {
        self.config
            .accounts
            .get(config_key)
            .and_then(|a| a.color.clone())
            .or_else(|| self.config.inactive_accounts.get(config_key).and_then(|a| a.color.clone()))
    }

    /// The `list_accounts` view of the rows of the database: their address
    /// and name come from the file (active or inactive), their error from the engine.
    pub fn account_views(&self, rows: Vec<AccountRow>) -> Vec<AccountView> {
        let auth_str = |auth: config::AuthMethod| {
            match auth {
                config::AuthMethod::Password => "password",
                config::AuthMethod::Oauth2 => "oauth2",
            }
            .to_string()
        };
        rows.into_iter()
            .map(|row| {
                let active = (row.kind == "imap" && !row.disabled)
                    .then(|| self.config.accounts.get(&row.config_key))
                    .flatten();
                let inactive = (row.kind == "imap" && row.disabled)
                    .then(|| self.config.inactive_accounts.get(&row.config_key))
                    .flatten();
                AccountView {
                    id: row.id,
                    email: active
                        .map(|a| a.email.clone())
                        .or_else(|| inactive.map(|a| a.email.clone()))
                        .or(row.address),
                    display_name: active
                        .and_then(|a| a.display_name.clone())
                        .or_else(|| inactive.and_then(|a| a.display_name.clone())),
                    enabled: !row.disabled,
                    error: self.account_error(row.id).map(|w| w.message()),
                    why: self.account_error(row.id).map(|w| w.data()),
                    position: row.position,
                    read_only: active.is_some_and(|a| a.read_only) || inactive.is_some_and(|a| a.read_only),
                    auth: active.map(|a| auth_str(a.auth)).or_else(|| inactive.map(|a| auth_str(a.auth))),
                    in_config: active.is_some() || inactive.is_some(),
                    correspondents_accepted: row.correspondents_accepted,
                    config_sync: active.is_some_and(|a| a.config_sync && !a.read_only),
                    config_sync_author: active
                        .and_then(|a| a.config_sync_author.clone())
                        .or_else(|| inactive.and_then(|a| a.config_sync_author.clone())),
                    signature: active.and_then(|a| a.signature.clone()).or_else(|| inactive.and_then(|a| a.signature.clone())),
                    identities: active
                        .map(|a| &a.identities)
                        .or_else(|| inactive.map(|a| &a.identities))
                        .map(|ids| {
                            ids.iter()
                                .map(|i| nm_api::IdentityView { email: i.email.clone(), name: i.name.clone(), signature: i.signature.clone() })
                                .collect()
                        })
                        .unwrap_or_default(),
                    color: active.and_then(|a| a.color.clone()).or_else(|| inactive.and_then(|a| a.color.clone())),
                    key: row.config_key,
                    kind: row.kind,
                }
            })
            .collect()
    }
}

/// A [`Problem`] in the shape of the contract.
pub fn problem_view(p: &Problem) -> ConfigProblem {
    ConfigProblem { file: p.file.clone(), line: p.line, key: p.key.clone(), message: p.message.clone() }
}
