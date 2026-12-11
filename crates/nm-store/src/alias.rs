//! The alias a mail used (`ui.md`, "Alias"): the identity of
//! `accounts.toml` it was sent from or received on, shown by the list and
//! the reader so that the mail of `billing@` does not look like the mail of
//! the main address.
//!
//! The database keeps what decides it:
//! - `message.delivered_to`, the addresses the receiving server delivered
//!   the mail to (`X-Original-To`, then `Delivered-To`; `ingest.rs`), written
//!   once, at insertion: an alias the mail reached in Bcc, through a list or
//!   a redirection is in neither To nor Cc;
//! - `own_address.is_identity`, the addresses `accounts.toml` declares as
//!   identities (`Store::set_own_addresses`), which the core writes at its
//!   start and at each reading of the file: an identity added or removed
//!   applies to every mail at once, nothing is computed again.
//!
//! The rule itself is the pure function [`alias_of`].

use std::collections::BTreeSet;

use rusqlite::Connection;

use crate::Result;

/// `message.delivered_to` as stored: the addresses separated by one space
/// (an address never holds one once normalized, `ingest.rs`), the empty
/// string when the headers named none. NULL is left to the mails stored
/// before version 28, which were never read for it.
pub(crate) fn join(addresses: &[String]) -> String {
    addresses.join(" ")
}

/// The addresses of a stored `message.delivered_to`.
pub(crate) fn split(stored: Option<&str>) -> Vec<String> {
    stored.map(|s| s.split_whitespace().map(str::to_string).collect()).unwrap_or_default()
}

/// The identities `accounts.toml` declares, lowercase (`own_address`
/// rows with `is_identity`). A handful of rows; empty for a mailbox
/// without alias, which then skips every other step.
pub(crate) fn identities(conn: &Connection) -> Result<BTreeSet<String>> {
    let mut stmt = conn.prepare_cached("SELECT addr FROM own_address WHERE is_identity = 1")?;
    let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
    let mut out = BTreeSet::new();
    for a in rows {
        out.insert(a?.to_lowercase());
    }
    Ok(out)
}

/// What [`alias_of`] reads of a mail.
#[derive(Debug, Clone, Copy, Default)]
pub struct AliasInputs<'a> {
    /// The address of `From`, lowercase.
    pub from: Option<&'a str>,
    /// `message.delivered_to`, split.
    pub delivered_to: &'a [String],
    /// The addresses of To then Cc, in header order.
    pub recipients: &'a [&'a str],
    /// The address of the mail's account when the database holds it (an
    /// archive account, `account.address`).
    pub account_address: Option<&'a str>,
}

