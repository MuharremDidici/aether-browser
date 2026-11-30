//! Live community filter list downloader & atomic disk cache for Aether Shield.
//!
//! Downloads standard open-source ABP/uBO filter lists (EasyList, EasyPrivacy,
//! uBlock Origin Filters, uBlock Quick Fixes, AdGuard Turkish, Peter Lowe's list)
//! over pure-Rust TLS (`ureq`) and caches them atomically in `cache_dir`.

use std::fs;
use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use aether_core::models::now_millis;

#[derive(Debug, Clone, Copy)]
pub struct CommunityFilterListSpec {
    pub id: &'static str,
    pub name: &'static str,
    pub url: &'static str,
}

pub const COMMUNITY_FILTER_LISTS: &[CommunityFilterListSpec] = &[
    CommunityFilterListSpec {
        id: "easylist",
        name: "EasyList",
        url: "https://easylist.to/easylist/easylist.txt",
    },
    CommunityFilterListSpec {
        id: "easyprivacy",
        name: "EasyPrivacy",
        url: "https://easylist.to/easylist/easyprivacy.txt",
    },
    CommunityFilterListSpec {
        id: "ublock-filters",
        name: "uBlock Origin Filters",
        url: "https://raw.githubusercontent.com/uBlockOrigin/uAssets/master/filters/filters.txt",
    },
    CommunityFilterListSpec {
        id: "ublock-quick-fixes",
        name: "uBlock Quick Fixes",
        url: "https://raw.githubusercontent.com/uBlockOrigin/uAssets/master/filters/quick-fixes.txt",
    },
    CommunityFilterListSpec {
        id: "adguard-turkish",
        name: "AdGuard Turkish",
        url: "https://filters.adtidy.org/extension/ublock/filters/13.txt",
    },
    CommunityFilterListSpec {
        id: "peter-lowe",
        name: "Peter Lowe's Ad & Tracking List",
        url: "https://pgl.yoyo.org/adservers/serverlist.php?hostformat=adblockplus&showintro=1&mimetype=plaintext",
    },
];

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FilterListStatus {
    pub id: String,
    pub name: String,
    pub rule_count: usize,
    pub last_updated: u64,
    pub enabled: bool,
}

#[derive(Debug, Clone)]
pub struct FilterUpdateResult {
    pub extra_rules: Vec<String>,
    pub statuses: Vec<FilterListStatus>,
    pub total_rules: usize,
    pub updated_count: usize,
    pub failed_count: usize,
}

/// Counts active filter rules in an ABP/uBO filter list text (ignoring comments & blank lines).
pub fn count_active_rules(list_text: &str) -> usize {
    list_text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('!') && !line.starts_with('['))
        .count()
}

/// Loads any previously cached community filter lists from `cache_dir`.
pub fn read_cached_lists_from_disk(cache_dir: &Path) -> (Vec<String>, Vec<FilterListStatus>) {
    let saved_meta: Vec<FilterListStatus> = fs::read_to_string(cache_dir.join("metadata.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();

    let mut extra_rules = Vec::new();
    let mut statuses = Vec::with_capacity(COMMUNITY_FILTER_LISTS.len());

    for spec in COMMUNITY_FILTER_LISTS {
        let file_path = cache_dir.join(format!("{}.txt", spec.id));
        let prev_updated = saved_meta
            .iter()
            .find(|m| m.id == spec.id)
            .map(|m| m.last_updated)
            .unwrap_or(0);

        match fs::read_to_string(&file_path) {
            Ok(content) if !content.trim().is_empty() => {
                let rule_count = count_active_rules(&content);
                let last_updated = if prev_updated > 0 {
                    prev_updated
                } else {
                    file_modified_millis(&file_path)
                };
                extra_rules.push(content);
                statuses.push(FilterListStatus {
                    id: spec.id.to_string(),
                    name: spec.name.to_string(),
                    rule_count,
                    last_updated,
                    enabled: true,
                });
            }
            _ => {
                statuses.push(FilterListStatus {
                    id: spec.id.to_string(),
                    name: spec.name.to_string(),
                    rule_count: 0,
                    last_updated: 0,
                    enabled: true,
                });
            }
        }
    }

    (extra_rules, statuses)
}

/// Downloads fresh community filter lists synchronously (intended to run on a background worker thread),
/// writes each list atomically to `cache_dir`, and gracefully falls back to cached copies on error.
pub fn update_filter_lists_sync(cache_dir: &Path) -> FilterUpdateResult {
    let _ = fs::create_dir_all(cache_dir);

    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(6))
        .timeout_read(Duration::from_secs(8))
        .timeout(Duration::from_secs(8))
        .user_agent("AetherBrowser/2.0")
        .build();

    let mut extra_rules = Vec::new();
    let mut statuses = Vec::with_capacity(COMMUNITY_FILTER_LISTS.len());
    let mut updated_count = 0usize;
    let mut failed_count = 0usize;
    let mut total_rules = 0usize;

    for spec in COMMUNITY_FILTER_LISTS {
        let file_path = cache_dir.join(format!("{}.txt", spec.id));
        let downloaded = agent
            .get(spec.url)
            .call()
            .ok()
            .filter(|resp| resp.status() >= 200 && resp.status() < 300)
            .and_then(|resp| resp.into_string().ok())
            .filter(|body| body.len() > 64);

        if let Some(body) = downloaded {
            let rule_count = count_active_rules(&body);
            let now = now_millis();
            let _ = write_atomic(&file_path, body.as_bytes());
            extra_rules.push(body);
            statuses.push(FilterListStatus {
                id: spec.id.to_string(),
                name: spec.name.to_string(),
                rule_count,
                last_updated: now,
                enabled: true,
            });
            total_rules += rule_count;
            updated_count += 1;
        } else {
            failed_count += 1;
            // Fallback to existing cached copy if present
            if let Ok(cached) = fs::read_to_string(&file_path) {
                let rule_count = count_active_rules(&cached);
                extra_rules.push(cached);
                statuses.push(FilterListStatus {
                    id: spec.id.to_string(),
                    name: spec.name.to_string(),
                    rule_count,
                    last_updated: file_modified_millis(&file_path),
                    enabled: true,
                });
                total_rules += rule_count;
            } else {
                statuses.push(FilterListStatus {
                    id: spec.id.to_string(),
                    name: spec.name.to_string(),
                    rule_count: 0,
                    last_updated: 0,
                    enabled: true,
                });
            }
        }
    }

    if let Ok(meta_json) = serde_json::to_string_pretty(&statuses) {
        let _ = write_atomic(&cache_dir.join("metadata.json"), meta_json.as_bytes());
    }

    FilterUpdateResult {
        extra_rules,
        statuses,
        total_rules,
        updated_count,
        failed_count,
    }
}

fn write_atomic(target: &Path, data: &[u8]) -> std::io::Result<()> {
    let tmp = target.with_extension("txt.tmp");
    fs::write(&tmp, data)?;
    if fs::rename(&tmp, target).is_err() {
        let _ = fs::remove_file(target);
        fs::rename(&tmp, target)?;
    }
    Ok(())
}

fn file_modified_millis(path: &Path) -> u64 {
    fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}
