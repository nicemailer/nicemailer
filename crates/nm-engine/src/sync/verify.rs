//! `nicemailer sync verify <account>`: the criterion of "perfect
//! retrieval" (`plan-imap.md`, section 4). Folder by folder, the server and
//! the database must have the same UIDs and the same flags, and every
//! complete message a raw file whose hash is checked.
//!
//! The verification opens a connection of its own, read-only like the
//! synchronization (`EXAMINE`), and reads `UID FETCH 1:* (FLAGS)` of each
//! folder: about 40 bytes a message. It changes nothing. Run while the
//! synchronization works, it may see a mail the server has and the
//! database not yet: the tests run it once the synchronization is idle.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::ErrorKind;
use std::sync::Arc;
use std::time::Instant;

use nm_api::{FolderVerify, SyncVerifyReport};
use nm_proto::imap::{FetchItems, ImapError, MailboxName, Session, Timeouts, Uids};
use nm_store::raw::Hash;
use nm_store::sync::ServerFlags;

use super::{AccountSpec, SyncHost, read};
use crate::config::AuthMethod;
use crate::oauth2::Oauth;
use crate::probe::imap_spec;
use crate::secrets::{self, Secrets};

/// Differences listed per kind, at most.
const LIST_MAX: usize = 20;

/// Result of [`verify_blocking`]: the user-facing report plus every account id
/// whose body queue must be reloaded after `--repair` reset shared raw blobs.
pub struct VerifyOutcome {
    pub report: SyncVerifyReport,
    pub refetch_accounts: BTreeSet<i64>,
}

/// Runs the verification on a thread of the caller (blocking): it builds
/// its own runtime, like the workers.
pub fn verify_blocking(
    spec: &AccountSpec,
    secrets: Arc<dyn Secrets>,
    oauth: Arc<Oauth>,
    host: Arc<dyn SyncHost>,
    skip_hash: bool,
    repair: bool,
) -> Result<VerifyOutcome, String> {
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
    rt.block_on(verify(spec, secrets.as_ref(), &oauth, host.as_ref(), skip_hash, repair))
}

