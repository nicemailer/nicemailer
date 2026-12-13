//! Reading and validating `config.toml` and `accounts.toml`
//! (`configuration.md`, sections 3, 4 and 12).

use nm_core::FolderRole;
use nm_engine::config::{
    self, AuthMethod, OPT_IN_SWITCHES, Config, Parsed, Problem, Security, accounts_template, changed_keys, config_template, defaults_file,
    flatten, parse,
};

/// The example of `configuration.md`, section 3: `config.toml`...
const SETTINGS: &str = r#"version = 1

[core]
background_sorting = true

[sync]
poll_interval_secs = 300
"#;

/// ...and `accounts.toml`.
const EXAMPLE: &str = r#"version = 1

[accounts.perso]
email = "Prenom@Example.org"
display_name = "Prénom Nom"
auth = "password"
config_sync = false

[accounts.perso.imap]
host = "imap.example.org"
port = 993
security = "tls"
username = "prenom"

[accounts.perso.smtp]
host = "smtp.example.org"
port = 465
security = "tls"
username = "prenom"

[[accounts.perso.identities]]
email = "contact@example.org"
name = "Prénom Nom"
"#;

/// `text` as `config.toml`, without accounts.
fn settings(text: &str) -> Result<Parsed, Problem> {
    parse(text, "")
}

/// `text` as `accounts.toml`, with the default settings.
fn accounts(text: &str) -> Result<Parsed, Problem> {
    parse("", text)
}

/// A `config.toml` expected to be refused, and its problem.
fn refused(text: &str) -> Problem {
    match settings(text) {
        Err(p) => {
            assert_eq!(p.file, "config.toml", "{p}");
            p
        }
        Ok(_) => panic!("expected the file to be refused:\n{text}"),
    }
}

/// An `accounts.toml` expected to be refused, and its problem.
fn refused_accounts(text: &str) -> Problem {
    match accounts(text) {
        Err(p) => {
            assert_eq!(p.file, "accounts.toml", "{p}");
            p
        }
        Ok(_) => panic!("expected the file to be refused:\n{text}"),
    }
}

#[test]
fn an_empty_file_gives_the_defaults() {
    let parsed = parse("", "").unwrap();
    assert_eq!(parsed.config, Config::default());
    assert!(parsed.warnings.is_empty());
    assert!(parsed.config.accounts.is_empty());
}

#[test]
fn a_missing_file_reads_as_none() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(config::read(&dir.path().join("config.toml"), config::CONFIG_FILE).unwrap(), None);
}

#[test]
fn a_file_that_is_not_utf8_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    std::fs::write(&path, [0xff, 0xfe, b'a']).unwrap();
    assert!(config::read(&path, config::CONFIG_FILE).unwrap_err().message.contains("UTF-8"));
}

#[test]
fn the_example_of_the_specification_is_read() {
    let parsed = parse(SETTINGS, EXAMPLE).unwrap();
    assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
    let a = &parsed.config.accounts["perso"];
    // Addresses are lowercased; names are kept as written.
    assert_eq!(a.email, "prenom@example.org");
    assert_eq!(a.display_name.as_deref(), Some("Prénom Nom"));
    assert_eq!(a.auth, AuthMethod::Password);
    assert_eq!(a.imap.host, "imap.example.org");
    assert_eq!(a.imap.port, 993);
    assert_eq!(a.imap.security, Security::Tls);
    assert_eq!(a.imap.username, "prenom");
    assert_eq!(a.smtp.as_ref().unwrap().port, 465);
    assert_eq!(a.identities.len(), 1);
    assert_eq!(a.identities[0].email, "contact@example.org");
    assert_eq!(a.sync.poll_interval_secs, 300);
}

#[test]
fn server_defaults_follow_the_security() {
    let text = r#"
[accounts.a]
email = "me@example.com"
[accounts.a.imap]
host = "IMAP.Example.com"
security = "starttls"
[accounts.a.smtp]
host = "smtp.example.com"
security = "starttls"
"#;
    let a = &accounts(text).unwrap().config.accounts["a"];
    assert_eq!(a.imap.host, "imap.example.com");
    assert_eq!(a.imap.port, 143);
    assert_eq!(a.imap.username, "me@example.com", "the username defaults to the email");
    assert_eq!(a.smtp.as_ref().unwrap().port, 587);

    let tls = accounts("[accounts.a]\nemail = \"me@example.com\"\n[accounts.a.imap]\nhost = \"h\"\n").unwrap();
    assert_eq!(tls.config.accounts["a"].imap.port, 993);
    assert_eq!(tls.config.accounts["a"].imap.security, Security::Tls);
}

#[test]
fn a_syntax_error_gives_its_line() {
    let p = refused("version = 1\n\n[sync]\npoll_interval_secs = = 3\n");
    assert_eq!(p.line, Some(4), "{p}");
}

#[test]
fn a_duplicate_key_is_refused() {
    let p = refused("[sync]\npoll_interval_secs = 60\npoll_interval_secs = 90\n");
    assert_eq!(p.line, Some(3), "{p}");
}

#[test]
fn a_wrong_type_gives_its_line_and_key() {
    let p = refused("version = 1\n[sync]\npoll_interval_secs = \"often\"\n");
    assert_eq!(p.line, Some(3));
    assert_eq!(p.key.as_deref(), Some("sync.poll_interval_secs"));
    assert!(p.message.contains("integer"));
}

#[test]
fn a_value_out_of_range_gives_its_line() {
    let p = refused("[events]\nreplay_buffer = 10000\nclient_queue = 3\n");
    assert_eq!(p.line, Some(3));
    assert_eq!(p.key.as_deref(), Some("events.client_queue"));
    assert!(p.message.contains("between 10 and 100000"), "{p}");
    // Negative numbers too, which must not wrap around.
    let p = refused("[sync]\npoll_interval_secs = -1\n");
    assert_eq!(p.key.as_deref(), Some("sync.poll_interval_secs"));
}

#[test]
fn the_port_must_fit() {
    let p = refused_accounts("[accounts.a]\nemail = \"a@b.c\"\n[accounts.a.imap]\nhost = \"h\"\nport = 70000\n");
    assert_eq!(p.line, Some(5));
    assert_eq!(p.key.as_deref(), Some("accounts.a.imap.port"));
}

#[test]
fn an_unknown_key_is_a_warning_and_the_rest_applies() {
    let text = "version = 1\nfuture_feature = true\n[sync]\npoll_interval_secs = 60\nturbo = 3\n[newer_table]\nx = 1\n";
    let parsed = settings(text).unwrap();
    assert_eq!(parsed.config.sync.poll_interval_secs, 60);
    let keys: Vec<_> = parsed.warnings.iter().map(|w| (w.key.clone().unwrap(), w.line)).collect();
    assert_eq!(
        keys,
        vec![
            ("sync.turbo".to_string(), Some(5)),
            ("future_feature".to_string(), Some(2)),
            ("newer_table".to_string(), Some(6)),
        ]
    );
}

#[test]
fn unknown_keys_inside_accounts_are_warnings() {
    let text = "[accounts.a]\nemail = \"a@b.c\"\nnickname = \"x\"\n[accounts.a.imap]\nhost = \"h\"\ncompress = true\n";
    let parsed = accounts(text).unwrap();
    let keys: Vec<_> = parsed.warnings.iter().map(|w| w.key.clone().unwrap()).collect();
    assert_eq!(keys, vec!["accounts.a.imap.compress", "accounts.a.nickname"]);
}

