//! What each source may ask the core (`specifications/mcp.md`, section 4,
//! "Droits"; `architecture.md`, section 9).
//!
//! For now only the source `mcp`, an AI agent speaking through
//! `nicemailer-mcp`, is limited here: it gets the methods of an
//! **allowlist**, and everything else is refused with `FORBIDDEN` before
//! the method runs. A list of what is allowed rather than of what is
//! refused: a method added to the contract is closed to the agent until
//! someone opens it here, on purpose. The test
//! `every_contract_method_outside_the_list_is_refused` reads every method
//! of `nm_api::method` to hold that.
//!
//! The rights are the core's, not the proxy's: `nicemailer-mcp` only shows
//! the tools these methods allow, but a modified proxy, or another program
//! declaring itself `mcp` in `hello`, gets nothing more.
//!
//! The source comes from the client's code signature, verified at the
//! connect (`signing.rs`; `architecture.md`, section 9): only a debug
//! build, which verifies nothing, takes it from what the client declares
//! in `hello`. That is why sending by an agent (phase 3 of `mcp.md`) is
//! for release builds only.
//!
//! Some methods are reserved to NiceMailer.app ([`APP_ONLY`]): the update
//! of NiceMailer (`prepare_update`, `cancel_update`), which Sparkle
//! installs (`mise-a-jour.md`, section 3), and the protected settings
//! (`set_protected_setting`, `configuration.md`, section 7), the rights of
//! AI agents, which neither an agent nor a script calling the CLI may
//! give.
//!
//! Finer rules live with the methods they limit: an agent changes only its
//! own drafts (`drafts.rs`, `writer`), never saves a password
//! (`set_password`).

use nm_api::reason;
use nm_api::{RpcError, error_code, method};
use nm_core::Source;

/// The methods an AI agent may call (`mcp.md`, section 10, phases 1 and
/// 2): reading the mailbox, writing its own drafts, and keeping the
/// contact groups. `ping`, `hello`
/// and `subscribe` are the connection's own and never reach this check.
///
/// Deliberately not here, with the reason the agent is given
/// ([`refusal`]): sending (phase 3, after the signature check), filing
/// (phase 4, behind a protected setting), screening decisions without a
/// mail, unsubscribing and remote images (requests to addresses the sender
/// chose), accounts, passwords, settings, import, synchronization, the raw
/// store, the AI assistance (the agent is a model itself), and
/// `prepare_draft` (the screen of the app; the agent writes at once).
pub(crate) const MCP_ALLOWED: &[&str] = &[
    // Reading (phase 1).
    method::LIST_ACCOUNTS,
    method::LIST_FOLDERS,
    method::LIST_TAGS,
    method::LIST_THREADS,
    method::GET_THREAD,
    method::SEARCH,
    method::LOCATE_MESSAGE,
    method::MESSAGE_TEXT,
    method::GET_ATTACHMENT,
    method::ATTACHMENT_TEXT,
    method::SUGGEST_RECIPIENTS,
    method::LIST_HISTORY,
    // The bounds of the answers, `[mcp]` of config.toml.
    method::CONFIG_STATUS,
    // Drafts (phase 2): its own only (`drafts.rs`).
    method::PARSE_ADDRESSES,
    method::LIST_SENDERS,
    method::CREATE_DRAFT,
    method::OPEN_DRAFT,
    method::UPDATE_DRAFT,
    method::ADD_DRAFT_ATTACHMENT,
    method::REMOVE_DRAFT_ATTACHMENT,
    method::CLOSE_DRAFT,
    method::DISCARD_DRAFT,
    // Sending, after the user's confirmation in the app (`mcp.md`, section
    // 6): the agent's `send_draft` opens a request, never a sending
    // (`send_requests.rs`). For people only otherwise (`PEOPLE_ONLY`).
    method::SEND_DRAFT,
    method::GET_SEND_REQUEST,
    // Contact groups (phase 2, `mcp.md`, section 5, "Groupes"): a group
    // changes neither filing nor screening and sends nothing out, so no
    // protected setting. `rename_group` is the app's (the agent changes a
    // name with `update_group`, by id); `delete_group` is closed: it
    // cannot be undone, and a group recreated under its name starts empty.
    method::LIST_GROUPS,
    method::LIST_GROUP_MEMBERS,
    method::CREATE_GROUP,
    method::UPDATE_GROUP,
    method::SET_GROUP_MEMBER,
];

