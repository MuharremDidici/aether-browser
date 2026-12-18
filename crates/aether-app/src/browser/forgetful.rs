//! Forgetful domain normalization, origin-burn planning, and deferred/hibernated
//! workspace partition wipe queuing and disk cleanup.

use super::ipc_vault::extract_origin_strict;
use crate::events::UserEvent;
use crate::webview2_hooks;
use aether_core::models::Tab;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use uuid::Uuid;

const PENDING_FORGETFUL_BURNS_FILE: &str = "pending-forgetful-burns.json";

/// Queued origin-level CDP storage burn persisted across tab close / shutdown races
/// and flushed when that partition's WebView2 context next mounts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingOriginBurn {
    pub partition: String,
    pub origin: String,
}

fn pending_burns_path(data_dir: &Path) -> PathBuf {
    data_dir.join(PENDING_FORGETFUL_BURNS_FILE)
}

pub fn load_pending_origin_burns(data_dir: &Path) -> Vec<PendingOriginBurn> {
    let path = pending_burns_path(data_dir);
    std::fs::read_to_string(path)
        .ok()
        .and_then(|raw| serde_json::from_str::<Vec<PendingOriginBurn>>(&raw).ok())
        .unwrap_or_default()
}

fn save_pending_origin_burns(data_dir: &Path, items: &[PendingOriginBurn]) {
    let path = pending_burns_path(data_dir);
    if items.is_empty() {
        let _ = std::fs::remove_file(path);
        return;
    }
    if let Ok(json) = serde_json::to_string(items) {
        let _ = aether_core::storage::write_bytes_atomic(&path, json.as_bytes());
    }
}

pub fn enqueue_pending_origin_burns(data_dir: &Path, new_items: &[PendingOriginBurn]) {
    if new_items.is_empty() {
        return;
    }
    let mut existing = load_pending_origin_burns(data_dir);
    let mut changed = false;
    for item in new_items {
        if !item.partition.trim().is_empty()
            && !item.origin.trim().is_empty()
            && !existing.contains(item)
        {
            existing.push(item.clone());
            changed = true;
        }
    }
    if changed {
        save_pending_origin_burns(data_dir, &existing);
    }
}

pub fn complete_pending_origin_burn(data_dir: &Path, partition: &str, origin: &str) {
    let mut existing = load_pending_origin_burns(data_dir);
    let before = existing.len();
    existing.retain(|item| !(item.partition == partition && item.origin == origin));
    if existing.len() != before {
        save_pending_origin_burns(data_dir, &existing);
    }
}

pub fn pending_origin_burns_for_partition(
    data_dir: &Path,
    partition: &str,
) -> Vec<PendingOriginBurn> {
    load_pending_origin_burns(data_dir)
        .into_iter()
        .filter(|item| item.partition == partition)
        .collect()
}

/// Queued browsing-data wipe for a workspace partition whose WebView2 profile is not
/// currently mounted (e.g. all tabs in that workspace are hibernated or closed).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PendingPartitionWipe {
    pub cookies: bool,
    pub cache: bool,
    pub local_storage: bool,
    pub range_ms: Option<u64>,
    pub full_burn: bool,
}

impl PendingPartitionWipe {
    pub fn full() -> Self {
        Self {
            cookies: true,
            cache: true,
            local_storage: true,
            range_ms: None,
            full_burn: true,
        }
    }

    pub fn granular(
        cookies: bool,
        cache: bool,
        local_storage: bool,
        range_ms: Option<u64>,
    ) -> Self {
        let normalized_range = range_ms.filter(|&ms| ms > 0);
        Self {
            cookies,
            cache,
            local_storage,
            range_ms: normalized_range,
            full_burn: false,
        }
    }

    pub fn is_empty(&self) -> bool {
        !self.full_burn && !self.cookies && !self.cache && !self.local_storage
    }

    /// Merges an incoming wipe into `self`, widening scope and time range monotonically.
    pub fn merge(&mut self, incoming: &Self) {
        if incoming.is_empty() {
            return;
        }
        if self.full_burn || incoming.full_burn {
            *self = Self::full();
            return;
        }
        self.cookies |= incoming.cookies;
        self.cache |= incoming.cache;
        self.local_storage |= incoming.local_storage;
        self.range_ms = match (self.range_ms, incoming.range_ms) {
            (None, _) | (_, None) => None,
            (Some(a), Some(b)) => Some(a.max(b)),
        };
    }
}

/// Queues or merges a wipe request for an unmounted workspace partition.
pub fn queue_partition_wipe(
    pending: &mut HashMap<String, PendingPartitionWipe>,
    partition: &str,
    wipe: PendingPartitionWipe,
) {
    if partition.trim().is_empty() || wipe.is_empty() {
        return;
    }
    if let Some(existing) = pending.get_mut(partition) {
        existing.merge(&wipe);
    } else {
        pending.insert(partition.to_string(), wipe);
    }
}

/// Consumes and removes any queued wipe for `partition` when a tab mounts in it.
pub fn consume_partition_wipe(
    pending: &mut HashMap<String, PendingPartitionWipe>,
    partition: &str,
) -> Option<PendingPartitionWipe> {
    pending.remove(partition).filter(|w| !w.is_empty())
}