#[test]
fn an_account_needs_an_email_and_an_imap_server() {
    let p = refused_accounts("version = 1\n[accounts.a]\ndisplay_name = \"A\"\n[accounts.a.imap]\nhost = \"h\"\n");
    assert_eq!(p.key.as_deref(), Some("accounts.a.email"));
    assert_eq!(p.line, Some(2), "on the header of the account");
    let p = refused_accounts("[accounts.a]\nemail = \"a@b.c\"\n");
    assert_eq!(p.key.as_deref(), Some("accounts.a.imap"));
    let p = refused_accounts("[accounts.a]\nemail = \"a@b.c\"\n[accounts.a.imap]\nport = 993\n");
    assert_eq!(p.key.as_deref(), Some("accounts.a.imap.host"));
    let p = refused_accounts("[accounts.a]\nemail = \"not an address\"\n[accounts.a.imap]\nhost = \"h\"\n");
    assert_eq!(p.key.as_deref(), Some("accounts.a.email"));
}

#[test]
fn an_account_key_is_simple() {
    let p = refused_accounts("[accounts.\"mon compte\"]\nemail = \"a@b.c\"\n[accounts.\"mon compte\".imap]\nhost = \"h\"\n");
    assert!(p.message.contains("letters, digits"), "{p}");
}

#[test]
fn an_empty_string_is_refused() {
    let p = refused_accounts("[accounts.a]\nemail = \"a@b.c\"\ndisplay_name = \"  \"\n[accounts.a.imap]\nhost = \"h\"\n");
    assert_eq!(p.key.as_deref(), Some("accounts.a.display_name"));
}

#[test]
fn a_choice_outside_the_list_is_refused() {
    let p = refused_accounts("[accounts.a]\nemail = \"a@b.c\"\n[accounts.a.imap]\nhost = \"h\"\nsecurity = \"ssl\"\n");
    assert_eq!(p.line, Some(5));
    assert!(p.message.contains("tls, starttls, none"), "{p}");
}

#[test]
fn no_encryption_only_on_this_mac() {
    let p = refused_accounts("[accounts.a]\nemail = \"a@b.c\"\n[accounts.a.imap]\nhost = \"imap.example.com\"\nsecurity = \"none\"\n");
    assert_eq!(p.key.as_deref(), Some("accounts.a.imap.security"));
    assert!(p.message.contains("clear text"));
    let ok = accounts("[accounts.a]\nemail = \"a@b.c\"\n[accounts.a.imap]\nhost = \"localhost\"\nsecurity = \"none\"\n").unwrap();
    assert_eq!(ok.config.accounts["a"].imap.port, 143);
}

#[test]
fn a_newer_format_is_refused() {
    let p = refused("version = 2\n");
    assert_eq!(p.line, Some(1));
    assert!(p.message.contains("newer NiceMailer"));
    assert!(settings("version = 0\n").is_err());
}

#[test]
fn an_account_overrides_general_settings() {
    let general = "[sync]\npoll_interval_secs = 120\n[import]\nbatch_size = 500\n";
    let text = r#"
[accounts.a]
email = "a@b.c"
[accounts.a.imap]
host = "h"
[accounts.a.sync]
poll_interval_secs = 60

[accounts.b]
email = "b@b.c"
[accounts.b.imap]
host = "h"
[accounts.b.import]
threshold_total = 10
"#;
    let c = parse(general, text).unwrap().config;
    assert_eq!(c.sync.poll_interval_secs, 120);
    assert_eq!(c.accounts["a"].sync.poll_interval_secs, 60);
    assert_eq!(c.accounts["b"].sync.poll_interval_secs, 120, "inherits the general value");
    // An override starts from the general values: batch_size stays 500.
    assert_eq!(c.accounts["b"].import.threshold_total, 10);
    assert_eq!(c.accounts["b"].import.batch_size, 500);
    assert_eq!(c.accounts["a"].import.batch_size, 500);
}

#[test]
fn identities_as_tables_or_inline() {
    let tables = "[accounts.a]\nemail = \"a@b.c\"\n[accounts.a.imap]\nhost = \"h\"\n\
                  [[accounts.a.identities]]\nemail = \"X@b.c\"\n[[accounts.a.identities]]\nemail = \"y@b.c\"\nname = \"Y\"\n";
    let inline = "[accounts.a]\nemail = \"a@b.c\"\nidentities = [{ email = \"X@b.c\" }, { email = \"y@b.c\", name = \"Y\" }]\n\
                  [accounts.a.imap]\nhost = \"h\"\n";
    for text in [tables, inline] {
        let ids = accounts(text).unwrap().config.accounts["a"].identities.clone();
        assert_eq!(ids.len(), 2);
        assert_eq!(ids[0].email, "x@b.c");
        assert_eq!(ids[1].name.as_deref(), Some("Y"));
    }
    let p = refused_accounts("[accounts.a]\nemail = \"a@b.c\"\n[accounts.a.imap]\nhost = \"h\"\n[[accounts.a.identities]]\nname = \"N\"\n");
    assert_eq!(p.key.as_deref(), Some("accounts.a.identities[0].email"));
}

#[test]
fn signatures_of_the_main_address_and_of_each_identity() {
    let text = "[accounts.a]\nemail = \"a@b.c\"\nsignature = \"\"\"\n-- \nAlice   \r\nAcme\n\n\"\"\"\n[accounts.a.imap]\nhost = \"h\"\n\
                [[accounts.a.identities]]\nemail = \"x@b.c\"\nsignature = \"Billing\"\n[[accounts.a.identities]]\nemail = \"y@b.c\"\n";
    let a = accounts(text).unwrap().config.accounts["a"].clone();
    assert_eq!(a.signature.as_deref(), Some("Alice\nAcme"), "separator, line ends, spaces and blank lines cleaned");
    assert_eq!(a.identities[0].signature.as_deref(), Some("Billing"));
    assert_eq!(a.identities[1].signature, None);
    let long = format!("[accounts.a]\nemail = \"a@b.c\"\nsignature = \"{}\"\n[accounts.a.imap]\nhost = \"h\"\n", "x".repeat(config::SIGNATURE_MAX_CHARS + 1));
    assert_eq!(refused_accounts(&long).key.as_deref(), Some("accounts.a.signature"));
    let p = refused_accounts("[accounts.a]\nemail = \"a@b.c\"\n[accounts.a.imap]\nhost = \"h\"\n[[accounts.a.identities]]\nemail = \"x@b.c\"\nsignature = 3\n");
    assert_eq!(p.key.as_deref(), Some("accounts.a.identities[0].signature"));
}

#[test]
fn a_signature_is_cleaned_to_what_a_draft_writes() {
    assert_eq!(config::clean_signature("--\nBob"), Some("Bob".into()));
    assert_eq!(config::clean_signature("--"), None);
    assert_eq!(config::clean_signature(" \n\t\n"), None);
    assert_eq!(config::clean_signature("Bob\n\n  Acme  "), Some("Bob\n\n  Acme".into()), "inner blank lines and indent kept");
    assert_eq!(config::clean_signature("Bob\r\nAcme\rLtd"), Some("Bob\nAcme\nLtd".into()));
}

#[test]
fn paths_accept_the_home_folder() {
    let home = std::env::var("HOME").unwrap();
    let c = accounts("[accounts.a]\nemail = \"a@b.c\"\n[accounts.a.imap]\nhost = \"h\"\nca_file = \"~/certs/ca.pem\"\n").unwrap();
    assert_eq!(c.config.accounts["a"].imap.ca_file.as_ref().unwrap(), &std::path::PathBuf::from(home).join("certs/ca.pem"));
    let p = refused("[raw]\ndir = \"relative/dir\"\n");
    assert_eq!(p.key.as_deref(), Some("raw.dir"));
}

