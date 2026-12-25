use super::super::StorageManager;
use super::MAX_DOWNLOAD_ENTRIES;
use crate::models::DownloadItem;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

impl StorageManager {
    pub(crate) fn schedule_downloads_persist(&self) {
        self.writer.schedule_arc(
            self.data_dir.join("downloads.json"),
            Arc::clone(&self.downloads),
            false,
        );
    }

    // --- Downloads Persistence ---
    pub fn list_downloads(&self) -> Vec<DownloadItem> {
        (*self.downloads).clone()
    }

    pub fn upsert_download(&mut self, item: DownloadItem) {
        let mut state_changed = true;
        let is_terminal_or_paused = item.state != "progressing";
        let downloads = Arc::make_mut(&mut self.downloads);
        if let Some(existing) = downloads.iter_mut().find(|d| d.id == item.id) {
            state_changed = existing.state != item.state;
            *existing = item;
        } else {
            downloads.insert(0, item);
            if downloads.len() > MAX_DOWNLOAD_ENTRIES {
                downloads.truncate(MAX_DOWNLOAD_ENTRIES);
            }
        }

        let interval_elapsed = self
            .last_download_persist_at
            .map(|t| t.elapsed() >= Duration::from_millis(500))
            .unwrap_or(true);
        if state_changed || is_terminal_or_paused || interval_elapsed {
            self.last_download_persist_at = Some(Instant::now());
            self.downloads_dirty.store(false, Ordering::Release);
            self.schedule_downloads_persist();
        } else {
            self.downloads_dirty.store(true, Ordering::Release);
        }
    }

    pub fn save_downloads(&mut self, mut items: Vec<DownloadItem>) -> std::io::Result<()> {
        if !self.is_profile_locked() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::WouldBlock,
                "Cannot write downloads.json without holding profile.lock",
            ));
        }
        if items.len() > MAX_DOWNLOAD_ENTRIES {
            items.truncate(MAX_DOWNLOAD_ENTRIES);
        }
        self.downloads = Arc::new(items);
        self.downloads_dirty.store(false, Ordering::Release);
        self.schedule_downloads_persist();
        Ok(())
    }

    pub fn clear_completed_downloads(&mut self) {
        Arc::make_mut(&mut self.downloads)
            .retain(|d| d.state == "progressing" || d.state == "paused");
        self.downloads_dirty.store(false, Ordering::Release);
        self.schedule_downloads_persist();
    }

    /// Removes a download item by ID and persists the updated list.
    pub fn delete_download(&mut self, id: &str) -> bool {
        let downloads = Arc::make_mut(&mut self.downloads);
        let before = downloads.len();
        downloads.retain(|d| d.id != id);
        if downloads.len() != before {
            self.downloads_dirty.store(false, Ordering::Release);
            self.schedule_downloads_persist();
            true
        } else {
            false
        }
    }
}
