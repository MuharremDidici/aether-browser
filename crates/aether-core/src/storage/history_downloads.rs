use crate::models::{now_millis, DownloadItem, HistoryEntry, INTERNAL_PROTOCOL};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};
use uuid::Uuid;

use super::StorageManager;

const MAX_HISTORY_ENTRIES: usize = 5000;
const MAX_DOWNLOAD_ENTRIES: usize = 2000;
const HISTORY_PERSIST_INTERVAL: Duration = Duration::from_secs(2);

fn contains_ascii_ci(haystack: &str, needle_lower: &str) -> bool {
    let n = needle_lower.as_bytes();
    if n.is_empty() {
        return true;
    }
    let h = haystack.as_bytes();
    if h.len() < n.len() {
        return false;
    }
    h.windows(n.len()).any(|w| w.eq_ignore_ascii_case(n))
}

fn split_host_path_query_fast(raw_url: &str) -> Option<(&str, &str, &str)> {
    let sep = raw_url.find("://")?;
    let rest = &raw_url[sep + 3..];
    let auth_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..auth_end];
    if authority.is_empty() || !authority.is_ascii() {
        return None;
    }
    let host_port = authority
        .rsplit_once('@')
        .map(|(_, hp)| hp)
        .unwrap_or(authority);
    let host = if let Some(inner) = host_port.strip_prefix('[') {
        let close = inner.find(']')?;
        &host_port[..close + 2]
    } else {
        host_port.split(':').next().unwrap_or(host_port)
    };
    let after_auth = &rest[auth_end..];
    let frag_pos = after_auth.find('#').unwrap_or(after_auth.len());
    let pq = &after_auth[..frag_pos];
    let (path, query) = match pq.find('?') {
        Some(q_pos) => (&pq[..q_pos], &pq[q_pos + 1..]),
        None => (pq, ""),
    };
    Some((host, path, query))
}

/// Returns true for transient OAuth, SSO, cookie-sync, consent, and anti-bot bounce URLs
/// that should not pollute browser history or omnibox autocomplete.
pub fn is_transient_auth_or_redirect_url(raw_url: &str) -> bool {
    let (host, path, query) = match split_host_path_query_fast(raw_url) {
        Some(parts) => parts,
        None => {
            let Ok(parsed) = url::Url::parse(raw_url) else {
                return false;
            };
            let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();
            let path = parsed.path().to_ascii_lowercase();
            let query = parsed.query().unwrap_or("").to_ascii_lowercase();
            return check_transient_parts(&host, &path, &query);
        }
    };
    check_transient_parts(host, path, query)
}

fn check_transient_parts(host: &str, path: &str, query: &str) -> bool {
    if host.eq_ignore_ascii_case("gds.google.com")
        || host.eq_ignore_ascii_case("consent.google.com")
        || host.eq_ignore_ascii_case("consent.youtube.com")
        || host.eq_ignore_ascii_case("accounts.youtube.com")
    {
        return true;
    }

    if host
        .get(..16)
        .map(|p| p.eq_ignore_ascii_case("accounts.google."))
        .unwrap_or(false)
        && (contains_ascii_ci(path, "/setsid")
            || contains_ascii_ci(path, "/checkcookie")
            || contains_ascii_ci(path, "/servicelogin")
            || contains_ascii_ci(path, "/passivelogin")
            || contains_ascii_ci(path, "/mergesession")
            || contains_ascii_ci(path, "/rotatecookies")
            || contains_ascii_ci(path, "/v3/signin")
            || contains_ascii_ci(path, "/o/oauth")
            || contains_ascii_ci(path, "/signin/"))
    {
        return true;
    }

    if host.eq_ignore_ascii_case("login.live.com") && contains_ascii_ci(path, "/ppsecure") {
        return true;
    }
    if host.eq_ignore_ascii_case("login.microsoftonline.com") && contains_ascii_ci(path, "/oauth2")
    {
        return true;
    }
    if host.eq_ignore_ascii_case("appleid.apple.com") && contains_ascii_ci(path, "/auth/authorize")
    {
        return true;
    }

    const PATTERNS: &[&str] = &[
        "/accounts/setsid",
        "/accounts/checkcookie",
        "action_handle_signin",
        "/oauth/authorize",
        "/oauth2/authorize",
        "/oauth/callback",
        "/oauth2/callback",
        "/auth/callback",
        "/sso/callback",
        "/saml/acs",
        "/cdn-cgi/challenge",
        "/cdn-cgi/l/chk_",
    ];

    PATTERNS
        .iter()
        .any(|pat| contains_ascii_ci(path, pat) || contains_ascii_ci(query, pat))
}

fn is_allowed_history_url(url: &str) -> bool {
    let trimmed = url.trim();
    !trimmed.is_empty()
        && !trimmed.chars().any(char::is_control)
        && (trimmed
            .get(..7)
            .map(|p| p.eq_ignore_ascii_case("http://"))
            .unwrap_or(false)
            || trimmed
                .get(..8)
                .map(|p| p.eq_ignore_ascii_case("https://"))
                .unwrap_or(false))
}

fn history_index_key(normalized_ws: &str, url: &str) -> String {
    let mut key = String::with_capacity(normalized_ws.len() + 1 + url.len());
    key.push_str(normalized_ws);
    key.push('\0');
    key.push_str(url);
    key
}

struct HistoryNode {
    entry: Arc<HistoryEntry>,
    prev: Option<usize>,
    next: Option<usize>,
}