pub fn sanitize_partition_dir(partition: &str) -> String {
    let cleaned: String = partition
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if cleaned.is_empty() {
        "persist_personal".into()
    } else {
        cleaned
    }
}

/// Resolves the on-disk WebView2 UserDataFolder for a workspace partition.
pub fn partition_profile_dir(data_dir: &Path, partition: &str) -> PathBuf {
    if partition == "persist:personal" || partition == "persist:ws-default" {
        data_dir.join("WebView2Profile")
    } else {
        data_dir
            .join("Profiles")
            .join(sanitize_partition_dir(partition))
    }
}

/// Best-effort removal of non-locked WebView2 cache and site storage entries inside an
/// unmounted partition directory during a full wipe or panic burn.
pub fn safely_remove_unmounted_partition_files(profile_dir: &Path) {
    if !profile_dir.exists() {
        return;
    }

    let eb_root = profile_dir.join("EBWebView");
    let default_profile = eb_root.join("Default");
    let target_dirs = [
        default_profile.join("Cache"),
        default_profile.join("Code Cache"),
        default_profile.join("GPUCache"),
        default_profile.join("DawnCache"),
        default_profile.join("Service Worker"),
        default_profile.join("Local Storage"),
        default_profile.join("Session Storage"),
        default_profile.join("IndexedDB"),
        default_profile.join("Storage"),
        default_profile.join("Network"),
        default_profile.join("Shared Dictionary"),
        eb_root.join("GrShaderCache"),
        eb_root.join("ShaderCache"),
        eb_root.join("GraphiteDawnCache"),
    ];
    for dir in &target_dirs {
        if dir.exists() {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    let target_files = [
        default_profile.join("Cookies"),
        default_profile.join("Cookies-journal"),
        default_profile.join("History"),
        default_profile.join("History-journal"),
        default_profile.join("Visited Links"),
        default_profile.join("Web Data"),
        default_profile.join("Web Data-journal"),
    ];
    for file in &target_files {
        if file.exists() {
            let _ = std::fs::remove_file(file);
        }
    }
}

/// Normalizes a domain or URL string into a lowercase hostname without trailing dots.
pub(crate) fn normalize_domain_host(input: &str) -> String {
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

pub(crate) fn extract_domain_host_from_url(raw_url: &str) -> Option<String> {
    let parsed = url::Url::parse(raw_url.trim()).ok()?;
    let scheme = parsed.scheme();
    if scheme != "http" && scheme != "https" {
        return None;
    }
    let host = parsed
        .host_str()?
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if host.is_empty() {
        None
    } else {
        Some(host)
    }
}

pub(crate) fn matched_forgetful_domain(host: &str, forgetful_domains: &[String]) -> Option<String> {
    if host.is_empty() || forgetful_domains.is_empty() {
        return None;
    }
    forgetful_domains.iter().find_map(|entry| {
        let d = normalize_domain_host(entry);
        if !d.is_empty() && (host == d || host.ends_with(&format!(".{d}"))) {
            Some(d)
        } else {
            None
        }
    })
}

pub(crate) fn is_host_forgetful(host: &str, forgetful_domains: &[String]) -> bool {
    matched_forgetful_domain(host, forgetful_domains).is_some()
}

pub(crate) fn is_url_forgetful(raw_url: &str, forgetful_domains: &[String]) -> bool {
    let Some(host) = extract_domain_host_from_url(raw_url) else {
        return false;
    };
    is_host_forgetful(&host, forgetful_domains)
}

/// Returns `true` only when per-origin zoom persistence is allowed (non-private, non-forgetful).
pub(crate) fn should_persist_origin_zoom(
    is_private: bool,
    url: &str,
    forgetful_domains: &[String],
) -> bool {
    !is_private && !is_url_forgetful(url, forgetful_domains)
}

/// Returns `true` when `h1` and `h2` belong to the same forgetful domain scope or share the same
/// PSL-aware registrable domain (so closing `a.example.com` does not wipe `.example.com` / root
/// `example.com` while `b.example.com` is still open, whereas `alice.github.io` vs `bob.github.io`
/// remain isolated).
pub(crate) fn hosts_share_registrable_domain(
    h1: &str,
    h2: &str,
    forgetful_domains: &[String],
) -> bool {
    let n1 = normalize_domain_host(h1);
    let n2 = normalize_domain_host(h2);
    if n1.is_empty() || n2.is_empty() {
        return false;
    }
    if n1 == n2 {
        return true;
    }
    if let (Some(r1), Some(r2)) = (
        matched_forgetful_domain(&n1, forgetful_domains),
        matched_forgetful_domain(&n2, forgetful_domains),
    ) {
        if r1 == r2 {
            return true;
        }
    }
    aether_vault::origins_match(&format!("https://{n1}"), &format!("https://{n2}"))
}

pub(crate) fn should_burn_domain_for_tabs(
    tabs: &[Tab],
    forgetful_domains: &[String],
    host: &str,
    excluding_tab_id: &str,
) -> bool {
    let norm = normalize_domain_host(host);
    if norm.is_empty() || !is_host_forgetful(&norm, forgetful_domains) {
        return false;
    }
    let excluding_ws = tabs
        .iter()
        .find(|t| t.id == excluding_tab_id)
        .map(|t| t.workspace_id.as_str());

    !tabs.iter().any(|t| {
        if t.id == excluding_tab_id || t.is_private {
            return false;
        }
        if let Some(ws) = excluding_ws {
            if t.workspace_id != ws {
                return false;
            }
        }
        extract_domain_host_from_url(&t.url)
            .map(|rem_host| hosts_share_registrable_domain(&norm, &rem_host, forgetful_domains))
            .unwrap_or(false)
    })
}

#[cfg(test)]
pub(crate) fn collect_origins_to_burn_for_tabs(
    tabs: &[Tab],
    forgetful_domains: &[String],
    closing_tab_ids: &[String],
) -> Vec<String> {
    if forgetful_domains.is_empty() || closing_tab_ids.is_empty() {
        return Vec::new();
    }
    let closing_set: HashSet<&str> = closing_tab_ids.iter().map(String::as_str).collect();
    let mut remaining_hosts_by_ws: HashMap<&str, Vec<String>> = HashMap::new();
    for tab in tabs {
        if tab.is_private || closing_set.contains(tab.id.as_str()) {
            continue;
        }
        if let Some(host) = extract_domain_host_from_url(&tab.url) {
            remaining_hosts_by_ws
                .entry(tab.workspace_id.as_str())
                .or_default()
                .push(host);
        }
    }

    let mut origins = Vec::new();
    let mut seen_origins = HashSet::new();
    for tab in tabs {
        if tab.is_private || !closing_set.contains(tab.id.as_str()) {
            continue;
        }
        let Some(host) = extract_domain_host_from_url(&tab.url) else {
            continue;
        };
        if !is_host_forgetful(&host, forgetful_domains) {
            continue;
        }
        let overlaps_remaining = remaining_hosts_by_ws
            .get(tab.workspace_id.as_str())
            .map(|rem_list| {
                rem_list
                    .iter()
                    .any(|rem| hosts_share_registrable_domain(&host, rem, forgetful_domains))
            })
            .unwrap_or(false);
        if !overlaps_remaining {
            if let Some(origin) = extract_origin_strict(&tab.url) {
                if seen_origins.insert(origin.clone()) {
                    origins.push(origin);
                }
            }
        }
    }
    origins
}

/// Strictly selects a mounted non-private tab ID within `workspace_id` for CDP origin burn.
/// Never falls back to another workspace's WebView. Returns `(tab_id, is_closing)`.
pub(crate) fn select_burn_webview_tab_id<'a>(
    tabs: &'a [Tab],
    mounted_tab_ids: &HashSet<&str>,
    workspace_id: &str,
    preferred_tab_id: &str,
    closing_set: &HashSet<&str>,
) -> Option<(&'a str, bool)> {
    if let Some(surviving) = tabs.iter().find(|t| {
        !t.is_private
            && t.workspace_id == workspace_id
            && !closing_set.contains(t.id.as_str())
            && mounted_tab_ids.contains(t.id.as_str())
    }) {
        return Some((surviving.id.as_str(), false));
    }

    if let Some(preferred) = tabs.iter().find(|t| {
        t.id == preferred_tab_id
            && !t.is_private
            && t.workspace_id == workspace_id
            && mounted_tab_ids.contains(t.id.as_str())
    }) {
        return Some((
            preferred.id.as_str(),
            closing_set.contains(preferred.id.as_str()),
        ));
    }

    tabs.iter()
        .find(|t| {
            !t.is_private
                && t.workspace_id == workspace_id
                && mounted_tab_ids.contains(t.id.as_str())
        })
        .map(|t| (t.id.as_str(), closing_set.contains(t.id.as_str())))
}

fn dispose_parked_burn_webview(wv: super::TabWebView) {
    webview2_hooks::invalidate_webview_region_cache(&wv);
    let env_key = webview2_hooks::get_webview_env_key(&wv);
    webview2_hooks::close_webview(&wv);
    drop(wv);
    if let Some(key) = env_key {
        webview2_hooks::evict_extended_cache_for_env(key);
    }
}

impl super::BrowserEngine {
    fn pick_webview_for_origin_burn(
        &self,
        workspace_id: &str,
        preferred_tab_id: &str,
        closing_set: &HashSet<&str>,
    ) -> Option<(String, bool)> {
        let mounted: HashSet<&str> = self
            .tab_state
            .tab_webviews
            .keys()
            .map(String::as_str)
            .collect();
        let (tid, is_closing) = select_burn_webview_tab_id(
            &self.tabs,
            &mounted,
            workspace_id,
            preferred_tab_id,
            closing_set,
        )?;
        Some((tid.to_string(), is_closing))
    }

    fn park_closing_webview_for_origin_burn(
        &mut self,
        picked_tid: &str,
        part: &str,
        origins: Vec<String>,
    ) {
        if origins.is_empty() {
            return;
        }
        // Move the closing tab's WebView into pending_burn_webviews (hidden & muted) so
        // remove_tab_webview does not drop the COM controller before CDP finishes.
        let Some(wv) = self.tab_state.tab_webviews.remove(picked_tid) else {
            return;
        };
        crate::assets::remove_tab_thumbnail(picked_tid);
        let _ = wv.set_visible(false);
        webview2_hooks::set_webview_muted(&wv, true);
        self.cleanup_tab_metadata_and_hooks(picked_tid);

        let burn_id = format!("burn-{}", Uuid::new_v4());
        // Hold +1 sentinel across the dispatch loop so an async completion racing with a
        // subsequent failed dispatch can never miss releasing `burn_id` or drop early.
        let remaining_count = Arc::new(AtomicUsize::new(origins.len() + 1));
        for orig in origins {
            let proxy = self.proxy.clone();
            let part_c = part.to_string();
            let orig_c = orig.clone();
            let burn_id_c = burn_id.clone();
            let rem_c = Arc::clone(&remaining_count);
            let started = webview2_hooks::clear_origin_storage_cdp_with_done(
                &wv,
                &orig,
                Box::new(move |ok| {
                    let prev = rem_c.fetch_sub(1, Ordering::AcqRel);
                    let release_id = if prev == 1 { burn_id_c } else { String::new() };
                    let _ = proxy.send_event(UserEvent::ForgetfulOriginBurnCompleted {
                        burn_id: release_id,
                        partition: part_c,
                        origin: orig_c,
                        ok,
                    });
                }),
            );
            if !started {
                remaining_count.fetch_sub(1, Ordering::AcqRel);
            }
        }

        let prev_before_sentinel_release = remaining_count.fetch_sub(1, Ordering::AcqRel);
        if prev_before_sentinel_release > 1 {
            self.security
                .pending_burn_webviews
                .insert(burn_id.clone(), wv);
            let proxy_timeout = self.proxy.clone();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_secs(2));
                let _ = proxy_timeout.send_event(UserEvent::ForgetfulOriginBurnCompleted {
                    burn_id,
                    partition: String::new(),
                    origin: String::new(),
                    ok: false,
                });
            });
        } else {
            dispose_parked_burn_webview(wv);
        }
    }

    pub(crate) fn on_forgetful_origin_burn_completed(
        &mut self,
        burn_id: String,
        partition: String,
        origin: String,
        ok: bool,
    ) {
        if !burn_id.is_empty() {
            if let Some(wv) = self.security.pending_burn_webviews.remove(&burn_id) {
                dispose_parked_burn_webview(wv);
            }
            if let Some((tid, url)) = self.security.pending_burn_navigations.remove(&burn_id) {
                if self.tabs.iter().any(|t| t.id == tid && t.url == url) {
                    if let Some(mounted) = self.tab_state.tab_webviews.get(&tid) {
                        let _ = mounted.load_url(&url);
                    }
                }
            }
        }
        if ok && !partition.is_empty() && !origin.is_empty() {
            let data_dir = self.storage_lock().data_dir().to_path_buf();
            complete_pending_origin_burn(&data_dir, &partition, &origin);
        }
    }

    pub(crate) fn flush_pending_forgetful_burns_for_partition(
        &mut self,
        partition: &str,
        wv: &super::TabWebView,
        tab_id: &str,
        target_url: &str,
    ) -> bool {
        let data_dir = self.storage_lock().data_dir().to_path_buf();
        let pending = pending_origin_burns_for_partition(&data_dir, partition);
        if pending.is_empty() {
            return false;
        }
        let should_gate_nav = !target_url.is_empty() && target_url != "about:blank";
        if !should_gate_nav {
            for item in pending {
                let proxy = self.proxy.clone();
                let part = item.partition.clone();
                let orig = item.origin.clone();
                let _ = webview2_hooks::clear_origin_storage_cdp_with_done(
                    wv,
                    &item.origin,
                    Box::new(move |ok| {
                        let _ = proxy.send_event(UserEvent::ForgetfulOriginBurnCompleted {
                            burn_id: String::new(),
                            partition: part,
                            origin: orig,
                            ok,
                        });
                    }),
                );
            }
            return false;
        }

        let gate_id = format!("navgate-{}", Uuid::new_v4());
        let remaining_count = Arc::new(AtomicUsize::new(pending.len()));
        let mut dispatched_any = false;
        for item in pending {
            let proxy = self.proxy.clone();
            let part = item.partition.clone();
            let orig = item.origin.clone();
            let gate_c = gate_id.clone();
            let rem_c = Arc::clone(&remaining_count);
            let started = webview2_hooks::clear_origin_storage_cdp_with_done(
                wv,
                &item.origin,
                Box::new(move |ok| {
                    let prev = rem_c.fetch_sub(1, Ordering::AcqRel);
                    let release_id = if prev == 1 { gate_c } else { String::new() };
                    let _ = proxy.send_event(UserEvent::ForgetfulOriginBurnCompleted {
                        burn_id: release_id,
                        partition: part,
                        origin: orig,
                        ok,
                    });
                }),
            );
            if started {
                dispatched_any = true;
            }
        }

        if dispatched_any && remaining_count.load(Ordering::Acquire) > 0 {
            self.security.pending_burn_navigations.insert(
                gate_id.clone(),
                (tab_id.to_string(), target_url.to_string()),
            );
            let proxy_timeout = self.proxy.clone();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(1500));
                let _ = proxy_timeout.send_event(UserEvent::ForgetfulOriginBurnCompleted {
                    burn_id: gate_id,
                    partition: String::new(),
                    origin: String::new(),
                    ok: false,
                });
            });
            true
        } else {
            false
        }
    }

    pub(crate) fn burn_forgetful_origins_for_closing_tabs(&mut self, closing_tab_ids: &[String]) {
        if closing_tab_ids.is_empty() {
            return;
        }
        let (forgetful, data_dir) = {
            let storage = self.storage_lock();
            (
                storage.settings_ref().shield.forgetful_domains.clone(),
                storage.data_dir().to_path_buf(),
            )
        };
        if forgetful.is_empty() {
            return;
        }
        let closing_set: HashSet<&str> = closing_tab_ids.iter().map(String::as_str).collect();

        // Remaining non-private hosts grouped by workspace_id AND global list for history scrub.
        let mut remaining_by_ws: HashMap<String, Vec<String>> = HashMap::new();
        let mut all_remaining_hosts: Vec<String> = Vec::new();
        for tab in &self.tabs {
            if tab.is_private || closing_set.contains(tab.id.as_str()) {
                continue;
            }
            if let Some(host) = extract_domain_host_from_url(&tab.url) {
                remaining_by_ws
                    .entry(tab.workspace_id.clone())
                    .or_default()
                    .push(host.clone());
                all_remaining_hosts.push(host);
            }
        }

        // Collect (ws_id, partition, origin, preferred_tab_id) per workspace.
        let mut burns_by_ws: HashMap<String, (String, Vec<String>, String)> = HashMap::new();
        let mut seen_ws_origins: HashSet<(String, String)> = HashSet::new();
        let mut domains_to_scrub: Vec<String> = Vec::new();

        for tab in &self.tabs {
            if tab.is_private || !closing_set.contains(tab.id.as_str()) {
                continue;
            }
            let Some(host) = extract_domain_host_from_url(&tab.url) else {
                continue;
            };
            if !is_host_forgetful(&host, &forgetful) {
                continue;
            }
            let overlaps_ws = remaining_by_ws
                .get(&tab.workspace_id)
                .map(|list| {
                    list.iter()
                        .any(|rem| hosts_share_registrable_domain(&host, rem, &forgetful))
                })
                .unwrap_or(false);
            if overlaps_ws {
                continue;
            }

            let matched_root = matched_forgetful_domain(&host, &forgetful);
            let overlaps_global = all_remaining_hosts
                .iter()
                .any(|rem| hosts_share_registrable_domain(&host, rem, &forgetful));
            if !overlaps_global {
                let scrub = matched_root.clone().unwrap_or_else(|| host.clone());
                if !domains_to_scrub.contains(&scrub) {
                    domains_to_scrub.push(scrub);
                }
            }

            let Some(origin) = extract_origin_strict(&tab.url) else {
                continue;
            };
            let part = self.workspace_partition(&tab.workspace_id);
            let entry = burns_by_ws
                .entry(tab.workspace_id.clone())
                .or_insert_with(|| (part, Vec::new(), tab.id.clone()));
            if seen_ws_origins.insert((tab.workspace_id.clone(), origin.clone())) {
                entry.1.push(origin);
            }
            if let Some(ref root) = matched_root {
                if host != *root {
                    let root_origin = format!("https://{root}");
                    if seen_ws_origins.insert((tab.workspace_id.clone(), root_origin.clone())) {
                        entry.1.push(root_origin);
                    }
                }
            }
        }

        if !burns_by_ws.is_empty() {
            let mut to_enqueue: Vec<PendingOriginBurn> = Vec::new();
            for (part, origins, _) in burns_by_ws.values() {
                for orig in origins {
                    to_enqueue.push(PendingOriginBurn {
                        partition: part.clone(),
                        origin: orig.clone(),
                    });
                }
            }
            enqueue_pending_origin_burns(&data_dir, &to_enqueue);
        }

        for (ws_id, (part, origins, preferred_tid)) in burns_by_ws {
            if origins.is_empty() || self.session.shutdown_done {
                continue;
            }
            let Some((picked_tid, is_closing)) =
                self.pick_webview_for_origin_burn(&ws_id, &preferred_tid, &closing_set)
            else {
                // No mounted WebView in this workspace; pending-forgetful-burns.json will flush
                // when a WebView in this partition next mounts.
                continue;
            };

            if is_closing {
                self.park_closing_webview_for_origin_burn(&picked_tid, &part, origins);
                continue;
            }

            if let Some(wv) = self.tab_state.tab_webviews.get(&picked_tid) {
                for orig in origins {
                    let proxy = self.proxy.clone();
                    let part_c = part.clone();
                    let orig_c = orig.clone();
                    let _ = webview2_hooks::clear_origin_storage_cdp_with_done(
                        wv,
                        &orig,
                        Box::new(move |ok| {
                            let _ = proxy.send_event(UserEvent::ForgetfulOriginBurnCompleted {
                                burn_id: String::new(),
                                partition: part_c,
                                origin: orig_c,
                                ok,
                            });
                        }),
                    );
                }
            }
        }

        if !domains_to_scrub.is_empty() {
            let mut storage = self.storage_lock();
            for domain in domains_to_scrub {
                storage.delete_history_matching_domain(&domain);
            }
        }
        self.tab_state
            .closed_tabs
            .retain(|c| !is_url_forgetful(&c.url, &forgetful));
    }

    pub(crate) fn maybe_burn_origin_on_leave(
        &mut self,
        tab_id: &str,
        old_url: &str,
        new_url: &str,
    ) {
        self.maybe_burn_origin_on_leave_with_closing(tab_id, old_url, new_url, false);
    }

    pub(crate) fn maybe_burn_origin_on_leave_with_closing(
        &mut self,
        tab_id: &str,
        old_url: &str,
        new_url: &str,
        tab_is_closing: bool,
    ) {
        let Some((is_private, ws_id)) = self
            .tabs
            .iter()
            .find(|t| t.id == tab_id)
            .map(|t| (t.is_private, t.workspace_id.clone()))
        else {
            return;
        };
        if is_private {
            return;
        }
        let Some(old_host) = extract_domain_host_from_url(old_url) else {
            return;
        };
        if extract_domain_host_from_url(new_url).as_deref() == Some(old_host.as_str()) {
            return;
        }
        let (forgetful, data_dir) = {
            let storage = self.storage_lock();
            (
                storage.settings_ref().shield.forgetful_domains.clone(),
                storage.data_dir().to_path_buf(),
            )
        };
        if !should_burn_domain_for_tabs(&self.tabs, &forgetful, &old_host, tab_id) {
            return;
        }
        let Some(old_origin) = extract_origin_strict(old_url) else {
            return;
        };
        let matched_root = matched_forgetful_domain(&old_host, &forgetful);
        let part = self.workspace_partition(&ws_id);
        let mut origins = vec![old_origin];
        if let Some(ref root) = matched_root {
            if old_host != *root {
                origins.push(format!("https://{root}"));
            }
        }

        let enqueue_items: Vec<PendingOriginBurn> = origins
            .iter()
            .map(|orig| PendingOriginBurn {
                partition: part.clone(),
                origin: orig.clone(),
            })
            .collect();
        enqueue_pending_origin_burns(&data_dir, &enqueue_items);

        if !self.session.shutdown_done {
            let mut closing_set = HashSet::new();
            if tab_is_closing {
                closing_set.insert(tab_id);
            }
            if let Some((picked_tid, picked_is_closing)) =
                self.pick_webview_for_origin_burn(&ws_id, tab_id, &closing_set)
            {
                if picked_is_closing {
                    self.park_closing_webview_for_origin_burn(&picked_tid, &part, origins);
                } else if let Some(wv) = self.tab_state.tab_webviews.get(&picked_tid) {
                    for orig in origins {
                        let proxy = self.proxy.clone();
                        let part_c = part.clone();
                        let orig_c = orig.clone();
                        let _ = webview2_hooks::clear_origin_storage_cdp_with_done(
                            wv,
                            &orig,
                            Box::new(move |ok| {
                                let _ = proxy.send_event(UserEvent::ForgetfulOriginBurnCompleted {
                                    burn_id: String::new(),
                                    partition: part_c,
                                    origin: orig_c,
                                    ok,
                                });
                            }),
                        );
                    }
                }
            }
        }

        let any_other_ws_open = self.tabs.iter().any(|t| {
            t.id != tab_id
                && !t.is_private
                && extract_domain_host_from_url(&t.url)
                    .map(|h| hosts_share_registrable_domain(&old_host, &h, &forgetful))
                    .unwrap_or(false)
        });
        if !any_other_ws_open {
            let scrub_domain = matched_root.as_deref().unwrap_or(&old_host);
            self.storage_lock()
                .delete_history_matching_domain(scrub_domain);
        }
        self.tab_state
            .closed_tabs
            .retain(|c| !is_url_forgetful(&c.url, &forgetful));
    }
}

