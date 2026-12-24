pub mod bookmarks;
pub mod history_downloads;
pub mod sessions_notes;
pub mod settings_workspaces;

pub use crate::secrets::{
    harden_path_user_only_acl, harden_path_user_only_acl_if_needed, is_path_user_only_acl_hardened,
};
pub use bookmarks::{decode_html_entities, parse_netscape_bookmarks_html};
pub use history_downloads::is_transient_auth_or_redirect_url;

use crate::models::{
    default_workspaces, now_millis, Bookmark, BrowserSettings, DownloadItem, ExtensionsManifest,
    HistoryEntry, ProfilesManifest, ReadingListItem, SessionData, SessionSnapshot, SiteBoostConfig,
    SitePermissionEntry, TabGroup, Workspace,
};
use serde::{de::DeserializeOwned, Serialize};
use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use uuid::Uuid;

const WRITE_DEBOUNCE: Duration = Duration::from_millis(250);
const SENTINEL_FILENAME: &str = "session.active";
const PROFILE_LOCK_FILENAME: &str = "profile.lock";
const STARTUP_SENSITIVE_FILES: &[&str] = &[
    "settings.json",
    "vault.enc.json",
    "vault.hello.json",
    "vault.lockout.json",
    "vault.lockout.key",
    "sync.state.json",
    "profiles.json",
    "extensions.json",
];

type WriteJob = Box<dyn FnOnce() -> serde_json::Result<String> + Send>;

enum WriteCmd {
    Enqueue { path: PathBuf, job: WriteJob },
    Flush(Sender<()>),
    Shutdown,
}

pub(crate) struct BackgroundWriter {
    tx: Sender<WriteCmd>,
    handle: Option<JoinHandle<()>>,
}

impl BackgroundWriter {
    fn spawn() -> Self {
        let (tx, rx) = mpsc::channel::<WriteCmd>();
        let handle = thread::Builder::new()
            .name("aether-storage-writer".into())
            .spawn(move || {
                let mut pending: HashMap<PathBuf, WriteJob> = HashMap::new();
                let mut deadline: Option<Instant> = None;

                let flush_all = |pending: &mut HashMap<PathBuf, WriteJob>| {
                    for (path, job) in pending.drain() {
                        match job() {
                            Ok(payload) => {
                                if let Err(err) = write_string_atomic(&path, &payload) {
                                    eprintln!(
                                        "[aether-storage] failed atomic write to {}: {err}",
                                        path.display()
                                    );
                                }
                            }
                            Err(err) => {
                                eprintln!(
                                    "[aether-storage] failed serializing write for {}: {err}",
                                    path.display()
                                );
                            }
                        }
                    }
                };

                loop {
                    let msg = match deadline {
                        Some(dl) => {
                            let wait = dl.saturating_duration_since(Instant::now());
                            match rx.recv_timeout(wait) {
                                Ok(cmd) => Some(cmd),
                                Err(RecvTimeoutError::Timeout) => {
                                    flush_all(&mut pending);
                                    deadline = None;
                                    continue;
                                }
                                Err(RecvTimeoutError::Disconnected) => None,
                            }
                        }
                        None => rx.recv().ok(),
                    };

                    match msg {
                        Some(WriteCmd::Enqueue { path, job }) => {
                            pending.insert(path, job);
                            if deadline.is_none() {
                                deadline = Some(Instant::now() + WRITE_DEBOUNCE);
                            }
                        }
                        Some(WriteCmd::Flush(ack)) => {
                            flush_all(&mut pending);
                            deadline = None;
                            let _ = ack.send(());
                        }
                        Some(WriteCmd::Shutdown) | None => {
                            flush_all(&mut pending);
                            break;
                        }
                    }
                }
            })
            .ok();

        Self { tx, handle }
    }