/// O(1) recency-ordered history container backed by an arena doubly-linked list + `HashMap` index.
///
/// - New front insertions, capacity evictions, deep revisits (move-to-front), and in-place
///   title/favicon updates all run in strictly O(1) without shifting 5,000 entries.
/// - Storing entries in `Arc<HistoryEntry>` lets background JSON persistence snapshot the list
///   via cheap reference-count increments instead of deep-cloning 5,000 entries on the UI thread.
pub(crate) struct HistoryLru {
    nodes: Vec<Option<HistoryNode>>,
    free_slots: Vec<usize>,
    head: Option<usize>,
    tail: Option<usize>,
    len: usize,
    index: HashMap<String, usize>,
}

impl HistoryLru {
    pub(crate) fn from_vec(entries: Vec<HistoryEntry>) -> Self {
        let len = entries.len();
        let mut nodes = Vec::with_capacity(len);
        let mut index = HashMap::with_capacity(len);
        for (i, entry) in entries.into_iter().enumerate() {
            let ws = entry.workspace_id.as_deref().unwrap_or("ws-default");
            let key = history_index_key(ws, &entry.url);
            index.entry(key).or_insert(i);
            nodes.push(Some(HistoryNode {
                entry: Arc::new(entry),
                prev: i.checked_sub(1),
                next: if i + 1 < len { Some(i + 1) } else { None },
            }));
        }
        Self {
            nodes,
            free_slots: Vec::new(),
            head: if len > 0 { Some(0) } else { None },
            tail: if len > 0 { Some(len - 1) } else { None },
            len,
            index,
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.len
    }

    pub(crate) fn iter(&self) -> HistoryLruIter<'_> {
        HistoryLruIter {
            nodes: &self.nodes,
            curr: self.head,
        }
    }

    pub(crate) fn ordered_arcs(&self) -> Vec<Arc<HistoryEntry>> {
        let mut out = Vec::with_capacity(self.len);
        let mut curr = self.head;
        while let Some(slot) = curr {
            if let Some(node) = self.nodes[slot].as_ref() {
                out.push(Arc::clone(&node.entry));
                curr = node.next;
            } else {
                break;
            }
        }
        out
    }

    pub(crate) fn to_ordered_vec(&self) -> Vec<HistoryEntry> {
        let mut out = Vec::with_capacity(self.len);
        let mut curr = self.head;
        while let Some(slot) = curr {
            if let Some(node) = self.nodes[slot].as_ref() {
                out.push((*node.entry).clone());
                curr = node.next;
            } else {
                break;
            }
        }
        out
    }

    fn get_slot(&self, normalized_ws: &str, url: &str) -> Option<usize> {
        if let Some(head_slot) = self.head {
            if let Some(head_node) = self.nodes[head_slot].as_ref() {
                if head_node.entry.url == url
                    && StorageManager::matches_workspace(
                        head_node.entry.workspace_id.as_deref(),
                        normalized_ws,
                    )
                {
                    return Some(head_slot);
                }
            }
        }
        let key = history_index_key(normalized_ws, url);
        let &slot = self.index.get(&key)?;
        self.nodes
            .get(slot)
            .and_then(|opt| opt.as_ref())
            .filter(|n| {
                n.entry.url == url
                    && StorageManager::matches_workspace(
                        n.entry.workspace_id.as_deref(),
                        normalized_ws,
                    )
            })
            .map(|_| slot)
    }

    fn get(&self, slot: usize) -> Option<&HistoryEntry> {
        self.nodes
            .get(slot)
            .and_then(|opt| opt.as_ref())
            .map(|n| &*n.entry)
    }

    fn get_mut(&mut self, slot: usize) -> Option<&mut HistoryEntry> {
        self.nodes
            .get_mut(slot)
            .and_then(|opt| opt.as_mut())
            .map(|n| Arc::make_mut(&mut n.entry))
    }

    fn move_to_front(&mut self, slot: usize) {
        if self.head == Some(slot) {
            return;
        }
        let Some((prev, next)) = self.nodes[slot].as_ref().map(|n| (n.prev, n.next)) else {
            return;
        };
        if let Some(p) = prev {
            if let Some(pn) = self.nodes[p].as_mut() {
                pn.next = next;
            }
        }
        if let Some(n) = next {
            if let Some(nn) = self.nodes[n].as_mut() {
                nn.prev = prev;
            }
        } else {
            self.tail = prev;
        }

        let old_head = self.head;
        if let Some(node) = self.nodes[slot].as_mut() {
            node.prev = None;
            node.next = old_head;
        }
        if let Some(oh) = old_head {
            if let Some(ohn) = self.nodes[oh].as_mut() {
                ohn.prev = Some(slot);
            }
        } else {
            self.tail = Some(slot);
        }
        self.head = Some(slot);
    }

    fn pop_back(&mut self) -> Option<Arc<HistoryEntry>> {
        let tail_slot = self.tail?;
        let node = self.nodes[tail_slot].take()?;
        self.tail = node.prev;
        if let Some(prev) = node.prev {
            if let Some(pn) = self.nodes[prev].as_mut() {
                pn.next = None;
            }
        } else {
            self.head = None;
        }
        let ws = node.entry.workspace_id.as_deref().unwrap_or("ws-default");
        let key = history_index_key(ws, &node.entry.url);
        if self.index.get(&key) == Some(&tail_slot) {
            self.index.remove(&key);
        }
        self.free_slots.push(tail_slot);
        self.len -= 1;
        Some(node.entry)
    }

