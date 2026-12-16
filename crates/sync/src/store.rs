use std::fmt::Write as _;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use papercraft_sync_protocol::{
    DEFAULT_SERVER_URL, LocalDiscoverySummary, normalize_server_url, sanitize_device_name,
    sanitize_server_id,
};
use sha2::{Digest, Sha256};

use crate::types::{
    ACCOUNTS_DIR, ActiveAccountSession, ActiveWorkspaceTarget, GLOBAL_SYNC_FILE, GlobalSyncState,
    MAX_PROFILE_NICKNAME_LEN, MAX_REMEMBERED_SERVER_ACCOUNTS, PROFILES_DIR,
    RememberedServerAccount, SYNC_MANIFEST_FILE, SYNC_MANIFEST_SCHEMA_VERSION, SyncError,
    SyncManifest, server_urls_equivalent,
};

pub const WORKSPACE_LOCK_FILE: &str = ".papercraft.lock";

const RENAME_BACKOFF_MS: &[u64] = &[15, 25, 45, 75, 110, 150, 230];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StoreLoadOutcome<T> {
    Loaded(T),
    Missing,
    Corrupt(String),
    NewerSchema { found: u32, supported: u32 },
}

#[derive(Debug)]
pub enum WorkspaceLockOutcome {
    Acquired(fs::File),
    Busy,
    Unavailable(String),
}

static ATOMIC_WRITE_SEQ: AtomicU64 = AtomicU64::new(0);

pub fn sanitize_client_id(raw: &str) -> String {
    raw.trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        .take(64)
        .collect()
}

fn fallback_os_device_name() -> &'static str {
    #[cfg(target_os = "windows")]
    {
        "Windows Desktop"
    }
    #[cfg(target_os = "macos")]
    {
        "macOS"
    }
    #[cfg(target_os = "android")]
    {
        "Android Device"
    }
    #[cfg(all(
        not(target_os = "windows"),
        not(target_os = "macos"),
        not(target_os = "android")
    ))]
    {
        if cfg!(target_os = "linux") {
            "Linux Desktop"
        } else {
            "Desktop"
        }
    }
}

pub fn default_device_name() -> String {
    let raw = std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .unwrap_or_else(|_| fallback_os_device_name().to_string());
    sanitize_device_name(&raw)
}

pub fn sanitize_profile_nickname(raw: &str) -> String {
    let cleaned: String = raw
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_PROFILE_NICKNAME_LEN)
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        "Personal".to_string()
    } else {
        trimmed.to_string()
    }
}

pub fn sanitize_account_dir_segment(user_id: &str) -> String {
    let cleaned: String = user_id
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        .take(64)
        .collect();
    if cleaned.is_empty() {
        "default-user".to_string()
    } else {
        cleaned
    }
}

pub fn account_library_dir(root_dir: &Path, user_id: &str) -> PathBuf {
    root_dir
        .join(ACCOUNTS_DIR)
        .join(sanitize_account_dir_segment(user_id))
}

/// Returns the isolated local cache directory for `(server_url, user_id)` so identically named
/// accounts across distinct self-hosted servers cannot collide.
pub fn account_library_dir_for_server(root_dir: &Path, server_url: &str, user_id: &str) -> PathBuf {
    let norm = normalize_server_url(server_url)
        .unwrap_or_else(|_| server_url.trim().to_string())
        .to_ascii_lowercase();
    let mut hasher = Sha256::new();
    hasher.update(norm.as_bytes());
    let digest = hasher.finalize();
    let mut hash16 = String::with_capacity(16);
    for b in &digest[..8] {
        let _ = write!(&mut hash16, "{b:02x}");
    }
    root_dir.join(ACCOUNTS_DIR).join(format!(
        "{}__{hash16}",
        sanitize_account_dir_segment(user_id)
    ))
}

