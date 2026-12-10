//! The real Keychain (`keychain.rs`), on a throwaway keychain file: these
//! tests never touch the login keychain, and never show a dialog
//! (`never_prompt`).

use std::path::{Path, PathBuf};
use std::process::Command;

use nm_engine::config::SecretString;
use nm_engine::keychain::{Keychain, never_prompt};
use nm_engine::secrets::{Binding, Credential, Secrets};

/// A new, unlocked keychain file in a temporary directory. `security
/// create-keychain` does not add it to the user's search list, so nothing
/// else on the machine sees it.
fn throwaway() -> (tempfile::TempDir, PathBuf) {
    never_prompt().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.keychain-db");
    security(&["create-keychain", "-p", "test", path.to_str().unwrap()]);
    security(&["unlock-keychain", "-p", "test", path.to_str().unwrap()]);
    (dir, path)
}

fn security(args: &[&str]) {
    let out = Command::new("/usr/bin/security").args(args).output().unwrap();
    assert!(out.status.success(), "security {args:?}: {}", String::from_utf8_lossy(&out.stderr));
}

fn credential(host: &str, password: &str) -> Credential {
    Credential { binding: Binding::new(host, "me@example.com"), secret: SecretString::new(password) }
}

fn keychain(path: &Path) -> Keychain {
    Keychain::file(path).unwrap()
}

#[test]
fn a_saved_password_is_read_back_with_its_server() {
    let (_dir, path) = throwaway();
    let kc = keychain(&path);
    assert_eq!(kc.imap_binding("perso").unwrap(), None);
    assert_eq!(kc.imap("perso").unwrap(), None);
    kc.set_imap("perso", &credential("imap.example.com", "pâss wörd")).unwrap();
    let binding = kc.imap_binding("perso").unwrap().unwrap();
    assert_eq!(binding.host, "imap.example.com");
    assert_eq!(binding.username, "me@example.com");
    let c = kc.imap("perso").unwrap().unwrap();
    assert_eq!(c.secret.expose(), "pâss wörd", "UTF-8 and spaces kept");
    // Another account has nothing.
    assert_eq!(kc.imap("pro").unwrap(), None);
}

#[test]
fn saving_again_replaces_the_password_and_the_server() {
    let (_dir, path) = throwaway();
    let kc = keychain(&path);
    kc.set_imap("perso", &credential("imap.example.com", "one")).unwrap();
    kc.set_imap("perso", &credential("imap.new.example", "two")).unwrap();
    let c = kc.imap("perso").unwrap().unwrap();
    assert_eq!(c.secret.expose(), "two");
    assert_eq!(c.binding.host, "imap.new.example");
}

#[test]
fn the_item_is_readable_in_keychain_access() {
    // What a user sees: the label and the server, never needed to guess.
    let (_dir, path) = throwaway();
    keychain(&path).set_imap("perso", &credential("imap.example.com", "pw")).unwrap();
    let out = Command::new("/usr/bin/security")
        .args(["find-generic-password", "-s", "NiceMailer", "-a", "imap:perso", path.to_str().unwrap()])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("NiceMailer: perso (IMAP)"), "{text}");
    assert!(text.contains("imap.example.com"), "{text}");
    assert!(!text.contains("\"pw\""), "the password is not printed without -w");
}

#[test]
fn another_application_gets_the_server_but_not_the_password() {
    // An item saved by another program (here the `security` tool) is
    // readable by the core only with a permission it may not ask for: the
    // server is still given, the password is refused with a message.
    let (_dir, path) = throwaway();
    security(&[
        "add-generic-password", "-s", "NiceMailer", "-a", "imap:perso", "-j",
        r#"{"host":"imap.example.com","username":"me@example.com"}"#, "-w", "pw", path.to_str().unwrap(),
    ]);
    let kc = keychain(&path);
    assert_eq!(kc.imap_binding("perso").unwrap().unwrap().host, "imap.example.com");
    let err = kc.imap("perso").unwrap_err();
    assert!(err.contains("Apple Development"), "{err}");
    // And it cannot be replaced either: deleting it needs the same
    // permission.
    assert!(kc.set_imap("perso", &credential("imap.example.com", "new")).is_err());
}

#[test]
fn a_locked_keychain_refuses_without_a_dialog() {
    let (_dir, path) = throwaway();
    let kc = keychain(&path);
    kc.set_imap("perso", &credential("imap.example.com", "pw")).unwrap();
    security(&["lock-keychain", path.to_str().unwrap()]);
    // The test would hang on a dialog if `never_prompt` did not work.
    let err = kc.imap("perso").unwrap_err();
    assert!(err.contains("locked"), "{err}");
    // The server is still known: the state of the account can be shown
    // while the keychain is locked.
    assert_eq!(kc.imap_binding("perso").unwrap().unwrap().host, "imap.example.com");
}

#[test]
fn a_removed_password_is_gone_and_removing_nothing_is_fine() {
    let (_dir, path) = throwaway();
    let kc = keychain(&path);
    kc.set_imap("perso", &credential("imap.example.com", "pw")).unwrap();
    kc.remove_imap("perso").unwrap();
    assert!(kc.imap_binding("perso").unwrap().is_none());
    kc.remove_imap("perso").unwrap();
}