    pub(crate) fn schedule<T: Serialize + Clone + Send + 'static>(
        &self,
        path: PathBuf,
        data: &T,
        pretty: bool,
    ) {
        self.schedule_owned(path, data.clone(), pretty);
    }

    pub(crate) fn schedule_arc<T: Serialize + Send + Sync + 'static>(
        &self,
        path: PathBuf,
        data: Arc<T>,
        pretty: bool,
    ) {
        let job: WriteJob = Box::new(move || {
            if pretty {
                serde_json::to_string_pretty(&*data)
            } else {
                serde_json::to_string(&*data)
            }
        });
        if let Err(mpsc::SendError(WriteCmd::Enqueue { path, job })) =
            self.tx.send(WriteCmd::Enqueue { path, job })
        {
            match job() {
                Ok(payload) => {
                    if let Err(err) = write_string_atomic(&path, &payload) {
                        eprintln!(
                            "[aether-storage] fallback atomic write failed for {}: {err}",
                            path.display()
                        );
                    }
                }
                Err(err) => {
                    eprintln!(
                        "[aether-storage] fallback serialization failed for {}: {err}",
                        path.display()
                    );
                }
            }
        }
    }

    pub(crate) fn schedule_owned<T: Serialize + Send + 'static>(
        &self,
        path: PathBuf,
        data: T,
        pretty: bool,
    ) {
        let job: WriteJob = Box::new(move || {
            if pretty {
                serde_json::to_string_pretty(&data)
            } else {
                serde_json::to_string(&data)
            }
        });
        if let Err(mpsc::SendError(WriteCmd::Enqueue { path, job })) =
            self.tx.send(WriteCmd::Enqueue { path, job })
        {
            match job() {
                Ok(payload) => {
                    if let Err(err) = write_string_atomic(&path, &payload) {
                        eprintln!(
                            "[aether-storage] fallback atomic write failed for {}: {err}",
                            path.display()
                        );
                    }
                }
                Err(err) => {
                    eprintln!(
                        "[aether-storage] fallback serialization failed for {}: {err}",
                        path.display()
                    );
                }
            }
        }
    }

    fn flush(&self) {
        let (ack_tx, ack_rx) = mpsc::channel();
        if self.tx.send(WriteCmd::Flush(ack_tx)).is_ok() {
            let _ = ack_rx.recv_timeout(Duration::from_secs(5));
        }
    }
}