#[cfg(test)]
mod tests {
    use super::{
        collect_origins_to_burn_for_tabs, complete_pending_origin_burn, consume_partition_wipe,
        enqueue_pending_origin_burns, load_pending_origin_burns, partition_profile_dir,
        pending_origin_burns_for_partition, queue_partition_wipe,
        safely_remove_unmounted_partition_files, select_burn_webview_tab_id,
        should_burn_domain_for_tabs, PendingOriginBurn, PendingPartitionWipe,
    };
    use aether_core::models::Tab;
    use std::collections::{HashMap, HashSet};
    use uuid::Uuid;

    fn dummy_tab(id: &str, ws: &str, url: &str, is_private: bool) -> Tab {
        Tab {
            id: id.to_string(),
            url: url.to_string(),
            title: id.to_string(),
            favicon: String::new(),
            is_loading: false,
            can_go_back: false,
            can_go_forward: false,
            is_pinned: false,
            is_muted: false,
            is_audible: false,
            is_hibernated: false,
            group_id: None,
            workspace_id: ws.to_string(),
            memory_kb: 0,
            cpu_percent: 0.0,
            last_active_at: 1000,
            is_private,
            zoom_factor: 1.0,
            scroll_y: None,
            blocked_count: None,
            parent_tab_id: None,
            island_id: None,
            is_suspended: false,
            media_paused: false,
            is_pip: false,
            thumbnail_url: None,
            pin_tier: "none".into(),
            essential_container_id: None,
            folder_id: None,
            last_touched_at: 1000,
        }
    }

