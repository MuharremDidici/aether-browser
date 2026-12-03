use crate::models::{now_millis, ReadingListItem, SavedTab, SessionData, SessionSnapshot};
use uuid::Uuid;

use super::StorageManager;

impl StorageManager {
    // --- Session ---
    pub fn session(&self) -> Option<SessionData> {
        self.session.clone()
    }

    pub fn save_session(&mut self, session: SessionData) {
        self.session = Some(session);
        if let Some(ref s) = self.session {
            self.writer
                .schedule(self.data_dir.join("session.json"), s, false);
        }
    }

    // --- Reading List ---
    pub fn list_reading_list(&self) -> Vec<ReadingListItem> {
        self.reading_list.clone()
    }

    pub fn add_reading_list_item(
        &mut self,
        url: String,
        title: String,
        favicon: Option<String>,
    ) -> ReadingListItem {
        if let Some(existing) = self.reading_list.iter_mut().find(|i| i.url == url) {
            if !title.is_empty() {
                existing.title = title;
            }
            if favicon.is_some() {
                existing.favicon = favicon;
            }
            let clone = existing.clone();
            self.writer.schedule(
                self.data_dir.join("reading-list.json"),
                &self.reading_list,
                true,
            );
            return clone;
        }
        let item = ReadingListItem {
            id: Uuid::new_v4().to_string(),
            title: if title.is_empty() { url.clone() } else { title },
            url,
            favicon,
            added_at: now_millis(),
            is_read: false,
        };
        self.reading_list.insert(0, item.clone());
        self.writer.schedule(
            self.data_dir.join("reading-list.json"),
            &self.reading_list,
            true,
        );
        item
    }

    pub fn toggle_reading_list_item(&mut self, id: &str) -> Option<ReadingListItem> {
        let item = self.reading_list.iter_mut().find(|i| i.id == id)?;
        item.is_read = !item.is_read;
        let clone = item.clone();
        self.writer.schedule(
            self.data_dir.join("reading-list.json"),
            &self.reading_list,
            true,
        );
        Some(clone)
    }

    pub fn delete_reading_list_item(&mut self, id: &str) -> bool {
        let before = self.reading_list.len();
        self.reading_list.retain(|i| i.id != id);
        if self.reading_list.len() != before {
            self.writer.schedule(
                self.data_dir.join("reading-list.json"),
                &self.reading_list,
                true,
            );
            true
        } else {
            false
        }
    }

    // --- Quick Notes ---
    pub fn get_notes(&self) -> String {
        self.quick_notes.clone()
    }

    pub fn save_notes(&mut self, text: String) {
        self.quick_notes = text;
        self.writer
            .schedule(self.data_dir.join("notes.json"), &self.quick_notes, false);
    }

    // --- Named Session Snapshots ---
    pub fn list_session_snapshots(&self) -> Vec<SessionSnapshot> {
        self.session_snapshots.clone()
    }

    pub fn save_session_snapshot(&mut self, name: String, tabs: Vec<SavedTab>) -> SessionSnapshot {
        let snap = SessionSnapshot {
            id: Uuid::new_v4().to_string(),
            name: if name.trim().is_empty() {
                "Saved Session".into()
            } else {
                name.trim().to_string()
            },
            created_at: now_millis(),
            tabs,
        };
        self.session_snapshots.insert(0, snap.clone());
        self.writer.schedule(
            self.data_dir.join("session-snapshots.json"),
            &self.session_snapshots,
            true,
        );
        snap
    }

    pub fn get_session_snapshot(&self, id: &str) -> Option<SessionSnapshot> {
        self.session_snapshots.iter().find(|s| s.id == id).cloned()
    }

    pub fn delete_session_snapshot(&mut self, id: &str) -> bool {
        let before = self.session_snapshots.len();
        self.session_snapshots.retain(|s| s.id != id);
        if self.session_snapshots.len() != before {
            self.writer.schedule(
                self.data_dir.join("session-snapshots.json"),
                &self.session_snapshots,
                true,
            );
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn notes_and_crash_sentinel_persist_across_reloads() {
        let dir = std::env::temp_dir().join(format!("aether-sentinel-{}", Uuid::new_v4()));
        let mut store = StorageManager::new(dir.clone());
        store.save_notes("Hello Aether Notes".into());
        store.mark_session_active();
        store.flush();

        let mut reloaded = StorageManager::new(dir.clone());
        assert!(reloaded.was_unclean_shutdown());
        assert_eq!(reloaded.get_notes(), "Hello Aether Notes");

        reloaded.mark_session_clean_exit();
        let clean_reload = StorageManager::new(dir.clone());
        assert!(!clean_reload.was_unclean_shutdown());

        let _ = fs::remove_dir_all(&dir);
    }
}