impl Drop for BackgroundWriter {
    fn drop(&mut self) {
        let _ = self.tx.send(WriteCmd::Shutdown);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

/// Crash-safe debounced async JSON persistence layer in `%APPDATA%/AetherBrowser`.
pub struct StorageManager {
    pub(crate) data_dir: PathBuf,
    pub(crate) _profile_lock: Option<fs::File>,
    pub(crate) writer: BackgroundWriter,
    pub(crate) unclean_shutdown_detected: bool,
    pub(crate) settings: BrowserSettings,
    pub(crate) settings_encrypted_ai_key_raw: Option<String>,
    pub(crate) settings_encrypted_proxy_url_raw: Option<String>,
    pub(crate) bookmarks: Arc<Vec<Bookmark>>,
    pub(crate) history: history_downloads::HistoryLru,
    pub(crate) history_slice_cache: OnceLock<Arc<Vec<HistoryEntry>>>,
    pub(crate) last_history_persist_at: Option<Instant>,
    pub(crate) history_dirty: AtomicBool,
    pub(crate) workspaces: Arc<Vec<Workspace>>,
    pub(crate) tab_groups: Arc<Vec<TabGroup>>,
    pub(crate) session: Option<SessionData>,
    pub(crate) reading_list: Arc<Vec<ReadingListItem>>,
    pub(crate) quick_notes: String,
    pub(crate) boosts: Arc<HashMap<String, SiteBoostConfig>>,
    pub(crate) session_snapshots: Arc<Vec<SessionSnapshot>>,
    pub(crate) permissions: Arc<Vec<SitePermissionEntry>>,
    pub(crate) downloads: Arc<Vec<DownloadItem>>,
    pub(crate) last_download_persist_at: Option<Instant>,
    pub(crate) downloads_dirty: bool,
    pub(crate) profiles_manifest: ProfilesManifest,
    pub(crate) extensions_manifest: ExtensionsManifest,
}

fn try_acquire_profile_lock(data_dir: &Path) -> std::io::Result<fs::File> {
    let lock_path = data_dir.join(PROFILE_LOCK_FILENAME);
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(&lock_path)?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(fs::TryLockError::WouldBlock) => Err(std::io::Error::new(
            std::io::ErrorKind::WouldBlock,
            format!(
                "Profile directory '{}' is already locked by another instance",
                data_dir.display()
            ),
        )),
        Err(fs::TryLockError::Error(err)) => Err(err),
    }
}

fn harden_data_dir_and_sensitive_files(data_dir: &Path) {
    // Single-object O(1) directory ACL with `(OI)(CI)` inheritance for newly created children
    // (via `SetKernelObjectSecurity`; skips on repeat launches and never walks existing `WebView2Profile/`).
    if let Err(err) = harden_path_user_only_acl_if_needed(data_dir) {
        eprintln!(
            "[aether-storage] warning: could not harden ACL on {}: {err}",
            data_dir.display()
        );
    }
    // Apply user-only file ACLs strictly to direct sensitive files in `data_dir`.
    for filename in STARTUP_SENSITIVE_FILES {
        let file_path = data_dir.join(filename);
        if file_path.is_file() {
            if let Err(err) = harden_path_user_only_acl_if_needed(&file_path) {
                eprintln!(
                    "[aether-storage] warning: could not harden ACL on {}: {err}",
                    file_path.display()
                );
            }
        }
    }
}

fn load_settings_single_parse(path: &Path) -> BrowserSettings {
    let Ok(raw) = fs::read_to_string(path) else {
        return BrowserSettings::default();
    };
    match serde_json::from_str::<serde_json::Value>(&raw) {
        Ok(val) => {
            let predates_onboarding = val
                .as_object()
                .is_some_and(|obj| !obj.contains_key("onboardingCompleted"));
            match serde_json::from_value::<BrowserSettings>(val) {
                Ok(mut settings) => {
                    if predates_onboarding {
                        settings.onboarding_completed = true;
                    }
                    settings
                }
                Err(_) => {
                    if !raw.trim().is_empty() {
                        backup_corrupt_file(path);
                    }
                    BrowserSettings::default()
                }
            }
        }
        Err(_) => {
            if !raw.trim().is_empty() {
                backup_corrupt_file(path);
            }
            BrowserSettings::default()
        }
    }
}

impl StorageManager {
    pub fn default_data_dir() -> PathBuf {
        dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("AetherBrowser")
    }

    /// Acquires an exclusive OS file lock (`profile.lock`) on `data_dir` before loading state.
    /// Returns `Err(WouldBlock)` if another active `StorageManager` holds the lock.
    pub fn try_new(data_dir: PathBuf) -> std::io::Result<Self> {
        fs::create_dir_all(&data_dir)?;
        harden_data_dir_and_sensitive_files(&data_dir);
        let lock = try_acquire_profile_lock(&data_dir)?;
        Ok(Self::init_with_lock(data_dir, Some(lock)))
    }

    pub fn new(data_dir: PathBuf) -> Self {
        let _ = fs::create_dir_all(&data_dir);
        harden_data_dir_and_sensitive_files(&data_dir);
        let lock = match try_acquire_profile_lock(&data_dir) {
            Ok(file) => Some(file),
            Err(err) => {
                eprintln!(
                    "[aether-storage] warning: could not acquire exclusive profile lock at {}: {err}",
                    data_dir.display()
                );
                None
            }
        };
        Self::init_with_lock(data_dir, lock)
    }

