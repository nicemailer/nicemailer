//! Secrets of the accounts: where the password comes from, and the rule
//! that binds it to its server (`configuration.md`, section 6, "Secrets
//! liés au serveur").
//!
//! Secrets live in the macOS Keychain ([`crate::keychain`]), entered only in
//! the app or the CLI, and sent to the core, which alone reads and writes
//! them. There is no secret in `config.toml` or `accounts.toml`.
//!
//! # The binding to the server
//!
//! Each secret is stored with the host and the user name it was entered
//! for. If the file later names another host or user, the core refuses to
//! authenticate ([`Refusal::ServerChanged`]) until the user confirms the new
//! server by entering the password again. Without this rule, anyone able to
//! edit the file, an agent tricked by a mail included, could point an
//! account at their own server and receive the password at the next login.
//!
//! # Two reads, one of which never asks anything
//!
//! The Keychain may refuse to give a secret, or want the user's permission,
//! but it gives the *attributes* of an item (here the host and the user
//! name) to anyone. So the trait has two reads:
//! - [`Secrets::imap_binding`]: the attributes only. It never blocks on the
//!   user, so the core calls it while holding its locks, at each reading of
//!   the file, to tell the user at once that an account lacks a password or
//!   points at another server;
//! - [`Secrets::imap`]: the secret itself, only at login time, without any
//!   lock held.

use std::collections::BTreeMap;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::config::{AccountConfig, AuthMethod, SecretString};

/// Which kind of credential lives in an `imap:<key>` item: distinguishes a
/// plain password from an OAuth2 JSON bundle so toggling `auth` in
/// `accounts.toml` can never send a refresh token JSON as an IMAP `LOGIN`
/// password.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecretKind {
    Password,
    Oauth2,
}

/// The server a secret was entered for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Binding {
    pub host: String,
    pub username: String,
    /// Optional custom CA file path bound to this credential (`None` = system
    /// trust store). Bound so editing `accounts.toml` cannot inject a rogue
    /// root CA without triggering [`Refusal::ServerChanged`].
    pub ca_file: Option<String>,
    /// Kind of item stored in the Keychain (`None` for legacy items written
    /// before the kind discriminator existed).
    pub kind: Option<SecretKind>,
}

impl Binding {
    /// A binding for a server using the system trust store.
    pub fn new(host: impl Into<String>, username: impl Into<String>) -> Binding {
        Binding { host: host.into(), username: username.into(), ca_file: None, kind: None }
    }

    /// A binding for a server with an optional custom CA file.
    pub fn with_ca_file(host: impl Into<String>, username: impl Into<String>, ca_file: Option<&std::path::Path>) -> Binding {
        Binding {
            host: host.into(),
            username: username.into(),
            ca_file: ca_file.map(|p| p.to_string_lossy().into_owned()),
            kind: None,
        }
    }

    /// The server of an account's IMAP settings.
    pub fn of(account: &AccountConfig) -> Binding {
        Binding::with_ca_file(&account.imap.host, &account.imap.username, account.imap.ca_file.as_deref())
    }

    /// Whether it is the server the file names now. Host names are
    /// compared without case (the file reader lowercases them); user names
    /// and custom CA file paths exactly.
    pub fn matches(&self, account: &AccountConfig) -> bool {
        let expected_ca = account.imap.ca_file.as_ref().map(|p| p.to_string_lossy());
        self.host.eq_ignore_ascii_case(&account.imap.host)
            && self.username == account.imap.username
            && self.ca_file.as_deref() == expected_ca.as_deref()
    }
}

/// A secret, with the server it was entered for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Credential {
    pub binding: Binding,
    pub secret: SecretString,
}

