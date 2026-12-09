//! `update_account` over JSON-RPC (`docs/accounts.md`): edits display name,
//! key in `accounts.toml`, and active/inactive state (commenting and
//! uncommenting IMAP/SMTP sections), and refuses AI agents (`rights.rs`).

mod common;

use nm_api::{error_code, method};
use serde_json::json;

use common::{Client, start};

#[test]
fn update_account_edits_name_key_and_active_state_and_refuses_mcp() {
    let dir = tempfile::tempdir().unwrap();
    let accounts_toml = dir.path().join("accounts.toml");
    // Pre-write an account in `accounts.toml` pointing to a closed loopback
    // port; `update_account` works purely on the local config and database.
    std::fs::write(
        &accounts_toml,
        concat!(
            "version = 1\n\n",
            "[accounts.perso]\n",
            "email = \"me@example.org\"\n",
            "display_name = \"Pierre\"\n",
            "[accounts.perso.imap]\n",
            "host = \"127.0.0.1\"\n",
            "port = 1\n",
            "security = \"none\"\n",
            "[accounts.perso.smtp]\n",
            "host = \"127.0.0.1\"\n",
            "port = 2\n",
            "security = \"none\"\n",
        ),
    )
    .unwrap();

    let _core = start(dir.path());
    let mut c = Client::connect(dir.path());

    // Initially active and in_config.
    let list = c.call(method::LIST_ACCOUNTS, json!({})).unwrap();
    let items = list["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["key"], "perso");
    assert_eq!(items[0]["display_name"], "Pierre");
    assert_eq!(items[0]["enabled"], true);
    assert_eq!(items[0]["in_config"], true);

    // Edit display_name, rename key, and deactivate in one call.
    let updated = c
        .call(
            method::UPDATE_ACCOUNT,
            json!({
                "account": "perso",
                "display_name": "Pierre Dupont",
                "new_key": "home",
                "active": false,
            }),
        )
        .unwrap();
    assert_eq!(updated["key"], "home");
    assert_eq!(updated["active"], false);

    // Check accounts.toml has commented IMAP/SMTP sections under the new key.
    let file_text = std::fs::read_to_string(&accounts_toml).unwrap();
    assert!(file_text.contains("[accounts.home]\n"), "{file_text}");
    assert!(file_text.contains("display_name = \"Pierre Dupont\"\n"), "{file_text}");
    assert!(file_text.contains("# [accounts.home.imap]\n"), "{file_text}");
    assert!(file_text.contains("# [accounts.home.smtp]\n"), "{file_text}");

    // `list_accounts` still reports the inactive account with its metadata and `in_config: true`.
    let list_off = c.call(method::LIST_ACCOUNTS, json!({})).unwrap();
    let items_off = list_off["items"].as_array().unwrap();
    assert_eq!(items_off.len(), 1);
    assert_eq!(items_off[0]["key"], "home");
    assert_eq!(items_off[0]["email"], "me@example.org");
    assert_eq!(items_off[0]["display_name"], "Pierre Dupont");
    assert_eq!(items_off[0]["enabled"], false);
    assert_eq!(items_off[0]["in_config"], true);

    // Reactivate and clear display_name.
    let reactivated = c
        .call(
            method::UPDATE_ACCOUNT,
            json!({
                "account": "home",
                "display_name": "",
                "active": true,
            }),
        )
        .unwrap();
    assert_eq!(reactivated["key"], "home");
    assert_eq!(reactivated["active"], true);

    let file_on = std::fs::read_to_string(&accounts_toml).unwrap();
    assert!(!file_on.contains("# [accounts.home.imap]"), "{file_on}");
    assert!(file_on.contains("[accounts.home.imap]\n"), "{file_on}");
    assert!(file_on.contains("[accounts.home.smtp]\n"), "{file_on}");
    assert!(!file_on.contains("display_name"), "{file_on}");

    let list_on = c.call(method::LIST_ACCOUNTS, json!({})).unwrap();
    let items_on = list_on["items"].as_array().unwrap();
    assert_eq!(items_on[0]["enabled"], true);
    assert_eq!(items_on[0]["display_name"], json!(null));

    // Unknown account: NOT_FOUND.
    let err = c.call(method::UPDATE_ACCOUNT, json!({ "account": "missing", "active": false })).unwrap_err();
    assert_eq!(err["code"], error_code::NOT_FOUND);

    // AI agent (`mcp`): refused with FORBIDDEN (`rights.rs`).
    let mut agent = Client::connect_as(dir.path(), "mcp");
    let refused = agent.call(method::UPDATE_ACCOUNT, json!({ "account": "home", "active": false })).unwrap_err();
    assert_eq!(refused["code"], error_code::FORBIDDEN);
}
