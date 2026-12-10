//! The methods of the settings shared between Macs
//! (`synchronisation-configuration.md`, sections 7 and 8): their state,
//! the authors refused or accepted again, the undoing of an author's
//! changes, and the comparison of the server with the database.
//!
//! The work itself is elsewhere: the worker of each account reads and
//! writes the folder (`nm-engine`, `sync/config_sync.rs`), the database
//! keeps the outbox, the authors and the history (`nm-store`,
//! `config_sync.rs`). Here, the account key of the client becomes the
//! account of the database, and each change is announced.

use std::sync::Arc;

use nm_api::reason;
use nm_api::{
    AccountConfigSync, ConfigSyncStatus, ConfigSyncStatusParams, ConfigSyncVerifyParams, ConfigSyncVerifyReport, Event,
    RevertSyncAuthorParams, RevertSyncAuthorResult, RpcError, SetSyncAuthorRefusedParams, SetSyncAuthorRefusedResult,
    SyncAuthorView, error_code,
};
use nm_core::Source;
use nm_engine::sync::{AccountSpec, SyncHost};

use crate::sync::CoreHost;
use crate::{Core, rights, with_reader, with_store};

/// The worker's settings of an account that shares its settings; the
/// refusal otherwise. Only an account with a worker can: an archive, or a
/// disabled account, has no folder to read.
fn sharing(core: &Core, key: &str) -> Result<AccountSpec, RpcError> {
    let syncer = core.syncer.get().ok_or_else(|| RpcError::internal("synchronization not started"))?;
    let Some(spec) = syncer.spec(key) else {
        return Err(RpcError::new(error_code::NOT_FOUND, reason::ACCOUNT_NOT_SYNCHRONIZED.with("account", key)));
    };
    if !spec.config.config_sync || spec.config.read_only {
        return Err(RpcError::new(error_code::INVALID_PARAMS, reason::CONFIG_SYNC_OFF.with("account", key)));
    }
    Ok(spec)
}

/// `config_sync_status`: the state of each account that shares its
/// settings, read now from the database.
pub async fn status(core: &Arc<Core>, p: ConfigSyncStatusParams) -> Result<ConfigSyncStatus, RpcError> {
    let specs: Vec<AccountSpec> = match &p.account {
        Some(key) => vec![sharing(core, key)?],
        None => {
            let syncer = core.syncer.get().ok_or_else(|| RpcError::internal("synchronization not started"))?;
            syncer
                .status()
                .into_iter()
                .filter_map(|a| syncer.spec(&a.key))
                .filter(|s| s.config.config_sync && !s.config.read_only)
                .collect()
        }
    };
    let accounts = with_reader(core, move |st| {
        // Order matches `list_accounts` (`ORDER BY position, id`) as
        // documented on `ConfigSyncStatus.accounts`.
        let order: std::collections::HashMap<i64, usize> =
            st.list_account_rows()?.into_iter().enumerate().map(|(i, r)| (r.id, i)).collect();
        let mut specs = specs;
        specs.sort_by_key(|s| (order.get(&s.account_id).copied().unwrap_or(usize::MAX), s.account_id));
        let mut out = Vec::with_capacity(specs.len());
        for spec in specs {
            let id = spec.account_id;
            let state = st.config_sync_state(id)?;
            let outbox = st.config_sync_outbox_status(id)?;
            out.push(AccountConfigSync {
                account_id: id,
                key: spec.key,
                author: spec.config.config_sync_author.unwrap_or_default(),
                folder: st.config_sync_folder_path(id)?,
                read: state.as_ref().is_some_and(|s| s.uidvalidity.is_some()),
                problem: state.and_then(|s| s.problem),
                outbox: outbox.count as u64,
                outbox_since: outbox.first,
                pending: st.config_sync_pending_count(id)? as u64,
                authors: st
                    .list_sync_authors(id)?
                    .into_iter()
                    .map(|a| SyncAuthorView { name: a.name, first_seen: a.date_first_seen, refused: a.date_refused })
                    .collect(),
            });
        }
        Ok(out)
    })
    .await?;
    Ok(ConfigSyncStatus { accounts })
}