/// The OAuth2 entry of an account, stored in the Keychain in place of the
/// IMAP password, under the same derived name (`imap:<key>`): the refresh
/// token, the provider and the application id that got it, the tenant and
/// user ids, and the authorized address (`specifications/oauth2.md`,
/// section 6). The access token is never stored: it lives in memory only
/// (`crate::oauth2`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OauthCredential {
    pub binding: Binding,
    pub refresh_token: SecretString,
    pub provider: String,
    pub client_id: String,
    pub tenant: Option<String>,
    pub user_id: Option<String>,
    pub email: String,
}

/// The JSON form stored in the item's data. The binding stays in the
/// item's comment, as for a password.
#[derive(Serialize, Deserialize)]
pub struct StoredOauth {
    pub provider: String,
    pub client_id: String,
    pub refresh_token: String,
    pub tenant: Option<String>,
    pub user_id: Option<String>,
    pub email: String,
}

impl OauthCredential {
    pub fn to_stored(&self) -> StoredOauth {
        StoredOauth {
            provider: self.provider.clone(),
            client_id: self.client_id.clone(),
            refresh_token: self.refresh_token.expose().to_string(),
            tenant: self.tenant.clone(),
            user_id: self.user_id.clone(),
            email: self.email.clone(),
        }
    }

    pub fn from_stored(binding: Binding, s: StoredOauth) -> OauthCredential {
        OauthCredential {
            binding,
            refresh_token: SecretString::new(s.refresh_token),
            provider: s.provider,
            client_id: s.client_id,
            tenant: s.tenant,
            user_id: s.user_id,
            email: s.email,
        }
    }
}

/// Where the secrets of the accounts are kept.
///
/// Rust note: a *trait* is an interface: a set of methods a type promises
/// to provide. The engine works with `dyn Secrets` ("any type implementing
/// `Secrets`"): the Keychain in the core, [`MemorySecrets`] in tests.
/// `Send + Sync` allows sharing it between threads.
pub trait Secrets: Send + Sync {
    /// The server the IMAP secret of account `key` was entered for, if one
    /// is stored. Never asks the user anything.
    fn imap_binding(&self, key: &str) -> Result<Option<Binding>, String>;
    /// The IMAP secret of account `key`, with its server. The Keychain may
    /// refuse it: call it only to log in, never with a lock held.
    fn imap(&self, key: &str) -> Result<Option<Credential>, String>;
    /// Stores (or replaces) the IMAP secret of account `key`.
    fn set_imap(&self, key: &str, credential: &Credential) -> Result<(), String>;
    /// Deletes the IMAP secret of account `key` (`account remove`,
    /// `account rename`); nothing stored is not an error.
    fn remove_imap(&self, key: &str) -> Result<(), String>;
    /// The SMTP secret of account `key`, saved apart when the SMTP server
    /// wants another password than the IMAP one (`reponse.md`, section 7).
    /// Same rule as [`Secrets::imap`]: only to log in, never with a lock held.
    fn smtp(&self, key: &str) -> Result<Option<Credential>, String>;
    fn set_smtp(&self, key: &str, credential: &Credential) -> Result<(), String>;
    fn remove_smtp(&self, key: &str) -> Result<(), String>;
    /// The OAuth2 entry of account `key`, stored in the `imap:<key>` item
    /// in place of the password (`specifications/oauth2.md`, section 6).
    /// Same rule as [`Secrets::imap`]: only to log in, never with a lock held.
    fn oauth(&self, key: &str) -> Result<Option<OauthCredential>, String>;
    /// Stores (or replaces) the OAuth2 entry of account `key`. Removed by
    /// [`Secrets::remove_imap`]: it is the same item.
    fn set_oauth(&self, key: &str, credential: &OauthCredential) -> Result<(), String>;

    // The API keys of the AI providers (`ia.md`, section 3, "Clés et
    // adresses"), one per provider, `ai:<provider>`. Rust note: a trait
    // method with a body is a default: a store that keeps no key (a test
    // double) need not write these.