    fn init_with_lock(data_dir: PathBuf, profile_lock: Option<fs::File>) -> Self {
        let sentinel_path = data_dir.join(SENTINEL_FILENAME);
        let sentinel_exists = sentinel_path.exists();

        let settings_path = data_dir.join("settings.json");
        let mut settings = load_settings_single_parse(&settings_path);
        let mut settings_encrypted_ai_key_raw: Option<String> = None;
        let mut settings_encrypted_proxy_url_raw: Option<String> = None;
        let mut migrate_plaintext_secret = false;
        if !settings.ai_api_key.is_empty() {
            if crate::secrets::is_encrypted_secret(&settings.ai_api_key) {
                let raw_cipher = settings.ai_api_key.clone();
                match crate::secrets::decrypt_secret(&raw_cipher) {
                    Ok(plain) => settings.ai_api_key = plain,
                    Err(_) => {
                        // Preserve unreadable DPAPI ciphertext blob so subsequent settings writes
                        // do not permanently wipe the key.
                        settings_encrypted_ai_key_raw = Some(raw_cipher);
                        settings.ai_api_key.clear();
                    }
                }
            } else {
                // Legacy plaintext key on disk: keep decrypted in memory and auto-migrate on disk.
                migrate_plaintext_secret = true;
            }
        }
        if !settings.tunnel.custom_proxy_url.is_empty() {
            if crate::secrets::is_encrypted_secret(&settings.tunnel.custom_proxy_url) {
                let raw_cipher = settings.tunnel.custom_proxy_url.clone();
                match crate::secrets::decrypt_secret(&raw_cipher) {
                    Ok(plain) => settings.tunnel.custom_proxy_url = plain,
                    Err(_) => {
                        settings_encrypted_proxy_url_raw = Some(raw_cipher);
                        settings.tunnel.custom_proxy_url.clear();
                    }
                }
            } else {
                // Legacy plaintext proxy URL on disk: keep decrypted in memory and auto-migrate.
                migrate_plaintext_secret = true;
            }
        }
        if migrate_plaintext_secret {
            if let Ok(disk_settings) = settings_workspaces::encrypt_settings_for_disk(
                &settings,
                settings_encrypted_ai_key_raw.as_deref(),
                settings_encrypted_proxy_url_raw.as_deref(),
            ) {
                if disk_settings.ai_api_key != settings.ai_api_key
                    || disk_settings.tunnel.custom_proxy_url != settings.tunnel.custom_proxy_url
                {
                    let _ = write_json_atomic(&settings_path, &disk_settings);
                }
            }
        }
        let (
            (bookmarks, history, reading_list, quick_notes, session_snapshots, downloads),
            (
                mut workspaces,
                tab_groups,
                session,
                boosts,
                permissions,
                profiles_manifest,
                extensions_manifest,
            ),
        ) = thread::scope(|s| {
            let dir = &data_dir;
            let secondary = s.spawn(move || {
                (
                    read_json(&dir.join("bookmarks.json")).unwrap_or_default(),
                    read_json(&dir.join("history.json")).unwrap_or_default(),
                    read_json(&dir.join("reading-list.json")).unwrap_or_default(),
                    read_json(&dir.join("notes.json")).unwrap_or_default(),
                    read_json(&dir.join("session-snapshots.json")).unwrap_or_default(),
                    read_json(&dir.join("downloads.json")).unwrap_or_default(),
                )
            });
            let ws: Vec<Workspace> = read_json(&dir.join("workspaces.json")).unwrap_or_default();
            let tg = read_json(&dir.join("groups.json")).unwrap_or_default();
            let sess: Option<SessionData> = read_json(&dir.join("session.json"));
            let b = settings_workspaces::read_boosts_compat(&dir.join("boosts.json"));
            let perms = read_json(&dir.join("permissions.json")).unwrap_or_default();
            let profs: ProfilesManifest = load_profiles_manifest(dir);
            let exts: ExtensionsManifest = load_extensions_manifest(dir);
            let sec_res = secondary.join().unwrap_or_default();
            (sec_res, (ws, tg, sess, b, perms, profs, exts))
        });
        if workspaces.is_empty() {
            workspaces = default_workspaces();
        }
        let unclean_shutdown_detected = sentinel_exists
            || session
                .as_ref()
                .map(|s| s.unclean_shutdown)
                .unwrap_or(false);

        let history = history_downloads::HistoryLru::from_vec(history);
        Self {
            data_dir,
            _profile_lock: profile_lock,
            writer: BackgroundWriter::spawn(),
            unclean_shutdown_detected,
            settings,
            settings_encrypted_ai_key_raw,
            settings_encrypted_proxy_url_raw,
            bookmarks: Arc::new(bookmarks),
            history,
            history_slice_cache: OnceLock::new(),
            last_history_persist_at: None,
            history_dirty: AtomicBool::new(false),
            workspaces: Arc::new(workspaces),
            tab_groups: Arc::new(tab_groups),
            session,
            reading_list: Arc::new(reading_list),
            quick_notes,
            boosts: Arc::new(boosts),
            session_snapshots: Arc::new(session_snapshots),
            permissions: Arc::new(permissions),
            downloads: Arc::new(downloads),
            last_download_persist_at: None,
            downloads_dirty: false,
            profiles_manifest,
            extensions_manifest,
        }
    }

