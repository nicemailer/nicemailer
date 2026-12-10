//! The macOS Keychain as the store of secrets ([`Secrets`]).
//!
//! # One item per account
//!
//! A *generic password* item of the login keychain:
//!
//! | Attribute | Value |
//! | --- | --- |
//! | service | `NiceMailer` |
//! | account | `imap:<key>` (the key of `[accounts.<key>]`) |
//! | label | `NiceMailer: <key> (IMAP)`, what Keychain Access shows |
//! | comment | `{"host": "…", "username": "…"}`: the server it was saved for |
//! | data | the password, UTF-8 |
//!
//! The binding to the server is in the comment, an attribute: the Keychain
//! gives attributes to anyone without asking, while the data needs the
//! item's permission (see `secrets.rs`, "Two reads").
//!
//! # Who may read the password
//!
//! An item of the file keychain has an access list: the application that
//! created it reads it without any dialog, any other one needs the user's
//! permission. macOS recognizes the application by its code signature.
//! The core creates the items itself (the CLI and the app send it the
//! password), so the core, and only it, reads them.
//!
//! A Rust binary is signed by the linker with a signature of its own
//! content ("ad hoc"): every rebuild is a new application for the Keychain.
//! In development, `make core` therefore signs the core with an Apple
//! Development certificate (`scripts/sign-core.sh`). Its Team ID matters:
//! besides the access list, an item of the login keychain has a
//! *partition* made from the signature of its creator, `teamid:<team>`
//! for a signature with a Team ID, the same from one build to the next,
//! but `cdhash:<hash of the binary>` for one without (a self-signed
//! certificate), which the next build does not match
//! (`docs/configuration.md`, "Passwords"). The shipped core is signed by
//! the developer ID of the same team, which plays the same role.
//!
//! The access list names the creator by its *designated requirement*, a
//! rule of its signature. `sign-core.sh` writes one that names only the
//! identifier `eu.nicemailer.core` and the team: the default one names the
//! kind of certificate (Apple Development or Developer ID), which made a
//! release refuse the passwords saved by a development build, and the
//! reverse.
//!
//! # Never a dialog
//!
//! The core runs in the background: a Keychain dialog would appear out of
//! nowhere and block the thread that asked, with the core's locks held.
//! [`never_prompt`] turns them off for the whole process at start, so an
//! access that would need one fails instead, and the account's error says
//! why.

use core_foundation::array::CFArray;
use core_foundation::base::{CFType, TCFType};
use core_foundation::data::CFData;
use core_foundation::dictionary::CFDictionary;
use core_foundation::string::CFString;
use security_framework::base::Error;
use security_framework::item::{ItemAddOptions, ItemAddValue, ItemClass, ItemSearchOptions, Location, SearchResult};
use security_framework::os::macos::keychain::SecKeychain;
use security_framework_sys::item::{
    kSecAttrAccount, kSecAttrComment, kSecAttrLabel, kSecAttrService, kSecClass, kSecClassGenericPassword, kSecMatchSearchList, kSecValueData,
};
use security_framework_sys::keychain_item::SecItemUpdate;

use crate::config::SecretString;
use crate::secrets::{Binding, Credential, OauthCredential, SecretKind, Secrets, StoredOauth};

const SERVICE: &str = "NiceMailer";

// Status codes of the Security framework (`SecBase.h`).
/// errSecItemNotFound.
const NOT_FOUND: i32 = -25300;
/// errSecDuplicateItem.
const DUPLICATE: i32 = -25299;
/// errSecAuthFailed: the access list refused, and no dialog was allowed.
const AUTH_FAILED: i32 = -25293;
/// errSecInteractionNotAllowed: a dialog was needed (locked keychain…).
const INTERACTION_NOT_ALLOWED: i32 = -25308;

/// Turns the Keychain's dialogs off for the whole process, for good.
///
/// Rust note: `disable_user_interaction` returns a guard that turns them
/// back on when dropped (`Drop`). `std::mem::forget` drops nothing and
/// runs no destructor: the guard is never dropped, so the setting stays.
pub fn never_prompt() -> Result<(), String> {
    let guard = SecKeychain::disable_user_interaction().map_err(|e| e.to_string())?;
    std::mem::forget(guard);
    Ok(())
}

/// The secrets of the accounts in a keychain: the login keychain, or a
/// keychain file of its own (tests, a separate development keychain).
pub struct Keychain {
    /// `None`: the default keychain, the login keychain.
    file: Option<SecKeychain>,
}

impl Keychain {
    /// The login keychain.
    pub fn login() -> Keychain {
        Keychain { file: None }
    }

