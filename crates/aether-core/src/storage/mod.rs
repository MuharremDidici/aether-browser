mod atomic_io;
pub mod bookmarks;
pub mod history_downloads;
pub mod sessions_notes;
mod settings_load;
pub mod settings_workspaces;
mod writer;

#[cfg(test)]
mod tests;

pub use crate::secrets::{
    harden_path_user_only_acl, harden_path_user_only_acl_if_needed, is_path_user_only_acl_hardened,
};
pub use atomic_io::{
    harden_sensitive_file, replace_file_atomic, write_bytes_atomic, write_json_atomic,
};
#[cfg(feature = "extensions-pkg")]
pub(crate) use bookmarks::decode_html_entities;
pub(crate) use bookmarks::parse_netscape_bookmarks_html;
pub(crate) use history_downloads::is_transient_auth_or_redirect_url;
pub use settings_load::read_settings_readonly;

use crate::models::{
    default_workspaces, now_millis, Bookmark, BrowserSettings, DownloadItem, ExtensionsManifest,
    HistoryEntry, ProfilesManifest, ReadingListItem, SessionData, SessionSnapshot, SiteBoostConfig,
    SitePermissionEntry, TabGroup, Workspace,
};
use atomic_io::read_json_inner;
use settings_load::load_settings_single_parse;
use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::thread;
use std::time::Instant;
use writer::BackgroundWriter;

const SENTINEL_FILENAME: &str = "session.active";
const PROFILE_LOCK_FILENAME: &str = "profile.lock";
const STARTUP_SENSITIVE_FILES: &[&str] = &[
    "settings.json",
    "settings.json.corrupt.bak",
    "vault.enc.json",
    "vault.enc.json.bak",
    "vault.enc.json.pre-sync.bak",
    "vault.enc.json.corrupt.bak",
    "vault.hello.json",
    "vault.lockout.json",
    "vault.lockout.key",
    "vault.devicekey.json",
    "sync.state.json",
    "sync_tier.json",
    "sync_v2_byoc.json",
    "profiles.json",
    "extensions.json",
    "mcp-bridge.json",
    "ai_key_origins.json",
    "pilot_memory.json",
    "pilot_rag_index.json",
];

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
    pub(crate) downloads_dirty: AtomicBool,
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
    if let Ok(entries) = fs::read_dir(data_dir) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            if name
                .to_string_lossy()
                .to_ascii_lowercase()
                .ends_with(".corrupt.bak")
            {
                let file_path = entry.path();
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
    }
}

impl StorageManager {
    pub fn default_data_dir() -> PathBuf {
        dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("AetherBrowser")
    }

    /// Acquires an exclusive OS file lock (`profile.lock`) on `data_dir` BEFORE hardening ACLs,
    /// reading/migrating files, or spawning `BackgroundWriter`.
    /// Returns `Err(WouldBlock)` if another active `StorageManager` holds the lock.
    pub fn try_new(data_dir: PathBuf) -> std::io::Result<Self> {
        fs::create_dir_all(&data_dir)?;
        let lock = try_acquire_profile_lock(&data_dir)?;
        harden_data_dir_and_sensitive_files(&data_dir);
        Ok(Self::init_with_lock(data_dir, Some(lock)))
    }

    /// Opens `data_dir`, acquiring `profile.lock` before mutating ACLs or spawning `BackgroundWriter`.
    /// If another instance already holds `profile.lock`, opens strictly read-only without mutating
    /// ACLs, migrating/backing up files, or spawning a background writer thread.
    pub fn new(data_dir: PathBuf) -> Self {
        let _ = fs::create_dir_all(&data_dir);
        let lock = match try_acquire_profile_lock(&data_dir) {
            Ok(file) => {
                harden_data_dir_and_sensitive_files(&data_dir);
                Some(file)
            }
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
        let has_lock = profile_lock.is_some();
        let sentinel_path = data_dir.join(SENTINEL_FILENAME);
        let sentinel_exists = sentinel_path.exists();

        let settings_path = data_dir.join("settings.json");
        let mut settings = load_settings_single_parse(&settings_path, has_lock);
        let mut settings_encrypted_ai_key_raw: Option<String> = None;
        let mut settings_encrypted_proxy_url_raw: Option<String> = None;
        let mut migrate_plaintext_secret = false;
        if !settings.ai_api_key.is_empty() {
            if crate::secrets::is_encrypted_secret(&settings.ai_api_key) {
                let raw_cipher = settings.ai_api_key.clone();
                match crate::secrets::decrypt_secret(&raw_cipher) {
                    Ok(plain) => settings.ai_api_key = plain,
                    Err(_) => {
                        settings_encrypted_ai_key_raw = Some(raw_cipher);
                        settings.ai_api_key.clear();
                    }
                }
            } else {
                #[cfg(all(not(windows), not(test)))]
                {
                    use zeroize::Zeroize;
                    eprintln!(
                        "[aether-storage] refusing to load plaintext ai_api_key on non-Windows release build"
                    );
                    settings.ai_api_key.zeroize();
                    settings.ai_api_key_configured = false;
                }
                #[cfg(any(windows, test))]
                {
                    migrate_plaintext_secret = true;
                }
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
                #[cfg(all(not(windows), not(test)))]
                {
                    use zeroize::Zeroize;
                    eprintln!(
                        "[aether-storage] refusing to load plaintext custom_proxy_url on non-Windows release build"
                    );
                    settings.tunnel.custom_proxy_url.zeroize();
                }
                #[cfg(any(windows, test))]
                {
                    migrate_plaintext_secret = true;
                }
            }
        }
        if has_lock && migrate_plaintext_secret {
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
                    read_json_inner(&dir.join("bookmarks.json"), has_lock).unwrap_or_default(),
                    read_json_inner(&dir.join("history.json"), has_lock).unwrap_or_default(),
                    read_json_inner(&dir.join("reading-list.json"), has_lock).unwrap_or_default(),
                    read_json_inner(&dir.join("notes.json"), has_lock).unwrap_or_default(),
                    read_json_inner(&dir.join("session-snapshots.json"), has_lock)
                        .unwrap_or_default(),
                    read_json_inner(&dir.join("downloads.json"), has_lock).unwrap_or_default(),
                )
            });
            let ws: Vec<Workspace> =
                read_json_inner(&dir.join("workspaces.json"), has_lock).unwrap_or_default();
            let tg = read_json_inner(&dir.join("groups.json"), has_lock).unwrap_or_default();
            let sess: Option<SessionData> = read_json_inner(&dir.join("session.json"), has_lock);
            let b =
                settings_workspaces::read_boosts_compat_inner(&dir.join("boosts.json"), has_lock);
            let perms =
                read_json_inner(&dir.join("permissions.json"), has_lock).unwrap_or_default();
            let profs: ProfilesManifest = load_profiles_manifest_inner(dir, has_lock);
            let exts: ExtensionsManifest = load_extensions_manifest_inner(dir, has_lock);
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