#[test]
fn a_password_in_the_file_is_refused() {
    let text = "[accounts.a]\nemail = \"a@b.c\"\n[accounts.a.imap]\nhost = \"h\"\npassword = \"hunter2\"\n";
    let p = refused_accounts(text);
    assert_eq!(p.line, Some(5));
    assert_eq!(p.key.as_deref(), Some("accounts.a.imap.password"));
    assert!(p.message.contains("nicemailer account password a"), "{p}");
    // The problem never quotes the password.
    assert!(!p.to_string().contains("hunter2"));
}

#[test]
fn a_secret_is_never_shown() {
    let secret = nm_engine::config::SecretString::new("hunter2");
    assert!(!format!("{secret:?}").contains("hunter2"));
    let json = serde_json::to_string(&secret).unwrap();
    assert!(json.starts_with("\"sha256:") && !json.contains("hunter2"), "{json}");
}

#[test]
fn changed_keys_name_what_changed() {
    let a = accounts(EXAMPLE).unwrap().config;
    let b = accounts(&EXAMPLE.replace("port = 993", "port = 994")).unwrap().config;
    assert_eq!(changed_keys(&a, &b), vec!["accounts.perso.imap.port"]);
    assert!(changed_keys(&a, &a).is_empty());
    // An account removed lists its keys.
    let removed = changed_keys(&a, &Config::default());
    assert!(removed.contains(&"accounts.perso.email".to_string()));
    assert!(removed.iter().all(|k| k.starts_with("accounts.perso.")), "{removed:?}");
}

#[test]
fn the_defaults_file_is_valid_and_complete() {
    let text = defaults_file();
    let parsed = settings(&text).unwrap();
    assert_eq!(parsed.config, Config::default(), "the defaults file gives the defaults");
    assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
    // Every setting that has a value appears explicitly, so the file shows
    // every key; `raw.dir` (no value: computed from the data directory)
    // appears in a comment. The accounts are not in this file.
    let doc: toml_edit::DocumentMut = text.parse().unwrap();
    for (key, value) in flatten(&Config::default()) {
        // Replaced by the theme (`themes.md`, section 9): still read, no
        // longer offered.
        if key == "ui.title_bar" {
            assert!(!text.contains("title_bar"), "{text}");
            continue;
        }
        if value == "null" {
            assert!(text.contains(&format!("# {}", key.rsplit('.').next().unwrap())), "{key} commented");
            continue;
        }
        let mut item = doc.as_item();
        for part in key.split('.') {
            item = &item[part];
        }
        assert!(!item.is_none(), "{key} missing from the defaults file");
    }
    assert!(!text.contains("[accounts"), "the accounts are in accounts.toml:\n{text}");
}

/// Removes the `# ` in front of a line that is a commented `key = value`
/// or `[table]`, as a user would to change it.
fn uncomment(line: &str) -> String {
    match line.strip_prefix("# ") {
        // A header, maybe followed by a comment: `[table]  # why`.
        Some(rest) if rest.starts_with('[') && rest.split('#').next().unwrap().trim_end().ends_with(']') => rest.to_string(),
        Some(rest) if rest.contains(" = ") => rest.to_string(),
        _ => line.to_string(),
    }
}

#[test]
fn the_created_config_lists_every_setting_commented_out() {
    let text = config_template();
    // As created, it changes nothing.
    let parsed = settings(&text).unwrap();
    assert_eq!(parsed.config, Config::default());
    assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
    // Every key of `defaults_file` is there, commented out, with its
    // default value: the same lines, behind "# ". An opt-in switch is
    // there with its unusual value, never its default.
    let mut table = "";
    for line in defaults_file().lines() {
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            table = name;
        }
        let is_setting = !line.is_empty() && !line.starts_with('#') && !line.starts_with('[') && !line.starts_with("version ");
        let key = line.split(" = ").next().unwrap();
        let dotted = format!("{table}.{key}");
        if let Some(value) = config::template_value(&dotted).filter(|_| is_setting) {
            assert_ne!(line, format!("{key} = {value}"), "{dotted}: the value shown is not the default");
            assert!(text.lines().any(|l| l == format!("# {key} = {value}")), "{line}: uncommenting chooses {value}");
        } else if is_setting {
            assert!(text.lines().any(|l| l == format!("# {line}")), "{line} missing, or not commented out");
        } else if line.starts_with('[') {
            assert!(text.lines().any(|l| l == line), "the header {line} stays, to uncomment under it");
        }
    }
    // Uncommenting any one line gives a valid file, with that setting at
    // its default; so does uncommenting them all (raw.dir included, which
    // only names the default place).
    for (i, line) in text.lines().enumerate() {
        let edited = uncomment(line);
        if edited == line {
            continue;
        }
        let changed: String = text.lines().enumerate().map(|(j, l)| if j == i { edited.clone() } else { l.to_string() } + "\n").collect();
        let parsed = settings(&changed).unwrap_or_else(|p| panic!("uncommenting {line:?}: {p}"));
        assert!(parsed.warnings.is_empty(), "uncommenting {line:?}: {:?}", parsed.warnings);
    }
    let all: String = text.lines().map(|l| uncomment(l) + "\n").collect();
    let parsed = settings(&all).unwrap();
    // Uncommented, the opt-in switches take their unusual value; everything
    // else is its default.
    let c = &parsed.config;
    assert!(c.unsubscribe.in_banned && c.ui.auto_confirm_calls && c.ai.enabled);
    assert!(c.ui.palette.is_some(), "uncommenting the palette example sets ui.palette");
    let defaults = Config::default();
    let ui = config::UiSettings { auto_confirm_calls: false, palette: None, ..c.ui.clone() };
    // The AI's examples (Ollama's models, a compatible server) are valid
    // but not defaults: the default is to leave them out.
    let mut ai = config::AiSettings { enabled: false, ..c.ai.clone() };
    ai.providers.ollama.models = defaults.ai.providers.ollama.models.clone();
    ai.providers.openai_compatible = defaults.ai.providers.openai_compatible.clone();
    // ... and the folders their proposed French names.
    for (id, name) in config::FOLDER_NAMES_PROPOSED {
        assert_eq!(c.folder_names.name(id), Some(name));
    }
    assert_eq!(
        Config {
            raw: defaults.raw.clone(),
            unsubscribe: defaults.unsubscribe.clone(),
            // The example GUID of the template is valid but not the
            // default: the default is to leave the key out.
            oauth: defaults.oauth.clone(),
            folder_names: defaults.folder_names.clone(),
            ui,
            ai,
            ..parsed.config
        },
        defaults
    );
}

/// Removing the `# ` of an opt-in switch chooses its unusual value: what a
/// user means by touching that line.
#[test]
fn uncommenting_an_opt_in_switch_chooses_its_unusual_value() {
    let text = config_template();
    assert!(text.contains("\n# in_banned = true\n"), "{text}");
    // `ui.title_bar` is no longer offered: the theme says it.
    assert!(!text.contains("title_bar"), "{text}");
    assert!(text.contains("\n# auto_confirm_calls = true\n"), "{text}");
    assert!(text.contains("\n# enabled = true\n"), "{text}");
    let commented = settings(&text).unwrap().config;
    assert!(!commented.unsubscribe.in_banned, "commented: the default");
    assert_eq!(commented.ui.title_bar, None);
    assert_eq!(commented.ui.theme, "clean");
    assert!(!commented.ui.auto_confirm_calls && !commented.ai.enabled);
    let on = text.replace("\n# in_banned = true\n", "\nin_banned = true\n");
    assert!(settings(&on).unwrap().config.unsubscribe.in_banned);
    let clean = text.replace("\n# theme = \"geek\"\n", "\ntheme = \"clean\"\n");
    assert_eq!(settings(&clean).unwrap().config.ui.theme, "clean");
    // Every switch names a real key of the defaults.
    let defaults = defaults_file();
    for (switch, _) in OPT_IN_SWITCHES {
        let key = switch.rsplit('.').next().unwrap();
        assert!(defaults.contains(&format!("\n{key} = ")), "{switch}");
    }
}