/// Resolves the offline-first local cache directory for `(server_url, user_id)`, reusing a
/// pre-existing legacy `accounts/<user_id>` directory when it belongs to `server_url` (or is
/// unstamped from older versions) while isolating distinct servers.
pub fn resolve_account_library_dir(root_dir: &Path, server_url: &str, user_id: &str) -> PathBuf {
    let norm = normalize_server_url(server_url).unwrap_or_else(|_| server_url.trim().to_string());
    let scoped = account_library_dir_for_server(root_dir, &norm, user_id);
    if scoped.exists() {
        return scoped;
    }
    let legacy = account_library_dir(root_dir, user_id);
    if legacy.exists() {
        match load_manifest_checked(&legacy) {
            StoreLoadOutcome::Loaded(m)
                if m.server_url
                    .as_deref()
                    .is_some_and(|owner| !owner.eq_ignore_ascii_case(&norm)) =>
            {
                return scoped;
            }
            _ => return legacy,
        }
    }
    scoped
}

/// Returns `true` when removing `candidate` for `(server_url, user_id)` cannot delete another
/// server's cache or an unreadable/newer-schema directory.
pub fn can_safely_delete_account_dir(
    root_dir: &Path,
    server_url: &str,
    user_id: &str,
    candidate: &Path,
) -> bool {
    let norm = normalize_server_url(server_url).unwrap_or_else(|_| server_url.trim().to_string());
    let scoped = account_library_dir_for_server(root_dir, &norm, user_id);
    if candidate == scoped {
        return true;
    }
    let legacy = account_library_dir(root_dir, user_id);
    if candidate != legacy {
        return false;
    }
    match load_manifest_checked(candidate) {
        StoreLoadOutcome::Loaded(m) => m
            .server_url
            .as_deref()
            .is_none_or(|owner| owner.eq_ignore_ascii_case(&norm)),
        StoreLoadOutcome::Missing => true,
        StoreLoadOutcome::Corrupt(_) | StoreLoadOutcome::NewerSchema { .. } => false,
    }
}

pub fn profile_library_dir(root_dir: &Path, local_profile_id: &str) -> PathBuf {
    root_dir
        .join(PROFILES_DIR)
        .join(sanitize_account_dir_segment(local_profile_id))
}