    fn push_front(&mut self, entry: HistoryEntry) {
        let ws = entry.workspace_id.as_deref().unwrap_or("ws-default");
        let key = history_index_key(ws, &entry.url);
        let old_head = self.head;
        let node = HistoryNode {
            entry: Arc::new(entry),
            prev: None,
            next: old_head,
        };
        let slot = if let Some(free) = self.free_slots.pop() {
            self.nodes[free] = Some(node);
            free
        } else {
            let idx = self.nodes.len();
            self.nodes.push(Some(node));
            idx
        };
        if let Some(oh) = old_head {
            if let Some(ohn) = self.nodes[oh].as_mut() {
                ohn.prev = Some(slot);
            }
        } else {
            self.tail = Some(slot);
        }
        self.head = Some(slot);
        self.len += 1;
        self.index.insert(key, slot);
    }

    fn retain<F: FnMut(&HistoryEntry) -> bool>(&mut self, mut keep: F) -> usize {
        let mut removed = 0usize;
        let mut curr = self.head;
        while let Some(slot) = curr {
            let next = self.nodes[slot].as_ref().and_then(|n| n.next);
            let should_keep = self.nodes[slot].as_ref().is_some_and(|n| keep(&n.entry));
            if !should_keep {
                if let Some(node) = self.nodes[slot].take() {
                    match node.prev {
                        Some(p) => {
                            if let Some(pn) = self.nodes[p].as_mut() {
                                pn.next = node.next;
                            }
                        }
                        None => self.head = node.next,
                    }
                    match node.next {
                        Some(n) => {
                            if let Some(nn) = self.nodes[n].as_mut() {
                                nn.prev = node.prev;
                            }
                        }
                        None => self.tail = node.prev,
                    }
                    let ws = node.entry.workspace_id.as_deref().unwrap_or("ws-default");
                    let key = history_index_key(ws, &node.entry.url);
                    if self.index.get(&key) == Some(&slot) {
                        self.index.remove(&key);
                    }
                    self.free_slots.push(slot);
                    self.len -= 1;
                    removed += 1;
                }
            }
            curr = next;
        }
        if self.len == 0 {
            self.nodes.clear();
            self.free_slots.clear();
            self.index.clear();
        }
        removed
    }
}

pub(crate) struct HistoryLruIter<'a> {
    nodes: &'a [Option<HistoryNode>],
    curr: Option<usize>,
}

impl<'a> Iterator for HistoryLruIter<'a> {
    type Item = &'a HistoryEntry;

    fn next(&mut self) -> Option<Self::Item> {
        let slot = self.curr?;
        let node = self.nodes.get(slot)?.as_ref()?;
        self.curr = node.next;
        Some(&*node.entry)
    }
}

struct HistoryArcSnapshot(Vec<Arc<HistoryEntry>>);

impl serde::Serialize for HistoryArcSnapshot {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeSeq;
        let mut seq = serializer.serialize_seq(Some(self.0.len()))?;
        for entry in &self.0 {
            seq.serialize_element(&**entry)?;
        }
        seq.end()
    }
}

impl StorageManager {
    fn matches_workspace(entry_ws: Option<&str>, target_ws: &str) -> bool {
        entry_ws == Some(target_ws) || (target_ws == "ws-default" && entry_ws.is_none())
    }

    #[cfg(test)]
    fn find_history_pos(&self, normalized_ws: &str, url: &str) -> Option<usize> {
        let target_slot = self.history.get_slot(normalized_ws, url)?;
        let mut curr = self.history.head;
        let mut pos = 0usize;
        while let Some(slot) = curr {
            if slot == target_slot {
                return Some(pos);
            }
            curr = self.history.nodes[slot].as_ref().and_then(|n| n.next);
            pos += 1;
        }
        None
    }

    pub(crate) fn schedule_history_persist(&self) {
        let path = self.data_dir.join("history.json");
        if let Some(cached) = self.history_slice_cache.get() {
            self.writer.schedule_arc(path, Arc::clone(cached), false);
        } else {
            let snapshot = HistoryArcSnapshot(self.history.ordered_arcs());
            self.writer.schedule_owned(path, snapshot, false);
        }
    }

    fn persist_history_throttled(&mut self) {
        let interval_elapsed = self
            .last_history_persist_at
            .map(|t| t.elapsed() >= HISTORY_PERSIST_INTERVAL)
            .unwrap_or(true);
        if interval_elapsed {
            self.last_history_persist_at = Some(Instant::now());
            self.history_dirty.store(false, Ordering::Release);
            self.schedule_history_persist();
        } else {
            self.history_dirty.store(true, Ordering::Release);
        }
    }

    fn persist_history_now(&mut self) {
        self.last_history_persist_at = Some(Instant::now());
        self.history_dirty.store(false, Ordering::Release);
        self.schedule_history_persist();
    }