    /// Returns `true` if this `StorageManager` currently holds the exclusive `profile.lock`.
    pub fn is_profile_locked(&self) -> bool {
        self._profile_lock.is_some()
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    /// Synchronously flushes all queued debounced writes to disk.
    pub fn flush(&self) {
        if self.history_dirty.swap(false, Ordering::AcqRel) {
            self.schedule_history_persist();
        }
        self.writer.flush();
    }

    // --- Crash Recovery Sentinel ---
    pub fn was_unclean_shutdown(&self) -> bool {
        self.unclean_shutdown_detected
    }

    pub fn mark_session_active(&mut self) {
        let sentinel = self.data_dir.join(SENTINEL_FILENAME);
        let _ = fs::write(sentinel, format!("{}", now_millis()));
    }

    pub fn mark_session_clean_exit(&mut self) {
        self.unclean_shutdown_detected = false;
        if let Some(ref mut s) = self.session {
            s.unclean_shutdown = false;
            self.writer
                .schedule(self.data_dir.join("session.json"), s, false);
        }
        if self.downloads_dirty {
            self.writer.schedule_arc(
                self.data_dir.join("downloads.json"),
                Arc::clone(&self.downloads),
                false,
            );
            self.downloads_dirty = false;
        }
        self.flush();
        let _ = fs::remove_file(self.data_dir.join(SENTINEL_FILENAME));
    }

    // --- Profiles & Extensions Manifests ---
    pub fn profiles(&self) -> ProfilesManifest {
        self.profiles_manifest.clone()
    }

    pub fn save_profiles(&mut self, manifest: ProfilesManifest) -> std::io::Result<()> {
        save_profiles_manifest(&self.data_dir, &manifest)?;
        self.profiles_manifest = manifest;
        Ok(())
    }

    pub fn extensions(&self) -> ExtensionsManifest {
        self.extensions_manifest.clone()
    }

    pub fn save_extensions(&mut self, manifest: ExtensionsManifest) -> std::io::Result<()> {
        save_extensions_manifest(&self.data_dir, &manifest)?;
        self.extensions_manifest = manifest;
        Ok(())
    }
}

/// Loads `profiles.json` from `data_dir`, returning the default manifest if absent or unreadable.
pub fn load_profiles_manifest(data_dir: &Path) -> ProfilesManifest {
    let mut manifest: ProfilesManifest =
        read_json(&data_dir.join("profiles.json")).unwrap_or_default();
    if manifest.profiles.is_empty() {
        manifest = ProfilesManifest::default();
    }
    manifest
}

/// Atomically writes `profiles.json` inside `data_dir` (user-only ACLs are hardened once inside
/// `write_bytes_atomic` via `is_sensitive_filename`).
pub fn save_profiles_manifest(data_dir: &Path, manifest: &ProfilesManifest) -> std::io::Result<()> {
    let path = data_dir.join("profiles.json");
    write_json_atomic(&path, manifest)
}

/// Loads `extensions.json` from `data_dir`, returning an empty manifest if absent or unreadable.
pub fn load_extensions_manifest(data_dir: &Path) -> ExtensionsManifest {
    read_json(&data_dir.join("extensions.json")).unwrap_or_default()
}

/// Atomically writes `extensions.json` inside `data_dir` (user-only ACLs are hardened once inside
/// `write_bytes_atomic` via `is_sensitive_filename`).
pub fn save_extensions_manifest(
    data_dir: &Path,
    manifest: &ExtensionsManifest,
) -> std::io::Result<()> {
    let path = data_dir.join("extensions.json");
    write_json_atomic(&path, manifest)
}

impl Drop for StorageManager {
    fn drop(&mut self) {
        use zeroize::Zeroize;
        if self.history_dirty.swap(false, Ordering::AcqRel) {
            self.schedule_history_persist();
        }
        if self.downloads_dirty {
            self.writer.schedule_arc(
                self.data_dir.join("downloads.json"),
                Arc::clone(&self.downloads),
                false,
            );
            self.downloads_dirty = false;
        }
        self.settings.zeroize_secrets();
        if let Some(ref mut raw) = self.settings_encrypted_ai_key_raw {
            raw.zeroize();
        }
        if let Some(ref mut raw) = self.settings_encrypted_proxy_url_raw {
            raw.zeroize();
        }
    }
}

fn backup_corrupt_file(path: &Path) {
    let bak_path = PathBuf::from(format!("{}.corrupt.bak", path.to_string_lossy()));
    let _ = fs::remove_file(&bak_path);
    if fs::rename(path, &bak_path).is_err() {
        let _ = fs::copy(path, &bak_path);
    }
}

pub(crate) fn read_json<T: DeserializeOwned>(path: &Path) -> Option<T> {
    let raw = fs::read_to_string(path).ok()?;
    match serde_json::from_str(&raw) {
        Ok(val) => Some(val),
        Err(_) => {
            if !raw.trim().is_empty() {
                backup_corrupt_file(path);
            }
            None
        }
    }
}

#[cfg(windows)]
fn move_file_replace_atomic_win32(tmp: &Path, dest: &Path) -> std::io::Result<()> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;