    /// The last four characters of the key of `provider`, read without
    /// the key itself: `Some("")` for a key too short to show any, `None`
    /// when no key is saved. Never asks the user anything.
    fn ai_key_hint(&self, _provider: &str) -> Result<Option<String>, String> {
        Ok(None)
    }
    /// The server host the API key of `provider` was saved for, when the
    /// provider has a configurable address (`openai-compatible`), read from
    /// item attributes without prompting. `None` when not bound or no key saved.
    fn ai_key_host(&self, _provider: &str) -> Result<Option<String>, String> {
        Ok(None)
    }
    /// The key of `provider`. Same rule as [`Secrets::imap`]: only to call
    /// the provider, never with a lock held.
    fn ai_key(&self, _provider: &str) -> Result<Option<SecretString>, String> {
        Ok(None)
    }
    /// Stores (or replaces) the key of `provider`.
    fn set_ai_key(&self, _provider: &str, _key: &SecretString) -> Result<(), String> {
        Err("this store keeps no API key".into())
    }
    /// Stores (or replaces) the key of `provider`, optionally bound to a
    /// server `host` (`openai-compatible`) so editing `config.toml` cannot
    /// redirect the key to another host.
    fn set_ai_key_for_host(&self, provider: &str, key: &SecretString, _host: Option<&str>) -> Result<(), String> {
        self.set_ai_key(provider, key)
    }
    /// Deletes the key of `provider`; nothing stored is not an error.
    fn remove_ai_key(&self, _provider: &str) -> Result<(), String> {
        Ok(())
    }
}

/// What the item of an API key says of it, in its comment: its last four
/// characters, so that the user recognizes it, but none of a key shorter
/// than 12 characters (four would be too much of it). Not a secret: the
/// providers show the same in their consoles.
pub fn ai_key_hint_of(key: &str) -> String {
    let chars: Vec<char> = key.chars().collect();
    if chars.len() < 12 { String::new() } else { chars[chars.len() - 4..].iter().collect() }
}

/// Why the core will not authenticate an account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// No secret stored for this account.
    Missing,
    /// `auth = "oauth2"`, but the IMAP server is not a known OAuth2 server:
    /// no token is ever requested or sent to it (`oauth2.md`, section 7).
    OauthUnknownServer { host: String },
    /// `auth = "oauth2"`, but no OAuth2 entry is stored: sign in again.
    OauthMissing,
    /// The file names another server than the one the secret was entered
    /// for: the user must confirm it.
    ServerChanged { stored: Binding },
    /// The store of secrets failed (Keychain locked, access refused…).
    Unavailable(String),
    /// The account has no `[smtp]`: it cannot send.
    NoSmtp,
    /// The SMTP password saved apart was entered for another server than
    /// the one the file names now.
    SmtpServerChanged { stored: Binding },
    /// No SMTP password saved apart, and the SMTP server is not of the
    /// IMAP server's provider: the IMAP password is not sent there.
    SmtpPasswordNeeded,
}

impl Refusal {
    /// The English sentence (`AccountError`, `list_accounts`, the logs):
    /// that of its reason.
    pub fn message(&self, key: &str, account: &AccountConfig) -> String {
        self.why(key, account).message()
    }

    /// Why, as the contract says it (`nm_api::reason`): a client writes
    /// the sentence in the user's language from the reason and its values.
    pub fn why(&self, key: &str, account: &AccountConfig) -> nm_api::Why {
        use nm_api::reason as r;
        let smtp = account.smtp.as_ref();
        match self {
            Refusal::Missing => r::PASSWORD_MISSING.with("account", key),
            Refusal::OauthUnknownServer { host } => r::OAUTH2_UNKNOWN_SERVER.with("host", host.as_str()),
            Refusal::OauthMissing => r::OAUTH_REAUTH_NEEDED.with("account", key),
            Refusal::ServerChanged { stored } => r::PASSWORD_SERVER_CHANGED
                .with("account", key)
                .with("saved_user", stored.username.as_str())
                .with("saved_host", stored.host.as_str())
                .with("user", account.imap.username.as_str())
                .with("host", account.imap.host.as_str()),
            Refusal::Unavailable(e) => r::KEYCHAIN.with("system_text", e.as_str()),
            Refusal::NoSmtp => r::NO_SMTP_SERVER.with("account", key),
            Refusal::SmtpServerChanged { stored } => r::SMTP_PASSWORD_SERVER_CHANGED
                .with("account", key)
                .with("saved_user", stored.username.as_str())
                .with("saved_host", stored.host.as_str())
                .with("user", smtp.map(|s| s.username.as_str()).unwrap_or(""))
                .with("host", smtp.map(|s| s.host.as_str()).unwrap_or("")),
            Refusal::SmtpPasswordNeeded => r::SMTP_PASSWORD_NEEDED
                .with("account", key)
                .with("smtp_host", smtp.map(|s| s.host.as_str()).unwrap_or(""))
                .with("host", account.imap.host.as_str()),
        }
    }
}