#[cfg(not(target_arch = "wasm32"))]
pub fn try_acquire_workspace_lock(root_dir: &Path) -> WorkspaceLockOutcome {
    if let Err(err) = fs::create_dir_all(root_dir) {
        return WorkspaceLockOutcome::Unavailable(format!(
            "failed to prepare `{}`: {err}",
            root_dir.display()
        ));
    }
    let lock_path = root_dir.join(WORKSPACE_LOCK_FILE);
    let mut opts = fs::OpenOptions::new();
    opts.create(true).read(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let file = match opts.open(&lock_path) {
        Ok(f) => f,
        Err(err) => {
            return WorkspaceLockOutcome::Unavailable(format!(
                "failed to open `{}`: {err}",
                lock_path.display()
            ));
        }
    };
    let result = file.try_lock();
    workspace_lock_outcome(file, result)
}

/// Maps a lock attempt to an outcome. Platforms whose standard library cannot lock files
/// (for example Android) run a single app instance, so the library opens normally there
/// instead of falling into read-only recovery; the open handle is kept as the marker.
#[cfg(not(target_arch = "wasm32"))]
fn workspace_lock_outcome(
    file: fs::File,
    result: Result<(), fs::TryLockError>,
) -> WorkspaceLockOutcome {
    match result {
        Ok(()) => WorkspaceLockOutcome::Acquired(file),
        Err(fs::TryLockError::WouldBlock) => WorkspaceLockOutcome::Busy,
        Err(fs::TryLockError::Error(err)) if err.kind() == std::io::ErrorKind::Unsupported => {
            log::warn!(
                "Workspace file locking is unavailable on this platform ({err}); continuing without an exclusive lock."
            );
            WorkspaceLockOutcome::Acquired(file)
        }
        Err(fs::TryLockError::Error(err)) => {
            WorkspaceLockOutcome::Unavailable(format!("workspace lock failed: {err}"))
        }
    }
}

#[cfg(target_arch = "wasm32")]
pub fn try_acquire_workspace_lock(_root_dir: &Path) -> WorkspaceLockOutcome {
    WorkspaceLockOutcome::Unavailable("workspace file lock unsupported on wasm32".to_string())
}

fn unique_temp_path(path: &Path) -> PathBuf {
    let seq = ATOMIC_WRITE_SEQ.fetch_add(1, Ordering::Relaxed);
    let mut tmp_os = path.as_os_str().to_os_string();
    tmp_os.push(format!(".tmp.{}.{seq}", std::process::id()));
    PathBuf::from(tmp_os)
}

fn write_and_sync_file(file: &mut fs::File, bytes: &[u8]) -> std::io::Result<()> {
    file.write_all(bytes)?;
    file.flush()?;
    match file.sync_data() {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::Unsupported => Ok(()),
        Err(err) => Err(err),
    }
}

#[cfg(unix)]
fn sync_parent_dir(path: &Path) {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
        && let Ok(dir) = fs::File::open(parent)
    {
        let _ = dir.sync_all();
    }
}

#[cfg(not(unix))]
fn sync_parent_dir(_path: &Path) {}

fn open_temp_file_for_atomic_write(tmp: &Path, private_mode: bool) -> std::io::Result<fs::File> {
    let mut opts = fs::OpenOptions::new();
    opts.create(true).truncate(true).write(true);
    #[cfg(unix)]
    if private_mode {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    #[cfg(not(unix))]
    let _ = private_mode;
    let file = opts.open(tmp)?;
    #[cfg(unix)]
    if private_mode {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(tmp, fs::Permissions::from_mode(0o600));
    }
    Ok(file)
}

fn write_bytes_atomic_impl(path: &Path, bytes: &[u8], private_mode: bool) -> Result<(), SyncError> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .map_err(|e| SyncError::Io(format!("failed to create `{}`: {e}", parent.display())))?;
    }
    let tmp = unique_temp_path(path);
    let mut file = open_temp_file_for_atomic_write(&tmp, private_mode)
        .map_err(|e| SyncError::Io(format!("failed to create `{}`: {e}", tmp.display())))?;
    if let Err(err) = write_and_sync_file(&mut file, bytes) {
        drop(file);
        let _ = fs::remove_file(&tmp);
        return Err(SyncError::Io(format!(
            "failed to write `{}`: {err}",
            tmp.display()
        )));
    }
    drop(file);

    // Retry replacement on Windows to survive transient antivirus/indexer locks
    // without ever deleting the existing destination file before rename succeeds.
    let mut last_err = None;
    for attempt in 0..=RENAME_BACKOFF_MS.len() {
        match fs::rename(&tmp, path) {
            Ok(()) => {
                sync_parent_dir(path);
                return Ok(());
            }
            Err(err) => {
                last_err = Some(err);
                if let Some(&delay_ms) = RENAME_BACKOFF_MS.get(attempt) {
                    std::thread::sleep(Duration::from_millis(delay_ms));
                }
            }
        }
    }
    let _ = fs::remove_file(&tmp);
    let err_detail = last_err.map_or_else(
        || "unknown rename failure".to_string(),
        |err| err.to_string(),
    );
    Err(SyncError::Io(format!(
        "failed to commit `{}`: {err_detail}",
        path.display()
    )))
}

pub fn write_bytes_atomic(path: &Path, bytes: &[u8]) -> Result<(), SyncError> {
    write_bytes_atomic_impl(path, bytes, false)
}

/// Atomically writes sensitive local data (such as cached credentials) with `0600` POSIX permissions.
pub fn write_bytes_atomic_private(path: &Path, bytes: &[u8]) -> Result<(), SyncError> {
    write_bytes_atomic_impl(path, bytes, true)
}

/// Moves `src` to `dst`, retrying transient locks and falling back to an atomic copy-then-remove
/// for regular files if cross-volume or lingering locks prevent `fs::rename`.
pub fn rename_with_retry(src: &Path, dst: &Path) -> std::io::Result<()> {
    let mut last_err = None;
    for attempt in 0..=RENAME_BACKOFF_MS.len() {
        match fs::rename(src, dst) {
            Ok(()) => {
                sync_parent_dir(dst);
                return Ok(());
            }
            Err(err) => {
                last_err = Some(err);
                if let Some(&delay_ms) = RENAME_BACKOFF_MS.get(attempt) {
                    std::thread::sleep(Duration::from_millis(delay_ms));
                }
            }
        }
    }
    if fs::symlink_metadata(src).is_ok_and(|meta| meta.is_file()) {
        let bytes = fs::read(src)?;
        write_bytes_atomic(dst, &bytes).map_err(std::io::Error::other)?;
        fs::remove_file(src)?;
        return Ok(());
    }
    Err(last_err.unwrap_or_else(|| std::io::Error::other("rename failed")))
}