async fn verify(
    spec: &AccountSpec,
    secrets: &dyn Secrets,
    oauth: &Oauth,
    host: &dyn SyncHost,
    skip_hash: bool,
    repair: bool,
) -> Result<VerifyOutcome, String> {
    let started = Instant::now();
    let cfg = &spec.config;
    let mut s = Session::connect(&imap_spec(cfg), Timeouts::default()).await.map_err(|e| e.to_string())?;
    s.set_trace_label(&format!("{}/verify", spec.key));
    // Verifying reads only.
    s.forbid_writes();
    login(&mut s, spec, secrets, oauth).await?;
    let account_id = spec.account_id;
    let folders = read(host, |st| st.account_sync_folders(account_id)).map_err(|e| e.to_string())?;
    // Ignore `\Noselect` / `\NonExistent` hierarchy nodes so they never abort
    // `EXAMINE`.
    let listed: BTreeSet<String> = s
        .list()
        .await
        .map_err(|e| e.to_string())?
        .into_iter()
        .filter(|e| e.selectable())
        .map(|e| e.name.name)
        .collect();

    // Phase 1: IMAP comparison across every folder, then close the session
    // before disk hashing so long SHA-256 scans never trigger a server idle
    // disconnect mid-verify.
    let mut pending_folders: Vec<(i64, FolderVerify)> = Vec::new();
    for (f, _, _) in folders {
        if !listed.contains(&f.path) {
            // Not a difference of the synchronization: reported by
            // `sync status` (`missing_on_server`).
            continue;
        }
        let mut v = FolderVerify { path: f.path.clone(), role: f.role.clone(), ..Default::default() };
        let sel = s.examine(&MailboxName::new(&f.path), None).await.map_err(|e| format!("{}: {e}", f.path))?;
        if sel.uid_validity != f.uidvalidity {
            v.uidvalidity_differs = sel.uid_validity;
        }
        let server: BTreeMap<u32, ServerFlags> = if sel.exists == 0 {
            BTreeMap::new()
        } else {
            let items = FetchItems { flags: true, ..FetchItems::default() };
            s.uid_fetch(&Uids::From(1), &items)
                .await
                .map_err(|e| format!("{}: {e}", f.path))?
                .into_iter()
                .filter_map(|m| Some((m.uid?, ServerFlags::parse(m.flags.as_deref().unwrap_or(&[])))))
                .collect()
        };
        let folder_id = f.id;
        let local: BTreeMap<u32, ServerFlags> =
            read(host, |st| st.known_messages(folder_id)).map_err(|e| e.to_string())?.into_iter().map(|k| (k.uid, k.flags)).collect();
        v.server_messages = server.len() as u64;
        v.local_messages = local.len() as u64;
        for (uid, flags) in &server {
            match local.get(uid) {
                None => push(&mut v.missing_locally, &mut v.missing_locally_count, *uid),
                Some(l) if l != flags => push(&mut v.flags_differ, &mut v.flags_differ_count, *uid),
                Some(_) => {}
            }
        }
        for uid in local.keys() {
            if !server.contains_key(uid) {
                push(&mut v.extra_locally, &mut v.extra_locally_count, *uid);
            }
        }
        pending_folders.push((folder_id, v));
    }
    s.logout().await;

    // Phase 2: local raw file verification (deduplicated by content hash so
    // duplicate copies across folders are only decompressed and hashed once).
    // Cached value: `Option<(error_message, repairable)>`.
    let mut hash_cache: HashMap<Hash, Option<(String, bool)>> = HashMap::new();
    let mut repaired_hashes: BTreeSet<Hash> = BTreeSet::new();
    let mut refetch_accounts: BTreeSet<i64> = BTreeSet::new();
    let mut report = SyncVerifyReport { account: spec.key.clone(), ok: true, ..Default::default() };

    for (folder_id, mut v) in pending_folders {
        let (bodies, missing) = read(host, |st| st.folder_bodies(folder_id)).map_err(|e| e.to_string())?;
        v.bodies_missing = missing;
        for (uid, hash) in bodies {
            let outcome = hash_cache
                .entry(hash)
                .or_insert_with(|| check_raw_file(host.raw(), &hash, skip_hash))
                .clone();
            v.bodies_checked += 1;
            if let Some((p, repairable)) = outcome {
                if repair && repairable && repaired_hashes.insert(hash) {
                    let raw = host.raw().clone();
                    let r = super::write(host, |st| Ok((st.raw_damaged(&raw, &hash)?, nm_store::ChangeSet::default())))
                        .map_err(|e| e.to_string())?;
                    report.repaired += r.refetch;
                    refetch_accounts.extend(r.accounts);
                }
                if v.raw_problems.len() < LIST_MAX {
                    v.raw_problems.push(format!("{uid}: {p}"));
                }
            }
        }
        let clean = v.missing_locally_count + v.extra_locally_count + v.flags_differ_count == 0
            && v.uidvalidity_differs.is_none()
            && v.raw_problems.is_empty();
        report.ok &= clean;
        report.folders.push(v);
    }
    report.seconds = started.elapsed().as_secs_f64();
    Ok(VerifyOutcome { report, refetch_accounts })
}