    #[test]
    fn should_burn_domain_on_leave_and_collect_origins_respects_other_tabs() {
        let t1 = dummy_tab("t1", "ws-default", "https://bank.example/account", false);
        let t2 = dummy_tab("t2", "ws-default", "https://bank.example/transfer", false);
        let t3 = dummy_tab(
            "t3",
            "ws-default",
            "https://sub.news.example/article",
            false,
        );
        let t4 = dummy_tab("t4-priv", "ws-private", "https://news.example/home", true);

        let tabs = vec![t1, t2, t3, t4];
        let forgetful = vec!["bank.example".to_string(), "news.example".to_string()];

        assert!(!should_burn_domain_for_tabs(
            &tabs,
            &forgetful,
            "bank.example",
            "t1"
        ));
        assert!(should_burn_domain_for_tabs(
            &tabs,
            &forgetful,
            "sub.news.example",
            "t3"
        ));
        assert!(!should_burn_domain_for_tabs(
            &tabs,
            &forgetful,
            "docs.example",
            "t1"
        ));

        let origins_partial =
            collect_origins_to_burn_for_tabs(&tabs, &forgetful, &["t1".into(), "t3".into()]);
        assert_eq!(
            origins_partial,
            vec!["https://sub.news.example".to_string()]
        );

        let origins_both =
            collect_origins_to_burn_for_tabs(&tabs, &forgetful, &["t1".into(), "t2".into()]);
        assert_eq!(origins_both, vec!["https://bank.example".to_string()]);
    }