/// The API key of an AI provider (`ia.md`, section 3, "Clés et adresses"):
/// `ai:<provider>`, read back, replaced, removed; its last four characters
/// are read without the key, from the item's comment.
#[test]
fn an_ai_key_is_saved_per_provider_with_its_hint() {
    let (_dir, path) = throwaway();
    let kc = keychain(&path);
    assert_eq!(kc.ai_key_hint("openai").unwrap(), None);
    kc.set_ai_key("openai", &SecretString::new("sk-example-0000-a1b2")).unwrap();
    assert_eq!(kc.ai_key_hint("openai").unwrap().as_deref(), Some("a1b2"));
    assert_eq!(kc.ai_key("openai").unwrap().unwrap().expose(), "sk-example-0000-a1b2");
    assert_eq!(kc.ai_key("mistral").unwrap(), None, "one key per provider");
    // Replaced, then removed; removing again is not an error.
    kc.set_ai_key("openai", &SecretString::new("sk-example-1111-c3d4")).unwrap();
    assert_eq!(kc.ai_key_hint("openai").unwrap().as_deref(), Some("c3d4"));
    kc.remove_ai_key("openai").unwrap();
    assert_eq!(kc.ai_key("openai").unwrap(), None);
    kc.remove_ai_key("openai").unwrap();
    // What Keychain Access shows: a label that says what it is, the hint,
    // never the key.
    kc.set_ai_key("gemini", &SecretString::new("example-key-9876-wxyz")).unwrap();
    let out = Command::new("/usr/bin/security")
        .args(["find-generic-password", "-s", "NiceMailer", "-a", "ai:gemini", path.to_str().unwrap()])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("NiceMailer: gemini (API key)") && text.contains("wxyz"), "{text}");
    assert!(!text.contains("example-key-9876"), "the key is not printed without -w");
    assert!(!text.contains("\"sync\"<uint32>=0x00000001"), "API keys stay local, never iCloud-synced: {text}");

    // Compatible server keys record the host they were saved for so editing
    // config.toml cannot silently redirect the key to another server.
    kc.set_ai_key_for_host("openai-compatible", &SecretString::new("sk-compat-0000-9999"), Some("LLM.Example")).unwrap();
    assert_eq!(kc.ai_key_hint("openai-compatible").unwrap().as_deref(), Some("9999"));
    assert_eq!(kc.ai_key_host("openai-compatible").unwrap().as_deref(), Some("llm.example"));
}

/// A key shorter than 12 characters shows none of its characters.
#[test]
fn a_short_key_shows_no_hint() {
    assert_eq!(nm_engine::secrets::ai_key_hint_of("short-key"), "");
    assert_eq!(nm_engine::secrets::ai_key_hint_of("sk-éxample-0000-ü1b2"), "ü1b2", "characters, not bytes");
}

#[test]
fn oauth_and_password_items_are_strictly_separated_and_ca_file_is_bound() {
    use nm_engine::secrets::{OauthCredential, SecretKind};

    let (_dir, path) = throwaway();
    let kc = keychain(&path);

    // Custom `ca_file` round-trips in the binding attributes and secret read.
    let mut c = credential("imap.example.com", "pw-1");
    c.binding.ca_file = Some("/tmp/corp-ca.pem".into());
    kc.set_imap("perso", &c).unwrap();
    let b = kc.imap_binding("perso").unwrap().unwrap();
    assert_eq!(b.ca_file.as_deref(), Some("/tmp/corp-ca.pem"));
    assert_eq!(b.kind, Some(SecretKind::Password));
    // A password item is never read back as an OAuth2 credential.
    assert!(kc.oauth("perso").unwrap().is_none());

    // Saving an OAuth2 credential atomically updates the item in place and
    // marks it as OAuth2 so `kc.imap` refuses to hand back the refresh JSON.
    let oc = OauthCredential {
        binding: Binding::new("outlook.office365.com", "me@outlook.com"),
        refresh_token: SecretString::new("RT-top-secret"),
        provider: "microsoft".into(),
        client_id: "cid".into(),
        tenant: Some("tid".into()),
        user_id: Some("uid".into()),
        email: "me@outlook.com".into(),
    };
    kc.set_oauth("perso", &oc).unwrap();
    let b2 = kc.imap_binding("perso").unwrap().unwrap();
    assert_eq!(b2.kind, Some(SecretKind::Oauth2));
    assert_eq!(b2.ca_file, None);
    assert!(kc.imap("perso").unwrap().is_none(), "OAuth2 JSON must never leak via imap()");
    let got = kc.oauth("perso").unwrap().unwrap();
    assert_eq!(got.refresh_token.expose(), "RT-top-secret");

    // Rotating the OAuth2 refresh token updates in place cleanly.
    let mut oc2 = oc;
    oc2.refresh_token = SecretString::new("RT-rotated");
    kc.set_oauth("perso", &oc2).unwrap();
    assert_eq!(kc.oauth("perso").unwrap().unwrap().refresh_token.expose(), "RT-rotated");
}