pub fn sanitize_remembered_accounts(
    entries: Vec<RememberedServerAccount>,
) -> Vec<RememberedServerAccount> {
    let mut cleaned = Vec::with_capacity(entries.len().min(MAX_REMEMBERED_SERVER_ACCOUNTS));
    for mut entry in entries {
        entry.server_url = normalize_server_url(&entry.server_url)
            .unwrap_or_else(|_| DEFAULT_SERVER_URL.to_string());
        entry.user_id = entry.user_id.trim().to_string();
        entry.username = entry.username.trim().to_string();
        entry.display_name = entry.display_name.trim().to_string();
        entry.email = entry
            .email
            .take()
            .map(|e| e.trim().to_string())
            .filter(|e| !e.is_empty());
        entry.server_id = entry.server_id.as_deref().and_then(sanitize_server_id);
        if entry.user_id.is_empty() || entry.username.is_empty() {
            continue;
        }
        if let Some(existing) =
            cleaned
                .iter_mut()
                .find(|existing: &&mut RememberedServerAccount| {
                    existing.user_id == entry.user_id
                        && server_urls_equivalent(&existing.server_url, &entry.server_url)
                })
        {
            if existing.server_id.is_none() && entry.server_id.is_some() {
                existing.server_id = entry.server_id;
            }
            continue;
        }
        cleaned.push(entry);
        if cleaned.len() >= MAX_REMEMBERED_SERVER_ACCOUNTS {
            break;
        }
    }
    cleaned
}

pub fn sanitize_cached_sessions(entries: Vec<ActiveAccountSession>) -> Vec<ActiveAccountSession> {
    let mut cleaned = Vec::with_capacity(entries.len().min(MAX_REMEMBERED_SERVER_ACCOUNTS));
    for mut entry in entries {
        entry.server_url = normalize_server_url(&entry.server_url)
            .unwrap_or_else(|_| DEFAULT_SERVER_URL.to_string());
        entry.user.user_id = entry.user.user_id.trim().to_string();
        entry.user.username = entry.user.username.trim().to_string();
        entry.user.display_name = entry.user.display_name.trim().to_string();
        entry.user.email = entry
            .user
            .email
            .take()
            .map(|e| e.trim().to_string())
            .filter(|e| !e.is_empty());
        entry.device_name = sanitize_device_name(&entry.device_name);
        entry.server_id = entry.server_id.as_deref().and_then(sanitize_server_id);
        if entry.user.user_id.is_empty() || entry.user.username.is_empty() {
            continue;
        }
        if let Some(existing) = cleaned
            .iter_mut()
            .find(|existing: &&mut ActiveAccountSession| {
                existing.user.user_id == entry.user.user_id
                    && server_urls_equivalent(&existing.server_url, &entry.server_url)
            })
        {
            if existing.server_id.is_none() && entry.server_id.is_some() {
                existing.server_id = entry.server_id;
            }
            continue;
        }
        cleaned.push(entry);
        if cleaned.len() >= MAX_REMEMBERED_SERVER_ACCOUNTS {
            break;
        }
    }
    cleaned
}