    /// A keychain file, which must exist and be unlocked
    /// (`security create-keychain`, `security unlock-keychain`).
    pub fn file(path: &std::path::Path) -> Result<Keychain, String> {
        let kc = SecKeychain::open(path).map_err(|e| format!("keychain {}: {e}", path.display()))?;
        Ok(Keychain { file: Some(kc) })
    }

    /// The account name of an item: `imap:<key>`, or `smtp:<key>` for the
    /// SMTP password saved apart (`reponse.md`, section 7).
    fn account(proto: Proto, key: &str) -> String {
        format!("{}:{key}", proto.prefix())
    }

    /// A search for the item of `key`.
    fn search(&self, proto: Proto, key: &str) -> ItemSearchOptions {
        let mut s = ItemSearchOptions::new();
        s.class(ItemClass::generic_password()).service(SERVICE).account(&Self::account(proto, key));
        if let Some(kc) = &self.file {
            s.keychains(std::slice::from_ref(kc));
        }
        s
    }

    /// The attributes (and the data, if `data`) of the item of `key`, as
    /// strings by attribute name (`icmt` comment, `v_Data` data).
    fn find(&self, proto: Proto, key: &str, data: bool) -> Result<Option<std::collections::HashMap<String, String>>, String> {
        let mut s = self.search(proto, key);
        s.load_attributes(true).load_data(data);
        match s.search() {
            Ok(items) => Ok(items.first().and_then(SearchResult::simplify_dict)),
            Err(e) if e.code() == NOT_FOUND => Ok(None),
            Err(e) => Err(describe(proto, e)),
        }
    }
}

/// The comment holding the server: `{"host": …, "username": …, "kind": …, "ca_file": …}`.
fn binding_of(attrs: &std::collections::HashMap<String, String>) -> Result<Binding, String> {
    let comment = attrs.get("icmt").ok_or("Keychain item without its server: save the password again")?;
    let v: serde_json::Value = serde_json::from_str(comment).map_err(|_| "Keychain item with an unreadable server: save the password again")?;
    let kind = match v["kind"].as_str() {
        Some("password") => Some(SecretKind::Password),
        Some("oauth2") => Some(SecretKind::Oauth2),
        _ => None,
    };
    let ca_file = v["ca_file"].as_str().map(str::to_string);
    match (v["host"].as_str(), v["username"].as_str()) {
        (Some(h), Some(u)) => Ok(Binding { host: h.to_string(), username: u.to_string(), ca_file, kind }),
        _ => Err("Keychain item with an unreadable server: save the password again".into()),
    }
}

fn binding_comment(binding: &Binding, kind: SecretKind) -> String {
    let kind_str = match kind {
        SecretKind::Password => "password",
        SecretKind::Oauth2 => "oauth2",
    };
    let mut obj = serde_json::json!({
        "host": binding.host,
        "username": binding.username,
        "kind": kind_str,
    });
    if let Some(ca) = &binding.ca_file {
        obj["ca_file"] = serde_json::json!(ca);
    }
    obj.to_string()
}

/// A message for the user about a failure of the Keychain.
fn describe(proto: Proto, e: Error) -> String {
    match e.code() {
        AUTH_FAILED | INTERACTION_NOT_ALLOWED => match proto {
            Proto::Ai => "the Keychain refused the API key of this provider: it is locked, \
                 or the key was saved by another build of the core (sign it with an Apple Development certificate, \
                 see docs/configuration.md, \"Passwords\", then save the key again)"
                .into(),
            Proto::Imap | Proto::Smtp => "the Keychain refused the password of this account: it is locked, \
                 or the password was saved by another build of the core (sign it with an Apple Development certificate, \
                 see docs/configuration.md, \"Passwords\", then save the password again)"
                .into(),
        },
        _ => format!("Keychain: {e}"),
    }
}

/// Which password of an account an item holds.
#[derive(Debug, Clone, Copy)]
enum Proto {
    Imap,
    Smtp,
    /// The API key of an AI provider, `ai:<provider>` (`ia.md`, section 3).
    Ai,
}

impl Proto {
    fn prefix(self) -> &'static str {
        match self {
            Proto::Imap => "imap",
            Proto::Smtp => "smtp",
            Proto::Ai => "ai",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Proto::Imap => "IMAP",
            Proto::Smtp => "SMTP",
            Proto::Ai => "API key",
        }
    }
}

impl Keychain {
    fn remove(&self, proto: Proto, key: &str) -> Result<(), String> {
        match self.search(proto, key).delete() {
            Ok(()) => Ok(()),
            Err(e) if e.code() == NOT_FOUND => Ok(()),
            Err(e) => Err(describe(proto, e)),
        }
    }