    pub fn record_history(
        &mut self,
        url: &str,
        title: &str,
        favicon: Option<String>,
        workspace_id: Option<String>,
    ) {
        if !is_allowed_history_url(url)
            || url.starts_with(INTERNAL_PROTOCOL)
            || url.starts_with("about:")
            || is_transient_auth_or_redirect_url(url)
        {
            return;
        }
        let normalized_ws = workspace_id.unwrap_or_else(|| "ws-default".to_string());
        let now = now_millis();
        if let Some(slot) = self.history.get_slot(&normalized_ws, url) {
            self.history.move_to_front(slot);
            if let Some(existing) = self.history.get_mut(slot) {
                if !title.is_empty() {
                    existing.title = title.to_string();
                }
                if favicon.is_some() {
                    existing.favicon = favicon;
                }
                existing.visit_count = existing.visit_count.saturating_add(1);
                existing.last_visited_at = now;
                if existing.workspace_id.is_none() {
                    existing.workspace_id = Some(normalized_ws);
                }
            }
        } else {
            while self.history.len() >= MAX_HISTORY_ENTRIES {
                let _ = self.history.pop_back();
            }
            self.history.push_front(HistoryEntry {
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
            });
        }
        self.history_slice_cache.take();
        self.persist_history_throttled();
    }

    /// Batch-inserts imported history entries in a single write, merging duplicates by URL
    /// inside `ws-default` and enforcing `MAX_HISTORY_ENTRIES` sorted by recency.
    pub fn import_history_batch(&mut self, items: Vec<HistoryEntry>) -> usize {
        if items.is_empty() {
            return 0;
        }
        let mut flat = self.history.to_ordered_vec();
        let mut by_url: HashMap<String, usize> = HashMap::with_capacity(flat.len());
        for (idx, existing) in flat.iter().enumerate() {
            if Self::matches_workspace(existing.workspace_id.as_deref(), "ws-default") {
                by_url.entry(existing.url.clone()).or_insert(idx);
            }
        }

        let mut imported = 0usize;
        let mut changed = false;
        for mut item in items {
            let trimmed_url = item.url.trim().to_string();
            if !is_allowed_history_url(&trimmed_url)
                || is_transient_auth_or_redirect_url(&trimmed_url)
            {
                continue;
            }
            item.url = trimmed_url;
            if let Some(&idx) = by_url.get(&item.url) {
                let existing = &mut flat[idx];
                existing.visit_count = existing.visit_count.saturating_add(item.visit_count.max(1));
                if item.last_visited_at > existing.last_visited_at {
                    existing.last_visited_at = item.last_visited_at;
                    if !item.title.is_empty() {
                        existing.title = item.title;
                    }
                }
                changed = true;
                continue;
            }
            if item.id.is_empty() {
                item.id = Uuid::new_v4().to_string();
            }
            if item.title.is_empty() {
                item.title = item.url.clone();
            }
            if item.visit_count == 0 {
                item.visit_count = 1;
            }
            if item.workspace_id.is_none() {
                item.workspace_id = Some("ws-default".to_string());
            }
            by_url.insert(item.url.clone(), flat.len());
            flat.push(item);
            imported += 1;
            changed = true;
        }

        if changed {
            flat.sort_by_key(|a| std::cmp::Reverse(a.last_visited_at));
            if flat.len() > MAX_HISTORY_ENTRIES {
                flat.truncate(MAX_HISTORY_ENTRIES);
            }
            self.history = HistoryLru::from_vec(flat);
            self.history_slice_cache.take();
            self.persist_history_now();
        }
        imported
    }

    /// Updates an existing history entry's title/favicon in-place in O(1) without shifting
    /// order or inflating `visit_count`, honoring `HISTORY_PERSIST_INTERVAL` throttling.
    /// Skips mutating/writing altogether if the title and favicon are unchanged.
    /// Returns `true` when history was mutated.
    pub fn record_history_title_update(
        &mut self,
        url: &str,
        title: &str,
        favicon: Option<String>,
        workspace_id: Option<String>,
    ) -> bool {
        if !is_allowed_history_url(url)
            || url.starts_with(INTERNAL_PROTOCOL)
            || url.starts_with("about:")
            || is_transient_auth_or_redirect_url(url)
        {
            return false;
        }
        let normalized_ws = workspace_id.unwrap_or_else(|| "ws-default".to_string());
        let norm_favicon = favicon.filter(|s| !s.is_empty());

        if let Some(slot) = self.history.get_slot(&normalized_ws, url) {
            let (title_changed, favicon_changed) = match self.history.get(slot) {
                Some(existing) => (
                    !title.is_empty() && existing.title != title,
                    norm_favicon.is_some() && existing.favicon != norm_favicon,
                ),
                None => return false,
            };
            if !title_changed && !favicon_changed {
                return false;
            }
            if let Some(existing) = self.history.get_mut(slot) {
                if title_changed {
                    existing.title = title.to_string();
                }
                if favicon_changed {
                    existing.favicon = norm_favicon;
                }
            }
            self.history_slice_cache.take();
            self.persist_history_throttled();
            return true;
        }

        self.record_history(url, title, norm_favicon, Some(normalized_ws));
        true
    }