/// Whether two host names belong to the same organization: identical host
/// names, or identical non-empty organizational domains. IP literals (IPv4 and
/// IPv6) have no organizational domain, so two distinct IP addresses never
/// match (preventing `192.168.0.1` and `203.0.0.1` from sharing `"0.1"`).
pub fn same_organization_with(a: &str, b: &str, organizational_domain: fn(&str) -> String) -> bool {
    let a = a.trim().trim_end_matches('.').to_ascii_lowercase();
    let b = b.trim().trim_end_matches('.').to_ascii_lowercase();
    if a.is_empty() || b.is_empty() {
        return false;
    }
    if a == b {
        return true;
    }
    fn strip_brackets(s: &str) -> &str {
        s.strip_prefix('[').and_then(|s| s.strip_suffix(']')).unwrap_or(s)
    }
    if strip_brackets(&a).parse::<std::net::IpAddr>().is_ok() || strip_brackets(&b).parse::<std::net::IpAddr>().is_ok() {
        return false;
    }
    let oa = organizational_domain(&a);
    let ob = organizational_domain(&b);
    !oa.is_empty() && oa == ob
}

/// Whether the core could log in to the account: a secret is stored, for
/// the server the file names. Reads no secret, asks nothing: used at each
/// reading of the file to show the state of the accounts.
pub fn check(secrets: &dyn Secrets, key: &str, account: &AccountConfig) -> Result<(), Refusal> {
    if account.auth == AuthMethod::Oauth2 {
        // OAuth2 accounts never allow a custom CA file: an attacker editing
        // `accounts.toml` must not be able to inject a rogue root CA.
        if crate::oauth2::provider_for_imap(&account.imap.host).is_none() || account.imap.ca_file.is_some() {
            return Err(Refusal::OauthUnknownServer { host: account.imap.host.clone() });
        }
        let stored = secrets.imap_binding(key).map_err(Refusal::Unavailable)?.ok_or(Refusal::OauthMissing)?;
        if stored.kind == Some(SecretKind::Password) {
            return Err(Refusal::OauthMissing);
        }
        if !stored.matches(account) {
            return Err(Refusal::ServerChanged { stored });
        }
        return Ok(());
    }
    let stored = secrets.imap_binding(key).map_err(Refusal::Unavailable)?.ok_or(Refusal::Missing)?;
    if stored.kind == Some(SecretKind::Oauth2) {
        return Err(Refusal::Missing);
    }
    if !stored.matches(account) {
        return Err(Refusal::ServerChanged { stored });
    }
    Ok(())
}