pub fn load_global_state_checked(root_dir: &Path) -> StoreLoadOutcome<GlobalSyncState> {
    let path = root_dir.join(GLOBAL_SYNC_FILE);
    let raw = match fs::read_to_string(&path) {
        Ok(raw) => raw,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return StoreLoadOutcome::Missing,
        Err(err) => {
            log::warn!(
                "Failed reading global sync state `{}`: {err}",
                path.display()
            );
            return StoreLoadOutcome::Corrupt(format!(
                "failed to read `{}`: {err}",
                path.display()
            ));
        }
    };
    let mut parsed = match serde_json::from_str::<GlobalSyncState>(&raw) {
        Ok(parsed) => parsed,
        Err(err) => {
            log::warn!(
                "Ignoring malformed sync state file `{}`: {err}",
                path.display()
            );
            return StoreLoadOutcome::Corrupt(format!("malformed `{GLOBAL_SYNC_FILE}`: {err}"));
        }
    };
    parsed.server_url =
        normalize_server_url(&parsed.server_url).unwrap_or_else(|_| DEFAULT_SERVER_URL.to_string());
    parsed.device_name = sanitize_device_name(&parsed.device_name);
    let _ = parsed.migrate_legacy_session();
    parsed.remembered_server_accounts =
        sanitize_remembered_accounts(std::mem::take(&mut parsed.remembered_server_accounts));
    parsed.cached_server_sessions =
        sanitize_cached_sessions(std::mem::take(&mut parsed.cached_server_sessions));
    for sess in parsed.cached_server_sessions.clone() {
        if let Some(existing) = parsed.remembered_server_accounts.iter_mut().find(|r| {
            r.user_id == sess.user.user_id
                && server_urls_equivalent(&r.server_url, &sess.server_url)
        }) {
            if existing.server_id.is_none() && sess.server_id.is_some() {
                existing.server_id = sess.server_id;
            }
        } else {
            parsed.remember_server_account(&sess);
        }
    }
    if let ActiveWorkspaceTarget::Cloud {
        ref mut server_url,
        ref mut user_id,
    } = parsed.active_workspace
    {
        *server_url =
            normalize_server_url(server_url).unwrap_or_else(|_| DEFAULT_SERVER_URL.to_string());
        *user_id = user_id.trim().to_string();
        if user_id.is_empty() {
            parsed.active_workspace = ActiveWorkspaceTarget::Local;
        }
    }
    for profile in &mut parsed.local_profiles {
        profile.local_profile_id = sanitize_account_dir_segment(&profile.local_profile_id);
        profile.nickname = sanitize_profile_nickname(&profile.nickname);
    }
    if !parsed.server_configured
        && (!parsed.cached_server_sessions.is_empty()
            || !parsed.remembered_server_accounts.is_empty()
            || !parsed.server_url.eq_ignore_ascii_case(DEFAULT_SERVER_URL))
    {
        parsed.server_configured = true;
    }
    parsed.client_id = sanitize_client_id(&parsed.client_id);
    parsed.sanitize_release_notices();
    parsed.sanitize_preference_sync_flags();
    StoreLoadOutcome::Loaded(parsed)
}

pub fn load_global_state(root_dir: &Path) -> GlobalSyncState {
    match load_global_state_checked(root_dir) {
        StoreLoadOutcome::Loaded(parsed) => parsed,
        StoreLoadOutcome::Missing
        | StoreLoadOutcome::Corrupt(_)
        | StoreLoadOutcome::NewerSchema { .. } => {
            GlobalSyncState::with_defaults(default_device_name())
        }
    }
}

pub fn save_global_state(root_dir: &Path, state: &GlobalSyncState) -> Result<(), SyncError> {
    let bytes = serde_json::to_vec_pretty(state)
        .map_err(|e| SyncError::Io(format!("failed to serialize global sync state: {e}")))?;
    write_bytes_atomic_private(&root_dir.join(GLOBAL_SYNC_FILE), &bytes)
}

pub fn load_manifest_checked(library_dir: &Path) -> StoreLoadOutcome<SyncManifest> {
    let path = library_dir.join(SYNC_MANIFEST_FILE);
    let raw = match fs::read_to_string(&path) {
        Ok(raw) => raw,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return StoreLoadOutcome::Missing,
        Err(err) => {
            log::warn!("Failed reading sync manifest `{}`: {err}", path.display());
            return StoreLoadOutcome::Corrupt(format!(
                "failed to read `{SYNC_MANIFEST_FILE}`: {err}"
            ));
        }
    };
    let mut manifest = match serde_json::from_str::<SyncManifest>(&raw) {
        Ok(manifest) => manifest,
        Err(err) => {
            log::warn!("Malformed sync manifest `{}`: {err}", path.display());
            return StoreLoadOutcome::Corrupt(format!("malformed `{SYNC_MANIFEST_FILE}`: {err}"));
        }
    };
    if manifest.schema_version > SYNC_MANIFEST_SCHEMA_VERSION {
        return StoreLoadOutcome::NewerSchema {
            found: manifest.schema_version,
            supported: SYNC_MANIFEST_SCHEMA_VERSION,
        };
    }
    manifest.migrate_if_needed();
    if let Some(ref mut url) = manifest.server_url {
        if let Ok(norm) = normalize_server_url(url) {
            *url = norm;
        } else if url.trim().is_empty() {
            manifest.server_url = None;
        }
    }
    StoreLoadOutcome::Loaded(manifest)
}