    #[test]
    fn registrable_domain_overlap_prevents_wiping_root_while_sibling_subdomain_open() {
        let a = dummy_tab("t-a", "ws-default", "https://a.example.com/1", false);
        let b = dummy_tab("t-b", "ws-default", "https://b.example.com/2", false);
        let gh_a = dummy_tab("t-gha", "ws-default", "https://alice.github.io/", false);
        let gh_b = dummy_tab("t-ghb", "ws-default", "https://bob.github.io/", false);

        let tabs = vec![a, b, gh_a, gh_b];
        let forgetful = vec![
            "example.com".to_string(),
            "alice.github.io".to_string(),
            "bob.github.io".to_string(),
        ];

        // Closing a.example.com while b.example.com is open MUST NOT burn!
        assert!(!should_burn_domain_for_tabs(
            &tabs,
            &forgetful,
            "a.example.com",
            "t-a"
        ));
        assert!(collect_origins_to_burn_for_tabs(&tabs, &forgetful, &["t-a".into()]).is_empty());

        // Closing BOTH a.example.com and b.example.com burns both!
        let both =
            collect_origins_to_burn_for_tabs(&tabs, &forgetful, &["t-a".into(), "t-b".into()]);
        assert_eq!(
            both,
            vec![
                "https://a.example.com".to_string(),
                "https://b.example.com".to_string(),
            ]
        );

        // Multi-tenant public suffix: closing alice.github.io DOES burn even while bob.github.io is open!
        assert!(should_burn_domain_for_tabs(
            &tabs,
            &forgetful,
            "alice.github.io",
            "t-gha"
        ));
        assert_eq!(
            collect_origins_to_burn_for_tabs(&tabs, &forgetful, &["t-gha".into()]),
            vec!["https://alice.github.io".to_string()]
        );
    }

