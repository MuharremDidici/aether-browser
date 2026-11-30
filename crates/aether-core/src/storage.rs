use crate::models::{
    default_workspaces, now_millis, Bookmark, BrowserSettings, HistoryEntry, ReadingListItem,
    SavedTab, SessionData, SessionSnapshot, TabGroup, Workspace, INTERNAL_PROTOCOL,
};
use serde::{de::DeserializeOwned, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use uuid::Uuid;

const MAX_HISTORY_ENTRIES: usize = 5000;

/// Crash-safe atomic JSON persistence layer in `%APPDATA%/AetherBrowser`.
pub struct StorageManager {
    data_dir: PathBuf,
    settings: BrowserSettings,
    bookmarks: Vec<Bookmark>,
    history: Vec<HistoryEntry>,
    workspaces: Vec<Workspace>,
    tab_groups: Vec<TabGroup>,
    session: Option<SessionData>,
    reading_list: Vec<ReadingListItem>,
    quick_notes: String,
    boosts: HashMap<String, Value>,
    session_snapshots: Vec<SessionSnapshot>,
}

impl StorageManager {
    pub fn default_data_dir() -> PathBuf {
        dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("AetherBrowser")
    }

    pub fn new(data_dir: PathBuf) -> Self {
        let _ = fs::create_dir_all(&data_dir);
        let settings = read_json(&data_dir.join("settings.json")).unwrap_or_default();
        let bookmarks = read_json(&data_dir.join("bookmarks.json")).unwrap_or_default();
        let history = read_json(&data_dir.join("history.json")).unwrap_or_default();
        let mut workspaces: Vec<Workspace> =
            read_json(&data_dir.join("workspaces.json")).unwrap_or_default();
        if workspaces.is_empty() {
            workspaces = default_workspaces();
        }
        let tab_groups = read_json(&data_dir.join("groups.json")).unwrap_or_default();
        let session = read_json(&data_dir.join("session.json"));
        let reading_list = read_json(&data_dir.join("reading-list.json")).unwrap_or_default();
        let quick_notes = read_json(&data_dir.join("notes.json")).unwrap_or_default();
        let boosts = read_json(&data_dir.join("boosts.json")).unwrap_or_default();
        let session_snapshots =
            read_json(&data_dir.join("session-snapshots.json")).unwrap_or_default();

        Self {
            data_dir,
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
        }
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    // --- Settings ---
    pub fn settings(&self) -> BrowserSettings {
        self.settings.clone()
    }

    pub fn update_settings(&mut self, next: BrowserSettings) -> BrowserSettings {
        self.settings = next;
        let _ = write_json_atomic(&self.data_dir.join("settings.json"), &self.settings);
        self.settings.clone()
    }

    // --- Bookmarks ---
    pub fn list_bookmarks(&self) -> Vec<Bookmark> {
        self.bookmarks.clone()
    }

    pub fn is_bookmarked(&self, url: &str) -> bool {
        self.bookmarks.iter().any(|b| b.url == url)
    }

    pub fn add_bookmark(
        &mut self,
        title: String,
        url: String,
        folder: String,
        favicon: Option<String>,
    ) -> Bookmark {
        if let Some(existing) = self.bookmarks.iter_mut().find(|b| b.url == url) {
            if !title.is_empty() {
                existing.title = title;
            }
            if !folder.is_empty() {
                existing.folder = folder;
            }
            if favicon.is_some() {
                existing.favicon = favicon;
            }
            let clone = existing.clone();
            let _ = write_json_atomic(&self.data_dir.join("bookmarks.json"), &self.bookmarks);
            return clone;
        }
        let bm = Bookmark {
            id: Uuid::new_v4().to_string(),
            title: if title.is_empty() { url.clone() } else { title },
            url,
            favicon,
            folder: if folder.is_empty() {
                "Bookmarks Bar".into()
            } else {
                folder
            },
            created_at: now_millis(),
        };
        self.bookmarks.insert(0, bm.clone());
        let _ = write_json_atomic(&self.data_dir.join("bookmarks.json"), &self.bookmarks);
        bm
    }

    pub fn update_bookmark(
        &mut self,
        id: &str,
        title: Option<String>,
        url: Option<String>,
        folder: Option<String>,
    ) -> Option<Bookmark> {
        let bm = self.bookmarks.iter_mut().find(|b| b.id == id)?;
        if let Some(t) = title {
            bm.title = t;
        }
        if let Some(u) = url {
            bm.url = u;
        }
        if let Some(f) = folder {
            bm.folder = f;
        }
        let clone = bm.clone();
        let _ = write_json_atomic(&self.data_dir.join("bookmarks.json"), &self.bookmarks);
        Some(clone)
    }

    pub fn remove_bookmark(&mut self, id: &str) -> bool {
        let before = self.bookmarks.len();
        self.bookmarks.retain(|b| b.id != id);
        if self.bookmarks.len() != before {
            let _ = write_json_atomic(&self.data_dir.join("bookmarks.json"), &self.bookmarks);
            true
        } else {
            false
        }
    }

    pub fn export_bookmarks_html(&self) -> String {
        let mut by_folder: BTreeMap<&str, Vec<&Bookmark>> = BTreeMap::new();
        for bm in &self.bookmarks {
            by_folder
                .entry(if bm.folder.is_empty() { "Bookmarks Bar" } else { &bm.folder })
                .or_default()
                .push(bm);
        }
        let mut lines = vec![
            "<!DOCTYPE NETSCAPE-Bookmark-file-1>".to_string(),
            "<META HTTP-EQUIV=\"Content-Type\" CONTENT=\"text/html; charset=UTF-8\">".to_string(),
            "<TITLE>Aether Browser Bookmarks</TITLE>".to_string(),
            "<H1>Bookmarks</H1>".to_string(),
            "<DL><p>".to_string(),
        ];
        for (folder, items) in by_folder {
            lines.push(format!("  <DT><H3>{}</H3>", escape_html(folder)));
            lines.push("  <DL><p>".to_string());
            for item in items {
                lines.push(format!(
                    "    <DT><A HREF=\"{}\" ADD_DATE=\"{}\">{}</A>",
                    escape_html(&item.url),
                    item.created_at / 1000,
                    escape_html(&item.title)
                ));
            }
            lines.push("  </DL><p>".to_string());
        }
        lines.push("</DL><p>".to_string());
        lines.join("\n")
    }

    pub fn import_bookmarks_html(&mut self, html: &str) -> usize {
        let mut imported = 0usize;
        let lower = html.to_ascii_lowercase();
        let mut idx = 0;
        while let Some(pos) = lower[idx..].find("<a ") {
            let start = idx + pos;
            let Some(end_tag) = lower[start..].find("</a>") else {
                break;
            };
            let chunk = &html[start..start + end_tag];
            let chunk_lower = &lower[start..start + end_tag];
            if let Some(href_pos) = chunk_lower.find("href=\"") {
                let after_href = &chunk[href_pos + 6..];
                if let Some(quote_end) = after_href.find('"') {
                    let url = after_href[..quote_end].trim().to_string();
                    let title = chunk
                        .find('>')
                        .map(|gt| chunk[gt + 1..].trim().to_string())
                        .unwrap_or_else(|| url.clone());
                    if (url.starts_with("http://") || url.starts_with("https://"))
                        && !self.is_bookmarked(&url)
                    {
                        self.add_bookmark(title, url, "Imported".into(), None);
                        imported += 1;
                    }
                }
            }
            idx = start + end_tag + 4;
        }
        imported
    }

    // --- History ---
    pub fn record_history(
        &mut self,
        url: &str,
        title: &str,
        favicon: Option<String>,
        workspace_id: Option<String>,
    ) {
        if url.is_empty() || url.starts_with(INTERNAL_PROTOCOL) || url.starts_with("about:") {
            return;
        }
        let now = now_millis();
        if let Some(existing) = self.history.iter_mut().find(|h| h.url == url) {
            if !title.is_empty() {
                existing.title = title.to_string();
            }
            if favicon.is_some() {
                existing.favicon = favicon;
            }
            existing.visit_count += 1;
            existing.last_visited_at = now;
            self.history.sort_by(|a, b| b.last_visited_at.cmp(&a.last_visited_at));
        } else {
            self.history.insert(
                0,
                HistoryEntry {
                    id: Uuid::new_v4().to_string(),
                    url: url.to_string(),
                    title: if title.is_empty() { url.to_string() } else { title.to_string() },
                    favicon,
                    visit_count: 1,
                    last_visited_at: now,
                    workspace_id,
                },
            );
            if self.history.len() > MAX_HISTORY_ENTRIES {
                self.history.truncate(MAX_HISTORY_ENTRIES);
            }
        }
        let _ = write_json_atomic(&self.data_dir.join("history.json"), &self.history);
    }

    pub fn query_history(&self, search: &str, limit: usize) -> Vec<HistoryEntry> {
        let q = search.trim().to_ascii_lowercase();
        let cap = limit.max(1);
        self.history
            .iter()
            .filter(|h| {
                q.is_empty()
                    || h.title.to_ascii_lowercase().contains(&q)
                    || h.url.to_ascii_lowercase().contains(&q)
            })
            .take(cap)
            .cloned()
            .collect()
    }

    pub fn delete_history(&mut self, id: &str) -> bool {
        let before = self.history.len();
        self.history.retain(|h| h.id != id);
        if self.history.len() != before {
            let _ = write_json_atomic(&self.data_dir.join("history.json"), &self.history);
            true
        } else {
            false
        }
    }

    pub fn clear_history(&mut self, range: &str) {
        if range == "all" {
            self.history.clear();
        } else {
            let ms: u64 = match range {
                "hour" => 60 * 60 * 1000,
                "day" => 24 * 60 * 60 * 1000,
                "week" => 7 * 24 * 60 * 60 * 1000,
                _ => return,
            };
            let cutoff = now_millis().saturating_sub(ms);
            self.history.retain(|h| h.last_visited_at < cutoff);
        }
        let _ = write_json_atomic(&self.data_dir.join("history.json"), &self.history);
    }

    // --- Workspaces & Groups ---
    pub fn workspaces(&self) -> Vec<Workspace> {
        self.workspaces.clone()
    }

    pub fn save_workspaces(&mut self, workspaces: Vec<Workspace>) {
        self.workspaces = workspaces;
        let _ = write_json_atomic(&self.data_dir.join("workspaces.json"), &self.workspaces);
    }

    pub fn tab_groups(&self) -> Vec<TabGroup> {
        self.tab_groups.clone()
    }

    pub fn save_tab_groups(&mut self, groups: Vec<TabGroup>) {
        self.tab_groups = groups;
        let _ = write_json_atomic(&self.data_dir.join("groups.json"), &self.tab_groups);
    }

    // --- Session ---
    pub fn session(&self) -> Option<SessionData> {
        self.session.clone()
    }

    pub fn save_session(&mut self, session: SessionData) {
        self.session = Some(session);
        if let Some(ref s) = self.session {
            let _ = write_json_atomic(&self.data_dir.join("session.json"), s);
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
            let _ = write_json_atomic(&self.data_dir.join("reading-list.json"), &self.reading_list);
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
        let _ = write_json_atomic(&self.data_dir.join("reading-list.json"), &self.reading_list);
        item
    }

    pub fn toggle_reading_list_item(&mut self, id: &str) -> Option<ReadingListItem> {
        let item = self.reading_list.iter_mut().find(|i| i.id == id)?;
        item.is_read = !item.is_read;
        let clone = item.clone();
        let _ = write_json_atomic(&self.data_dir.join("reading-list.json"), &self.reading_list);
        Some(clone)
    }

    pub fn delete_reading_list_item(&mut self, id: &str) -> bool {
        let before = self.reading_list.len();
        self.reading_list.retain(|i| i.id != id);
        if self.reading_list.len() != before {
            let _ = write_json_atomic(&self.data_dir.join("reading-list.json"), &self.reading_list);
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
        let _ = write_json_atomic(&self.data_dir.join("notes.json"), &self.quick_notes);
    }

    // --- Site Boosts ---
    pub fn list_boosts(&self) -> HashMap<String, Value> {
        self.boosts.clone()
    }

    pub fn save_boost(&mut self, origin: String, config: Value) -> HashMap<String, Value> {
        self.boosts.insert(origin, config);
        let _ = write_json_atomic(&self.data_dir.join("boosts.json"), &self.boosts);
        self.boosts.clone()
    }

    pub fn delete_boost(&mut self, origin: &str) -> bool {
        let removed = self.boosts.remove(origin).is_some();
        if removed {
            let _ = write_json_atomic(&self.data_dir.join("boosts.json"), &self.boosts);
        }
        removed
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
        let _ = write_json_atomic(
            &self.data_dir.join("session-snapshots.json"),
            &self.session_snapshots,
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
            let _ = write_json_atomic(
                &self.data_dir.join("session-snapshots.json"),
                &self.session_snapshots,
            );
            true
        } else {
            false
        }
    }
}

fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn read_json<T: DeserializeOwned>(path: &Path) -> Option<T> {
    let raw = fs::read_to_string(path).ok()?;
    serde_json::from_str(&raw).ok()
}

pub fn write_json_atomic<T: Serialize>(path: &Path, data: &T) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension(format!("json.{}.tmp", Uuid::new_v4()));
    let serialized = serde_json::to_string_pretty(data)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    fs::write(&tmp, serialized)?;
    if fs::rename(&tmp, path).is_err() {
        fs::copy(&tmp, path)?;
        let _ = fs::remove_file(&tmp);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bookmarks_html_roundtrip_and_history_clear() {
        let dir = std::env::temp_dir().join(format!("aether-test-{}", Uuid::new_v4()));
        let mut store = StorageManager::new(dir.clone());
        store.add_bookmark("Rust".into(), "https://www.rust-lang.org".into(), "Dev".into(), None);
        let html = store.export_bookmarks_html();
        assert!(html.contains("https://www.rust-lang.org"));

        let dir2 = std::env::temp_dir().join(format!("aether-test-{}", Uuid::new_v4()));
        let mut store2 = StorageManager::new(dir2.clone());
        assert_eq!(store2.import_bookmarks_html(&html), 1);
        assert!(store2.is_bookmarked("https://www.rust-lang.org"));

        store.record_history("https://docs.rs", "Docs.rs", None, None);
        assert_eq!(store.query_history("docs", 10).len(), 1);
        store.clear_history("all");
        assert!(store.query_history("", 10).is_empty());

        // Reading List & Quick Notes persistence
        let item = store.add_reading_list_item(
            "https://doc.rust-lang.org".into(),
            "Rust Book".into(),
            None,
        );
        assert!(!item.is_read);
        let toggled = store.toggle_reading_list_item(&item.id).unwrap();
        assert!(toggled.is_read);
        assert!(store.delete_reading_list_item(&item.id));
        assert!(store.list_reading_list().is_empty());

        store.save_notes("Hello Aether Notes".into());
        let reloaded = StorageManager::new(dir.clone());
        assert_eq!(reloaded.get_notes(), "Hello Aether Notes");
        assert_eq!(reloaded.settings().language, "tr");

        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&dir2);
    }
}