#[test]
fn the_created_accounts_file_has_no_account_and_a_valid_example() {
    let text = accounts_template();
    let parsed = accounts(&text).unwrap();
    assert!(parsed.config.accounts.is_empty());
    assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
    // Uncommenting the example gives a valid account, without warning.
    let example: String = text.lines().map(|l| uncomment(l) + "\n").collect();
    let parsed = accounts(&example).unwrap_or_else(|p| panic!("{p}\n{example}"));
    let a = &parsed.config.accounts["perso"];
    assert_eq!(a.identities.len(), 2, "the example repeats the block");
    assert_eq!(a.identities[0].name.as_deref(), Some("My Company"));
    assert_eq!(a.identities[1].name, None);
    assert!(a.smtp.is_some());
    assert_eq!(a.sync.poll_interval_secs, 600, "the override example applies");
    assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
}

#[test]
fn accounts_in_config_toml_are_refused() {
    // Ignoring them would start without the user's accounts, silently.
    let p = refused(&format!("[sync]\npoll_interval_secs = 60\n\n{EXAMPLE}").replace("version = 1\n", ""));
    assert_eq!(p.key.as_deref(), Some("accounts"));
    assert_eq!(p.line, Some(5), "on the first account's header: {p}");
    assert!(p.message.contains("accounts.toml"), "{p}");
}

#[test]
fn every_problem_names_its_file() {
    // The same line, 2, in either file: only the file tells them apart.
    let p = refused("[sync]\npoll_interval_secs = 1\n");
    assert_eq!((p.file.as_str(), p.line), ("config.toml", Some(2)));
    assert!(p.to_string().starts_with("config.toml, line 2: sync.poll_interval_secs: "), "{p}");
    let p = refused_accounts("[accounts.a]\nemail = 3\n");
    assert_eq!((p.file.as_str(), p.line), ("accounts.toml", Some(2)));
    assert!(p.to_string().starts_with("accounts.toml, line 2: "), "{p}");
    // A valid config.toml does not save an invalid accounts.toml: both are
    // refused (`configuration.md`, section 4).
    assert_eq!(parse(SETTINGS, "[accounts.a]\nemail = 3\n").unwrap_err().file, "accounts.toml");
    let p = parse("[sync]\npoll_interval_secs = 1\n", EXAMPLE).unwrap_err();
    assert_eq!(p.file, "config.toml");
    // Warnings too.
    let parsed = parse("turbo = 1\n", "[sync]\npoll_interval_secs = 60\n").unwrap();
    let w: Vec<_> = parsed.warnings.iter().map(|w| (w.file.as_str(), w.key.clone().unwrap())).collect();
    assert_eq!(w, vec![("config.toml", "turbo".into()), ("accounts.toml", "sync".into())]);
    assert_eq!(parsed.config.sync.poll_interval_secs, 300, "[sync] in accounts.toml has no effect");
}

#[test]
fn accounts_toml_has_its_own_version() {
    let p = refused_accounts("version = 2\n");
    assert_eq!(p.line, Some(1));
    assert!(p.message.contains("newer NiceMailer"));
}

#[test]
fn accounts_toml_is_next_to_config_toml() {
    let path = std::path::Path::new("/somewhere/dotfiles/nicemailer.toml");
    assert_eq!(config::accounts_path(path), std::path::Path::new("/somewhere/dotfiles/accounts.toml"));
}

#[test]
fn compose_and_save_sent() {
    // Defaults: 5 s to cancel, Sent copied unless the provider does it.
    let c = accounts(EXAMPLE).unwrap().config;
    assert_eq!(c.compose.undo_send_seconds, 5);
    assert_eq!(c.accounts["perso"].save_sent, config::SaveSent::Auto);
    let c = parse("[compose]\nundo_send_seconds = 0\n", &EXAMPLE.replace("config_sync = false", "config_sync = false\nsave_sent = \"never\""))
        .unwrap()
        .config;
    assert_eq!(c.compose.undo_send_seconds, 0);
    assert_eq!(c.accounts["perso"].save_sent, config::SaveSent::Never);
    // Out of range, or not a choice: refused with the line.
    let p = refused("[compose]\nundo_send_seconds = 31\n");
    assert_eq!(p.line, Some(2));
    let p = refused_accounts(&EXAMPLE.replace("config_sync = false", "config_sync = false\nsave_sent = \"sometimes\""));
    assert_eq!(p.key.as_deref(), Some("accounts.perso.save_sent"));
}

/// `[config_sync]` and `config_sync_author` (`synchronisation-configuration.md`,
/// section 12).
#[test]
fn the_configuration_sync_settings_and_author() {
    let c = settings("").unwrap().config.config_sync;
    assert_eq!(
        (c.poll_interval_secs, c.push_delay_secs, c.push_max_delay_secs, c.compact_max_updates, c.compact_max_age_days),
        (120, 60, 300, 200, 14)
    );
    let c = settings("[config_sync]\npoll_interval_secs = 60\npush_delay_secs = 0\ncompact_max_updates = 50\n").unwrap().config.config_sync;
    assert_eq!((c.poll_interval_secs, c.push_delay_secs, c.compact_max_updates), (60, 0, 50));
    for (key, bad) in [("poll_interval_secs", 10), ("push_delay_secs", 3_601), ("compact_max_updates", 5), ("compact_max_age_days", 0)] {
        let p = refused(&format!("[config_sync]\n{key} = {bad}\n"));
        assert_eq!(p.key.as_deref(), Some(format!("config_sync.{key}").as_str()), "{key}");
    }
    let p = refused("[config_sync]\npush_delay_secs = 120\npush_max_delay_secs = 60\n");
    assert_eq!(p.key.as_deref(), Some("config_sync.push_max_delay_secs"));

    // No author: fine while the sync is off.
    let c = accounts(EXAMPLE).unwrap().config;
    assert_eq!(c.accounts["perso"].config_sync_author, None);
    // On, the author is required.
    let p = refused_accounts(&EXAMPLE.replace("config_sync = false", "config_sync = true"));
    assert_eq!((p.key.as_deref(), p.message.as_str()), (Some("accounts.perso.config_sync_author"), "required key missing"));
    // Trimmed; `_`, spaces and accents are fine (the author is all that
    // follows the second `_` of the subject).
    let c = accounts(&EXAMPLE.replace("config_sync = false", "config_sync = true\nconfig_sync_author = \" jean_Hélène M \""))
        .unwrap()
        .config;
    assert_eq!(c.accounts["perso"].config_sync_author.as_deref(), Some("jean_Hélène M"));
    // Two lines, or too long: refused on the key.
    let long = "x".repeat(config::SYNC_AUTHOR_MAX_CHARS + 1);
    for bad in ["jean\\nmarc", "jean\\tmarc", long.as_str()] {
        let p = refused_accounts(&EXAMPLE.replace("config_sync = false", &format!("config_sync = true\nconfig_sync_author = \"{bad}\"")));
        assert_eq!(p.key.as_deref(), Some("accounts.perso.config_sync_author"), "{bad}");
    }
}