    pub fn all_history(&self) -> &[HistoryEntry] {
        self.history_slice_cache
            .get_or_init(|| Arc::new(self.history.to_ordered_vec()))
            .as_slice()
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
                tokens
                    .iter()
                    .all(|tok| contains_ascii_ci(&h.title, tok) || contains_ascii_ci(&h.url, tok))
            })
            .take(cap)
            .cloned()
            .collect()
    }

    pub fn delete_history(&mut self, id: &str) -> bool {
        let removed = self.history.retain(|h| h.id != id);
        if removed > 0 {
            self.history_slice_cache.take();
            self.persist_history_now();
            true
        } else {
            false
        }
    }

    /// Removes history entries whose URL host matches `domain` (case-insensitive normalized host),
    /// scoped to `workspace_id` when `Some(ws)` or globally across all workspaces when `None`.
    pub fn delete_history_by_domain_in_workspace(
        &mut self,
        domain: &str,
        workspace_id: Option<&str>,
    ) -> usize {
        let target_host = normalize_host(domain);
        if target_host.is_empty() {
            return 0;
        }
        let removed = self.history.retain(|h| {
            let in_target_ws = match workspace_id {
                Some(target_ws) => Self::matches_workspace(h.workspace_id.as_deref(), target_ws),
                None => true,
            };
            !(in_target_ws && normalize_host(&h.url) == target_host)
        });
        if removed > 0 {
            self.history_slice_cache.take();
            self.persist_history_now();
        }
        removed
    }

    /// Removes all history entries whose URL host matches `domain` (case-insensitive normalized host).
    pub fn delete_history_by_domain(&mut self, domain: &str) -> usize {
        self.delete_history_by_domain_in_workspace(domain, None)
    }

    /// Removes all history entries whose URL host equals `domain` or is a subdomain of `domain`
    /// (e.g. `www.instagram.com` matches `instagram.com`).
    pub fn delete_history_matching_domain(&mut self, domain: &str) -> usize {
        let target_host = normalize_host(domain);
        if target_host.is_empty() {
            return 0;
        }
        let suffix = format!(".{target_host}");
        let removed = self.history.retain(|h| {
            let host = normalize_host(&h.url);
            host != target_host && !host.ends_with(&suffix)
        });
        if removed > 0 {
            self.history_slice_cache.take();
            self.persist_history_now();
        }
        removed
    }

    /// Removes all history entries matching any ID in `ids`.
    pub fn delete_history_batch(&mut self, ids: &[String]) -> usize {
        if ids.is_empty() {
            return 0;
        }
        let id_set: HashSet<&str> = ids.iter().map(String::as_str).collect();
        let removed = self.history.retain(|h| !id_set.contains(h.id.as_str()));
        if removed > 0 {
            self.history_slice_cache.take();
            self.persist_history_now();
        }
        removed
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
        self.history_slice_cache.take();
        self.persist_history_now();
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
            .map(|t| t.elapsed() >= std::time::Duration::from_millis(500))
            .unwrap_or(true);
        if state_changed || is_terminal_or_paused || interval_elapsed {
            self.last_download_persist_at = Some(std::time::Instant::now());
            self.downloads_dirty = false;
            self.writer.schedule_arc(
                self.data_dir.join("downloads.json"),
                Arc::clone(&self.downloads),
                false,
            );
        } else {
            self.downloads_dirty = true;
        }
    }

    pub fn save_downloads(&mut self, mut items: Vec<DownloadItem>) {
        if items.len() > MAX_DOWNLOAD_ENTRIES {
            items.truncate(MAX_DOWNLOAD_ENTRIES);
        }
        self.downloads = Arc::new(items);
        self.writer.schedule_arc(
            self.data_dir.join("downloads.json"),
            Arc::clone(&self.downloads),
            false,
        );
    }

    pub fn clear_completed_downloads(&mut self) {
        Arc::make_mut(&mut self.downloads)
            .retain(|d| d.state == "progressing" || d.state == "paused");
        self.writer.schedule_arc(
            self.data_dir.join("downloads.json"),
            Arc::clone(&self.downloads),
            false,
        );
    }

    /// Removes a download item by ID and persists the updated list.
    pub fn delete_download(&mut self, id: &str) -> bool {
        let downloads = Arc::make_mut(&mut self.downloads);
        let before = downloads.len();
        downloads.retain(|d| d.id != id);
        if downloads.len() != before {
            self.writer.schedule_arc(
                self.data_dir.join("downloads.json"),
                Arc::clone(&self.downloads),
                false,
            );
            true
        } else {
            false
        }
    }
}