/// The IMAP password of an account, if the core may send it to the server
/// named in the file. Every login goes through this function. The binding
/// is checked again on the item read, not on an earlier [`check`]: the
/// file may have changed in between.
pub fn imap_password(secrets: &dyn Secrets, key: &str, account: &AccountConfig) -> Result<SecretString, Refusal> {
    if account.auth == AuthMethod::Oauth2 {
        // The token path is used instead (`crate::oauth2`); this guard
        // keeps the JSON entry from ever being sent as a password.
        return Err(Refusal::OauthMissing);
    }
    let credential = secrets.imap(key).map_err(Refusal::Unavailable)?.ok_or(Refusal::Missing)?;
    if credential.binding.kind == Some(SecretKind::Oauth2) {
        return Err(Refusal::Missing);
    }
    // Defense-in-depth for legacy Keychain items written before `kind` existed:
    // never send a JSON OAuth2 bundle (holding a refresh_token) as a password.
    if serde_json::from_str::<StoredOauth>(credential.secret.expose()).is_ok() {
        return Err(Refusal::Missing);
    }
    if !credential.binding.matches(account) {
        return Err(Refusal::ServerChanged { stored: credential.binding });
    }
    Ok(credential.secret)
}

/// The SMTP password of an account (`reponse.md`, section 7, "SMTP"): the
/// one saved apart for the SMTP server (`smtp:<key>`), if any, checked
/// against the server the file names now; else the IMAP password, but only
/// when the SMTP server is of the same provider as the IMAP server (the
/// same host, or the same organizational domain: `smtp.gmail.com` and
/// `imap.gmail.com`). Without that rule, a file changed to point `[smtp]`
/// elsewhere would send the IMAP password to that server.
///
/// Rust note: `fn(&str) -> String` is a plain function pointer: the
/// caller passes the rule that computes an organizational domain (the
/// public suffix list lives in `nm-store`), which keeps this file free of it.
pub fn smtp_password(
    secrets: &dyn Secrets,
    key: &str,
    account: &AccountConfig,
    organizational_domain: fn(&str) -> String,
) -> Result<SecretString, Refusal> {
    if account.auth == AuthMethod::Oauth2 {
        return Err(Refusal::OauthMissing);
    }
    let smtp = account.smtp.as_ref().ok_or(Refusal::NoSmtp)?;
    if let Some(c) = secrets.smtp(key).map_err(Refusal::Unavailable)? {
        let expected_ca = smtp.ca_file.as_ref().map(|p| p.to_string_lossy());
        if !(c.binding.host.eq_ignore_ascii_case(&smtp.host)
            && c.binding.username == smtp.username
            && c.binding.ca_file.as_deref() == expected_ca.as_deref())
        {
            return Err(Refusal::SmtpServerChanged { stored: c.binding });
        }
        return Ok(c.secret);
    }
    // Never reuse the IMAP password for an SMTP server with a different custom
    // CA file (which could otherwise MITM the IMAP password).
    let same = same_organization_with(&smtp.host, &account.imap.host, organizational_domain)
        && smtp.ca_file == account.imap.ca_file;
    if !same {
        return Err(Refusal::SmtpPasswordNeeded);
    }
    imap_password(secrets, key, account)
}

/// The binding of the SMTP password of an account: its SMTP server.
pub fn smtp_binding(account: &AccountConfig) -> Option<Binding> {
    account.smtp.as_ref().map(|s| Binding::with_ca_file(&s.host, &s.username, s.ca_file.as_deref()))
}

/// The OAuth2 entry of an account, if the core may renew with it. The
/// server is checked against the compiled table first: a token is never
/// requested for, or sent to, a host outside it (`oauth2.md`, section 7).
/// The binding is checked again on the item read: the file may have
/// changed in between.
pub fn oauth_credential(secrets: &dyn Secrets, key: &str, account: &AccountConfig) -> Result<Option<OauthCredential>, Refusal> {
    if crate::oauth2::provider_for_imap(&account.imap.host).is_none() || account.imap.ca_file.is_some() {
        return Err(Refusal::OauthUnknownServer { host: account.imap.host.clone() });
    }
    let Some(c) = secrets.oauth(key).map_err(Refusal::Unavailable)? else { return Ok(None) };
    if c.binding.kind == Some(SecretKind::Password) {
        return Ok(None);
    }
    if !c.binding.matches(account) {
        return Err(Refusal::ServerChanged { stored: c.binding });
    }
    Ok(Some(c))
}