#[test]
fn the_title_bar_is_the_themes_unless_written() {
    // `themes.md`, section 9: replaced by `window.title_bar` of the theme,
    // `ui.title_bar` still wins while it is written, with a warning.
    assert_eq!(settings("").unwrap().config.ui.title_bar, None);
    let parsed = settings("[ui]\ntitle_bar = \"hidden\"\n").unwrap();
    assert_eq!(parsed.config.ui.title_bar, Some(config::TitleBar::Hidden));
    let w: Vec<_> = parsed.warnings.iter().map(|w| (w.key.clone().unwrap(), w.line)).collect();
    assert_eq!(w, vec![("ui.title_bar".to_string(), Some(2))]);
    assert!(parsed.warnings[0].message.contains("window.title_bar"), "{}", parsed.warnings[0]);
    let p = refused("[ui]\ntitle_bar = \"maybe\"\n");
    assert_eq!(p.key.as_deref(), Some("ui.title_bar"));
}

#[test]
fn the_theme_is_a_name_of_file() {
    assert_eq!(settings("").unwrap().config.ui.theme, "clean", "the default theme");
    assert_eq!(settings("[ui]\ntheme = \"sepia-2\"\n").unwrap().config.ui.theme, "sepia-2");
    // A name that names no theme is not an error of config.toml: the
    // theme says it (a warning of `theme_get`), the accounts stay on.
    assert_eq!(settings("[ui]\ntheme = \"nowhere\"\n").unwrap().config.ui.theme, "nowhere");
    let p = refused("[ui]\ntheme = \"My Theme\"\n");
    assert_eq!((p.key.as_deref(), p.line), (Some("ui.theme"), Some(2)));
    let p = refused("[ui]\ntheme = \"../clean\"\n");
    assert_eq!(p.key.as_deref(), Some("ui.theme"));
}

/// The app confirms its calls only when asked: the setting needs the
/// Accessibility permission (`docs/geek-ui.md`, "Calling a number").
#[test]
fn calls_are_confirmed_by_the_app_only_when_asked() {
    assert!(!settings("").unwrap().config.ui.auto_confirm_calls);
    assert!(settings("[ui]\nauto_confirm_calls = true\n").unwrap().config.ui.auto_confirm_calls);
    let p = refused("[ui]\nauto_confirm_calls = \"yes\"\n");
    assert_eq!(p.key.as_deref(), Some("ui.auto_confirm_calls"));
}

/// The two text sizes of the app (`docs/geek-ui.md`, "Text size"): 16 pt
/// and 18 pt for the status bar by default, each set on its own, and refused outside 9 to 32 on their
/// line, so that a typo never gives an unreadable window.
#[test]
fn the_text_sizes_default_to_16_and_18_and_are_set_apart() {
    let d = settings("").unwrap().config.ui;
    assert_eq!((d.text_size, d.status_bar_text_size), (16, 18));
    let ui = settings("[ui]\ntext_size = 18\nstatus_bar_text_size = 12\n").unwrap().config.ui;
    assert_eq!((ui.text_size, ui.status_bar_text_size), (18, 12));
    // One of them alone leaves the other at its default.
    let ui = settings("[ui]\nstatus_bar_text_size = 20\n").unwrap().config.ui;
    assert_eq!((ui.text_size, ui.status_bar_text_size), (16, 20));
    // The bounds are accepted, beyond them refused on the key's line.
    assert_eq!(settings("[ui]\ntext_size = 9\n").unwrap().config.ui.text_size, 9);
    assert_eq!(settings("[ui]\ntext_size = 32\n").unwrap().config.ui.text_size, 32);
    for (text, key) in [
        ("[ui]\ntext_size = 8\n", "ui.text_size"),
        ("[ui]\n\ntext_size = 33\n", "ui.text_size"),
        ("[ui]\nstatus_bar_text_size = 40\n", "ui.status_bar_text_size"),
        ("[ui]\ntext_size = \"big\"\n", "ui.text_size"),
        ("[ui]\ntext_size = 14.5\n", "ui.text_size"),
    ] {
        let p = refused(text);
        assert_eq!(p.key.as_deref(), Some(key), "{text}");
        assert_eq!(p.line, Some(text.lines().count() as u32), "{text}");
    }
    // A change of either is announced by its own key.
    let a = settings("").unwrap().config;
    let b = settings("[ui]\nstatus_bar_text_size = 11\n").unwrap().config;
    assert_eq!(config::changed_keys(&a, &b), vec!["ui.status_bar_text_size".to_string()]);
}

/// `ui.export_directory` (`ui.md`, "Enregistrer"): where the saved files go,
/// ~/Downloads by default, an absolute path or one starting with ~/ accepted
/// (the home is read at each use), a relative one refused on its line.
#[test]
fn the_export_directory_defaults_to_downloads_and_takes_a_path() {
    assert_eq!(settings("").unwrap().config.ui.export_directory, "~/Downloads");
    assert_eq!(
        settings("[ui]\nexport_directory = \"~/Documents/exports\"\n").unwrap().config.ui.export_directory,
        "~/Documents/exports"
    );
    assert_eq!(
        settings("[ui]\nexport_directory = \"/Volumes/Backup/saves\"\n").unwrap().config.ui.export_directory,
        "/Volumes/Backup/saves"
    );
    // `~` alone is the home; the home is expanded at each use.
    assert_eq!(config::expand_tilde("~/Downloads"), config::expand_tilde("~").join("Downloads"));
    assert_eq!(config::expand_tilde("/tmp/x"), std::path::PathBuf::from("/tmp/x"));
    for text in [
        "[ui]\nexport_directory = \"exports\"\n",   // relative
        "[ui]\nexport_directory = \"\"\n",          // empty: refused like any string
        "[ui]\nexport_directory = 42\n",            // not a string
    ] {
        let p = refused(text);
        assert_eq!(p.key.as_deref(), Some("ui.export_directory"), "{text}");
    }
    // A change is announced by its own key, and the created file writes it.
    let a = settings("").unwrap().config;
    let b = settings("[ui]\nexport_directory = \"~/Sauvegardes\"\n").unwrap().config;
    assert_eq!(config::changed_keys(&a, &b), vec!["ui.export_directory".to_string()]);
    assert!(config_template().contains("export_directory = \"~/Downloads\""), "the created file proposes it");
}

/// The names of the folders (`configuration.md`, "Noms des dossiers"):
/// English by default, each one replaced on its own, the others kept.
#[test]
fn folder_names_are_english_unless_the_file_names_them() {
    let d = settings("").unwrap().config.folder_names;
    for role in FolderRole::ALL {
        assert_eq!(d.get(role), role.display_name());
    }
    assert_eq!(d.to_map().len(), 20, "every role, virtual folder and screen, for the app");
    assert_eq!((d.name("all_mail"), d.name("work"), d.name("everything")), (Some("All Mail"), Some("Work"), Some("Everything")));
    let text = "[folder_names]\nwaiting = \"En attente\"\ntodo = \"  À faire \"\n";
    let parsed = settings(text).unwrap();
    assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
    let n = parsed.config.folder_names;
    assert_eq!((n.get(FolderRole::Waiting), n.get(FolderRole::Todo)), ("En attente", "À faire"), "trimmed");
    assert_eq!(n.get(FolderRole::Inbox), "Inbox");
    // A change is announced by the key of the folder.
    let a = settings("").unwrap().config;
    let b = settings("[folder_names]\ninbox = \"Réception\"\n").unwrap().config;
    assert_eq!(config::changed_keys(&a, &b), vec!["folder_names.inbox".to_string()]);
    // Changing the case of one's own name is not a clash.
    assert_eq!(settings("[folder_names]\ninbox = \"INBOX\"\n").unwrap().config.folder_names.get(FolderRole::Inbox), "INBOX");
    // The longest name accepted.
    let long = "é".repeat(config::FOLDER_NAME_MAX_CHARS);
    assert_eq!(settings(&format!("[folder_names]\njunk = \"{long}\"\n")).unwrap().config.folder_names.get(FolderRole::Junk), long);
}