    #[link(name = "kernel32")]
    extern "system" {
        fn MoveFileExW(
            lp_existing_file_name: *const u16,
            lp_new_file_name: *const u16,
            dw_flags: u32,
        ) -> i32;
    }

    const MOVEFILE_REPLACE_EXISTING: u32 = 0x1;
    const MOVEFILE_WRITE_THROUGH: u32 = 0x8;
    const ERROR_ACCESS_DENIED: i32 = 5;
    const ERROR_SHARING_VIOLATION: i32 = 32;

    fn encode_wide(os: &OsStr) -> Vec<u16> {
        os.encode_wide().chain(std::iter::once(0)).collect()
    }

    let tmp_w = encode_wide(tmp.as_os_str());
    let dest_w = encode_wide(dest.as_os_str());
    for attempt in 0..4 {
        // SAFETY: Both buffers are NUL-terminated UTF-16 paths valid for this call.
        let ok = unsafe {
            MoveFileExW(
                tmp_w.as_ptr(),
                dest_w.as_ptr(),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
        };
        if ok != 0 {
            return Ok(());
        }
        let err = std::io::Error::last_os_error();
        let code = err.raw_os_error().unwrap_or_default();
        if attempt < 3 && (code == ERROR_ACCESS_DENIED || code == ERROR_SHARING_VIOLATION) {
            thread::sleep(Duration::from_millis(15));
            continue;
        }
        return Err(err);
    }
    Err(std::io::Error::other("MoveFileExW retries exhausted"))
}

fn is_sensitive_filename(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    name.eq_ignore_ascii_case("vault.enc.json")
        || name.eq_ignore_ascii_case("vault.hello.json")
        || name.eq_ignore_ascii_case("vault.lockout.json")
        || name.eq_ignore_ascii_case("vault.lockout.key")
        || name.eq_ignore_ascii_case("sync.state.json")
        || name.eq_ignore_ascii_case("settings.json")
        || name.eq_ignore_ascii_case("profiles.json")
        || name.eq_ignore_ascii_case("extensions.json")
        || name.to_ascii_lowercase().ends_with(".aethersync")
}

/// Applies user-only ACL hardening (`harden_path_user_only_acl`) to a sensitive persisted file.
pub fn harden_sensitive_file(path: &Path) -> Result<(), String> {
    harden_path_user_only_acl(path)
}

/// Atomically writes `bytes` to `path` via a synced temp file (`create_new`, `0o600` on Unix)
/// + OS atomic replace (`MoveFileExW` on Windows, `rename` + parent dir `fsync` on Unix),
///   and hardens user-only ACLs on sensitive files.
pub fn write_bytes_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent)?;
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| format!("{e}.{}.tmp", Uuid::new_v4()))
        .unwrap_or_else(|| format!("{}.tmp", Uuid::new_v4()));
    let tmp = path.with_extension(ext);

    let write_res = (|| -> std::io::Result<()> {
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut file = opts.open(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        Ok(())
    })();
    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }

    #[cfg(windows)]
    let replace_res = move_file_replace_atomic_win32(&tmp, path);
    #[cfg(not(windows))]
    let replace_res = fs::rename(&tmp, path);

    if let Err(err) = replace_res {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }

    #[cfg(unix)]
    {
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        if let Ok(dir) = fs::File::open(parent) {
            let _ = dir.sync_all();
        }
    }
    if is_sensitive_filename(path) {
        if let Err(err) = harden_sensitive_file(path) {
            eprintln!(
                "[aether-storage] warning: could not harden ACL on {}: {err}",
                path.display()
            );
        }
    }
    Ok(())
}