/// The methods only a person's client calls (the app, the CLI, the TUI):
/// entering a secret, setting up or removing an account, sending
/// (`configuration.md`, section 6; `architecture.md`, section 9, "Droits
/// par client"). An agent, or the web server, must not bind a password of
/// its choosing to a server of its choosing, nor send.
///
/// The handlers check it too ([`human`]): the table is the rule, the call
/// in the handler a second lock, should a method be routed another way.
/// The filing methods (`mcp.md`, section 5, "Rangement"): open to an
/// agent only while the protected setting `mcp.allow_filing` is on, which
/// the user turns on in the app (`configuration.md`, section 7).
/// [`check`] lets them through for `mcp`; the core then reads the setting
/// (`main.rs`, `call`) and refuses with [`filing`] while it is off. Read
/// at each command rather than kept: a change in the app applies to the
/// next command, without restarting anything.
///
/// The screening decisions without a mail (`set_address_screening`,
/// `set_domain_screening`, `set_sender_kind`) are not here, nor
/// `rename_thread`: they stay closed whatever the setting (`mcp.md`,
/// section 16).
pub(crate) const MCP_FILING: &[&str] = &[
    method::MOVE_THREAD,
    method::MOVE_THREADS,
    method::SET_THREAD_SEEN,
    method::SET_THREAD_FLAGGED,
    method::TAG_THREAD,
    method::UNDO,
];

/// Whether `method` is one of the filing methods an agent may call when
/// the user allows it.
pub(crate) fn is_filing(source: Source, method: &str) -> bool {
    source == Source::Mcp && MCP_FILING.contains(&method)
}

/// The answer to an agent's filing command: `allowed` is the protected
/// setting `mcp.allow_filing`. Refused, the message says where to turn it
/// on.
pub(crate) fn filing(allowed: bool) -> Result<(), RpcError> {
    if allowed { Ok(()) } else { Err(RpcError::new(error_code::FORBIDDEN, reason::AGENT_CANNOT_FILE)) }
}

pub(crate) const PEOPLE_ONLY: &[&str] = &[
    method::SET_PASSWORD,
    method::SET_AI_KEY,
    method::CONFIG_SET_AI,
    method::AI_PROMPTS_DIR,
    method::OAUTH_BEGIN,
    method::TEST_ACCOUNT,
    method::DISCOVER_ACCOUNT,
    method::TEST_SMTP,
    method::COUNT_ARCHIVE,
    method::ADD_ACCOUNT,
    method::SET_FOLDER_ROLES,
    method::PREPARE_ACTIVATION,
    method::ACTIVATE_ACCOUNT,
    method::ACCEPT_CORRESPONDENTS,
    method::RENAME_ACCOUNT,
    method::UPDATE_ACCOUNT,
    method::REMOVE_ACCOUNT,
    method::PREPARE_DRAFT,
    method::SEND_DRAFT,
    method::CANCEL_SEND,
    method::LIST_PENDING_CONFIRMATIONS,
    // Whose changes of the shared settings apply on this Mac, and putting
    // back what one author did: the user's choice (`synchronisation-
    // configuration.md`, section 8), not a server's or an agent's.
    method::SET_SYNC_AUTHOR_REFUSED,
    method::REVERT_SYNC_AUTHOR,
];

/// Whether `source` is a person's client.
pub(crate) fn is_human(source: Source) -> bool {
    matches!(source, Source::App | Source::Cli | Source::Tui)
}

/// `Ok` for a person's client, the refusal otherwise: the one definition
/// the handlers call.
pub(crate) fn human(source: Source) -> Result<(), RpcError> {
    if is_human(source) { Ok(()) } else { Err(RpcError::new(error_code::FORBIDDEN, reason::RESERVED_TO_PEOPLE)) }
}

/// Whether `source` may call `method`; the refusal otherwise.
pub(crate) fn check(source: Source, method: &str) -> Result<(), RpcError> {
    match source {
        Source::Mcp if !MCP_ALLOWED.contains(&method) && !MCP_FILING.contains(&method) => Err(RpcError::new(error_code::FORBIDDEN, refusal(method))),
        // What the list opens to the agent, `send_draft` included, which
        // `PEOPLE_ONLY` below keeps from the other clients that are not a
        // person (the web server).
        Source::Mcp => Ok(()),
        _ if !is_human(source) && PEOPLE_ONLY.contains(&method) => Err(RpcError::new(error_code::FORBIDDEN, reason::RESERVED_TO_PEOPLE)),
        // The protected settings are the app's: a script given the CLI
        // (or an agent with a terminal) must not grant an agent the right
        // to file mail (`configuration.md`, section 7).
        _ if source != Source::App && method == method::SET_PROTECTED_SETTING => {
            Err(RpcError::new(error_code::FORBIDDEN, reason::PROTECTED_BY_APP))
        }
        // The update of NiceMailer is the app's: it is the one Sparkle
        // replaces (`mise-a-jour.md`, section 3). Another client that put
        // the core in maintenance would only lock everyone out.
        _ if source != Source::App && APP_ONLY.contains(&method) => {
            Err(RpcError::new(error_code::FORBIDDEN, reason::RESERVED_TO_APP.with("method", method)))
        }
        _ => Ok(()),
    }
}