/// A key of `[folder_names]` that is not a role is a typo: warned about and
/// ignored, like any unknown key, so the other names still apply.
#[test]
fn an_unknown_folder_is_warned_about_and_ignored() {
    let parsed = settings("[folder_names]\nwating = \"En attente\"\ninbox = \"Réception\"\n").unwrap();
    assert_eq!(parsed.warnings.len(), 1, "{:?}", parsed.warnings);
    assert_eq!(parsed.warnings[0].key.as_deref(), Some("folder_names.wating"));
    assert_eq!(parsed.warnings[0].line, Some(2));
    assert_eq!(parsed.config.folder_names.get(FolderRole::Waiting), "Waiting");
    assert_eq!(parsed.config.folder_names.get(FolderRole::Inbox), "Réception");
}

/// What makes a name unusable is refused on its line, and the whole file
/// with it (`configuration.md`, section 4).
#[test]
fn unusable_folder_names_are_refused_on_their_line() {
    let long = "x".repeat(config::FOLDER_NAME_MAX_CHARS + 1);
    for (text, key, message) in [
        ("[folder_names]\nwaiting = \"\"\n", "folder_names.waiting", "must not be empty"),
        ("[folder_names]\nwaiting = \"   \"\n", "folder_names.waiting", "must not be empty"),
        ("[folder_names]\nwaiting = 3\n", "folder_names.waiting", "expected a string"),
        (&format!("[folder_names]\njunk = \"{long}\"\n"), "folder_names.junk", "at most 24 characters"),
        ("[folder_names]\ntodo = \"À\\nfaire\"\n", "folder_names.todo", "on one line"),
        ("[folder_names]\ntodo = \"À\\tfaire\"\n", "folder_names.todo", "on one line"),
        ("folder_names = 3\n", "folder_names", "expected a table"),
    ] {
        let p = refused(text);
        assert_eq!(p.key.as_deref(), Some(key), "{text}");
        assert_eq!(p.line, Some(text.lines().count() as u32), "{text}");
        assert!(p.message.contains(message), "{text}: {}", p.message);
    }
}

/// Two folders with the same name, without regard to case, could not be
/// told apart in the menu of folders: refused, on the name the user wrote,
/// the later of the two when both are written.
#[test]
fn two_folders_cannot_have_the_same_name() {
    // A written name against an English one, in any case.
    for text in ["[folder_names]\nwaiting = \"Todo\"\n", "[folder_names]\nwaiting = \"ARCHIVE\"\n"] {
        let p = refused(text);
        assert_eq!((p.key.as_deref(), p.line), (Some("folder_names.waiting"), Some(2)), "{text}");
        assert!(p.message.contains("two folders cannot have the same name"), "{}", p.message);
    }
    // Two written names: the later line is blamed, whatever the order of
    // the roles.
    let p = refused("[folder_names]\njunk = \"Rebut\"\n\ninbox = \"rebut\"\n");
    assert_eq!((p.key.as_deref(), p.line), (Some("folder_names.inbox"), Some(4)));
    assert!(p.message.contains("of the junk folder"), "{}", p.message);
    // Swapping two names is fine: each is then unique.
    let n = settings("[folder_names]\ntodo = \"Waiting\"\nwaiting = \"Todo\"\n").unwrap().config.folder_names;
    assert_eq!((n.get(FolderRole::Todo), n.get(FolderRole::Waiting)), ("Waiting", "Todo"));
}

/// The virtual folders (Work, All Mail, Everything) are named like the
/// others, and count among them for a clash.
#[test]
fn the_virtual_folders_are_named_too() {
    let n = settings("[folder_names]\nall_mail =\"Tous les mails\"\neverything = \"Tout\"\n").unwrap().config.folder_names;
    assert_eq!((n.name("all_mail"), n.name("everything"), n.name("work")), (Some("Tous les mails"), Some("Tout"), Some("Work")));
    assert_eq!(n.to_map()["everything"], "Tout");
    // Against an English name, and between a role and a virtual folder.
    let p = refused("[folder_names]\narchive = \"Everything\"\n");
    assert_eq!(p.key.as_deref(), Some("folder_names.archive"));
    assert!(p.message.contains("of the everything folder"), "{}", p.message);
    let p = refused("[folder_names]\nwork = \"Boulot\"\ninbox = \"boulot\"\n");
    assert_eq!((p.key.as_deref(), p.line), (Some("folder_names.inbox"), Some(3)));
    // The same limits as a folder's name.
    let long = "x".repeat(config::FOLDER_NAME_MAX_CHARS + 1);
    assert_eq!(refused(&format!("[folder_names]\nwork = \"{long}\"\n")).key.as_deref(), Some("folder_names.work"));
}

/// The French names the created file proposes are valid together, unique,
/// and each within the limit: uncommenting them all names every folder.
#[test]
fn the_proposed_french_names_are_valid() {
    let ids: Vec<_> = config::FOLDER_NAMES_PROPOSED.iter().map(|(r, _)| *r).collect();
    let expected: Vec<_> = config::named_folders().map(|(id, _)| id).collect();
    assert_eq!(ids, expected, "one per role, virtual folder and screen, in order");
    let text = config_template();
    assert!(text.contains("\n[folder_names]\n"), "{text}");
    assert!(text.contains("\n# waiting = \"En attente\"\n"), "{text}");
    assert!(
        text.contains("# Inbox, Todo, Waiting, Archive, Sent, Drafts,\n# Newsletter, Paperwork, Quarantine, Deleted, Junk, Banned,\n# the views that gather folders: Work, All Mail, Everything,\n# and the screens: Contacts, Tags, Groups, Files, History.\n"),
        "{text}"
    );
    assert!(text.contains("\n# all_mail = \"Tous les mails\"\n"), "{text}");
    // Uncommenting one line names that folder alone.
    let one = text.replace("\n# waiting = \"En attente\"\n", "\nwaiting = \"En attente\"\n");
    let n = settings(&one).unwrap().config.folder_names;
    assert_eq!((n.get(FolderRole::Waiting), n.get(FolderRole::Inbox)), ("En attente", "Inbox"));
    for (_, name) in config::FOLDER_NAMES_PROPOSED {
        assert!(name.chars().count() <= config::FOLDER_NAME_MAX_CHARS, "{name}");
    }
}

/// The screens of the menu `;` are named as the folders, and their names
/// clash with the folders' (`configuration.md`, "Folder names").
#[test]
fn the_screens_are_named_too() {
    let d = settings("").unwrap().config.folder_names;
    assert_eq!((d.name("history"), d.name("files")), (Some("History"), Some("Files")));
    let n = settings("[folder_names]\nhistory = \"Journal\"\n").unwrap().config.folder_names;
    assert_eq!(n.name("history"), Some("Journal"));
    // A screen against a folder, and a folder against a screen's English name.
    let p = refused("[folder_names]\nhistory = \"Archive\"\n");
    assert_eq!(p.key.as_deref(), Some("folder_names.history"));
    let p = refused("[folder_names]\narchive = \"files\"\n");
    assert_eq!(p.key.as_deref(), Some("folder_names.archive"));
    // The French names the file proposes: Contacts and Tags are the
    // English ones, shown as defaults.
    let text = config_template();
    assert!(text.contains("\n# history = \"Historique\"\n") && text.contains("\n# contacts = \"Contacts\"\n"), "{text}");
}

