use crate::models::{
    default_workspaces, now_millis, Bookmark, BrowserSettings, DownloadItem, HistoryEntry,
    ReadingListItem, SavedTab, SessionData, SessionSnapshot, SiteBoostConfig, SitePermissionEntry,
    TabGroup, Workspace, INTERNAL_PROTOCOL,
};
use serde::{de::DeserializeOwned, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use uuid::Uuid;

const MAX_HISTORY_ENTRIES: usize = 5000;
const WRITE_DEBOUNCE: Duration = Duration::from_millis(250);
const SENTINEL_FILENAME: &str = "session.active";

/// Returns true for transient OAuth, SSO, cookie-sync, consent, and anti-bot bounce URLs
/// that should not pollute browser history or omnibox autocomplete.
pub fn is_transient_auth_or_redirect_url(raw_url: &str) -> bool {
    let Ok(parsed) = url::Url::parse(raw_url) else {
        return false;
    };
    let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();
    let path_low = parsed.path().to_ascii_lowercase();
    let full_pq = match parsed.query() {
        Some(q) => format!("{path_low}?{}", q.to_ascii_lowercase()),
        None => path_low.clone(),
    };

    if host == "gds.google.com"
        || host == "consent.google.com"
        || host == "consent.youtube.com"
        || host == "accounts.youtube.com"
    {
        return true;
    }

    if host.starts_with("accounts.google.")
        && (path_low.contains("/setsid")
            || path_low.contains("/checkcookie")
            || path_low.contains("/servicelogin")
            || path_low.contains("/passivelogin")
            || path_low.contains("/mergesession")
            || path_low.contains("/rotatecookies")
            || path_low.contains("/v3/signin")
            || path_low.contains("/o/oauth")
            || path_low.contains("/signin/"))
    {
        return true;
    }

    if host == "login.live.com" && path_low.contains("/ppsecure") {
        return true;
    }
    if host == "login.microsoftonline.com" && path_low.contains("/oauth2") {
        return true;
    }
    if host == "appleid.apple.com" && path_low.contains("/auth/authorize") {
        return true;
    }

    full_pq.contains("/accounts/setsid")
        || full_pq.contains("/accounts/checkcookie")
        || full_pq.contains("action_handle_signin")
        || full_pq.contains("/oauth/authorize")
        || full_pq.contains("/oauth2/authorize")
        || full_pq.contains("/oauth/callback")
        || full_pq.contains("/oauth2/callback")
        || full_pq.contains("/auth/callback")
        || full_pq.contains("/sso/callback")
        || full_pq.contains("/saml/acs")
        || full_pq.contains("/cdn-cgi/challenge")
        || full_pq.contains("/cdn-cgi/l/chk_")
}

type WriteJob = Box<dyn FnOnce() -> serde_json::Result<String> + Send>;

enum WriteCmd {
    Enqueue { path: PathBuf, job: WriteJob },
    Flush(Sender<()>),
    Shutdown,
}

struct BackgroundWriter {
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

    fn schedule<T: Serialize + Clone + Send + 'static>(
        &self,
        path: PathBuf,
        data: &T,
        pretty: bool,
    ) {
        self.schedule_owned(path, data.clone(), pretty);
    }

    fn schedule_owned<T: Serialize + Send + 'static>(&self, path: PathBuf, data: T, pretty: bool) {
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
    data_dir: PathBuf,
    writer: BackgroundWriter,
    unclean_shutdown_detected: bool,
    settings: BrowserSettings,
    bookmarks: Vec<Bookmark>,
    history: Vec<HistoryEntry>,
    workspaces: Vec<Workspace>,
    tab_groups: Vec<TabGroup>,
    session: Option<SessionData>,
    reading_list: Vec<ReadingListItem>,
    quick_notes: String,
    boosts: HashMap<String, SiteBoostConfig>,
    session_snapshots: Vec<SessionSnapshot>,
    permissions: Vec<SitePermissionEntry>,
    downloads: Vec<DownloadItem>,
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

        let settings = read_json(&data_dir.join("settings.json")).unwrap_or_default();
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
        let boosts = read_boosts_compat(&data_dir.join("boosts.json"));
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

    // --- Settings ---
    pub fn settings(&self) -> BrowserSettings {
        self.settings.clone()
    }

    pub fn update_settings(&mut self, next: BrowserSettings) -> BrowserSettings {
        self.settings = next;
        self.writer
            .schedule(self.data_dir.join("settings.json"), &self.settings, true);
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
            self.writer
                .schedule(self.data_dir.join("bookmarks.json"), &self.bookmarks, true);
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
        self.writer
            .schedule(self.data_dir.join("bookmarks.json"), &self.bookmarks, true);
        bm
    }

    /// Batch-inserts bookmarks in a single write, skipping duplicate URLs.
    /// Returns `(imported_count, skipped_duplicates)`.
    pub fn import_bookmarks_batch(&mut self, items: Vec<Bookmark>) -> (usize, usize) {
        let mut existing: HashSet<String> = self.bookmarks.iter().map(|b| b.url.clone()).collect();
        let mut imported = 0usize;
        let mut skipped = 0usize;

        for mut bm in items {
            if !(bm.url.starts_with("http://") || bm.url.starts_with("https://")) {
                continue;
            }
            if existing.insert(bm.url.clone()) {
                if bm.id.is_empty() {
                    bm.id = Uuid::new_v4().to_string();
                }
                if bm.title.is_empty() {
                    bm.title = bm.url.clone();
                }
                if bm.folder.is_empty() {
                    bm.folder = "Imported".into();
                }
                if bm.created_at == 0 {
                    bm.created_at = now_millis();
                }
                self.bookmarks.push(bm);
                imported += 1;
            } else {
                skipped += 1;
            }
        }

        if imported > 0 {
            self.writer
                .schedule(self.data_dir.join("bookmarks.json"), &self.bookmarks, true);
        }
        (imported, skipped)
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
        self.writer
            .schedule(self.data_dir.join("bookmarks.json"), &self.bookmarks, true);
        Some(clone)
    }

    pub fn remove_bookmark(&mut self, id: &str) -> bool {
        let before = self.bookmarks.len();
        self.bookmarks.retain(|b| b.id != id);
        if self.bookmarks.len() != before {
            self.writer
                .schedule(self.data_dir.join("bookmarks.json"), &self.bookmarks, true);
            true
        } else {
            false
        }
    }

    pub fn export_bookmarks_html(&self) -> String {
        let mut by_folder: BTreeMap<&str, Vec<&Bookmark>> = BTreeMap::new();
        for bm in &self.bookmarks {
            by_folder
                .entry(if bm.folder.is_empty() {
                    "Bookmarks Bar"
                } else {
                    &bm.folder
                })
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

    /// Parses Netscape Bookmarks HTML, preserving `<H3>` folder names and decoding HTML entities,
    /// and writes to disk at most ONCE.
    pub fn import_bookmarks_html(&mut self, html: &str) -> usize {
        let parsed = parse_netscape_bookmarks_html(html);
        let (imported, _) = self.import_bookmarks_batch(parsed);
        imported
    }

    // --- History ---
    fn matches_workspace(entry_ws: Option<&str>, target_ws: &str) -> bool {
        entry_ws == Some(target_ws) || (target_ws == "ws-default" && entry_ws.is_none())
    }

    pub fn record_history(
        &mut self,
        url: &str,
        title: &str,
        favicon: Option<String>,
        workspace_id: Option<String>,
    ) {
        if url.is_empty()
            || url.starts_with(INTERNAL_PROTOCOL)
            || url.starts_with("about:")
            || is_transient_auth_or_redirect_url(url)
        {
            return;
        }
        let normalized_ws = workspace_id.unwrap_or_else(|| "ws-default".to_string());
        let now = now_millis();
        if let Some(pos) = self
            .history
            .iter()
            .position(|h| h.url == url && Self::matches_workspace(h.workspace_id.as_deref(), &normalized_ws))
        {
            // O(1) amortized / single move-to-front instead of O(N log N) full sort
            let mut existing = self.history.remove(pos);
            if !title.is_empty() {
                existing.title = title.to_string();
            }
            if favicon.is_some() {
                existing.favicon = favicon;
            }
            existing.visit_count += 1;
            existing.last_visited_at = now;
            if existing.workspace_id.is_none() {
                existing.workspace_id = Some(normalized_ws);
            }
            self.history.insert(0, existing);
        } else {
            self.history.insert(
                0,
                HistoryEntry {
                    id: Uuid::new_v4().to_string(),
                    url: url.to_string(),
                    title: if title.is_empty() {
                        url.to_string()
                    } else {
                        title.to_string()
                    },
                    favicon,
                    visit_count: 1,
                    last_visited_at: now,
                    workspace_id: Some(normalized_ws),
                },
            );
            if self.history.len() > MAX_HISTORY_ENTRIES {
                self.history.truncate(MAX_HISTORY_ENTRIES);
            }
        }
        self.writer
            .schedule(self.data_dir.join("history.json"), &self.history, false);
    }

    /// Updates an existing history entry's title in-place without shifting the Vec or
    /// inflating visit_count. Skips writing altogether if the title and favicon are unchanged.
    /// Returns `true` when history was mutated/scheduled.
    pub fn record_history_title_update(
        &mut self,
        url: &str,
        title: &str,
        favicon: Option<String>,
        workspace_id: Option<String>,
    ) -> bool {
        if url.is_empty()
            || url.starts_with(INTERNAL_PROTOCOL)
            || url.starts_with("about:")
            || is_transient_auth_or_redirect_url(url)
        {
            return false;
        }
        let normalized_ws = workspace_id.unwrap_or_else(|| "ws-default".to_string());

        if let Some(existing) = self.history.iter_mut().find(|h| {
            h.url == url && Self::matches_workspace(h.workspace_id.as_deref(), &normalized_ws)
        }) {
            let title_changed = !title.is_empty() && existing.title != title;
            let favicon_changed = favicon.is_some() && existing.favicon != favicon;
            if !title_changed && !favicon_changed {
                return false;
            }
            if title_changed {
                existing.title = title.to_string();
            }
            if favicon_changed {
                existing.favicon = favicon;
            }
            self.writer
                .schedule(self.data_dir.join("history.json"), &self.history, false);
            return true;
        }

        self.record_history(url, title, favicon, Some(normalized_ws));
        true
    }

    pub fn all_history(&self) -> &[HistoryEntry] {
        &self.history
    }

    pub fn query_history(&self, search: &str, limit: usize) -> Vec<HistoryEntry> {
        let empty = HashSet::new();
        self.query_history_for_workspace(search, limit, None, &empty)
    }

    pub fn query_history_for_workspace(
        &self,
        search: &str,
        limit: usize,
        workspace_id: Option<&str>,
        excluded_workspaces: &HashSet<String>,
    ) -> Vec<HistoryEntry> {
        let q = search.trim().to_ascii_lowercase();
        let tokens: Vec<&str> = q.split_whitespace().collect();
        let cap = limit.max(1);
        self.history
            .iter()
            .filter(|h| {
                if let Some(target_ws) = workspace_id {
                    if !Self::matches_workspace(h.workspace_id.as_deref(), target_ws) {
                        return false;
                    }
                } else {
                    let eff_ws = h.workspace_id.as_deref().unwrap_or("ws-default");
                    if excluded_workspaces.contains(eff_ws) {
                        return false;
                    }
                }

                if tokens.is_empty() {
                    return true;
                }
                let title_low = h.title.to_ascii_lowercase();
                let url_low = h.url.to_ascii_lowercase();
                tokens
                    .iter()
                    .all(|tok| title_low.contains(tok) || url_low.contains(tok))
            })
            .take(cap)
            .cloned()
            .collect()
    }

    pub fn delete_history(&mut self, id: &str) -> bool {
        let before = self.history.len();
        self.history.retain(|h| h.id != id);
        if self.history.len() != before {
            self.writer
                .schedule(self.data_dir.join("history.json"), &self.history, false);
            true
        } else {
            false
        }
    }

    pub fn clear_history_since(&mut self, range_ms: Option<u64>) {
        self.clear_history_since_for_workspace(range_ms, None);
    }

    pub fn clear_history_since_for_workspace(
        &mut self,
        range_ms: Option<u64>,
        workspace_id: Option<&str>,
    ) {
        let cutoff = range_ms.map(|ms| now_millis().saturating_sub(ms));
        self.history.retain(|h| {
            let in_target_ws = match workspace_id {
                Some(target_ws) => Self::matches_workspace(h.workspace_id.as_deref(), target_ws),
                None => true,
            };
            if !in_target_ws {
                return true;
            }
            match cutoff {
                None => false,
                Some(ts) => h.last_visited_at < ts,
            }
        });
        self.writer
            .schedule(self.data_dir.join("history.json"), &self.history, false);
    }

    pub fn clear_history(&mut self, range: &str) {
        self.clear_history_for_workspace(range, None);
    }

    pub fn clear_history_for_workspace(&mut self, range: &str, workspace_id: Option<&str>) {
        let range_ms = match range {
            "all" => None,
            "hour" => Some(60 * 60 * 1000),
            "day" => Some(24 * 60 * 60 * 1000),
            "week" => Some(7 * 24 * 60 * 60 * 1000),
            _ => return,
        };
        self.clear_history_since_for_workspace(range_ms, workspace_id);
    }

    // --- Workspaces & Groups ---
    pub fn workspaces(&self) -> Vec<Workspace> {
        self.workspaces.clone()
    }

    pub fn save_workspaces(&mut self, workspaces: Vec<Workspace>) {
        self.workspaces = workspaces;
        self.writer
            .schedule(self.data_dir.join("workspaces.json"), &self.workspaces, true);
    }

    pub fn tab_groups(&self) -> Vec<TabGroup> {
        self.tab_groups.clone()
    }

    pub fn save_tab_groups(&mut self, groups: Vec<TabGroup>) {
        self.tab_groups = groups;
        self.writer
            .schedule(self.data_dir.join("groups.json"), &self.tab_groups, true);
    }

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

    // --- Site Permissions ---
    pub fn list_permissions(&self, origin: Option<&str>) -> Vec<SitePermissionEntry> {
        match origin {
            Some(orig) if !orig.is_empty() => self
                .permissions
                .iter()
                .filter(|p| p.origin == orig)
                .cloned()
                .collect(),
            _ => self.permissions.clone(),
        }
    }

    pub fn set_permission(
        &mut self,
        origin: String,
        permission: String,
        setting: String,
    ) -> SitePermissionEntry {
        let now = now_millis();
        if let Some(existing) = self
            .permissions
            .iter_mut()
            .find(|p| p.origin == origin && p.permission == permission)
        {
            existing.setting = setting;
            existing.updated_at = now;
            let clone = existing.clone();
            self.writer.schedule(
                self.data_dir.join("permissions.json"),
                &self.permissions,
                true,
            );
            return clone;
        }
        let entry = SitePermissionEntry {
            origin,
            permission,
            setting,
            updated_at: now,
        };
        self.permissions.push(entry.clone());
        self.writer.schedule(
            self.data_dir.join("permissions.json"),
            &self.permissions,
            true,
        );
        entry
    }

    pub fn clear_permissions(&mut self, origin: Option<&str>) {
        match origin {
            Some(orig) if !orig.is_empty() => self.permissions.retain(|p| p.origin != orig),
            _ => self.permissions.clear(),
        }
        self.writer.schedule(
            self.data_dir.join("permissions.json"),
            &self.permissions,
            true,
        );
    }

    // --- Downloads Persistence ---
    pub fn list_downloads(&self) -> Vec<DownloadItem> {
        self.downloads.clone()
    }

    pub fn upsert_download(&mut self, item: DownloadItem) {
        if let Some(existing) = self.downloads.iter_mut().find(|d| d.id == item.id) {
            *existing = item;
        } else {
            self.downloads.insert(0, item);
        }
        self.writer
            .schedule(self.data_dir.join("downloads.json"), &self.downloads, false);
    }

    pub fn save_downloads(&mut self, items: Vec<DownloadItem>) {
        self.downloads = items;
        self.writer
            .schedule(self.data_dir.join("downloads.json"), &self.downloads, false);
    }

    pub fn clear_completed_downloads(&mut self) {
        self.downloads
            .retain(|d| d.state == "progressing" || d.state == "paused");
        self.writer
            .schedule(self.data_dir.join("downloads.json"), &self.downloads, false);
    }

    // --- Site Boosts (Typed `SiteBoostConfig` + Value compat helpers) ---
    pub fn list_boost_configs(&self) -> HashMap<String, SiteBoostConfig> {
        self.boosts.clone()
    }

    pub fn save_boost_config(
        &mut self,
        host: String,
        mut config: SiteBoostConfig,
    ) -> HashMap<String, SiteBoostConfig> {
        if config.host.is_empty() {
            config.host = host.clone();
        }
        self.boosts.insert(host, config);
        self.writer
            .schedule(self.data_dir.join("boosts.json"), &self.boosts, true);
        self.boosts.clone()
    }

    pub fn list_boosts(&self) -> HashMap<String, Value> {
        self.boosts
            .iter()
            .filter_map(|(k, v)| serde_json::to_value(v).ok().map(|val| (k.clone(), val)))
            .collect()
    }

    pub fn save_boost(&mut self, origin: String, config: Value) -> HashMap<String, Value> {
        let parsed = parse_boost_value(&origin, &config);
        self.boosts.insert(origin, parsed);
        self.writer
            .schedule(self.data_dir.join("boosts.json"), &self.boosts, true);
        self.list_boosts()
    }

    pub fn delete_boost(&mut self, origin: &str) -> bool {
        let removed = self.boosts.remove(origin).is_some();
        if removed {
            self.writer
                .schedule(self.data_dir.join("boosts.json"), &self.boosts, true);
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

fn parse_boost_value(host: &str, val: &Value) -> SiteBoostConfig {
    if let Ok(mut cfg) = serde_json::from_value::<SiteBoostConfig>(val.clone()) {
        if cfg.host.is_empty() {
            cfg.host = host.to_string();
        }
        cfg.normalize_legacy_css(val.get("customCss").is_some());
        cfg
    } else {
        let mut cfg = SiteBoostConfig {
            host: host.to_string(),
            ..Default::default()
        };
        if let Some(css) = val
            .get("customCss")
            .or_else(|| val.get("css"))
            .and_then(|v| v.as_str())
        {
            cfg.custom_css = css.to_string();
        }
        cfg
    }
}

fn read_boosts_compat(path: &Path) -> HashMap<String, SiteBoostConfig> {
    if let Some(raw) = read_json::<HashMap<String, Value>>(path) {
        return raw
            .into_iter()
            .map(|(k, v)| {
                let parsed = parse_boost_value(&k, &v);
                (k, parsed)
            })
            .collect();
    }
    HashMap::new()
}

pub(crate) fn parse_netscape_bookmarks_html(html: &str) -> Vec<Bookmark> {
    let mut out = Vec::new();
    let lower = html.to_ascii_lowercase();
    let mut folder_stack: Vec<String> = Vec::new();
    let mut pending_folder: Option<String> = None;
    let mut idx = 0usize;

    while idx < lower.len() {
        let Some(rel_lt) = lower[idx..].find('<') else {
            break;
        };
        let pos = idx + rel_lt;
        let tail = &lower[pos..];

        if tail.starts_with("<h3") {
            if let (Some(gt), Some(close)) = (tail.find('>'), tail.find("</h3>")) {
                if close > gt {
                    let raw_name = html[pos + gt + 1..pos + close].trim();
                    let decoded = decode_html_entities(raw_name);
                    if !decoded.is_empty() {
                        pending_folder = Some(decoded);
                    }
                }
                idx = pos + close + 5;
                continue;
            }
        } else if tail.starts_with("<dl") {
            if let Some(name) = pending_folder.take() {
                folder_stack.push(name);
            }
            idx = pos + 3;
            continue;
        } else if tail.starts_with("</dl>") {
            folder_stack.pop();
            idx = pos + 5;
            continue;
        } else if tail.starts_with("<a ") {
            if let Some(end_tag) = tail.find("</a>") {
                let chunk = &html[pos..pos + end_tag];
                let chunk_lower = &lower[pos..pos + end_tag];
                if let Some(href_pos) = chunk_lower.find("href=\"") {
                    let after_href = &chunk[href_pos + 6..];
                    if let Some(quote_end) = after_href.find('"') {
                        let url = decode_html_entities(after_href[..quote_end].trim());
                        let title = chunk
                            .find('>')
                            .map(|gt| decode_html_entities(chunk[gt + 1..].trim()))
                            .unwrap_or_else(|| url.clone());
                        if url.starts_with("http://") || url.starts_with("https://") {
                            let folder = folder_stack
                                .last()
                                .cloned()
                                .unwrap_or_else(|| "Imported".into());
                            out.push(Bookmark {
                                id: Uuid::new_v4().to_string(),
                                title: if title.is_empty() { url.clone() } else { title },
                                url,
                                favicon: None,
                                folder,
                                created_at: now_millis(),
                            });
                        }
                    }
                }
                idx = pos + end_tag + 4;
                continue;
            }
        }

        idx = pos + 1;
    }

    out
}

fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

pub(crate) fn decode_html_entities(s: &str) -> String {
    s.replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

fn read_json<T: DeserializeOwned>(path: &Path) -> Option<T> {
    let raw = fs::read_to_string(path).ok()?;
    serde_json::from_str(&raw).ok()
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
    fn bookmarks_html_roundtrip_preserves_folders_entities_and_history_move_to_front() {
        let dir = std::env::temp_dir().join(format!("aether-test-{}", Uuid::new_v4()));
        let mut store = StorageManager::new(dir.clone());
        store.add_bookmark(
            "Rust & Docs <2>".into(),
            "https://www.rust-lang.org".into(),
            "Dev Tools".into(),
            None,
        );
        let html = store.export_bookmarks_html();
        assert!(html.contains("https://www.rust-lang.org"));
        assert!(html.contains("Rust &amp; Docs &lt;2&gt;"));

        let dir2 = std::env::temp_dir().join(format!("aether-test-{}", Uuid::new_v4()));
        let mut store2 = StorageManager::new(dir2.clone());
        assert_eq!(store2.import_bookmarks_html(&html), 1);
        let bms = store2.list_bookmarks();
        assert_eq!(bms.len(), 1);
        assert_eq!(bms[0].title, "Rust & Docs <2>");
        assert_eq!(bms[0].folder, "Dev Tools");

        // O(1) history move-to-front on revisit
        store.record_history("https://a.example", "A", None, None);
        store.record_history("https://b.example", "B", None, None);
        store.record_history("https://a.example", "A2", None, None);
        let hist = store.query_history("", 10);
        assert_eq!(hist.len(), 2);
        assert_eq!(hist[0].url, "https://a.example");
        assert_eq!(hist[0].visit_count, 2);
        assert_eq!(hist[0].title, "A2");

        store.clear_history_since(None);
        assert!(store.query_history("", 10).is_empty());

        // Permissions, Downloads, Boosts & Crash Recovery Sentinel
        store.set_permission("https://meet.example".into(), "camera".into(), "allow".into());
        assert_eq!(store.list_permissions(Some("https://meet.example")).len(), 1);

        store.save_boost_config(
            "https://example.com".into(),
            SiteBoostConfig {
                host: "https://example.com".into(),
                enabled: true,
                force_dark: true,
                font_scale: 1.15,
                sepia_tint: false,
                grayscale: false,
                hide_images: false,
                reader_tint: "sepia".into(),
                custom_css: "body { color: red; }".into(),
                css: None,
            },
        );

        store.save_notes("Hello Aether Notes".into());
        store.mark_session_active();
        store.flush();

        // Simulate crash (reopen without mark_session_clean_exit)
        let mut reloaded = StorageManager::new(dir.clone());
        assert!(reloaded.was_unclean_shutdown());
        assert_eq!(reloaded.get_notes(), "Hello Aether Notes");
        assert_eq!(reloaded.list_permissions(None).len(), 1);
        assert!(reloaded.list_boost_configs().get("https://example.com").unwrap().force_dark);

        reloaded.mark_session_clean_exit();
        let clean_reload = StorageManager::new(dir.clone());
        assert!(!clean_reload.was_unclean_shutdown());

        // Legacy boosts.json with `"css"` key must preserve custom_css and host
        let dir3 = std::env::temp_dir().join(format!("aether-legacy-boost-{}", Uuid::new_v4()));
        fs::create_dir_all(&dir3).unwrap();
        fs::write(
            dir3.join("boosts.json"),
            r#"{"https://example.com": {"css": "body{color:red}"}}"#,
        )
        .unwrap();
        let legacy_store = StorageManager::new(dir3.clone());
        let loaded_boost = legacy_store
            .list_boost_configs()
            .get("https://example.com")
            .cloned()
            .expect("legacy boost should load");
        assert_eq!(loaded_boost.host, "https://example.com");
        assert_eq!(loaded_boost.custom_css, "body{color:red}");

        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&dir2);
        let _ = fs::remove_dir_all(&dir3);
    }

    #[test]
    fn per_workspace_history_tracks_visits_filters_and_clears_independently() {
        let dir = std::env::temp_dir().join(format!("aether-ws-hist-{}", Uuid::new_v4()));
        let mut store = StorageManager::new(dir.clone());

        // Legacy None maps to ws-default, while ws-work tracks the same URL independently
        store.record_history("https://github.com/org/repo", "Repo (Personal)", None, None);
        store.record_history(
            "https://github.com/org/repo",
            "Repo (Work)",
            None,
            Some("ws-work".into()),
        );
        store.record_history(
            "https://github.com/org/repo",
            "Repo (Work)",
            None,
            Some("ws-work".into()),
        );
        store.record_history(
            "https://vault.internal/",
            "Secret Vault",
            None,
            Some("ws-isolated".into()),
        );

        let personal =
            store.query_history_for_workspace("", 10, Some("ws-default"), &HashSet::new());
        assert_eq!(personal.len(), 1);
        assert_eq!(personal[0].visit_count, 1);

        let work = store.query_history_for_workspace("", 10, Some("ws-work"), &HashSet::new());
        assert_eq!(work.len(), 1);
        assert_eq!(work[0].visit_count, 2);

        // "All" query excludes strictly isolated workspaces
        let mut excluded = HashSet::new();
        excluded.insert("ws-isolated".to_string());
        let visible_all = store.query_history_for_workspace("", 10, None, &excluded);
        assert_eq!(visible_all.len(), 2);
        assert!(!visible_all.iter().any(|h| h.url == "https://vault.internal/"));

        // Clearing only ws-work preserves ws-default and ws-isolated
        store.clear_history_for_workspace("all", Some("ws-work"));
        assert!(store
            .query_history_for_workspace("", 10, Some("ws-work"), &HashSet::new())
            .is_empty());
        assert_eq!(
            store
                .query_history_for_workspace("", 10, Some("ws-default"), &HashSet::new())
                .len(),
            1
        );
        assert_eq!(
            store
                .query_history_for_workspace("", 10, Some("ws-isolated"), &HashSet::new())
                .len(),
            1
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn record_history_title_update_deduplicates_and_updates_in_place_without_shifting() {
        let dir = std::env::temp_dir().join(format!("aether-hist-dedup-{}", Uuid::new_v4()));
        let mut store = StorageManager::new(dir.clone());

        store.record_history("https://first.example", "First", None, None);
        store.record_history("https://second.example", "Second", None, None);

        // Updating title on the older entry ("first.example" at index 1) updates in-place
        // without shifting it to index 0 or incrementing visit_count.
        assert!(store.record_history_title_update(
            "https://first.example",
            "First Updated",
            None,
            None
        ));
        let hist = store.all_history();
        assert_eq!(hist[0].url, "https://second.example");
        assert_eq!(hist[1].url, "https://first.example");
        assert_eq!(hist[1].title, "First Updated");
        assert_eq!(hist[1].visit_count, 1);

        // Repeated identical title on latest entry is a no-op
        assert!(!store.record_history_title_update(
            "https://second.example",
            "Second",
            None,
            None
        ));
        assert_eq!(store.all_history()[0].visit_count, 1);

        // Changed title on latest entry updates in-place with visit_count unchanged
        assert!(store.record_history_title_update(
            "https://second.example",
            "Second Live",
            None,
            None
        ));
        assert_eq!(store.all_history()[0].title, "Second Live");
        assert_eq!(store.all_history()[0].visit_count, 1);

        let _ = fs::remove_dir_all(&dir);
    }
}