/// The alias a mail used (`ui.md`, "Alias"), or `None`:
///
/// 1. a mail of the user (its From is one of `own`): the address it was
///    sent from;
/// 2. otherwise the address it was received on: the first delivery address
///    that is an identity, else the first of To then Cc that is one of
///    `own`;
/// 3. that address is an alias only when it is one of `identities`, and
///    not the address of the mail's own archive account (an mbox of
///    `billing@` imported as its own account: every mail of it would carry
///    the same label, which would say nothing).
///
/// Rule 2 looks for an identity among the delivery addresses before the To
/// line, but not for a main address: a server that writes the mailbox
/// (Gmail's `Delivered-To`) must not hide the alias of the To line. The
/// same order as the reply's address (`compose::choose_sender`). `own` and
/// `identities` are lowercase; the comparison ignores case.
pub fn alias_of(m: &AliasInputs, own: &BTreeSet<String>, identities: &BTreeSet<String>) -> Option<String> {
    if identities.is_empty() {
        return None;
    }
    let lower = |a: &str| a.trim().to_lowercase();
    let used = match m.from.map(lower).filter(|f| own.contains(f)) {
        Some(from) => Some(from),
        None => m
            .delivered_to
            .iter()
            .map(|d| lower(d))
            .find(|d| identities.contains(d))
            .or_else(|| m.recipients.iter().map(|r| lower(r)).find(|r| own.contains(r))),
    }?;
    let own_archive = m.account_address.is_some_and(|a| lower(a) == used);
    (identities.contains(&used) && !own_archive).then_some(used)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(list: &[&str]) -> BTreeSet<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    /// The mailbox of the tests: one account, `me@perso.example`, with the
    /// alias `billing@perso.example`.
    fn mailbox() -> (BTreeSet<String>, BTreeSet<String>) {
        (set(&["me@perso.example", "billing@perso.example"]), set(&["billing@perso.example"]))
    }

    #[test]
    fn a_mail_received_on_an_alias_names_it() {
        let (own, ids) = mailbox();
        // In To.
        let m = AliasInputs { from: Some("a@a.example"), recipients: &["Billing@Perso.example"], ..Default::default() };
        assert_eq!(alias_of(&m, &own, &ids).as_deref(), Some("billing@perso.example"));
        // In Bcc: only the delivery address says it.
        let delivered = ["billing@perso.example".to_string()];
        let m = AliasInputs { from: Some("a@a.example"), delivered_to: &delivered, recipients: &["list@l.example"], ..Default::default() };
        assert_eq!(alias_of(&m, &own, &ids).as_deref(), Some("billing@perso.example"));
    }

    #[test]
    fn a_mail_sent_from_an_alias_names_it() {
        let (own, ids) = mailbox();
        let m = AliasInputs { from: Some("billing@perso.example"), recipients: &["client@c.example"], ..Default::default() };
        assert_eq!(alias_of(&m, &own, &ids).as_deref(), Some("billing@perso.example"));
        // Sent from the main address to the alias: the mail used the main
        // address, the one it left from.
        let m = AliasInputs { from: Some("me@perso.example"), recipients: &["billing@perso.example"], ..Default::default() };
        assert_eq!(alias_of(&m, &own, &ids), None);
    }

    #[test]
    fn the_main_address_is_no_alias() {
        let (own, ids) = mailbox();
        let delivered = ["me@perso.example".to_string()];
        let m = AliasInputs { from: Some("a@a.example"), delivered_to: &delivered, recipients: &["me@perso.example"], ..Default::default() };
        assert_eq!(alias_of(&m, &own, &ids), None);
        // The main address first in To, the alias in Cc: the main address.
        let m = AliasInputs { from: Some("a@a.example"), recipients: &["me@perso.example", "billing@perso.example"], ..Default::default() };
        assert_eq!(alias_of(&m, &own, &ids), None);
        // Nobody of the mailbox: nothing.
        let m = AliasInputs { from: Some("a@a.example"), recipients: &["list@l.example"], ..Default::default() };
        assert_eq!(alias_of(&m, &own, &ids), None);
    }

    /// A server that writes the mailbox in `Delivered-To` does not hide the
    /// alias of the To line.
    #[test]
    fn a_delivery_to_the_mailbox_does_not_hide_the_alias_in_to() {
        let (own, ids) = mailbox();
        let delivered = ["me@perso.example".to_string()];
        let m = AliasInputs { from: Some("a@a.example"), delivered_to: &delivered, recipients: &["billing@perso.example"], ..Default::default() };
        assert_eq!(alias_of(&m, &own, &ids).as_deref(), Some("billing@perso.example"));
    }

    #[test]
    fn the_address_of_the_archive_account_itself_is_not_shown() {
        let (own, ids) = mailbox();
        let m = AliasInputs {
            from: Some("a@a.example"),
            recipients: &["billing@perso.example"],
            account_address: Some("Billing@perso.example"),
            ..Default::default()
        };
        assert_eq!(alias_of(&m, &own, &ids), None);
    }

    #[test]
    fn a_mailbox_without_identity_never_names_one() {
        let own = set(&["me@perso.example"]);
        let m = AliasInputs { from: Some("me@perso.example"), ..Default::default() };
        assert_eq!(alias_of(&m, &own, &BTreeSet::new()), None);
    }

    #[test]
    fn the_stored_delivery_addresses_go_back_and_forth() {
        let list = vec!["billing@perso.example".to_string(), "me@perso.example".to_string()];
        assert_eq!(split(Some(&join(&list))), list);
        assert!(split(Some("")).is_empty());
        assert!(split(None).is_empty());
    }
}