/// Shared slot for `imap:<key>` in [`MemorySecrets`]: mirrors the macOS
/// Keychain, where IMAP passwords and OAuth2 credentials occupy the same item.
#[derive(Clone)]
enum ImapEntry {
    Password(Credential),
    Oauth(OauthCredential),
}

/// Secrets in memory, for tests: the same behavior as the Keychain, without
/// touching it.
#[derive(Default)]
pub struct MemorySecrets {
    imap: Mutex<BTreeMap<String, ImapEntry>>,
    smtp: Mutex<BTreeMap<String, Credential>>,
    ai: Mutex<BTreeMap<String, (SecretString, Option<String>)>>,
}

impl Secrets for MemorySecrets {
    fn imap_binding(&self, key: &str) -> Result<Option<Binding>, String> {
        Ok(self.imap.lock().unwrap().get(key).map(|entry| match entry {
            ImapEntry::Password(c) => Binding { kind: Some(SecretKind::Password), ..c.binding.clone() },
            ImapEntry::Oauth(c) => Binding { kind: Some(SecretKind::Oauth2), ..c.binding.clone() },
        }))
    }

    fn imap(&self, key: &str) -> Result<Option<Credential>, String> {
        Ok(match self.imap.lock().unwrap().get(key) {
            Some(ImapEntry::Password(c)) => Some(Credential {
                binding: Binding { kind: Some(SecretKind::Password), ..c.binding.clone() },
                secret: c.secret.clone(),
            }),
            _ => None,
        })
    }

    fn set_imap(&self, key: &str, credential: &Credential) -> Result<(), String> {
        let mut c = credential.clone();
        c.binding.kind = Some(SecretKind::Password);
        self.imap.lock().unwrap().insert(key.to_string(), ImapEntry::Password(c));
        Ok(())
    }

    fn remove_imap(&self, key: &str) -> Result<(), String> {
        self.imap.lock().unwrap().remove(key);
        Ok(())
    }

    fn smtp(&self, key: &str) -> Result<Option<Credential>, String> {
        Ok(self.smtp.lock().unwrap().get(key).cloned())
    }

    fn set_smtp(&self, key: &str, credential: &Credential) -> Result<(), String> {
        let mut c = credential.clone();
        c.binding.kind = Some(SecretKind::Password);
        self.smtp.lock().unwrap().insert(key.to_string(), c);
        Ok(())
    }

    fn remove_smtp(&self, key: &str) -> Result<(), String> {
        self.smtp.lock().unwrap().remove(key);
        Ok(())
    }

    fn oauth(&self, key: &str) -> Result<Option<OauthCredential>, String> {
        Ok(match self.imap.lock().unwrap().get(key) {
            Some(ImapEntry::Oauth(c)) => Some(OauthCredential {
                binding: Binding { kind: Some(SecretKind::Oauth2), ..c.binding.clone() },
                ..c.clone()
            }),
            _ => None,
        })
    }

    fn set_oauth(&self, key: &str, credential: &OauthCredential) -> Result<(), String> {
        let mut c = credential.clone();
        c.binding.kind = Some(SecretKind::Oauth2);
        self.imap.lock().unwrap().insert(key.to_string(), ImapEntry::Oauth(c));
        Ok(())
    }

    fn ai_key_hint(&self, provider: &str) -> Result<Option<String>, String> {
        Ok(self.ai.lock().unwrap().get(provider).map(|(k, _)| ai_key_hint_of(k.expose())))
    }

    fn ai_key_host(&self, provider: &str) -> Result<Option<String>, String> {
        Ok(self.ai.lock().unwrap().get(provider).and_then(|(_, h)| h.clone()))
    }

    fn ai_key(&self, provider: &str) -> Result<Option<SecretString>, String> {
        Ok(self.ai.lock().unwrap().get(provider).map(|(k, _)| k.clone()))
    }