        let writer = if has_lock {
            BackgroundWriter::spawn()
        } else {
            BackgroundWriter::disabled()
        };

        let history = history_downloads::HistoryLru::from_vec(history);
        Self {
            data_dir,
            _profile_lock: profile_lock,
            writer,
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
            downloads_dirty: AtomicBool::new(false),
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

    /// Synchronously flushes all queued debounced writes (including dirty history & downloads) to disk.
    pub fn flush(&self) {
        if self.history_dirty.swap(false, Ordering::AcqRel) {
            self.schedule_history_persist();
        }
        if self.downloads_dirty.swap(false, Ordering::AcqRel) {
            self.schedule_downloads_persist();
        }
        self.writer.flush();
    }

    // --- Crash Recovery Sentinel ---
    pub fn was_unclean_shutdown(&self) -> bool {
        self.unclean_shutdown_detected
    }

    pub fn mark_session_active(&mut self) {
        if !self.is_profile_locked() {
            return;
        }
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
        if self.downloads_dirty.swap(false, Ordering::AcqRel) {
            self.schedule_downloads_persist();
        }
        self.flush();
        if self.is_profile_locked() {
            let _ = fs::remove_file(self.data_dir.join(SENTINEL_FILENAME));
        }
    }

    // --- Profiles & Extensions Manifests ---
    pub fn profiles(&self) -> ProfilesManifest {
        self.profiles_manifest.clone()
    }

    pub fn save_profiles(&mut self, manifest: ProfilesManifest) -> std::io::Result<()> {
        if !self.is_profile_locked() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::WouldBlock,
                "Cannot write profiles.json without holding profile.lock",
            ));
        }
        save_profiles_manifest(&self.data_dir, &manifest)?;
        self.profiles_manifest = manifest;
        Ok(())
    }

    pub fn extensions(&self) -> ExtensionsManifest {
        self.extensions_manifest.clone()
    }

    pub fn save_extensions(&mut self, manifest: ExtensionsManifest) -> std::io::Result<()> {
        if !self.is_profile_locked() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::WouldBlock,
                "Cannot write extensions.json without holding profile.lock",
            ));
        }
        save_extensions_manifest(&self.data_dir, &manifest)?;
        self.extensions_manifest = manifest;
        Ok(())
    }
}

fn load_profiles_manifest_inner(data_dir: &Path, allow_backup: bool) -> ProfilesManifest {
    let mut manifest: ProfilesManifest =
        read_json_inner(&data_dir.join("profiles.json"), allow_backup).unwrap_or_default();
    if manifest.profiles.is_empty() {
        manifest = ProfilesManifest::default();
    }
    manifest
}

fn load_extensions_manifest_inner(data_dir: &Path, allow_backup: bool) -> ExtensionsManifest {
    read_json_inner(&data_dir.join("extensions.json"), allow_backup).unwrap_or_default()
}

/// Loads `profiles.json` from `data_dir`, returning the default manifest if absent or unreadable.
pub fn load_profiles_manifest(data_dir: &Path) -> ProfilesManifest {
    load_profiles_manifest_inner(data_dir, true)
}

/// Atomically writes `profiles.json` inside `data_dir` (user-only ACLs are hardened once inside
/// `write_bytes_atomic` via `is_sensitive_filename`).
pub fn save_profiles_manifest(data_dir: &Path, manifest: &ProfilesManifest) -> std::io::Result<()> {
    let path = data_dir.join("profiles.json");
    write_json_atomic(&path, manifest)
}

/// Loads `extensions.json` from `data_dir`, returning an empty manifest if absent or unreadable.
pub fn load_extensions_manifest(data_dir: &Path) -> ExtensionsManifest {
    load_extensions_manifest_inner(data_dir, true)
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
        if self.downloads_dirty.swap(false, Ordering::AcqRel) {
            self.schedule_downloads_persist();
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

#[cfg(test)]
mod startup_acl_tests {
    use super::STARTUP_SENSITIVE_FILES;

    #[test]
    fn startup_sensitive_files_include_ai_key_origins() {
        assert!(STARTUP_SENSITIVE_FILES.contains(&"ai_key_origins.json"));
    }
}
