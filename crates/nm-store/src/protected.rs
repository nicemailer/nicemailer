//! The protected settings (`specifications/configuration.md`, section 7):
//! the rights of AI agents, kept in the table `protected_setting` rather
//! than in `config.toml`.
//!
//! Why not in the file: an agent that can write files (Claude Code, any
//! agent with a terminal or a file tool) could give itself the right to
//! move or delete mail by editing `config.toml`. The database is written
//! by the core only, and the core lets only NiceMailer.app, whose identity
//! it checks by its code signature, change these rows
//! (`nm-daemon/src/rights.rs`, `APP_ONLY`). Every client may read them.
//!
//! The limit is assumed (same section): a program with the user's rights
//! can still write the database itself. The protection is for agents that
//! write files or speak the contract, not for local malware.
//!
//! A key absent from the table is at its default: the table only holds
//! what the user changed, and a new setting needs no migration.

use nm_api::{ProtectedSettings, reason};
use nm_core::Source;
use rusqlite::{OptionalExtension, TransactionBehavior, params};
use serde_json::{Value, json};

use crate::{Result, Store, StoreError};

/// The protected settings there are, with their default value. One place
/// for the catalog: [`Store::protected_settings`] reads these keys, and
/// [`Store::set_protected_setting`] refuses any other.
///
/// Only booleans for now: a right is given or not.
pub const KEYS: &[(&str, bool)] = &[
    // `mcp.md`, section 4, "Droits": filing by an agent, off by default.
    ("mcp.allow_filing", false),
];

impl Store {
    /// The protected settings as they are: the rows of the table, the
    /// defaults of [`KEYS`] for the others. A row of a key this version
    /// does not know (written by a newer one) is ignored.
    pub fn protected_settings(&self) -> Result<ProtectedSettings> {
        let mut out = ProtectedSettings::default();
        for (key, default) in KEYS {
            let value = self.protected_bool(key)?.unwrap_or(*default);
            // Each key of the catalog to its field; a key added to `KEYS`
            // without its line here is caught by the test
            // `every_key_has_its_field`.
            if *key == "mcp.allow_filing" {
                out.mcp.allow_filing = value;
            }
        }
        Ok(out)
    }

    /// The value stored for `key`, if the user changed it. A value that is
    /// not a boolean (a database written by hand) reads as absent: the
    /// default, which is the safe side for a right.
    fn protected_bool(&self, key: &str) -> Result<Option<bool>> {
        let raw: Option<String> = self
            .conn
            .prepare_cached("SELECT value FROM protected_setting WHERE key = ?1")?
            .query_row([key], |r| r.get(0))
            .optional()?;
        Ok(raw.and_then(|v| serde_json::from_str::<Value>(&v).ok()).and_then(|v| v.as_bool()))
    }

    /// Changes the protected setting `key` to `value`, for the app only;
    /// returns whether it changed. The change and its line of `audit_log`
    /// (entity `config`, action `update`, `{"key", "before", "after",
    /// "protected": true}`; `tracabilite.md`, section 5) are one
    /// transaction. A value equal to the current one writes nothing.
    ///
    /// The core refuses other clients before this runs (`rights.rs`); the
    /// check here is a second lock, and the table's own `CHECK
    /// (modified_by = 'app')` a third.
    pub fn set_protected_setting(&mut self, key: &str, value: &Value, source: Source) -> Result<bool> {
        if source != Source::App {
            return Err(StoreError::Invalid(reason::PROTECTED_BY_APP.into()));
        }
        let Some((_, default)) = KEYS.iter().find(|(k, _)| *k == key) else {
            let keys: Vec<&str> = KEYS.iter().map(|(k, _)| *k).collect();
            return Err(StoreError::Invalid(reason::PROTECTED_SETTING_UNKNOWN.with("key", key).with("keys", keys.join(", "))));
        };
        let Some(after) = value.as_bool() else {
            return Err(StoreError::Invalid(reason::PROTECTED_SETTING_VALUE.with("key", key)));
        };
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let before: bool = tx
            .query_row("SELECT value FROM protected_setting WHERE key = ?1", [key], |r| r.get::<_, String>(0))
            .optional()?
            .and_then(|v| serde_json::from_str::<Value>(&v).ok())
            .and_then(|v| v.as_bool())
            .unwrap_or(*default);
        if before == after {
            return Ok(false);
        }
        tx.execute(
            "INSERT INTO protected_setting (key, value, modified_by) VALUES (?1, ?2, 'app')
             ON CONFLICT (key) DO UPDATE SET value = excluded.value, date_modified = unixepoch(), modified_by = 'app'",
            params![key, json!(after).to_string()],
        )?;
        tx.execute(
            "INSERT INTO audit_log (created_by, entity, entity_id, action, detail) VALUES (?1, 'config', 0, 'update', ?2)",
            params![source.as_str(), json!({"key": key, "before": before, "after": after, "protected": true}).to_string()],
        )?;
        tx.commit()?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_key_has_its_field() {
        let mut s = Store::open_in_memory().unwrap();
        for (key, default) in KEYS {
            assert!(s.set_protected_setting(key, &json!(!default), Source::App).unwrap(), "{key}");
            let read = serde_json::to_value(s.protected_settings().unwrap()).unwrap();
            let (section, name) = key.split_once('.').unwrap();
            assert_eq!(read[section][name], json!(!default), "{key} has no field in ProtectedSettings");
        }
    }
}