fn write_string_atomic(path: &Path, serialized: &str) -> std::io::Result<()> {
    write_bytes_atomic(path, serialized.as_bytes())
}

pub fn write_json_atomic<T: Serialize>(path: &Path, data: &T) -> std::io::Result<()> {
    let serialized = serde_json::to_string_pretty(data)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    write_string_atomic(path, &serialized)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corrupt_json_is_preserved_as_corrupt_bak_and_settings_ref_works() {
        let dir = std::env::temp_dir().join(format!("aether-corrupt-bak-{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let settings_path = dir.join("settings.json");
        let corrupt_payload = "{ not valid json !!!";
        fs::write(&settings_path, corrupt_payload).unwrap();

        let store = StorageManager::new(dir.clone());
        assert_eq!(store.settings_ref().theme, "dark");
        assert_eq!(store.settings_ref().accent_id, "indigo");

        let bak_path = dir.join("settings.json.corrupt.bak");
        assert!(bak_path.is_file(), "expected settings.json.corrupt.bak");
        assert_eq!(fs::read_to_string(&bak_path).unwrap(), corrupt_payload);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn write_bytes_atomic_writes_overwrites_and_handles_relative_paths() {
        let dir = std::env::temp_dir().join(format!("aether-atomic-write-{}", Uuid::new_v4()));
        let target = dir.join("nested").join("vault.json");
        write_bytes_atomic(&target, b"first-payload").unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"first-payload");

        write_bytes_atomic(&target, b"second-payload").unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"second-payload");

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&target).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn profile_lock_prevents_concurrent_try_new_and_releases_on_drop() {
        let dir = std::env::temp_dir().join(format!("aether-prof-lock-{}", Uuid::new_v4()));
        let first = StorageManager::try_new(dir.clone()).expect("first lock should succeed");
        assert!(first.is_profile_locked());
        assert!(dir.join(PROFILE_LOCK_FILENAME).is_file());

        let second_err = match StorageManager::try_new(dir.clone()) {
            Ok(_) => panic!("second try_new must fail while first holds profile.lock"),
            Err(e) => e,
        };
        assert_eq!(second_err.kind(), std::io::ErrorKind::WouldBlock);

        // Backward-compatible `new` still returns without panicking, reporting lock not held.
        let compat = StorageManager::new(dir.clone());
        assert!(!compat.is_profile_locked());
        drop(compat);

        drop(first);
        let reacquired = StorageManager::try_new(dir.clone())
            .expect("lock should be released once first StorageManager drops");
        assert!(reacquired.is_profile_locked());
        drop(reacquired);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn onboarding_completed_defaults_false_on_fresh_and_true_on_upgrade_settings() {
        // Fresh install: no settings.json -> onboarding_completed = false
        let fresh_dir =
            std::env::temp_dir().join(format!("aether-onboard-fresh-{}", Uuid::new_v4()));
        let fresh = StorageManager::new(fresh_dir.clone());
        assert!(!fresh.settings_ref().onboarding_completed);
        drop(fresh);

        // Existing legacy settings.json without "onboardingCompleted" -> auto-set true
        let upgrade_dir =
            std::env::temp_dir().join(format!("aether-onboard-upgrade-{}", Uuid::new_v4()));
        fs::create_dir_all(&upgrade_dir).unwrap();
        fs::write(upgrade_dir.join("settings.json"), r#"{"theme":"nord"}"#).unwrap();
        let upgraded = StorageManager::new(upgrade_dir.clone());
        assert!(upgraded.settings_ref().onboarding_completed);
        assert_eq!(upgraded.settings_ref().theme, "nord");
        drop(upgraded);

        // Explicit onboardingCompleted: false is respected
        let explicit_dir =
            std::env::temp_dir().join(format!("aether-onboard-explicit-{}", Uuid::new_v4()));
        fs::create_dir_all(&explicit_dir).unwrap();
        fs::write(
            explicit_dir.join("settings.json"),
            r#"{"theme":"dark","onboardingCompleted":false}"#,
        )
        .unwrap();
        let explicit = StorageManager::new(explicit_dir.clone());
        assert!(!explicit.settings_ref().onboarding_completed);
        drop(explicit);

        let _ = fs::remove_dir_all(&fresh_dir);
        let _ = fs::remove_dir_all(&upgrade_dir);
        let _ = fs::remove_dir_all(&explicit_dir);
    }

    #[test]
    fn startup_acl_hardens_data_dir_and_sensitive_files_without_touching_webview_profile() {
        let dir = std::env::temp_dir().join(format!("aether-startup-acl-{}", Uuid::new_v4()));
        let wv_dir = dir
            .join("WebView2Profile")
            .join("EBWebView")
            .join("Default");
        fs::create_dir_all(&wv_dir).unwrap();
        let wv_blob = wv_dir.join("Cache_Data.bin");
        fs::write(&wv_blob, b"chromium-cache-data").unwrap();
        let settings_path = dir.join("settings.json");
        fs::write(
            &settings_path,
            r#"{"theme":"dark","onboardingCompleted":true}"#,
        )
        .unwrap();
        let vault_path = dir.join("vault.enc.json");
        fs::write(&vault_path, b"{}").unwrap();

        let store = StorageManager::try_new(dir.clone()).expect("try_new must succeed");
        assert!(is_path_user_only_acl_hardened(&dir));
        assert!(is_path_user_only_acl_hardened(&settings_path));
        assert!(is_path_user_only_acl_hardened(&vault_path));
        assert!(
            !is_path_user_only_acl_hardened(&wv_dir),
            "WebView2Profile subdirectory must not be recursively hardened on startup"
        );
        assert!(
            !is_path_user_only_acl_hardened(&wv_blob),
            "WebView2Profile files must not be recursively hardened on startup"
        );
        drop(store);

        // Repeat launch must be an O(1) no-op on already hardened data_dir and sensitive files.
        assert!(!harden_path_user_only_acl_if_needed(&dir).unwrap());
        assert!(!harden_path_user_only_acl_if_needed(&settings_path).unwrap());

        let _ = fs::remove_dir_all(&dir);
    }
}
