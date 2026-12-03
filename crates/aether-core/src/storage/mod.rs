pub mod bookmarks;
pub mod history_downloads;
pub mod sessions_notes;
pub mod settings_workspaces;

pub use bookmarks::{decode_html_entities, parse_netscape_bookmarks_html};
pub use history_downloads::is_transient_auth_or_redirect_url;

use crate::models::{
    default_workspaces, now_millis, Bookmark, BrowserSettings, DownloadItem, HistoryEntry,
    ReadingListItem, SessionData, SessionSnapshot, SiteBoostConfig, SitePermissionEntry,
    TabGroup, Workspace,
};
use serde::{de::DeserializeOwned, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use uuid::Uuid;

const WRITE_DEBOUNCE: Duration = Duration::from_millis(250);
const SENTINEL_FILENAME: &str = "session.active";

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
                        if let Ok(payload) = job() {
                            let _ = write_string_atomic(&path, &payload);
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
            if let Ok(payload) = job() {
                let _ = write_string_atomic(&path, &payload);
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
    pub(crate) writer: BackgroundWriter,
    pub(crate) unclean_shutdown_detected: bool,
    pub(crate) settings: BrowserSettings,
    pub(crate) bookmarks: Vec<Bookmark>,
    pub(crate) history: Vec<HistoryEntry>,
    pub(crate) workspaces: Vec<Workspace>,
    pub(crate) tab_groups: Vec<TabGroup>,
    pub(crate) session: Option<SessionData>,
    pub(crate) reading_list: Vec<ReadingListItem>,
    pub(crate) quick_notes: String,
    pub(crate) boosts: HashMap<String, SiteBoostConfig>,
    pub(crate) session_snapshots: Vec<SessionSnapshot>,
    pub(crate) permissions: Vec<SitePermissionEntry>,
    pub(crate) downloads: Vec<DownloadItem>,
}

impl StorageManager {
    pub fn default_data_dir() -> PathBuf {
        dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("AetherBrowser")
    }

    pub fn new(data_dir: PathBuf) -> Self {
        let _ = fs::create_dir_all(&data_dir);
        let sentinel_path = data_dir.join(SENTINEL_FILENAME);
        let sentinel_exists = sentinel_path.exists();

        let settings_path = data_dir.join("settings.json");
        let mut settings: BrowserSettings = read_json(&settings_path).unwrap_or_default();
        let mut migrate_plaintext_secret = false;
        if !settings.ai_api_key.is_empty() {
            if crate::secrets::is_encrypted_secret(&settings.ai_api_key) {
                match crate::secrets::decrypt_secret(&settings.ai_api_key) {
                    Ok(plain) => settings.ai_api_key = plain,
                    Err(_) => settings.ai_api_key.clear(),
                }
            } else {
                // Legacy plaintext key on disk: keep decrypted in memory and auto-migrate on disk.
                migrate_plaintext_secret = true;
            }
        }
        if migrate_plaintext_secret {
            let disk_settings = settings_workspaces::encrypt_settings_for_disk(&settings);
            if disk_settings.ai_api_key != settings.ai_api_key {
                let _ = write_json_atomic(&settings_path, &disk_settings);
            }
        }
        let bookmarks = read_json(&data_dir.join("bookmarks.json")).unwrap_or_default();
        let history = read_json(&data_dir.join("history.json")).unwrap_or_default();
        let mut workspaces: Vec<Workspace> =
            read_json(&data_dir.join("workspaces.json")).unwrap_or_default();
        if workspaces.is_empty() {
            workspaces = default_workspaces();
        }
        let tab_groups = read_json(&data_dir.join("groups.json")).unwrap_or_default();
        let session: Option<SessionData> = read_json(&data_dir.join("session.json"));
        let unclean_shutdown_detected =
            sentinel_exists || session.as_ref().map(|s| s.unclean_shutdown).unwrap_or(false);
        let reading_list = read_json(&data_dir.join("reading-list.json")).unwrap_or_default();
        let quick_notes = read_json(&data_dir.join("notes.json")).unwrap_or_default();
        let boosts = settings_workspaces::read_boosts_compat(&data_dir.join("boosts.json"));
        let session_snapshots =
            read_json(&data_dir.join("session-snapshots.json")).unwrap_or_default();
        let permissions = read_json(&data_dir.join("permissions.json")).unwrap_or_default();
        let downloads = read_json(&data_dir.join("downloads.json")).unwrap_or_default();

        Self {
            data_dir,
            writer: BackgroundWriter::spawn(),
            unclean_shutdown_detected,
            settings,
            bookmarks,
            history,
            workspaces,
            tab_groups,
            session,
            reading_list,
            quick_notes,
            boosts,
            session_snapshots,
            permissions,
            downloads,
        }
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    /// Synchronously flushes all queued debounced writes to disk.
    pub fn flush(&self) {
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
        self.flush();
        let _ = fs::remove_file(self.data_dir.join(SENTINEL_FILENAME));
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

fn write_string_atomic(path: &Path, serialized: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension(format!("json.{}.tmp", Uuid::new_v4()));
    fs::write(&tmp, serialized)?;
    if fs::rename(&tmp, path).is_err() {
        fs::copy(&tmp, path)?;
        let _ = fs::remove_file(&tmp);
    }
    Ok(())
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
}