    fn set_ai_key(&self, provider: &str, key: &SecretString) -> Result<(), String> {
        self.set_ai_key_for_host(provider, key, None)
    }

    fn set_ai_key_for_host(&self, provider: &str, key: &SecretString, host: Option<&str>) -> Result<(), String> {
        self.ai.lock().unwrap().insert(provider.to_string(), (key.clone(), host.map(str::to_ascii_lowercase)));
        Ok(())
    }

    fn remove_ai_key(&self, provider: &str) -> Result<(), String> {
        self.ai.lock().unwrap().remove(provider);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_organization_rejects_different_ips_and_empty_hosts() {
        let org = nm_store::auth::organizational_domain;
        assert!(same_organization_with("imap.gmail.com", "smtp.gmail.com", org));
        assert!(same_organization_with("127.0.0.1", "127.0.0.1", org));
        assert!(!same_organization_with("192.168.0.1", "203.0.0.1", org), "distinct IPv4s must not share 0.1");
        assert!(!same_organization_with("::1", "fe80::1", org));
        assert!(!same_organization_with("", ".", org));
        assert!(!same_organization_with("", "", org));
    }

    #[test]
    fn ca_file_is_bound_and_forbidden_for_oauth2() {
        let text = "[accounts.a]\nemail = \"a@example.com\"\n[accounts.a.imap]\nhost = \"imap.example.com\"\nusername = \"a@example.com\"\nca_file = \"/tmp/rogue.pem\"\n";
        let acc = &crate::config::parse_accounts(text).unwrap()["a"];
        let secrets = MemorySecrets::default();
        secrets.set_imap("a", &Credential { binding: Binding::new("imap.example.com", "a@example.com"), secret: SecretString::new("pw") }).unwrap();
        assert!(matches!(check(&secrets, "a", acc), Err(Refusal::ServerChanged { .. })));
        assert!(matches!(imap_password(&secrets, "a", acc), Err(Refusal::ServerChanged { .. })));

        // OAuth2 rejects custom ca_file outright.
        let oauth_text = "[accounts.m]\nemail = \"a@outlook.com\"\nauth = \"oauth2\"\n[accounts.m.imap]\nhost = \"outlook.office365.com\"\nusername = \"a@outlook.com\"\nca_file = \"/tmp/rogue.pem\"\n";
        let m = &crate::config::parse_accounts(oauth_text).unwrap()["m"];
        assert!(matches!(check(&secrets, "m", m), Err(Refusal::OauthUnknownServer { .. })));
        assert!(matches!(oauth_credential(&secrets, "m", m), Err(Refusal::OauthUnknownServer { .. })));
    }

    #[test]
    fn oauth2_entry_never_leaks_as_imap_password() {
        let secrets = MemorySecrets::default();
        secrets
            .set_oauth(
                "m",
                &OauthCredential {
                    binding: Binding::new("outlook.office365.com", "a@outlook.com"),
                    refresh_token: SecretString::new("RT-secret"),
                    provider: "microsoft".into(),
                    client_id: "cid".into(),
                    tenant: None,
                    user_id: None,
                    email: "a@outlook.com".into(),
                },
            )
            .unwrap();
        // Account toggled from oauth2 -> password in accounts.toml.
        let pw_text = "[accounts.m]\nemail = \"a@outlook.com\"\nauth = \"password\"\n[accounts.m.imap]\nhost = \"outlook.office365.com\"\nusername = \"a@outlook.com\"\n";
        let acc = &crate::config::parse_accounts(pw_text).unwrap()["m"];
        assert_eq!(check(&secrets, "m", acc), Err(Refusal::Missing));
        assert_eq!(imap_password(&secrets, "m", acc), Err(Refusal::Missing));
        // MemorySecrets shares one slot like Keychain: remove_imap removes OAuth too.
        secrets.remove_imap("m").unwrap();
        assert!(secrets.oauth("m").unwrap().is_none());
        assert!(secrets.imap_binding("m").unwrap().is_none());
    }
}