    #[test]
    fn select_burn_webview_tab_id_never_falls_back_across_workspaces() {
        let t_def = dummy_tab("t-def", "ws-default", "https://other.example/", false);
        let t_work_close = dummy_tab("t-work-1", "ws-work", "https://bank.example/", false);
        let t_work_surv = dummy_tab("t-work-2", "ws-work", "https://docs.example/", false);

        let tabs = vec![t_def, t_work_close, t_work_surv];
        let mut mounted = HashSet::new();
        mounted.insert("t-def");
        mounted.insert("t-work-1");

        let mut closing = HashSet::new();
        closing.insert("t-work-1");

        // ws-work has no surviving mounted tab (t-work-2 isn't mounted), so it picks closing t-work-1
        assert_eq!(
            select_burn_webview_tab_id(&tabs, &mounted, "ws-work", "t-work-1", &closing),
            Some(("t-work-1", true))
        );

        // When ws-work has NO mounted tabs at all, it MUST return None instead of falling back to t-def!
        mounted.remove("t-work-1");
        assert_eq!(
            select_burn_webview_tab_id(&tabs, &mounted, "ws-work", "t-work-1", &closing),
            None
        );

        // When t-work-2 IS mounted, surviving t-work-2 is preferred over closing t-work-1
        mounted.insert("t-work-1");
        mounted.insert("t-work-2");
        assert_eq!(
            select_burn_webview_tab_id(&tabs, &mounted, "ws-work", "t-work-1", &closing),
            Some(("t-work-2", false))
        );
    }

