//! Live community filter list downloader & atomic disk cache for Aether Shield.
//!
//! Downloads standard open-source ABP/uBO filter lists (EasyList, EasyPrivacy,
//! uBlock Origin Filters, uBlock Quick Fixes, uBlock Annoyances/Cookies,
//! URLHaus / uBlock Badware, AdGuard Turkish, Peter Lowe's list) over pure-Rust TLS (`ureq`)
//! with:
//! - Strict 15 MB per-list download size cap (prevents OOM / malicious huge responses)
//! - Conditional `ETag` / `If-Modified-Since` caching (304 Not Modified skips re-download)
//! - 20s read timeout
//! - Unique PID + timestamp atomic temp filenames (zero concurrent rename collisions)

use std::fs;
use std::io::Read;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use aether_core::models::now_millis;

/// Maximum bytes accepted for any single downloaded filter list (15 MiB).
pub const MAX_FILTER_LIST_BYTES: u64 = 15 * 1024 * 1024;

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FilterCategory {
    Ad,
    Tracker,
    Malware,
    Annoyance,
}

#[derive(Debug, Clone, Copy)]
pub struct CommunityFilterListSpec {
    pub id: &'static str,
    pub name: &'static str,
    pub url: &'static str,
    pub category: FilterCategory,
}

pub const COMMUNITY_FILTER_LISTS: &[CommunityFilterListSpec] = &[
    CommunityFilterListSpec {
        id: "easylist",
        name: "EasyList",
        url: "https://easylist.to/easylist/easylist.txt",
        category: FilterCategory::Ad,
    },
    CommunityFilterListSpec {
        id: "easyprivacy",
        name: "EasyPrivacy",
        url: "https://easylist.to/easylist/easyprivacy.txt",
        category: FilterCategory::Tracker,
    },
    CommunityFilterListSpec {
        id: "ublock-filters",
        name: "uBlock Origin Filters",
        url: "https://raw.githubusercontent.com/uBlockOrigin/uAssets/master/filters/filters.txt",
        category: FilterCategory::Ad,
    },
    CommunityFilterListSpec {
        id: "ublock-quick-fixes",
        name: "uBlock Quick Fixes",
        url: "https://raw.githubusercontent.com/uBlockOrigin/uAssets/master/filters/quick-fixes.txt",
        category: FilterCategory::Ad,
    },
    CommunityFilterListSpec {
        id: "ublock-annoyances-cookies",
        name: "uBlock Annoyances & Cookie Notices",
        url: "https://raw.githubusercontent.com/uBlockOrigin/uAssets/master/filters/annoyances-cookies.txt",
        category: FilterCategory::Annoyance,
    },
    CommunityFilterListSpec {
        id: "ublock-badware",
        name: "uBlock Badware & URLHaus Malware",
        url: "https://raw.githubusercontent.com/uBlockOrigin/uAssets/master/filters/badware.txt",
        category: FilterCategory::Malware,
    },
    CommunityFilterListSpec {
        id: "urlhaus-malware",
        name: "URLHaus Malware Domains",
        url: "https://malware-filter.gitlab.io/malware-filter/urlhaus-filter-online.txt",
        category: FilterCategory::Malware,
    },
    CommunityFilterListSpec {
        id: "adguard-turkish",
        name: "AdGuard Turkish",
        url: "https://filters.adtidy.org/extension/ublock/filters/13.txt",
        category: FilterCategory::Ad,
    },
    CommunityFilterListSpec {
        id: "peter-lowe",
        name: "Peter Lowe's Ad & Tracking List",
        url: "https://pgl.yoyo.org/adservers/serverlist.php?hostformat=adblockplus&showintro=1&mimetype=plaintext",
        category: FilterCategory::Tracker,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub etag: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_modified: Option<String>,
}

#[derive(Debug, Clone)]
pub struct CategorizedRuleList {
    pub id: String,
    pub category: FilterCategory,
    pub content: String,
}

#[derive(Debug, Clone)]
pub struct FilterUpdateResult {
    pub extra_rules: Vec<String>,
    pub categorized_rules: Vec<CategorizedRuleList>,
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

/// Reads previously cached community filter lists from `cache_dir` (preserving categories).
pub fn read_cached_categorized_lists(
    cache_dir: &Path,
) -> (Vec<CategorizedRuleList>, Vec<FilterListStatus>) {
    let saved_meta: Vec<FilterListStatus> = fs::read_to_string(cache_dir.join("metadata.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();

    let mut lists = Vec::new();
    let mut statuses = Vec::with_capacity(COMMUNITY_FILTER_LISTS.len());

    for spec in COMMUNITY_FILTER_LISTS {
        let file_path = cache_dir.join(format!("{}.txt", spec.id));
        let prev = saved_meta.iter().find(|m| m.id == spec.id);

        match fs::read_to_string(&file_path) {
            Ok(content) if !content.trim().is_empty() => {
                let rule_count = count_active_rules(&content);
                let last_updated = prev
                    .map(|m| m.last_updated)
                    .filter(|&t| t > 0)
                    .unwrap_or_else(|| file_modified_millis(&file_path));
                lists.push(CategorizedRuleList {
                    id: spec.id.to_string(),
                    category: spec.category,
                    content,
                });
                statuses.push(FilterListStatus {
                    id: spec.id.to_string(),
                    name: spec.name.to_string(),
                    rule_count,
                    last_updated,
                    enabled: true,
                    etag: prev.and_then(|m| m.etag.clone()),
                    last_modified: prev.and_then(|m| m.last_modified.clone()),
                });
            }
            _ => {
                statuses.push(FilterListStatus {
                    id: spec.id.to_string(),
                    name: spec.name.to_string(),
                    rule_count: 0,
                    last_updated: 0,
                    enabled: true,
                    etag: None,
                    last_modified: None,
                });
            }
        }
    }

    (lists, statuses)
}

/// Backwards-compatible helper returning `(Vec<String>, Vec<FilterListStatus>)`.
pub fn read_cached_lists_from_disk(cache_dir: &Path) -> (Vec<String>, Vec<FilterListStatus>) {
    let (categorized, statuses) = read_cached_categorized_lists(cache_dir);
    let extra_rules = categorized.into_iter().map(|c| c.content).collect();
    (extra_rules, statuses)
}

/// Downloads fresh community filter lists synchronously (intended for a background thread),
/// enforcing a 15 MiB cap per list, conditional `ETag`/`If-Modified-Since` caching,
/// 20s read timeout, and collision-free atomic disk writes.
pub fn update_filter_lists_sync(cache_dir: &Path) -> FilterUpdateResult {
    let _ = fs::create_dir_all(cache_dir);

    let saved_meta: Vec<FilterListStatus> = fs::read_to_string(cache_dir.join("metadata.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();

    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(8))
        .timeout_read(Duration::from_secs(20))
        .timeout(Duration::from_secs(25))
        .user_agent("AetherBrowser/2.0")
        .build();

    let mut extra_rules = Vec::new();
    let mut categorized_rules = Vec::new();
    let mut statuses = Vec::with_capacity(COMMUNITY_FILTER_LISTS.len());
    let mut updated_count = 0usize;
    let mut failed_count = 0usize;
    let mut total_rules = 0usize;

    for spec in COMMUNITY_FILTER_LISTS {
        let file_path = cache_dir.join(format!("{}.txt", spec.id));
        let prev = saved_meta.iter().find(|m| m.id == spec.id);
        let has_cached_file = file_path.exists();

        let mut req = agent.get(spec.url);
        if has_cached_file {
            if let Some(etag) = prev.and_then(|m| m.etag.as_deref()) {
                req = req.set("If-None-Match", etag);
            }
            if let Some(lm) = prev.and_then(|m| m.last_modified.as_deref()) {
                req = req.set("If-Modified-Since", lm);
            }
        }

        match req.call() {
            Ok(resp) if resp.status() == 304 => {
                // 304 Not Modified — reuse cached copy and refresh timestamp
                if let Ok(cached) = fs::read_to_string(&file_path) {
                    let rule_count = count_active_rules(&cached);
                    let now = now_millis();
                    extra_rules.push(cached.clone());
                    categorized_rules.push(CategorizedRuleList {
                        id: spec.id.to_string(),
                        category: spec.category,
                        content: cached,
                    });
                    statuses.push(FilterListStatus {
                        id: spec.id.to_string(),
                        name: spec.name.to_string(),
                        rule_count,
                        last_updated: now,
                        enabled: true,
                        etag: prev.and_then(|m| m.etag.clone()),
                        last_modified: prev.and_then(|m| m.last_modified.clone()),
                    });
                    total_rules += rule_count;
                    updated_count += 1;
                    continue;
                }
                failed_count += 1;
            }
            Ok(resp) if (200..300).contains(&resp.status()) => {
                let etag = resp.header("ETag").map(String::from);
                let last_modified = resp.header("Last-Modified").map(String::from);

                // Enforce strict 15 MiB response size cap
                let content_len_ok = resp
                    .header("Content-Length")
                    .and_then(|s| s.parse::<u64>().ok())
                    .map(|len| len <= MAX_FILTER_LIST_BYTES)
                    .unwrap_or(true);

                if content_len_ok {
                    if let Some(body) = read_bounded_utf8(resp.into_reader(), MAX_FILTER_LIST_BYTES)
                    {
                        if body.len() > 64 {
                            let rule_count = count_active_rules(&body);
                            let now = now_millis();
                            let _ = write_atomic(&file_path, body.as_bytes());
                            extra_rules.push(body.clone());
                            categorized_rules.push(CategorizedRuleList {
                                id: spec.id.to_string(),
                                category: spec.category,
                                content: body,
                            });
                            statuses.push(FilterListStatus {
                                id: spec.id.to_string(),
                                name: spec.name.to_string(),
                                rule_count,
                                last_updated: now,
                                enabled: true,
                                etag,
                                last_modified,
                            });
                            total_rules += rule_count;
                            updated_count += 1;
                            continue;
                        }
                    }
                }
                failed_count += 1;
            }
            _ => {
                failed_count += 1;
            }
        }

        // Fallback to existing cached copy on any download failure / oversize response
        if let Ok(cached) = fs::read_to_string(&file_path) {
            let rule_count = count_active_rules(&cached);
            extra_rules.push(cached.clone());
            categorized_rules.push(CategorizedRuleList {
                id: spec.id.to_string(),
                category: spec.category,
                content: cached,
            });
            statuses.push(FilterListStatus {
                id: spec.id.to_string(),
                name: spec.name.to_string(),
                rule_count,
                last_updated: file_modified_millis(&file_path),
                enabled: true,
                etag: prev.and_then(|m| m.etag.clone()),
                last_modified: prev.and_then(|m| m.last_modified.clone()),
            });
            total_rules += rule_count;
        } else {
            statuses.push(FilterListStatus {
                id: spec.id.to_string(),
                name: spec.name.to_string(),
                rule_count: 0,
                last_updated: 0,
                enabled: true,
                etag: None,
                last_modified: None,
            });
        }
    }

    if let Ok(meta_json) = serde_json::to_string_pretty(&statuses) {
        let _ = write_atomic(&cache_dir.join("metadata.json"), meta_json.as_bytes());
    }

    FilterUpdateResult {
        extra_rules,
        categorized_rules,
        statuses,
        total_rules,
        updated_count,
        failed_count,
    }
}

/// Reads at most `max_bytes` from `reader` and returns `None` if the stream exceeds `max_bytes`.
pub(crate) fn read_bounded_utf8<R: Read>(reader: R, max_bytes: u64) -> Option<String> {
    let mut buf = Vec::new();
    let mut limited = reader.take(max_bytes.saturating_add(1));
    limited.read_to_end(&mut buf).ok()?;
    if buf.len() as u64 > max_bytes {
        return None;
    }
    String::from_utf8(buf).ok()
}

/// Atomically writes `data` to `target` using a unique PID + timestamp + counter temp filename.
pub(crate) fn write_atomic(target: &Path, data: &[u8]) -> std::io::Result<()> {
    let seq = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let ts = now_millis();
    let file_name = target
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("filter");
    let tmp_name = format!("{file_name}.{pid}.{ts}.{seq}.tmp");
    let tmp = target
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join(tmp_name);

    fs::write(&tmp, data)?;
    if fs::rename(&tmp, target).is_err() {
        let _ = fs::remove_file(target);
        if let Err(err) = fs::rename(&tmp, target) {
            let _ = fs::remove_file(&tmp);
            return Err(err);
        }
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
