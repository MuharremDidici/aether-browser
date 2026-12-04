//! Forgetful domain normalization, origin-burn planning, and deferred/hibernated
//! workspace partition wipe queuing and disk cleanup.

use super::ipc_vault::extract_origin_strict;
use aether_core::models::Tab;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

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

    pub fn granular(cookies: bool, cache: bool, local_storage: bool, range_ms: Option<u64>) -> Self {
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
    let host = parsed.host_str()?.trim_end_matches('.').to_ascii_lowercase();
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
    !tabs.iter().any(|t| {
        t.id != excluding_tab_id
            && !t.is_private
            && extract_domain_host_from_url(&t.url).as_deref() == Some(norm.as_str())
    })
}

pub(crate) fn collect_origins_to_burn_for_tabs(
    tabs: &[Tab],
    forgetful_domains: &[String],
    closing_tab_ids: &[String],
) -> Vec<String> {
    if forgetful_domains.is_empty() || closing_tab_ids.is_empty() {
        return Vec::new();
    }
    let closing_set: HashSet<&str> = closing_tab_ids.iter().map(String::as_str).collect();
    let remaining_hosts: HashSet<String> = tabs
        .iter()
        .filter(|t| !t.is_private && !closing_set.contains(t.id.as_str()))
        .filter_map(|t| extract_domain_host_from_url(&t.url))
        .collect();

    let mut origins = Vec::new();
    let mut seen_origins = HashSet::new();
    for tab in tabs {
        if tab.is_private || !closing_set.contains(tab.id.as_str()) {
            continue;
        }
        let Some(host) = extract_domain_host_from_url(&tab.url) else {
            continue;
        };
        if is_host_forgetful(&host, forgetful_domains) && !remaining_hosts.contains(&host) {
            if let Some(origin) = extract_origin_strict(&tab.url) {
                if seen_origins.insert(origin.clone()) {
                    origins.push(origin);
                }
            }
        }
    }
    origins
}

impl super::BrowserEngine {
    pub(crate) fn should_burn_domain_on_leave(&self, host: &str, excluding_tab_id: &str) -> bool {
        let forgetful = &self.storage.settings_ref().shield.forgetful_domains;
        should_burn_domain_for_tabs(&self.tabs, forgetful, host, excluding_tab_id)
    }

    pub(crate) fn collect_origins_to_burn_on_close(
        &self,
        closing_tab_ids: &[String],
    ) -> Vec<String> {
        let forgetful = &self.storage.settings_ref().shield.forgetful_domains;
        collect_origins_to_burn_for_tabs(&self.tabs, forgetful, closing_tab_ids)
    }

    fn pick_webview_for_origin_burn(
        &self,
        preferred_tab_id: &str,
        closing_set: &HashSet<&str>,
    ) -> Option<&wry::WebView> {
        let preferred_ws = self
            .tabs
            .iter()
            .find(|t| t.id == preferred_tab_id)
            .map(|t| t.workspace_id.as_str());

        if let Some(ws) = preferred_ws {
            if let Some(wv) = self
                .tabs
                .iter()
                .filter(|t| {
                    !t.is_private
                        && t.workspace_id == ws
                        && !closing_set.contains(t.id.as_str())
                })
                .find_map(|t| self.tab_webviews.get(&t.id))
            {
                return Some(wv);
            }
        }

        if let Some(wv) = self.tab_webviews.get(preferred_tab_id) {
            return Some(wv);
        }

        self.active_tab_id
            .as_deref()
            .and_then(|id| self.tab_webviews.get(id))
            .or_else(|| self.tab_webviews.values().next())
    }

    pub(crate) fn burn_forgetful_origins_for_closing_tabs(&mut self, closing_tab_ids: &[String]) {
        let origins = self.collect_origins_to_burn_on_close(closing_tab_ids);
        let forgetful = self.storage.settings_ref().shield.forgetful_domains.clone();
        if origins.is_empty() {
            return;
        }
        let closing_set: HashSet<&str> = closing_tab_ids.iter().map(String::as_str).collect();
        let mut domains_to_scrub: Vec<String> = Vec::new();
        for origin in origins {
            let origin_host = extract_domain_host_from_url(&origin);
            let matched_root = origin_host
                .as_deref()
                .and_then(|h| matched_forgetful_domain(h, &forgetful));
            if let Some(ref root) = matched_root {
                if !domains_to_scrub.contains(root) {
                    domains_to_scrub.push(root.clone());
                }
            } else if let Some(ref h) = origin_host {
                if !domains_to_scrub.contains(h) {
                    domains_to_scrub.push(h.clone());
                }
            }
            let preferred_tab_id = self
                .tabs
                .iter()
                .find(|t| {
                    !t.is_private
                        && closing_set.contains(t.id.as_str())
                        && extract_domain_host_from_url(&t.url) == origin_host
                })
                .map(|t| t.id.as_str())
                .or_else(|| closing_tab_ids.first().map(String::as_str))
                .unwrap_or("");
            if let Some(wv) = self.pick_webview_for_origin_burn(preferred_tab_id, &closing_set) {
                let _ = crate::webview2_hooks::clear_origin_storage_cdp(wv, &origin);
                if let Some(ref root) = matched_root {
                    if origin_host.as_deref() != Some(root.as_str()) {
                        let root_origin = format!("https://{root}");
                        let _ = crate::webview2_hooks::clear_origin_storage_cdp(wv, &root_origin);
                    }
                }
            }
        }
        for domain in domains_to_scrub {
            self.storage.delete_history_matching_domain(&domain);
        }
        self.closed_tabs
            .retain(|c| !is_url_forgetful(&c.url, &forgetful));
    }