/// `[folder_order]` (`configuration.md`, "Folder order"): the blocks of
/// before by default; a list checked, then completed.
#[test]
fn the_order_of_the_folders() {
    let d = settings("").unwrap().config.folder_order;
    assert_eq!(d.folders.join(" "), "inbox todo waiting work | archive newsletter paperwork quarantine | sent drafts all_mail | deleted junk banned everything");
    assert_eq!(d.screens.join(" "), "contacts tags groups files | history");

    // A folder left out goes at the end; the screens keep their default.
    let text = "[folder_order]\nfolders = [\"todo\", \"inbox\", \"|\", \"everything\"]\n";
    let o = settings(text).unwrap().config.folder_order;
    assert_eq!(&o.folders[..4], ["todo", "inbox", "|", "everything"]);
    // The 15 ids, and the one separator written.
    assert_eq!(o.folders.len(), 15 + 1);
    // In the order of the roles, then the virtual folders.
    assert_eq!(o.folders.last().map(String::as_str), Some("all_mail"));
    assert_eq!(o.screens, d.screens);

    for (list, says) in [
        ("[\"inbox\", \"inbox\"]", "twice"),
        ("[\"inbox\", \"wating\"]", "unknown"),
        ("[\"contacts\"]", "unknown"),
        ("[\"|\", \"inbox\"]", "first or last"),
        ("[\"inbox\", \"|\"]", "first or last"),
        ("[\"inbox\", \"|\", \"|\", \"todo\"]", "follow each other"),
        ("[\"inbox\", 3]", "strings"),
        ("\"inbox\"", "list"),
    ] {
        let p = refused(&format!("[folder_order]\nfolders = {list}\n"));
        assert_eq!(p.key.as_deref(), Some("folder_order.folders"), "{list}");
        assert!(p.message.contains(says), "{list}: {}", p.message);
    }
    let p = refused("[folder_order]\nscreens = [\"inbox\"]\n");
    assert_eq!(p.key.as_deref(), Some("folder_order.screens"));
    // Uncommenting the lines of the created file gives the defaults.
    let text = config_template().replace("\n# folders = ", "\nfolders = ").replace("\n# screens = ", "\nscreens = ");
    assert_eq!(settings(&text).unwrap().config.folder_order, d);
}

/// The unsubscribe of the mails of Banned: closed unless asked
/// (`ui.md`, "Désabonnement").
#[test]
fn unsubscribing_in_banned_is_off_unless_asked() {
    assert!(!settings("").unwrap().config.unsubscribe.in_banned);
    assert!(settings("[unsubscribe]\nin_banned = true\n").unwrap().config.unsubscribe.in_banned);
    let p = refused("[unsubscribe]\nin_banned = \"yes\"\n");
    assert_eq!(p.key.as_deref(), Some("unsubscribe.in_banned"));
}

/// `[ai]` (`ia.md`, section 13): off by default, every value checked.
#[test]
fn the_ai_is_off_unless_asked_and_its_settings_are_checked() {
    use nm_engine::config::{AiAccess, AiLevel, AiProvider, AiRoute};
    let d = settings("").unwrap().config.ai;
    assert!(!d.enabled, "nothing goes to an AI provider unless the user says so");
    assert_eq!(d.provider, AiProvider::Claude);
    assert_eq!(d.route(), AiRoute::ClaudeCode, "Claude by the subscription, as before the other providers");
    assert_eq!(d.model(AiLevel::Default), Some("claude-sonnet-5-5"));
    assert_eq!(d.model(AiLevel::Fast), Some("claude-haiku-5-5"));
    assert_eq!(d.model(AiLevel::High), Some("claude-opus-5-5"));
    assert_eq!(d.active().path, None);
    assert_eq!((d.timeout_secs, d.max_parallel, d.batch_size, d.max_folder_items, d.history_days), (120, 2, 20, 500, 30));

    let a = settings(
        "[ai]\nenabled = true\nprovider = \"claude\"\ntimeout_secs = 30\nmax_parallel = 1\nbatch_size = 5\n\
         max_folder_items = 100\nhistory_days = 7\n\
         [ai.claude]\naccess = \"api\"\npath = \"~/bin/claude\"\nmodels = { fast = \"claude-haiku-5-5\", default = \"claude-opus-5-5\" }\n",
    )
    .unwrap();
    assert!(a.warnings.is_empty(), "{:?}", a.warnings);
    let a = a.config.ai;
    assert!(a.enabled);
    assert_eq!(a.route(), AiRoute::AnthropicApi);
    assert_eq!(a.model(AiLevel::Default), Some("claude-opus-5-5"));
    let path = a.active().path.clone().unwrap();
    assert!(path.is_absolute() && path.ends_with("bin/claude"));
    assert_eq!((a.timeout_secs, a.max_parallel, a.batch_size, a.max_folder_items, a.history_days), (30, 1, 5, 100, 7));

    for (text, key) in [
        ("provider = \"chatgpt\"", "ai.provider"),
        ("timeout_secs = 4", "ai.timeout_secs"),
        ("timeout_secs = 601", "ai.timeout_secs"),
        ("max_parallel = 0", "ai.max_parallel"),
        ("max_parallel = 9", "ai.max_parallel"),
        ("batch_size = 101", "ai.batch_size"),
        ("max_folder_items = 5001", "ai.max_folder_items"),
        ("history_days = 0", "ai.history_days"),
        ("enabled = \"yes\"", "ai.enabled"),
        ("model = \"claude sonnet\"", "ai.model"),
        ("model = \"\"", "ai.model"),
        ("claude_path = \"bin/claude\"", "ai.claude_path"),
    ] {
        let p = refused(&format!("[ai]\n{text}\n"));
        assert_eq!(p.key.as_deref(), Some(key), "{text}: {p:?}");
        assert_eq!(p.line, Some(2), "{text}: {p:?}");
    }
    for (table, text, key) in [
        ("claude", "access = \"web\"", "ai.claude.access"),
        ("mistral", "access = \"cli\"", "ai.mistral.access"),
        ("claude", "path = \"bin/claude\"", "ai.claude.path"),
        ("claude", "models = { default = \"claude sonnet\" }", "ai.claude.models.default"),
        ("ollama", "url = \"localhost:11434\"", "ai.ollama.url"),
        ("ollama", "url = \"ftp://nas.example\"", "ai.ollama.url"),
        ("openai-compatible", "url = \"https://me:secret@llm.example/v1\"", "ai.openai-compatible.url"),
        ("ollama", "context = 1024", "ai.ollama.context"),
    ] {
        let p = refused(&format!("[ai.{table}]\n{text}\n"));
        assert_eq!(p.key.as_deref(), Some(key), "{text}: {p:?}");
    }
    // An unknown key is a warning, as everywhere: ai.languages was planned,
    // then dropped (`ia.md`, section 8). A key that has no sense for the
    // provider is one too.
    let w = settings("[ai]\nlanguages = [\"en\"]\n[ai.claude]\nurl = \"http://localhost\"\n").unwrap().warnings;
    let keys: Vec<_> = w.iter().map(|w| w.key.as_deref().unwrap_or_default()).collect();
    assert_eq!(keys, ["ai.claude.url", "ai.languages"]);
    assert_eq!(settings("[ai.ollama]\n").unwrap().config.ai.of(AiProvider::Ollama).access, None);
    assert_eq!(settings("[ai.openai]\n").unwrap().config.ai.of(AiProvider::Openai).access, Some(AiAccess::Api));
}