fn normalize_host(input: &str) -> String {
    let trimmed = input.trim().to_ascii_lowercase();
    if trimmed.is_empty() {
        return String::new();
    }
    let candidate = if trimmed.contains("://") {
        trimmed.clone()
    } else {
        format!("https://{trimmed}")
    };
    if let Ok(parsed) = url::Url::parse(&candidate) {
        if let Some(host) = parsed.host_str() {
            return host.trim_end_matches('.').to_ascii_lowercase();
        }
    }
    trimmed
        .trim_start_matches("http://")
        .trim_start_matches("https://")
        .split(['/', '?', '#', ':'])
        .next()
        .unwrap_or("")
        .trim_end_matches('.')
        .to_ascii_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn history_move_to_front_and_clear_work() {
        let dir = std::env::temp_dir().join(format!("aether-hist-test-{}", Uuid::new_v4()));
        let mut store = StorageManager::new(dir.clone());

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

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn per_workspace_history_tracks_visits_filters_and_clears_independently() {
        let dir = std::env::temp_dir().join(format!("aether-ws-hist-{}", Uuid::new_v4()));
        let mut store = StorageManager::new(dir.clone());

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

        let mut excluded = HashSet::new();
        excluded.insert("ws-isolated".to_string());
        let visible_all = store.query_history_for_workspace("", 10, None, &excluded);
        assert_eq!(visible_all.len(), 2);
        assert!(!visible_all
            .iter()
            .any(|h| h.url == "https://vault.internal/"));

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

        assert!(!store.record_history_title_update("https://second.example", "Second", None, None));
        assert_eq!(store.all_history()[0].visit_count, 1);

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

    #[test]
    fn delete_history_by_domain_batch_and_delete_download() {
        let dir = std::env::temp_dir().join(format!("aether-del-apis-{}", Uuid::new_v4()));
        let mut store = StorageManager::new(dir.clone());

        store.record_history("https://Example.COM/a", "Ex A", None, None);
        store.record_history("http://example.com.:8080/b", "Ex B", None, None);
        store.record_history("https://sub.example.com/c", "Sub", None, None);
        store.record_history("https://rust-lang.org/", "Rust", None, None);
        store.record_history("https://docs.rs/", "Docs", None, None);

        let removed_domain = store.delete_history_by_domain("HTTPS://EXAMPLE.com./path");
        assert_eq!(removed_domain, 2);
        let remaining: Vec<String> = store.all_history().iter().map(|h| h.url.clone()).collect();
        assert_eq!(
            remaining,
            vec![
                "https://docs.rs/".to_string(),
                "https://rust-lang.org/".to_string(),
                "https://sub.example.com/c".to_string(),
            ]
        );
        assert_eq!(store.delete_history_by_domain("   "), 0);
        assert_eq!(store.delete_history_by_domain("missing.example"), 0);

        let ids_to_delete: Vec<String> = store
            .all_history()
            .iter()
            .filter(|h| h.url.contains("docs.rs") || h.url.contains("sub.example.com"))
            .map(|h| h.id.clone())
            .collect();
        assert_eq!(store.delete_history_batch(&ids_to_delete), 2);
        assert_eq!(store.all_history().len(), 1);
        assert_eq!(store.all_history()[0].url, "https://rust-lang.org/");
        assert_eq!(store.delete_history_batch(&[]), 0);

        store.upsert_download(DownloadItem {
            id: "dl-1".into(),
            filename: "a.zip".into(),
            url: "https://example.com/a.zip".into(),
            save_path: "a.zip".into(),
            mime_type: "application/zip".into(),
            total_bytes: 100,
            received_bytes: 100,
            speed_bytes_per_sec: 0,
            state: "completed".into(),
            started_at: 1,
            completed_at: Some(2),
            sha256: None,
            is_dangerous: false,
            danger_reason: None,
        });
        store.upsert_download(DownloadItem {
            id: "dl-2".into(),
            filename: "b.zip".into(),
            url: "https://example.com/b.zip".into(),
            save_path: "b.zip".into(),
            mime_type: "application/zip".into(),
            total_bytes: 200,
            received_bytes: 200,
            speed_bytes_per_sec: 0,
            state: "completed".into(),
            started_at: 3,
            completed_at: Some(4),
            sha256: None,
            is_dangerous: false,
            danger_reason: None,
        });

        assert!(store.delete_download("dl-1"));
        assert!(!store.delete_download("dl-1"));
        assert_eq!(store.list_downloads().len(), 1);
        assert_eq!(store.list_downloads()[0].id, "dl-2");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn import_history_batch_deduplicates_and_filters_urls() {
        let dir = std::env::temp_dir().join(format!("aether-imp-hist-{}", Uuid::new_v4()));
        let mut store = StorageManager::new(dir.clone());

        let count = store.import_history_batch(vec![
            HistoryEntry {
                id: String::new(),
                url: "https://rust-lang.org/".into(),
                title: "Rust".into(),
                favicon: None,
                visit_count: 3,
                last_visited_at: 2000,
                workspace_id: None,
            },
            HistoryEntry {
                id: String::new(),
                url: "https://rust-lang.org/".into(),
                title: "Rust Updated".into(),
                favicon: None,
                visit_count: 2,
                last_visited_at: 3000,
                workspace_id: None,
            },
            HistoryEntry {
                id: String::new(),
                url: "chrome://settings".into(),
                title: "Settings".into(),
                favicon: None,
                visit_count: 1,
                last_visited_at: 4000,
                workspace_id: None,
            },
        ]);

        assert_eq!(count, 1);
        assert_eq!(store.all_history().len(), 1);
        assert_eq!(store.all_history()[0].visit_count, 5);
        assert_eq!(store.all_history()[0].title, "Rust Updated");

        // Merging ONLY into existing entries (imported == 0) MUST still persist!
        store.flush();
        let merge_only = store.import_history_batch(vec![HistoryEntry {
            id: String::new(),
            url: "https://rust-lang.org/".into(),
            title: "Rust Merged".into(),
            favicon: None,
            visit_count: 4,
            last_visited_at: 9000,
            workspace_id: None,
        }]);
        assert_eq!(merge_only, 0);
        store.flush();

        let reloaded = StorageManager::new(dir.clone());
        assert_eq!(reloaded.all_history().len(), 1);
        assert_eq!(reloaded.all_history()[0].visit_count, 9);
        assert_eq!(reloaded.all_history()[0].title, "Rust Merged");
        assert_eq!(reloaded.all_history()[0].last_visited_at, 9000);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn delete_history_matching_domain_removes_root_and_subdomains() {
        let dir = std::env::temp_dir().join(format!("aether-del-match-{}", Uuid::new_v4()));
        let mut store = StorageManager::new(dir.clone());

        store.record_history("https://instagram.com/", "IG Root", None, None);
        store.record_history(
            "https://www.instagram.com/accounts/login/",
            "IG Login",
            None,
            None,
        );
        store.record_history("https://l.instagram.com/?u=x", "IG Link", None, None);
        store.record_history("https://notinstagram.com/", "Other", None, None);
        store.record_history("https://rust-lang.org/", "Rust", None, None);

        let removed = store.delete_history_matching_domain("instagram.com");
        assert_eq!(removed, 3);
        let remaining: Vec<String> = store.all_history().iter().map(|h| h.url.clone()).collect();
        assert_eq!(
            remaining,
            vec![
                "https://rust-lang.org/".to_string(),
                "https://notinstagram.com/".to_string(),
            ]
        );
        assert_eq!(store.delete_history_matching_domain("   "), 0);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn record_history_rejects_dangerous_schemes_and_control_chars() {
        let dir = std::env::temp_dir().join(format!("aether-hist-scheme-{}", Uuid::new_v4()));
        let mut store = StorageManager::new(dir.clone());

        store.record_history("javascript:alert(1)", "XSS", None, None);
        store.record_history(
            "data:text/html,<script>alert(1)</script>",
            "Data",
            None,
            None,
        );
        store.record_history("file:///C:/Windows/win.ini", "File", None, None);
        store.record_history("https://evil.example/\r\nX-Injected: 1", "Ctrl", None, None);
        store.record_history("https://safe.example/", "Safe", None, None);

        assert_eq!(store.all_history().len(), 1);
        assert_eq!(store.all_history()[0].url, "https://safe.example/");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn delete_history_by_domain_in_workspace_scopes_deletions_cleanly() {
        let dir = std::env::temp_dir().join(format!("aether-hist-ws-dom-{}", Uuid::new_v4()));
        let mut store = StorageManager::new(dir.clone());

        store.record_history("https://example.com/p1", "Default", None, None);
        store.record_history(
            "https://example.com/w1",
            "Work",
            None,
            Some("ws-work".into()),
        );
        store.record_history(
            "https://example.com/r1",
            "Research",
            None,
            Some("ws-research".into()),
        );
        store.record_history(
            "https://other.org/w2",
            "Other Work",
            None,
            Some("ws-work".into()),
        );

        let removed_work =
            store.delete_history_by_domain_in_workspace("https://example.com", Some("ws-work"));
        assert_eq!(removed_work, 1);

        let work_left = store.query_history_for_workspace("", 10, Some("ws-work"), &HashSet::new());
        assert_eq!(work_left.len(), 1);
        assert_eq!(work_left[0].url, "https://other.org/w2");

        // Default and Research entries for example.com remain intact
        assert_eq!(
            store
                .query_history_for_workspace("", 10, Some("ws-default"), &HashSet::new())
                .len(),
            1
        );
        assert_eq!(
            store
                .query_history_for_workspace("", 10, Some("ws-research"), &HashSet::new())
                .len(),
            1
        );

        // None deletes globally across all remaining workspaces
        let removed_global = store.delete_history_by_domain_in_workspace("example.com", None);
        assert_eq!(removed_global, 2);
        assert_eq!(store.all_history().len(), 1);
        assert_eq!(store.all_history()[0].url, "https://other.org/w2");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn upsert_download_throttles_progress_ticks_and_flushes_on_state_change() {
        let dir = std::env::temp_dir().join(format!("aether-dl-throttle-{}", Uuid::new_v4()));
        let mut store = StorageManager::new(dir.clone());

        let make_dl = |received: u64, state: &str| DownloadItem {
            id: "dl-throttle".into(),
            filename: "large.iso".into(),
            url: "https://example.com/large.iso".into(),
            save_path: "large.iso".into(),
            mime_type: "application/octet-stream".into(),
            total_bytes: 1000,
            received_bytes: received,
            speed_bytes_per_sec: 100,
            state: state.into(),
            started_at: 1,
            completed_at: None,
            sha256: None,
            is_dangerous: false,
            danger_reason: None,
        };

        store.upsert_download(make_dl(10, "progressing"));
        assert!(!store.downloads_dirty);

        // Rapid progress tick within <500ms updates in-memory state and marks dirty without rescheduling
        store.upsert_download(make_dl(200, "progressing"));
        assert!(store.downloads_dirty);
        assert_eq!(store.list_downloads()[0].received_bytes, 200);

        // State transition immediately schedules persistence
        store.upsert_download(make_dl(1000, "completed"));
        assert!(!store.downloads_dirty);
        store.flush();

        let reloaded = StorageManager::new(dir.clone());
        assert_eq!(reloaded.list_downloads()[0].received_bytes, 1000);
        assert_eq!(reloaded.list_downloads()[0].state, "completed");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn import_history_batch_accepts_case_insensitive_http_and_rejects_control_chars() {
        let dir = std::env::temp_dir().join(format!("aether-imp-hist-ci-{}", Uuid::new_v4()));
        let mut store = StorageManager::new(dir.clone());
        let count = store.import_history_batch(vec![
            HistoryEntry {
                id: String::new(),
                url: "HTTP://example.com/1".into(),
                title: "Upper".into(),
                favicon: None,
                visit_count: 1,
                last_visited_at: 100,
                workspace_id: None,
            },
            HistoryEntry {
                id: String::new(),
                url: "  HtTpS://example.org/2  ".into(),
                title: "Mixed".into(),
                favicon: None,
                visit_count: 1,
                last_visited_at: 200,
                workspace_id: None,
            },
            HistoryEntry {
                id: String::new(),
                url: "https://evil.example/\r\nX-Hdr: 1".into(),
                title: "Ctrl".into(),
                favicon: None,
                visit_count: 1,
                last_visited_at: 300,
                workspace_id: None,
            },
        ]);
        assert_eq!(count, 2);
        assert_eq!(store.all_history().len(), 2);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn record_history_throttles_writes_and_flush_persists_dirty_entries() {
        let dir = std::env::temp_dir().join(format!("aether-hist-dirty-{}", Uuid::new_v4()));
        {
            let mut store = StorageManager::new(dir.clone());
            store.record_history("https://one.example", "One", None, None);
            assert!(!store.history_dirty.load(Ordering::Acquire));

            store.record_history("https://two.example", "Two", None, None);
            assert!(store.history_dirty.load(Ordering::Acquire));

            // Revisiting index 0 updates in-place without shifting
            store.record_history("https://two.example", "Two v2", None, None);
            assert_eq!(store.all_history()[0].title, "Two v2");
            assert_eq!(store.all_history()[0].visit_count, 2);

            // Revisit index 1 rotates into index 0
            store.record_history("https://one.example", "One v2", None, None);
            assert_eq!(store.all_history()[0].url, "https://one.example");
            assert_eq!(store.all_history()[1].url, "https://two.example");

            store.flush();
            assert!(!store.history_dirty.load(Ordering::Acquire));
        }

        let reloaded = StorageManager::new(dir.clone());
        assert_eq!(reloaded.all_history().len(), 2);
        assert_eq!(reloaded.all_history()[0].url, "https://one.example");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn record_history_index_map_maintains_order_at_capacity_and_revisits() {
        let dir = std::env::temp_dir().join(format!("aether-hist-cap-{}", Uuid::new_v4()));
        let mut store = StorageManager::new(dir.clone());

        // Fill up to MAX_HISTORY_ENTRIES + 5 to exercise eviction + index map consistency
        for i in 0..(MAX_HISTORY_ENTRIES + 5) {
            store.record_history(
                &format!("https://site-{i}.example/"),
                &format!("Site {i}"),
                None,
                None,
            );
        }
        assert_eq!(store.all_history().len(), MAX_HISTORY_ENTRIES);
        assert_eq!(
            store.all_history()[0].url,
            format!("https://site-{}.example/", MAX_HISTORY_ENTRIES + 4)
        );
        // Oldest 5 entries (0..5) were evicted
        assert!(store
            .find_history_pos("ws-default", "https://site-0.example/")
            .is_none());

        // Revisit a deep entry near the tail -> moves cleanly to index 0 with visit_count == 2
        let deep_url = "https://site-100.example/";
        let prev_pos = store.find_history_pos("ws-default", deep_url).unwrap();
        assert!(prev_pos > 100);
        store.record_history(deep_url, "Deep Revisited", None, None);
        assert_eq!(store.all_history()[0].url, deep_url);
        assert_eq!(store.all_history()[0].visit_count, 2);
        assert_eq!(store.all_history()[0].title, "Deep Revisited");
        assert_eq!(store.find_history_pos("ws-default", deep_url), Some(0));

        // Title update on another deep entry updates in-place without moving
        let mid_url = "https://site-250.example/";
        let mid_pos = store.find_history_pos("ws-default", mid_url).unwrap();
        assert!(store.record_history_title_update(mid_url, "Mid Updated", None, None));
        assert_eq!(store.find_history_pos("ws-default", mid_url), Some(mid_pos));
        assert_eq!(store.all_history()[mid_pos].title, "Mid Updated");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn record_history_title_update_honors_persist_interval_and_flushes_cleanly() {
        let dir = std::env::temp_dir().join(format!("aether-hist-title-throt-{}", Uuid::new_v4()));
        {
            let mut store = StorageManager::new(dir.clone());
            // Initial record triggers immediate persist and sets `last_history_persist_at`.
            store.record_history("https://throttle.example/page", "Initial", None, None);
            assert!(!store.history_dirty.load(Ordering::Acquire));

            // Title & favicon updates arriving within HISTORY_PERSIST_INTERVAL must be throttled
            // (marking dirty rather than scheduling an immediate write on every title mutation).
            assert!(store.record_history_title_update(
                "https://throttle.example/page",
                "Loaded Title",
                Some("https://throttle.example/favicon.ico".into()),
                None,
            ));
            assert!(
                store.history_dirty.load(Ordering::Acquire),
                "title update within HISTORY_PERSIST_INTERVAL must defer persistence"
            );

            // Once the persist interval has elapsed, the next title update schedules persistence.
            store.last_history_persist_at =
                Some(Instant::now() - HISTORY_PERSIST_INTERVAL - Duration::from_millis(50));
            assert!(store.record_history_title_update(
                "https://throttle.example/page",
                "Final Title",
                None,
                None,
            ));
            assert!(
                !store.history_dirty.load(Ordering::Acquire),
                "title update after HISTORY_PERSIST_INTERVAL must schedule persistence"
            );

            // Another rapid title update marks dirty again, and Drop/flush persists it cleanly.
            assert!(store.record_history_title_update(
                "https://throttle.example/page",
                "Flushed Title",
                None,
                None,
            ));
            assert!(store.history_dirty.load(Ordering::Acquire));
            store.flush();
            assert!(!store.history_dirty.load(Ordering::Acquire));
        }

        let reloaded = StorageManager::new(dir.clone());
        assert_eq!(reloaded.all_history().len(), 1);
        assert_eq!(reloaded.all_history()[0].title, "Flushed Title");
        assert_eq!(
            reloaded.all_history()[0].favicon.as_deref(),
            Some("https://throttle.example/favicon.ico")
        );

        let _ = fs::remove_dir_all(&dir);
    }
}