    fn get(&self, proto: Proto, key: &str) -> Result<Option<Credential>, String> {
        let Some(attrs) = self.find(proto, key, true)? else { return Ok(None) };
        let binding = binding_of(&attrs)?;
        if matches!(proto, Proto::Imap) && binding.kind == Some(SecretKind::Oauth2) {
            return Ok(None);
        }
        let secret = attrs.get("v_Data").ok_or("Keychain item without a password: save it again")?;
        if matches!(proto, Proto::Imap) && serde_json::from_str::<StoredOauth>(secret).is_ok() {
            return Ok(None);
        }
        Ok(Some(Credential { binding, secret: SecretString::new(secret.clone()) }))
    }

    fn set(&self, proto: Proto, key: &str, credential: &Credential) -> Result<(), String> {
        let comment = binding_comment(&credential.binding, SecretKind::Password);
        let data = CFData::from_buffer(credential.secret.expose().as_bytes());
        self.add_item(proto, key, comment, data)
    }

    /// The OAuth2 entry, stored as JSON in the `imap:<key>` item's data, in
    /// place of a password (`specifications/oauth2.md`, section 6). The
    /// binding stays in the item's comment, as for a password, so the
    /// same rule applies: another host or user name in the file refuses
    /// the login until the user signs in again.
    fn get_oauth(&self, key: &str) -> Result<Option<OauthCredential>, String> {
        let Some(attrs) = self.find(Proto::Imap, key, true)? else { return Ok(None) };
        let binding = binding_of(&attrs)?;
        if binding.kind == Some(SecretKind::Password) {
            return Ok(None);
        }
        let data = attrs.get("v_Data").ok_or("Keychain item without data: sign in again")?;
        let Ok(stored) = serde_json::from_str::<StoredOauth>(data) else {
            // A legacy password item without `"kind"`: treat as missing OAuth2
            // so the caller asks the user to sign in (`OAUTH_REAUTH_NEEDED`).
            return Ok(None);
        };
        Ok(Some(OauthCredential::from_stored(binding, stored)))
    }

    fn set_oauth(&self, key: &str, credential: &OauthCredential) -> Result<(), String> {
        let comment = binding_comment(&credential.binding, SecretKind::Oauth2);
        let data = CFData::from_buffer(serde_json::to_string(&credential.to_stored()).map_err(|e| e.to_string())?.as_bytes());
        self.add_item(Proto::Imap, key, comment, data)
    }

    /// Adds a new item, or updates an existing item atomically in place via
    /// `SecItemUpdate` (never delete-then-add, which could lose an existing
    /// secret or create a transient `Missing` window during token rotation).
    fn add_item(&self, proto: Proto, key: &str, comment: String, data: CFData) -> Result<(), String> {
        let account = Self::account(proto, key);
        let label = format!("NiceMailer: {key} ({})", proto.label());
        let mut add = ItemAddOptions::new(ItemAddValue::Data { class: ItemClass::generic_password(), data: data.clone() });
        add.set_service(SERVICE)
            .set_account_name(&account)
            .set_label(&label)
            .set_comment(&comment);
        add.set_location(match &self.file {
            Some(kc) => Location::FileKeychain(kc.clone()),
            None => Location::DefaultFileKeychain,
        });
        match add.add() {
            Ok(()) => Ok(()),
            Err(e) if e.code() == DUPLICATE => {
                // Verify our ACL can read the existing item before updating it
                // in place: on macOS file keychains, `SecItemUpdate` can
                // overwrite an item created by another build while keeping
                // that build's ACL (leaving the updated secret unreadable).
                self.find(proto, key, true)?;
                self.update_item(proto, &account, &label, &comment, data)
            }
            Err(e) => Err(describe(proto, e)),
        }
    }

