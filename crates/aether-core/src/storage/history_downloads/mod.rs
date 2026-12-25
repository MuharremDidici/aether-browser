mod downloads;
mod history_lru;
mod url_filter;

#[cfg(test)]
mod tests;

pub(crate) use history_lru::HistoryLru;
pub(crate) use url_filter::is_transient_auth_or_redirect_url;

use super::StorageManager;
use crate::models::{now_millis, HistoryEntry, INTERNAL_PROTOCOL};
use history_lru::{matches_workspace, HistoryArcSnapshot};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};
use url_filter::{contains_ascii_ci, is_allowed_history_url, normalize_host};
use uuid::Uuid;

pub(super) const MAX_HISTORY_ENTRIES: usize = 5000;
pub(super) const MAX_DOWNLOAD_ENTRIES: usize = 2000;
pub(super) const HISTORY_PERSIST_INTERVAL: Duration = Duration::from_secs(2);

impl StorageManager {
    #[cfg(test)]
    fn find_history_pos(&self, normalized_ws: &str, url: &str) -> Option<usize> {
        self.history.find_pos(normalized_ws, url)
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

    /// Batch-inserts imported history entries in a single write, merging duplicates by
    /// `(workspace_id, url)` and enforcing `MAX_HISTORY_ENTRIES` sorted by recency.
    pub fn import_history_batch(&mut self, items: Vec<HistoryEntry>) -> usize {
        if items.is_empty() {
            return 0;
        }
        let mut flat = self.history.to_ordered_vec();
        let mut by_ws_url: HashMap<(String, String), usize> = HashMap::with_capacity(flat.len());
        for (idx, existing) in flat.iter().enumerate() {
            let ws_key = existing
                .workspace_id
                .as_deref()
                .filter(|s| !s.is_empty())
                .unwrap_or("ws-default")
                .to_string();
            by_ws_url
                .entry((ws_key, existing.url.clone()))
                .or_insert(idx);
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
            let ws_key = item
                .workspace_id
                .as_deref()
                .filter(|s| !s.is_empty())
                .unwrap_or("ws-default")
                .to_string();
            if let Some(&idx) = by_ws_url.get(&(ws_key.clone(), item.url.clone())) {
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
            if item.workspace_id.as_deref().is_none_or(str::is_empty) {
                item.workspace_id = Some(ws_key.clone());
            }
            by_ws_url.insert((ws_key, item.url.clone()), flat.len());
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
                    if !matches_workspace(h.workspace_id.as_deref(), target_ws) {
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
                Some(target_ws) => matches_workspace(h.workspace_id.as_deref(), target_ws),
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
                Some(target_ws) => matches_workspace(h.workspace_id.as_deref(), target_ws),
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
}