    #[test]
    fn pending_origin_burn_queue_persists_dedups_and_completes() {
        let root = std::env::temp_dir().join(format!("aether-burn-q-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();

        let items = vec![
            PendingOriginBurn {
                partition: "persist:work".into(),
                origin: "https://bank.example".into(),
            },
            PendingOriginBurn {
                partition: "persist:work".into(),
                origin: "https://bank.example".into(),
            },
            PendingOriginBurn {
                partition: "persist:personal".into(),
                origin: "https://news.example".into(),
            },
        ];
        enqueue_pending_origin_burns(&root, &items);
        assert_eq!(load_pending_origin_burns(&root).len(), 2);
        assert_eq!(
            pending_origin_burns_for_partition(&root, "persist:work").len(),
            1
        );

        complete_pending_origin_burn(&root, "persist:work", "https://bank.example");
        assert!(pending_origin_burns_for_partition(&root, "persist:work").is_empty());
        assert_eq!(load_pending_origin_burns(&root).len(), 1);

        complete_pending_origin_burn(&root, "persist:personal", "https://news.example");
        assert!(load_pending_origin_burns(&root).is_empty());

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn pending_partition_wipe_queues_merges_and_consumes_cleanly() {
        let mut pending: HashMap<String, PendingPartitionWipe> = HashMap::new();

        // Empty wipe is ignored
        queue_partition_wipe(
            &mut pending,
            "persist:ws-work",
            PendingPartitionWipe::granular(false, false, false, Some(3_600_000)),
        );
        assert!(pending.is_empty());

        // First granular wipe (cookies only, last hour)
        queue_partition_wipe(
            &mut pending,
            "persist:ws-work",
            PendingPartitionWipe::granular(true, false, false, Some(3_600_000)),
        );
        assert_eq!(
            pending.get("persist:ws-work"),
            Some(&PendingPartitionWipe {
                cookies: true,
                cache: false,
                local_storage: false,
                range_ms: Some(3_600_000),
                full_burn: false,
            })
        );

        // Second granular wipe widens flags and time range (24h)
        queue_partition_wipe(
            &mut pending,
            "persist:ws-work",
            PendingPartitionWipe::granular(false, true, true, Some(86_400_000)),
        );
        assert_eq!(
            pending.get("persist:ws-work"),
            Some(&PendingPartitionWipe {
                cookies: true,
                cache: true,
                local_storage: true,
                range_ms: Some(86_400_000),
                full_burn: false,
            })
        );

        // Third wipe with None (all time) widens range to None
        queue_partition_wipe(
            &mut pending,
            "persist:ws-work",
            PendingPartitionWipe::granular(false, true, false, None),
        );
        assert_eq!(pending.get("persist:ws-work").unwrap().range_ms, None);

        // Full burn dominates granular wipes
        queue_partition_wipe(
            &mut pending,
            "persist:ws-work",
            PendingPartitionWipe::full(),
        );
        assert_eq!(
            pending.get("persist:ws-work"),
            Some(&PendingPartitionWipe::full())
        );

        // Consume removes and returns once
        let consumed = consume_partition_wipe(&mut pending, "persist:ws-work");
        assert_eq!(consumed, Some(PendingPartitionWipe::full()));
        assert_eq!(
            consume_partition_wipe(&mut pending, "persist:ws-work"),
            None
        );
    }

    #[test]
    fn safely_remove_unmounted_partition_files_clears_cache_and_storage_dirs() {
        let root = std::env::temp_dir().join(format!("aether-wipe-test-{}", Uuid::new_v4()));
        let prof = partition_profile_dir(&root, "persist:ws-work");
        let cache_dir = prof.join("EBWebView").join("Default").join("Cache");
        let ls_dir = prof.join("EBWebView").join("Default").join("Local Storage");
        let cookies_file = prof.join("EBWebView").join("Default").join("Cookies");
        let prefs_file = prof.join("EBWebView").join("Default").join("Preferences");

        std::fs::create_dir_all(&cache_dir).unwrap();
        std::fs::create_dir_all(&ls_dir).unwrap();
        std::fs::write(cache_dir.join("data_0"), b"cached").unwrap();
        std::fs::write(ls_dir.join("000003.log"), b"storage").unwrap();
        std::fs::write(&cookies_file, b"sqlite").unwrap();
        std::fs::write(&prefs_file, b"{}").unwrap();

        safely_remove_unmounted_partition_files(&prof);

        assert!(!cache_dir.exists());
        assert!(!ls_dir.exists());
        assert!(!cookies_file.exists());
        // Unrelated profile metadata file remains intact
        assert!(prefs_file.exists());

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn is_url_forgetful_matches_root_and_subdomains() {
        let domains = vec!["instagram.com".to_string(), "Bank.Example".to_string()];
        assert!(super::is_url_forgetful("https://instagram.com/", &domains));
        assert!(super::is_url_forgetful(
            "https://www.instagram.com/accounts/login/",
            &domains
        ));
        assert!(super::is_url_forgetful(
            "https://l.instagram.com/?u=1",
            &domains
        ));
        assert!(super::is_url_forgetful(
            "http://app.bank.example/home",
            &domains
        ));
        assert!(!super::is_url_forgetful(
            "https://notinstagram.com/",
            &domains
        ));
        assert!(!super::is_url_forgetful("aether://history", &domains));
        assert!(!super::is_url_forgetful("https://www.instagram.com/", &[]));
    }
}