    /// Atomically updates an existing Keychain item's label, comment and data
    /// via `SecItemUpdate`. If the item was created by another build/app,
    /// macOS refuses the update with `AUTH_FAILED`/`INTERACTION_NOT_ALLOWED`
    /// while leaving the existing item intact.
    fn update_item(&self, proto: Proto, account: &str, label: &str, comment: &str, data: CFData) -> Result<(), String> {
        // SAFETY: the `kSec*` symbols are valid immutable Core Foundation
        // `CFStringRef` constants provided by Security.framework, and
        // `wrap_under_get_rule` retains them properly.
        unsafe {
            let mut query_pairs: Vec<(CFString, CFType)> = vec![
                (CFString::wrap_under_get_rule(kSecClass), CFString::wrap_under_get_rule(kSecClassGenericPassword).as_CFType()),
                (CFString::wrap_under_get_rule(kSecAttrService), CFString::new(SERVICE).as_CFType()),
                (CFString::wrap_under_get_rule(kSecAttrAccount), CFString::new(account).as_CFType()),
            ];
            if let Some(kc) = &self.file {
                let list = CFArray::from_CFTypes(&[kc.clone()]);
                query_pairs.push((CFString::wrap_under_get_rule(kSecMatchSearchList), list.as_CFType()));
            }
            let query = CFDictionary::from_CFType_pairs(&query_pairs);
            let update_pairs: Vec<(CFString, CFType)> = vec![
                (CFString::wrap_under_get_rule(kSecAttrLabel), CFString::new(label).as_CFType()),
                (CFString::wrap_under_get_rule(kSecAttrComment), CFString::new(comment).as_CFType()),
                (CFString::wrap_under_get_rule(kSecValueData), data.as_CFType()),
            ];
            let update = CFDictionary::from_CFType_pairs(&update_pairs);
            let status = SecItemUpdate(query.as_concrete_TypeRef(), update.as_concrete_TypeRef());
            if status == 0 {
                Ok(())
            } else {
                Err(describe(proto, Error::from_code(status)))
            }
        }
    }
}

impl Secrets for Keychain {
    fn remove_imap(&self, key: &str) -> Result<(), String> {
        self.remove(Proto::Imap, key)
    }

    fn imap_binding(&self, key: &str) -> Result<Option<Binding>, String> {
        self.find(Proto::Imap, key, false)?.map(|a| binding_of(&a)).transpose()
    }

    fn imap(&self, key: &str) -> Result<Option<Credential>, String> {
        self.get(Proto::Imap, key)
    }

    fn set_imap(&self, key: &str, credential: &Credential) -> Result<(), String> {
        self.set(Proto::Imap, key, credential)
    }

    fn smtp(&self, key: &str) -> Result<Option<Credential>, String> {
        self.get(Proto::Smtp, key)
    }

    fn set_smtp(&self, key: &str, credential: &Credential) -> Result<(), String> {
        self.set(Proto::Smtp, key, credential)
    }

    fn remove_smtp(&self, key: &str) -> Result<(), String> {
        self.remove(Proto::Smtp, key)
    }

    fn oauth(&self, key: &str) -> Result<Option<OauthCredential>, String> {
        self.get_oauth(key)
    }

    fn set_oauth(&self, key: &str, credential: &OauthCredential) -> Result<(), String> {
        self.set_oauth(key, credential)
    }

    /// The hint is in the item's comment (`{"hint": "a1b2"}`), read with
    /// the attributes only: `ai_status` asks for it each time the Settings
    /// show, and the key itself is never read for that.
    fn ai_key_hint(&self, provider: &str) -> Result<Option<String>, String> {
        let Some(attrs) = self.find(Proto::Ai, provider, false)? else { return Ok(None) };
        let hint = attrs
            .get("icmt")
            .and_then(|c| serde_json::from_str::<serde_json::Value>(c).ok())
            .and_then(|v| v["hint"].as_str().map(str::to_string))
            .unwrap_or_default();
        Ok(Some(hint))
    }

    fn ai_key_host(&self, provider: &str) -> Result<Option<String>, String> {
        let Some(attrs) = self.find(Proto::Ai, provider, false)? else { return Ok(None) };
        let Some(comment) = attrs.get("icmt") else { return Ok(None) };
        let v: serde_json::Value = serde_json::from_str(comment).unwrap_or(serde_json::Value::Null);
        Ok(v["host"].as_str().map(str::to_string))
    }

    fn ai_key(&self, provider: &str) -> Result<Option<SecretString>, String> {
        let Some(attrs) = self.find(Proto::Ai, provider, true)? else { return Ok(None) };
        let key = attrs.get("v_Data").ok_or("Keychain item without a key: save the key again")?;
        Ok(Some(SecretString::new(key.clone())))
    }

    /// A generic password item, not synchronizable: the key stays on this
    /// Mac, as the IMAP passwords (`ia.md`, section 3, "Clés et adresses").
    fn set_ai_key(&self, provider: &str, key: &SecretString) -> Result<(), String> {
        self.set_ai_key_for_host(provider, key, None)
    }

    fn set_ai_key_for_host(&self, provider: &str, key: &SecretString, host: Option<&str>) -> Result<(), String> {
        let mut obj = serde_json::json!({ "hint": crate::secrets::ai_key_hint_of(key.expose()) });
        if let Some(h) = host {
            obj["host"] = serde_json::json!(h.to_ascii_lowercase());
        }
        self.add_item(Proto::Ai, provider, obj.to_string(), CFData::from_buffer(key.expose().as_bytes()))
    }

    fn remove_ai_key(&self, provider: &str) -> Result<(), String> {
        self.remove(Proto::Ai, provider)
    }
}