/// `set_sync_author_refused`: refuses an author's changes, or accepts them
/// again. Accepting reads the whole folder again at once, on the work
/// connection of the account: the author's entries in the stock and the
/// updates then apply.
pub async fn set_author_refused(core: &Arc<Core>, p: SetSyncAuthorRefusedParams, source: Source) -> Result<SetSyncAuthorRefusedResult, RpcError> {
    rights::human(source)?;
    let spec = sharing(core, &p.account)?;
    let id = spec.account_id;
    let (author, refused) = (p.author.clone(), p.refused);
    let (known, before) = with_store(core, move |st| {
        let before = st.list_sync_authors(id)?.into_iter().find(|a| a.name == author).map(|a| a.date_refused.is_some());
        let known = st.set_sync_author_refused(id, &author, refused)?;
        Ok((known, before))
    })
    .await?;
    if !known {
        return Err(RpcError::new(error_code::NOT_FOUND, reason::SYNC_AUTHOR_UNKNOWN.with("author", p.author)));
    }
    let changed = before != Some(p.refused);
    if changed {
        core.events.lock().unwrap().push(Event::ConfigSyncChanged { account_id: id });
        if !p.refused
            && let Some(syncer) = core.syncer.get()
        {
            syncer.config_sync_now(&spec.key);
        }
    }
    Ok(SetSyncAuthorRefusedResult { changed })
}

/// `revert_sync_author`: puts back what the author's changes replaced,
/// entry by entry, unless they changed since. The values put back are
/// changes of this Mac, by `source`, sent to the other Macs like any.
pub async fn revert_author(core: &Arc<Core>, p: RevertSyncAuthorParams, source: Source) -> Result<RevertSyncAuthorResult, RpcError> {
    rights::human(source)?;
    let spec = sharing(core, &p.account)?;
    let id = spec.account_id;
    let author = p.author.clone();
    let core2 = core.clone();
    let reverted = with_store(core, move |st| {
        if !st.list_sync_authors(id)?.iter().any(|a| a.name == author) {
            return Ok(None);
        }
        let (n, changes) = st.revert_sync_author(id, &author, source)?;
        // Emitted with the store's lock held, like every command's events.
        core2.events.lock().unwrap().emit(&changes);
        Ok(Some(n))
    })
    .await?;
    let Some(n) = reverted else {
        return Err(RpcError::new(error_code::NOT_FOUND, reason::SYNC_AUTHOR_UNKNOWN.with("author", p.author)));
    };
    Ok(RevertSyncAuthorResult { reverted: n as u64 })
}

/// `config_sync_verify`: on a blocking thread, with a connection of its
/// own, like `sync_verify`.
pub async fn verify(core: &Arc<Core>, p: ConfigSyncVerifyParams) -> Result<ConfigSyncVerifyReport, RpcError> {
    let spec = sharing(core, &p.account)?;
    let id = spec.account_id;
    if with_reader(core, move |st| st.config_sync_folder_path(id)).await?.is_none() {
        return Err(RpcError::new(error_code::NOT_FOUND, reason::CONFIG_SYNC_NOT_READ.with("account", p.account.as_str())));
    }
    let secrets = core.engine.lock().unwrap().secrets();
    let host: Arc<dyn SyncHost> = Arc::new(CoreHost(core.clone()));
    let oauth = core.oauth.clone();
    tokio::task::spawn_blocking(move || nm_engine::sync::config_sync::verify_blocking(&spec, secrets, oauth, host))
        .await
        .map_err(RpcError::internal)?
        .map_err(|e| RpcError::new(error_code::SERVER, reason::IMAP_FAILED.with("server_text", e)))
}