/// Checks one raw file on disk. Returns `None` when healthy, or
/// `Some((reason, repairable))` when missing/damaged or unreadable. Transient
/// OS errors (such as `PermissionDenied` or file descriptor exhaustion) are
/// reported but marked `repairable = false` so `--repair` never sets aside
/// intact files during a temporary OS glitch.
fn check_raw_file(raw: &nm_store::raw::RawStore, hash: &Hash, skip_hash: bool) -> Option<(String, bool)> {
    if skip_hash {
        return match std::fs::metadata(raw.path(hash)) {
            Ok(_) => None,
            Err(e) if e.kind() == ErrorKind::NotFound => Some(("raw file missing".to_string(), true)),
            Err(e) => Some((e.to_string(), false)),
        };
    }
    match raw.verify(hash) {
        Ok(true) => None,
        Ok(false) => Some(("raw file missing".to_string(), true)),
        Err(e) => {
            // `zstd::stream::read::Decoder` reports malformed frames (e.g.
            // "Unknown frame descriptor") as `ErrorKind::Other` with no OS
            // errno, whereas transient OS failures (`PermissionDenied`,
            // `EMFILE`, `EIO`) carry an OS errno or a distinct `ErrorKind`.
            let repairable = matches!(e.kind(), ErrorKind::InvalidData | ErrorKind::UnexpectedEof | ErrorKind::NotFound)
                || (e.kind() == ErrorKind::Other && e.raw_os_error().is_none());
            Some((e.to_string(), repairable))
        }
    }
}

fn push(list: &mut Vec<u32>, count: &mut u64, uid: u32) {
    *count += 1;
    if list.len() < LIST_MAX {
        list.push(uid);
    }
}

/// Logs in as the worker does: the password, or for an OAuth2 account
/// (Outlook, Microsoft 365) an access token, the one in memory else one
/// renewed, and a new one once if the server refuses it (`oauth2.md`,
/// section 6). The verification read a password only, and an OAuth2
/// account, which has none, could not be verified.
pub(super) async fn login(s: &mut Session, spec: &AccountSpec, secrets: &dyn Secrets, oauth: &Oauth) -> Result<(), String> {
    let cfg = &spec.config;
    let user = &cfg.imap.username;
    if cfg.auth != AuthMethod::Oauth2 {
        let password = secrets::imap_password(secrets, &spec.key, cfg).map_err(|r| r.message(&spec.key, cfg))?;
        return s.login(user, &password).await.map_err(|e| e.to_string());
    }
    let token = oauth.access_token(&spec.key, cfg, secrets).await.map_err(|e| e.why().message())?;
    match s.login_oauth2(user, &token).await {
        // A token the core believed valid, refused (revoked, or renewed by
        // another Mac): a new one, once. The session stays usable after a
        // refused AUTHENTICATE.
        Err(ImapError::AuthFailed(_)) => {
            let token = oauth.access_token_forced(&spec.key, cfg, secrets).await.map_err(|e| e.why().message())?;
            s.login_oauth2(user, &token).await.map_err(|e| e.to_string())
        }
        r => r.map_err(|e| e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn check_raw_file_distinguishes_corrupt_zstd_from_os_errors() {
        let dir = tempfile::tempdir().unwrap();
        let raw = nm_store::raw::RawStore::open(dir.path()).unwrap();
        let written = raw.write(b"Subject: hi\r\n\r\nbody\r\n").unwrap();

        // Intact file passes.
        assert!(check_raw_file(&raw, &written.hash, false).is_none());

        // Missing file is repairable.
        assert_eq!(check_raw_file(&raw, &[0xAB; 32], false).map(|(_, r)| r), Some(true));
        assert_eq!(check_raw_file(&raw, &[0xAB; 32], true).map(|(_, r)| r), Some(true));

        // Corrupt zstd frame (ErrorKind::Other with no OS errno) is repairable.
        let path = raw.path(&written.hash);
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        std::fs::write(&path, b"not zstd at all").unwrap();
        assert_eq!(check_raw_file(&raw, &written.hash, false).map(|(_, r)| r), Some(true));

        // PermissionDenied is NOT repairable (avoid quarantining intact files on OS glitches).
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000)).unwrap();
        if std::fs::File::open(&path).is_err() {
            assert_eq!(check_raw_file(&raw, &written.hash, false).map(|(_, r)| r), Some(false));
        }
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    }
}