/// Each provider's table: its route, its address, its models by level
/// (`ia.md`, section 3).
#[test]
fn each_provider_has_its_route_address_and_models() {
    use nm_engine::config::{AiLevel, AiProvider, AiRoute, OLLAMA_CONTEXT, OLLAMA_URL};
    let route = |text: &str| settings(text).unwrap().config.ai.route();
    assert_eq!(route("[ai]\nprovider = \"openai\"\n"), AiRoute::OpenaiApi);
    assert_eq!(route("[ai]\nprovider = \"openai\"\n[ai.openai]\naccess = \"cli\"\n"), AiRoute::Codex);
    assert_eq!(route("[ai]\nprovider = \"gemini\"\n"), AiRoute::GeminiApi);
    assert_eq!(route("[ai]\nprovider = \"gemini\"\n[ai.gemini]\naccess = \"cli\"\n"), AiRoute::Antigravity);
    assert_eq!(route("[ai]\nprovider = \"mistral\"\n"), AiRoute::MistralApi);
    assert_eq!(route("[ai]\nprovider = \"ollama\"\n"), AiRoute::Ollama);
    assert_eq!(route("[ai]\nprovider = \"openai-compatible\"\n"), AiRoute::OpenaiCompatible);

    // Ollama: its address and context by default, and no model, since the
    // models are what the user installed.
    let o = settings("[ai]\nprovider = \"ollama\"\n").unwrap().config.ai;
    assert_eq!(o.active().url.as_deref(), Some(OLLAMA_URL));
    assert_eq!(o.active().context, Some(OLLAMA_CONTEXT));
    assert_eq!((o.model(AiLevel::Fast), o.model(AiLevel::Default)), (None, None));
    // `fast` left out takes the model of `default`.
    let o = settings("[ai]\nprovider = \"ollama\"\n[ai.ollama]\nurl = \"http://nas.local:11434\"\ncontext = 8192\nmodels = { default = \"qwen3:14b\" }\n")
        .unwrap()
        .config
        .ai;
    assert_eq!(o.active().url.as_deref(), Some("http://nas.local:11434"));
    assert_eq!(o.active().context, Some(8192));
    assert_eq!((o.model(AiLevel::Fast), o.model(AiLevel::Default)), (Some("qwen3:14b"), Some("qwen3:14b")));
    // `high` left out takes `default` too; written, it is its own.
    assert_eq!(o.model(AiLevel::High), Some("qwen3:14b"));
    let h = settings("[ai]\nprovider = \"ollama\"\n[ai.ollama]\nmodels = { default = \"qwen3:14b\", high = \"qwen3:32b\" }\n").unwrap().config.ai;
    assert_eq!(h.model(AiLevel::High), Some("qwen3:32b"));
    // The most capable model of each provider by default.
    let high = |p: &str| settings(&format!("[ai]\nprovider = \"{p}\"\n")).unwrap().config.ai.model(AiLevel::High).map(str::to_string);
    assert_eq!(high("gemini").as_deref(), Some("gemini-4-neon"));
    assert_eq!(high("openai").as_deref(), Some("gpt-6.2-astra"));
    // The models of the other providers are theirs: Claude's are not used
    // for Mistral.
    let m = settings("[ai]\nprovider = \"mistral\"\n[ai.claude]\nmodels = { default = \"claude-opus-5-5\" }\n").unwrap().config.ai;
    assert_eq!(m.model(AiLevel::Default), Some("mistral-large-4-0"));
    assert_eq!(m.of(AiProvider::Claude).models.default.as_deref(), Some("claude-opus-5-5"));
    // A compatible server's name and address.
    let c = settings("[ai.openai-compatible]\nurl = \"http://localhost:1234/v1\"\nname = \"LM Studio\"\n").unwrap().config.ai;
    let s = c.of(AiProvider::OpenaiCompatible);
    assert_eq!((s.url.as_deref(), s.name.as_deref()), (Some("http://localhost:1234/v1"), Some("LM Studio")));

    // URL validation: query strings, fragments, malformed IPv6 brackets and
    // control characters are rejected; full IPv6 loopback is recognized as local.
    for bad in [
        "http://localhost:11434?x=1",
        "http://localhost:11434#frag",
        "http://[]:11434",
        "http://[::1:11434",
        "http://localhost:11434/\x1b",
    ] {
        assert!(config::ai_url_problem(bad).is_some(), "{bad} should be refused");
    }
    assert!(config::ai_url_is_local("http://[0:0:0:0:0:0:0:1]:11434"));
    assert!(!config::ai_url_in_clear("http://[0:0:0:0:0:0:0:1]:11434"));
    assert_eq!(config::ai_url_host("https://LLM.Example:8443/v1").as_deref(), Some("llm.example"));
    assert_eq!(refused("[ai.ollama]\nmodels = { default = \"qwen3\\u001b\" }\n").key.as_deref(), Some("ai.ollama.models.default"));
}

/// An API key is never in `config.toml`: one written there refuses the
/// file, rather than a warning that would leave it in a repository
/// (`ia.md`, section 3, "Clés et adresses").
#[test]
fn an_api_key_in_the_file_refuses_it() {
    let p = refused("[ai.openai]\nkey = \"sk-example\"\n");
    assert_eq!(p.key.as_deref(), Some("ai.openai.key"));
    assert!(p.message.contains("nicemailer ai key set openai"), "{p}");
}

/// The keys of before December 2026 still work, each with a warning that
/// gives its new form; a new key written as well wins (`ia.md`, section 13).
#[test]
fn the_ai_keys_of_before_are_read_as_their_new_form() {
    use nm_engine::config::{AiLevel, AiProvider, AiRoute};
    let p = settings("[ai]\nprovider = \"anthropic-api\"\nmodel = \"claude-opus-5-5\"\nclaude_path = \"/opt/claude\"\n").unwrap();
    let a = &p.config.ai;
    assert_eq!(a.provider, AiProvider::Claude);
    assert_eq!(a.route(), AiRoute::AnthropicApi);
    assert_eq!(a.model(AiLevel::Default), Some("claude-opus-5-5"));
    assert_eq!(a.active().path.as_deref(), Some(std::path::Path::new("/opt/claude")));
    let keys: Vec<_> = p.warnings.iter().map(|w| w.key.as_deref().unwrap_or_default()).collect();
    assert_eq!(keys, ["ai.provider", "ai.model", "ai.claude_path"]);
    assert!(p.warnings[0].message.contains("access = \"api\""), "{}", p.warnings[0]);
    assert_eq!(settings("[ai]\nprovider = \"claude-code\"\n").unwrap().config.ai.route(), AiRoute::ClaudeCode);

    // Both forms: the new one wins, and the warning says the old is ignored.
    let p = settings(
        "[ai]\nprovider = \"anthropic-api\"\nmodel = \"claude-opus-5-5\"\nclaude_path = \"/opt/claude\"\n\
         [ai.claude]\naccess = \"cli\"\npath = \"/usr/local/bin/claude\"\nmodels = { default = \"claude-sonnet-5-5\" }\n",
    )
    .unwrap();
    let a = &p.config.ai;
    assert_eq!(a.route(), AiRoute::ClaudeCode);
    assert_eq!(a.model(AiLevel::Default), Some("claude-sonnet-5-5"));
    assert_eq!(a.active().path.as_deref(), Some(std::path::Path::new("/usr/local/bin/claude")));
    assert!(p.warnings.iter().filter(|w| w.message.contains("ignored")).count() == 2, "{:?}", p.warnings);
}