pub fn load_manifest(library_dir: &Path) -> SyncManifest {
    match load_manifest_checked(library_dir) {
        StoreLoadOutcome::Loaded(manifest) => manifest,
        StoreLoadOutcome::Missing
        | StoreLoadOutcome::Corrupt(_)
        | StoreLoadOutcome::NewerSchema { .. } => SyncManifest::default(),
    }
}

pub fn save_manifest(library_dir: &Path, manifest: &SyncManifest) -> Result<(), SyncError> {
    let bytes = serde_json::to_vec_pretty(manifest)
        .map_err(|e| SyncError::Io(format!("failed to serialize sync manifest: {e}")))?;
    write_bytes_atomic(&library_dir.join(SYNC_MANIFEST_FILE), &bytes)
}

fn count_active_notebook_files(dir: &Path) -> usize {
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    let mut count = 0usize;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file()
            && path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                e.eq_ignore_ascii_case("pcraft") || e.eq_ignore_ascii_case("ncraft")
            })
        {
            count = count.saturating_add(1);
        }
    }
    count
}

/// Inspects a client library root directory and returns ONLY aggregate counts of
/// unsynced local accounts and their notebooks (no nicknames or titles are read or returned).
pub fn inspect_local_accounts_in_library(
    root_dir: &Path,
) -> Option<(String, LocalDiscoverySummary)> {
    let session_path = root_dir.join(GLOBAL_SYNC_FILE);
    if !session_path.is_file() {
        return None;
    }
    let global = load_global_state(root_dir);
    let client_id = if global.client_id.is_empty() {
        format!(
            "local-{}",
            sanitize_account_dir_segment(&global.device_name)
        )
    } else {
        global.client_id.clone()
    };
    if global.needs_initial_nickname {
        return Some((client_id, LocalDiscoverySummary::default()));
    }
    let accessible = global.accessible_local_profiles();
    let unsynced_local_accounts = accessible.len();
    let mut total_local_notebooks = 0usize;
    for profile in accessible {
        let dir = profile_library_dir(root_dir, &profile.local_profile_id);
        total_local_notebooks =
            total_local_notebooks.saturating_add(count_active_notebook_files(&dir));
    }
    Some((
        client_id,
        LocalDiscoverySummary {
            unsynced_local_accounts,
            total_local_notebooks,
        },
    ))
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod workspace_lock_tests {
    use super::*;

    struct TempDir(PathBuf);

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn temp_dir(tag: &str) -> TempDir {
        let dir = std::env::temp_dir().join(format!(
            "papercraft-lock-{tag}-{}-{}",
            std::process::id(),
            ATOMIC_WRITE_SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::create_dir_all(&dir);
        TempDir(dir)
    }

    #[test]
    fn platforms_without_file_locks_still_open_the_library_writable() {
        let dir = temp_dir("unsupported");
        let file = fs::File::create(dir.0.join(WORKSPACE_LOCK_FILE)).unwrap();
        let unsupported =
            std::io::Error::new(std::io::ErrorKind::Unsupported, "try_lock() not supported");
        assert!(matches!(
            workspace_lock_outcome(file, Err(fs::TryLockError::Error(unsupported))),
            WorkspaceLockOutcome::Acquired(_)
        ));
    }

    #[test]
    fn real_lock_failures_still_protect_the_library() {
        let dir = temp_dir("failure");
        let path = dir.0.join(WORKSPACE_LOCK_FILE);
        let denied = std::io::Error::new(std::io::ErrorKind::PermissionDenied, "denied");
        assert!(matches!(
            workspace_lock_outcome(
                fs::File::create(&path).unwrap(),
                Err(fs::TryLockError::Error(denied))
            ),
            WorkspaceLockOutcome::Unavailable(_)
        ));
        assert!(matches!(
            workspace_lock_outcome(
                fs::File::create(&path).unwrap(),
                Err(fs::TryLockError::WouldBlock)
            ),
            WorkspaceLockOutcome::Busy
        ));
    }
}