/// The methods reserved to NiceMailer.app: the update (`update.rs`) and
/// the protected settings.
/// The update's methods, the protected settings, and the decision on an
/// agent's sending (`mcp.md`, section 6: "Seule l'app peut appeler
/// `confirm_send`"), which a program of the user that is not the app (a
/// script, an agent with a terminal) must not take for the user.
pub(crate) const APP_ONLY: &[&str] = &[method::PREPARE_UPDATE, method::CANCEL_UPDATE, method::SET_PROTECTED_SETTING, method::CONFIRM_SEND];

/// `Ok` for the app, the refusal otherwise: the second lock of the
/// handlers of [`APP_ONLY`], as [`human`] is for [`PEOPLE_ONLY`].
pub(crate) fn app(source: Source) -> Result<(), RpcError> {
    if source == Source::App { Ok(()) } else { Err(RpcError::new(error_code::FORBIDDEN, reason::PROTECTED_BY_APP)) }
}

/// Why an agent is refused, its English sentence written for the agent to
/// act on or to tell the user: what it may do instead, where a right is
/// given.
fn refusal(m: &str) -> nm_api::Why {
    match m {
        method::UNSUBSCRIBE => reason::AGENT_CANNOT_UNSUBSCRIBE.into(),
        method::SET_PASSWORD => reason::AGENT_CANNOT_SET_PASSWORD.into(),
        method::SET_AI_KEY => reason::AGENT_CANNOT_SET_AI_KEY.into(),
        method::SET_PROTECTED_SETTING => reason::AGENT_CANNOT_CHANGE_RIGHTS.into(),
        _ => reason::AGENT_NOT_ALLOWED.with("method", m),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The methods of `nm_api::method`, read from its source as the test of
    /// `docs/contract.md` does (`nm-cli/src/contract_doc.rs`): a list kept
    /// in `nm-api` would be one more thing to keep up to date, and the
    /// point is to catch a method nobody thought of.
    fn contract_methods() -> Vec<String> {
        const API: &str = include_str!("../../nm-api/src/lib.rs");
        let start = API.find("pub mod method {").expect("nm-api has no `pub mod method`");
        let module = &API[start..];
        let end = module.find("\n}").expect("`pub mod method` is not closed");
        module[..end]
            .lines()
            .filter_map(|l| l.trim().strip_prefix("pub const "))
            .map(|rest| rest.split('"').nth(1).expect("a method constant without a string value").to_string())
            .collect()
    }

    /// The connection's own methods, answered before any check.
    const SESSION: [&str; 3] = [method::PING, method::HELLO, method::SUBSCRIBE];

    #[test]
    fn every_contract_method_outside_the_list_is_refused() {
        let methods = contract_methods();
        assert!(methods.len() > 60, "the methods of nm-api were not read: {}", methods.len());
        for m in &methods {
            if SESSION.contains(&m.as_str()) {
                continue;
            }
            let allowed = MCP_ALLOWED.contains(&m.as_str()) || MCP_FILING.contains(&m.as_str());
            match check(Source::Mcp, m) {
                Ok(()) => assert!(allowed, "{m} is open to mcp without being in the list"),
                Err(e) => {
                    assert!(!allowed, "{m} is in the list but refused");
                    assert_eq!(e.code, error_code::FORBIDDEN, "{m}");
                }
            }
            // The app may call everything; the CLI and the TUI everything
            // but what is the app's (`APP_ONLY`).
            assert!(check(Source::App, m).is_ok(), "{m} refused to the app");
            for source in [Source::Cli, Source::Tui] {
                assert_eq!(check(source, m).is_ok(), !APP_ONLY.contains(&m.as_str()), "{m} for {source:?}");
            }
        }
        // Every method of the list exists: a typo would open nothing and
        // close a tool.
        for m in MCP_ALLOWED.iter().chain(MCP_FILING) {
            assert!(methods.iter().any(|c| c == m), "{m} is not a method of the contract");
        }
    }

    /// Every source against every method of the contract: the table of
    /// `architecture.md`, section 9, "Droits par client", in one place.
    #[test]
    fn the_rights_of_every_source_on_every_method() {
        for m in &contract_methods() {
            let m = m.as_str();
            if SESSION.contains(&m) {
                continue;
            }
            let update = APP_ONLY.contains(&m);
            let people = PEOPLE_ONLY.contains(&m);
            let expected = [
                (Source::App, true),
                (Source::Cli, !update),
                (Source::Tui, !update),
                (Source::Web, !update && !people),
                (Source::Mcp, MCP_ALLOWED.contains(&m) || MCP_FILING.contains(&m)),
            ];
            for (source, allowed) in expected {
                assert_eq!(check(source, m).is_ok(), allowed, "{m} for {source:?}");
            }
            // An agent is never let into what only people do, but
            // `send_draft`, which for it only asks the user.
            assert!(!(people && MCP_ALLOWED.contains(&m)) || m == method::SEND_DRAFT, "{m} is both for people only and open to agents");
            assert!(!(people && MCP_FILING.contains(&m)), "{m} is both for people only and open to agents' filing");
        }
        for m in PEOPLE_ONLY {
            assert!(contract_methods().iter().any(|c| c == m), "{m} is not a method of the contract");
        }
        assert!(human(Source::Cli).is_ok());
        // Whose changes of the shared settings apply: the user's choice.
        for m in [method::SET_SYNC_AUTHOR_REFUSED, method::REVERT_SYNC_AUTHOR] {
            assert_eq!(check(Source::Web, m).unwrap_err().code, error_code::FORBIDDEN, "{m}");
            assert!(check(Source::App, m).is_ok());
        }
        assert_eq!(human(Source::Web).unwrap_err().code, error_code::FORBIDDEN);
    }

    #[test]
    fn what_an_agent_must_never_do_is_refused() {
        // `mcp.md`, section 12: passwords, sending, unsubscribing,
        // accounts, settings, the AI assistance; and, whatever the setting
        // of filing, the screening decisions without a mail and the private
        // title (section 16).
        for m in [
            method::SET_PASSWORD,
            method::CANCEL_SEND,
            method::CONFIRM_SEND,
            method::LIST_PENDING_CONFIRMATIONS,
            method::RENAME_THREAD,
            method::DELETE_GROUP,
            method::SET_ADDRESS_SCREENING,
            method::SET_DOMAIN_SCREENING,
            method::SET_SENDER_KIND,
            method::UNSUBSCRIBE,
            method::ADD_ACCOUNT,
            method::REMOVE_ACCOUNT,
            method::IMPORT_MBOX,
            method::SYNC_NOW,
            method::RAW_GC,
            method::AI_RUN,
            method::EXPORT_MESSAGE,
            method::PREPARE_DRAFT,
            method::CONFIG_SYNC_STATUS,
            method::SET_SYNC_AUTHOR_REFUSED,
            method::REVERT_SYNC_AUTHOR,
            method::CONFIG_SYNC_VERIFY,
        ] {
            assert_eq!(check(Source::Mcp, m).unwrap_err().code, error_code::FORBIDDEN, "{m}");
        }
        // A method that does not exist is refused too, not routed.
        assert!(check(Source::Mcp, "drop_database").is_err());
    }

    #[test]
    fn only_the_app_updates_and_changes_protected_settings() {
        for m in APP_ONLY {
            assert!(check(Source::App, m).is_ok());
            for source in [Source::Cli, Source::Tui, Source::Web, Source::Mcp] {
                assert_eq!(check(source, m).unwrap_err().code, error_code::FORBIDDEN, "{m} for {source:?}");
            }
        }
    }

    #[test]
    fn a_refusal_says_what_to_do_instead() {
        assert_eq!(refusal(method::CANCEL_SEND).message(), "cancel_send is not available to AI agents");
        assert!(filing(false).unwrap_err().message.contains("Settings > AI Agents"));
        assert!(filing(true).is_ok());
        assert_eq!(refusal(method::RENAME_THREAD).message(), "rename_thread is not available to AI agents");
        assert_eq!(refusal(method::ADD_ACCOUNT).message(), "add_account is not available to AI agents");
    }
}
