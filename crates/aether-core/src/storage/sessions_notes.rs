use crate::models::{now_millis, ReadingListItem, SavedTab, SessionData, SessionSnapshot};
use crate::net::is_safe_http_url;
use std::sync::Arc;
use uuid::Uuid;

use super::StorageManager;

const MAX_READING_LIST_ITEMS: usize = 2000;
const MAX_SESSION_SNAPSHOTS: usize = 200;
const MAX_QUICK_NOTES_BYTES: usize = 1024 * 1024;

fn truncate_utf8_bytes(mut s: String, max_bytes: usize) -> String {
    if s.len() <= max_bytes {
        return s;
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    s.truncate(end);
    s
}

impl StorageManager {
    // --- Session ---
    pub fn session(&self) -> Option<SessionData> {
        self.session.clone()
    }

    pub fn save_session(&mut self, session: SessionData) -> std::io::Result<()> {
        if !self.is_profile_locked() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::WouldBlock,
                "Cannot write session.json without holding profile.lock",
            ));
        }
        self.session = Some(session);
        if let Some(ref s) = self.session {
            self.writer
                .schedule(self.data_dir.join("session.json"), s, false);
        }
        Ok(())
    }

    // --- Reading List ---
    pub fn list_reading_list(&self) -> Vec<ReadingListItem> {
        (*self.reading_list).clone()
    }

    pub fn try_add_reading_list_item(
        &mut self,
        url: String,
        title: String,
        favicon: Option<String>,
    ) -> Result<ReadingListItem, String> {
        let clean_url = url.trim().to_string();
        if !is_safe_http_url(&clean_url) {
            return Err("Invalid reading list URL: only http:// and https:// are allowed".into());
        }
        let clean_title: String = title.chars().filter(|c| !c.is_control()).collect();
        let clean_favicon = crate::sync::sanitize_synced_favicon(&favicon);
        let list = Arc::make_mut(&mut self.reading_list);
        if let Some(existing) = list.iter_mut().find(|i| i.url == clean_url) {
            if !clean_title.is_empty() {
                existing.title = clean_title;
            }
            if favicon.is_some() {
                existing.favicon = clean_favicon;
            }
            let clone = existing.clone();
            self.writer.schedule_arc(
                self.data_dir.join("reading-list.json"),
                Arc::clone(&self.reading_list),
                true,
            );
            return Ok(clone);
        }
        let item = ReadingListItem {
            id: Uuid::new_v4().to_string(),
            title: if clean_title.is_empty() {
                clean_url.clone()
            } else {
                clean_title
            },
            url: clean_url,
            favicon: clean_favicon,
            added_at: now_millis(),
            is_read: false,
        };
        list.insert(0, item.clone());
        if list.len() > MAX_READING_LIST_ITEMS {
            list.truncate(MAX_READING_LIST_ITEMS);
        }
        self.writer.schedule_arc(
            self.data_dir.join("reading-list.json"),
            Arc::clone(&self.reading_list),
            true,
        );
        Ok(item)
    }

    pub fn add_reading_list_item(
        &mut self,
        url: String,
        title: String,
        favicon: Option<String>,
    ) -> ReadingListItem {
        self.try_add_reading_list_item(url, title.clone(), favicon)
            .unwrap_or(ReadingListItem {
                id: String::new(),
                title,
                url: String::new(),
                favicon: None,
                added_at: 0,
                is_read: false,
            })
    }

    pub fn toggle_reading_list_item(&mut self, id: &str) -> Option<ReadingListItem> {
        let list = Arc::make_mut(&mut self.reading_list);
        let item = list.iter_mut().find(|i| i.id == id)?;
        item.is_read = !item.is_read;
        let clone = item.clone();
        self.writer.schedule_arc(
            self.data_dir.join("reading-list.json"),
            Arc::clone(&self.reading_list),
            true,
        );
        Some(clone)
    }

    pub fn delete_reading_list_item(&mut self, id: &str) -> bool {
        let list = Arc::make_mut(&mut self.reading_list);
        let before = list.len();
        list.retain(|i| i.id != id);
        if list.len() != before {
            self.writer.schedule_arc(
                self.data_dir.join("reading-list.json"),
                Arc::clone(&self.reading_list),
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

    pub fn save_notes(&mut self, text: String) -> std::io::Result<()> {
        if !self.is_profile_locked() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::WouldBlock,
                "Cannot write notes.json without holding profile.lock",
            ));
        }
        self.quick_notes = truncate_utf8_bytes(text, MAX_QUICK_NOTES_BYTES);
        self.writer
            .schedule(self.data_dir.join("notes.json"), &self.quick_notes, false);
        Ok(())
    }

    // --- Named Session Snapshots ---
    pub fn list_session_snapshots(&self) -> Vec<SessionSnapshot> {
        (*self.session_snapshots).clone()
    }

    pub fn save_session_snapshot(
        &mut self,
        name: String,
        tabs: Vec<SavedTab>,
    ) -> std::io::Result<SessionSnapshot> {
        if !self.is_profile_locked() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::WouldBlock,
                "Cannot write session-snapshots.json without holding profile.lock",
            ));
        }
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
        let snaps = Arc::make_mut(&mut self.session_snapshots);
        snaps.insert(0, snap.clone());
        if snaps.len() > MAX_SESSION_SNAPSHOTS {
            snaps.truncate(MAX_SESSION_SNAPSHOTS);
        }
        self.writer.schedule_arc(
            self.data_dir.join("session-snapshots.json"),
            Arc::clone(&self.session_snapshots),
            true,
        );
        Ok(snap)
    }

    pub fn get_session_snapshot(&self, id: &str) -> Option<SessionSnapshot> {
        self.session_snapshots.iter().find(|s| s.id == id).cloned()
    }

    pub fn delete_session_snapshot(&mut self, id: &str) -> bool {
        let snaps = Arc::make_mut(&mut self.session_snapshots);
        let before = snaps.len();
        snaps.retain(|s| s.id != id);
        if snaps.len() != before {
            self.writer.schedule_arc(
                self.data_dir.join("session-snapshots.json"),
                Arc::clone(&self.session_snapshots),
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
        {
            let mut store = StorageManager::new(dir.clone());
            store.save_notes("Hello Aether Notes".into()).unwrap();
            store.mark_session_active();
            store.flush();
        }

        {
            let mut reloaded = StorageManager::new(dir.clone());
            assert!(reloaded.was_unclean_shutdown());
            assert_eq!(reloaded.get_notes(), "Hello Aether Notes");
            reloaded.mark_session_clean_exit();
        }

        let clean_reload = StorageManager::new(dir.clone());
        assert!(!clean_reload.was_unclean_shutdown());
        drop(clean_reload);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn reading_list_validates_urls_and_storage_enforces_caps() {
        let dir = std::env::temp_dir().join(format!("aether-sess-caps-{}", Uuid::new_v4()));
        let mut store = StorageManager::new(dir.clone());

        // Rejects dangerous schemes & control chars
        let bad_js = store.add_reading_list_item("javascript:alert(1)".into(), "XSS".into(), None);
        assert!(bad_js.id.is_empty());
        let bad_ctrl = store.add_reading_list_item(
            "https://example.com/\r\nInject".into(),
            "Ctrl".into(),
            None,
        );
        assert!(bad_ctrl.id.is_empty());
        assert!(store.list_reading_list().is_empty());

        // Accepts case-insensitive http/https
        let good = store.add_reading_list_item(
            "HTTPS://example.com/article".into(),
            "Article".into(),
            None,
        );
        assert!(!good.id.is_empty());
        assert_eq!(store.list_reading_list().len(), 1);

        // Caps session snapshots
        for i in 0..(MAX_SESSION_SNAPSHOTS + 10) {
            store
                .save_session_snapshot(format!("Snap {i}"), vec![])
                .unwrap();
        }
        assert_eq!(store.list_session_snapshots().len(), MAX_SESSION_SNAPSHOTS);

        // Caps quick notes at UTF-8 boundary
        let mut big_notes = "a".repeat(MAX_QUICK_NOTES_BYTES - 1);
        big_notes.push('ğ'); // 2-byte UTF-8 char straddling the limit
        store.save_notes(big_notes).unwrap();
        assert_eq!(store.get_notes().len(), MAX_QUICK_NOTES_BYTES - 1);

        // Caps reading list
        for i in 0..(MAX_READING_LIST_ITEMS + 5) {
            store.add_reading_list_item(
                format!("https://read-{i}.example.com/"),
                format!("Item {i}"),
                None,
            );
        }
        assert_eq!(store.list_reading_list().len(), MAX_READING_LIST_ITEMS);

        let _ = fs::remove_dir_all(&dir);
    }
}
