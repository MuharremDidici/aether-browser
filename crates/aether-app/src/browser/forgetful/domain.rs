//! Forgetful domain matching, registrable-domain overlap checks, and burn target selection.

#[cfg(test)]
use super::super::ipc_vault::extract_origin_strict;
use super::super::TabWebView;
use crate::webview2_hooks;
use aether_core::models::Tab;
#[cfg(test)]
use std::collections::HashMap;
use std::collections::HashSet;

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

pub(super) fn dispose_parked_burn_webview(wv: TabWebView) {
    webview2_hooks::invalidate_webview_region_cache(&wv);
    let env_key = webview2_hooks::get_webview_env_key(&wv);
    webview2_hooks::close_webview(&wv);
    drop(wv);
    if let Some(key) = env_key {
        webview2_hooks::evict_extended_cache_for_env(key);
    }
}