    pub(crate) fn maybe_burn_origin_on_leave(
        &mut self,
        tab_id: &str,
        old_url: &str,
        new_url: &str,
    ) {
        let is_private = self
            .tabs
            .iter()
            .find(|t| t.id == tab_id)
            .map(|t| t.is_private)
            .unwrap_or(false);
        if is_private {
            return;
        }
        let Some(old_host) = extract_domain_host_from_url(old_url) else {
            return;
        };
        if extract_domain_host_from_url(new_url).as_deref() == Some(old_host.as_str()) {
            return;
        }
        if !self.should_burn_domain_on_leave(&old_host, tab_id) {
            return;
        }
        let Some(old_origin) = extract_origin_strict(old_url) else {
            return;
        };
        let forgetful = self.storage.settings_ref().shield.forgetful_domains.clone();
        let matched_root = matched_forgetful_domain(&old_host, &forgetful);
        let empty = HashSet::new();
        if let Some(wv) = self.pick_webview_for_origin_burn(tab_id, &empty) {
            let _ = crate::webview2_hooks::clear_origin_storage_cdp(wv, &old_origin);
            if let Some(ref root) = matched_root {
                if old_host != *root {
                    let root_origin = format!("https://{root}");
                    let _ = crate::webview2_hooks::clear_origin_storage_cdp(wv, &root_origin);
                }
            }
        }
        let scrub_domain = matched_root.as_deref().unwrap_or(&old_host);
        self.storage.delete_history_matching_domain(scrub_domain);
        self.closed_tabs
            .retain(|c| !is_url_forgetful(&c.url, &forgetful));
    }
}

#[cfg(test)]
mod tests {
    use super::{
        collect_origins_to_burn_for_tabs, consume_partition_wipe, partition_profile_dir,
        queue_partition_wipe, safely_remove_unmounted_partition_files, should_burn_domain_for_tabs,
        PendingPartitionWipe,
    };
    use aether_core::models::Tab;
    use std::collections::HashMap;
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
        }
    }

    #[test]
    fn should_burn_domain_on_leave_and_collect_origins_respects_other_tabs() {
        let t1 = dummy_tab("t1", "ws-default", "https://bank.example/account", false);
        let t2 = dummy_tab("t2", "ws-default", "https://bank.example/transfer", false);
        let t3 = dummy_tab("t3", "ws-default", "https://sub.news.example/article", false);
        let t4 = dummy_tab("t4-priv", "ws-private", "https://news.example/home", true);

        let tabs = vec![t1, t2, t3, t4];
        let forgetful = vec!["bank.example".to_string(), "news.example".to_string()];

        assert!(!should_burn_domain_for_tabs(&tabs, &forgetful, "bank.example", "t1"));
        assert!(should_burn_domain_for_tabs(
            &tabs,
            &forgetful,
            "sub.news.example",
            "t3"
        ));
        assert!(!should_burn_domain_for_tabs(&tabs, &forgetful, "docs.example", "t1"));

        let origins_partial =
            collect_origins_to_burn_for_tabs(&tabs, &forgetful, &["t1".into(), "t3".into()]);
        assert_eq!(origins_partial, vec!["https://sub.news.example".to_string()]);

        let origins_both =
            collect_origins_to_burn_for_tabs(&tabs, &forgetful, &["t1".into(), "t2".into()]);
        assert_eq!(origins_both, vec!["https://bank.example".to_string()]);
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
        queue_partition_wipe(&mut pending, "persist:ws-work", PendingPartitionWipe::full());
        assert_eq!(
            pending.get("persist:ws-work"),
            Some(&PendingPartitionWipe::full())
        );

        // Consume removes and returns once
        let consumed = consume_partition_wipe(&mut pending, "persist:ws-work");
        assert_eq!(consumed, Some(PendingPartitionWipe::full()));
        assert_eq!(consume_partition_wipe(&mut pending, "persist:ws-work"), None);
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
        assert!(super::is_url_forgetful("https://l.instagram.com/?u=1", &domains));
        assert!(super::is_url_forgetful("http://app.bank.example/home", &domains));
        assert!(!super::is_url_forgetful("https://notinstagram.com/", &domains));
        assert!(!super::is_url_forgetful("aether://history", &domains));
        assert!(!super::is_url_forgetful("https://www.instagram.com/", &[]));
    }
}
