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

mod fetch;
#[cfg(test)]
mod tests;
mod validation;

use std::fs;
use std::io::Read;
use std::path::Path;

use serde::{Deserialize, Serialize};

pub use self::fetch::{update_filter_lists_sync, update_filter_lists_with_proxy_sync};
pub use self::validation::validate_filter_url_https_public;

/// Maximum bytes accepted for any single downloaded filter list (15 MiB).
pub const MAX_FILTER_LIST_BYTES: u64 = 15 * 1024 * 1024;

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
    #[serde(rename = "updatedAt", alias = "lastUpdated")]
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
    pub is_trusted: bool,
}

#[derive(Debug, Clone)]
pub struct FilterUpdateResult {
    pub extra_rules: Vec<String>,
    pub statuses: Vec<FilterListStatus>,
    pub total_rules: usize,
    pub updated_count: usize,
    pub failed_count: usize,
    pub any_changed: bool,
    pub errors: Vec<String>,
}

impl FilterUpdateResult {
    /// Consumes this update result and converts `extra_rules` into `CategorizedRuleList`s
    /// without duplicating rule strings in memory.
    pub fn into_categorized_rules(self) -> Vec<CategorizedRuleList> {
        let mut active_statuses = self
            .statuses
            .into_iter()
            .filter(|s| s.enabled && s.rule_count > 0);
        self.extra_rules
            .into_iter()
            .enumerate()
            .map(|(idx, content)| {
                let id = active_statuses
                    .next()
                    .map(|s| s.id)
                    .unwrap_or_else(|| format!("extra-{idx}"));
                let category = crate::snapshot::category_for_list_id(&id);
                let is_trusted =
                    !id.starts_with("custom-") && COMMUNITY_FILTER_LISTS.iter().any(|s| s.id == id);
                CategorizedRuleList {
                    id,
                    category,
                    content,
                    is_trusted,
                }
            })
            .collect()
    }
}

/// Counts active filter rules in an ABP/uBO filter list text (ignoring comments & blank lines).
pub fn count_active_rules(list_text: &str) -> usize {
    list_text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('!') && !line.starts_with('['))
        .count()
}

pub(crate) fn fnv1a_64(s: &str) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for &b in s.as_bytes() {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

/// Returns a deterministic safe filename/status ID for a custom filter list URL.
pub fn custom_list_id_for_url(url: &str) -> String {
    let norm = url.trim();
    format!("custom-{:016x}", fnv1a_64(norm))
}

/// Returns `true` if `id` strictly matches `custom-[0-9a-f]{16}`.
pub fn is_valid_custom_list_id(id: &str) -> bool {
    let Some(hex) = id.strip_prefix("custom-") else {
        return false;
    };
    hex.len() == 16 && hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CustomFilterListEntry {
    pub id: String,
    pub name: String,
    pub url: String,
}

pub(super) fn read_custom_entries(cache_dir: &Path) -> Vec<CustomFilterListEntry> {
    let mut entries: Vec<CustomFilterListEntry> =
        fs::read_to_string(cache_dir.join("custom_lists.json"))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
    entries.retain(|e| {
        is_valid_custom_list_id(&e.id) && validate_filter_url_https_public(&e.url).is_ok()
    });
    entries
}

/// Returns all cache filenames inspected by `read_cached_categorized_lists_with_disabled`
/// so snapshot warm-boot validation can stat them without reading or hashing `.txt` bodies.
pub(crate) fn cached_metadata_filenames(cache_dir: &Path) -> Vec<String> {
    let custom_entries = read_custom_entries(cache_dir);
    let mut names = Vec::with_capacity(2 + COMMUNITY_FILTER_LISTS.len() + custom_entries.len());
    names.push("metadata.json".to_string());
    names.push("custom_lists.json".to_string());
    for spec in COMMUNITY_FILTER_LISTS {
        names.push(format!("{}.txt", spec.id));
    }
    for custom in custom_entries {
        names.push(format!("{}.txt", custom.id));
    }
    names
}

fn save_custom_entries(cache_dir: &Path, entries: &[CustomFilterListEntry]) -> std::io::Result<()> {
    fs::create_dir_all(cache_dir)?;
    let raw = serde_json::to_string_pretty(entries)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    write_atomic(&cache_dir.join("custom_lists.json"), raw.as_bytes())
}

/// Validates and registers a custom public HTTPS filter list URL on disk (`custom_lists.json`).
pub fn register_custom_filter_url(
    cache_dir: &Path,
    raw_url: &str,
) -> Result<CustomFilterListEntry, String> {
    let parsed = validate_filter_url_https_public(raw_url)?;
    let trimmed = raw_url.trim();
    let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();
    let id = custom_list_id_for_url(trimmed);
    let name = format!("Custom: {host}");
    let entry = CustomFilterListEntry {
        id: id.clone(),
        name,
        url: trimmed.to_string(),
    };
    let mut entries = read_custom_entries(cache_dir);
    if !entries.iter().any(|e| e.id == id) {
        entries.push(entry.clone());
        save_custom_entries(cache_dir, &entries)
            .map_err(|e| format!("Failed saving custom filter list index: {e}"))?;
    }
    Ok(entry)
}

/// Removes a registered custom filter list URL and deletes its cached rule file.
pub fn unregister_custom_filter_url(cache_dir: &Path, raw_url: &str) -> bool {
    let trimmed = raw_url.trim();
    let id = custom_list_id_for_url(trimmed);
    let mut entries = read_custom_entries(cache_dir);
    let before = entries.len();
    entries.retain(|e| e.id != id && e.url != trimmed);
    let removed = entries.len() < before;
    if removed {
        if let Err(err) = save_custom_entries(cache_dir, &entries) {
            eprintln!(
                "[aether-shield] warning: failed saving custom filter index at '{}': {err}",
                cache_dir.display()
            );
        }
    }
    let rule_path = cache_dir.join(format!("{id}.txt"));
    if let Err(err) = fs::remove_file(&rule_path) {
        if err.kind() != std::io::ErrorKind::NotFound {
            eprintln!(
                "[aether-shield] warning: failed removing cached filter list '{}': {err}",
                rule_path.display()
            );
        }
    }
    let mut meta: Vec<FilterListStatus> = fs::read_to_string(cache_dir.join("metadata.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    let meta_before = meta.len();
    meta.retain(|m| m.id != id);
    if meta.len() < meta_before || removed {
        if let Err(err) = save_filter_list_metadata(cache_dir, &meta) {
            eprintln!(
                "[aether-shield] warning: failed saving filter list metadata at '{}': {err}",
                cache_dir.join("metadata.json").display()
            );
        }
    }
    removed || meta.len() < meta_before
}

/// Reads previously cached community + custom filter lists from `cache_dir` (preserving categories).
pub fn read_cached_categorized_lists(
    cache_dir: &Path,
) -> (Vec<CategorizedRuleList>, Vec<FilterListStatus>) {
    read_cached_categorized_lists_with_disabled(cache_dir, &[])
}

/// Reads cached community + custom filter lists from `cache_dir`, unifying `metadata.json`
/// `enabled` flags with `ShieldConfig.disabled_filter_lists`.
pub fn read_cached_categorized_lists_with_disabled(
    cache_dir: &Path,
    disabled_ids: &[String],
) -> (Vec<CategorizedRuleList>, Vec<FilterListStatus>) {
    let saved_meta: Vec<FilterListStatus> = fs::read_to_string(cache_dir.join("metadata.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    let custom_entries = read_custom_entries(cache_dir);

    let mut lists = Vec::new();
    let mut statuses = Vec::with_capacity(COMMUNITY_FILTER_LISTS.len() + custom_entries.len());

    let mut push_entry = |id: &str, name: &str, category: FilterCategory, is_trusted: bool| {
        let file_path = cache_dir.join(format!("{id}.txt"));
        let prev = saved_meta.iter().find(|m| m.id == id);
        let enabled =
            prev.map(|m| m.enabled).unwrap_or(true) && !disabled_ids.iter().any(|d| d == id);

        match fs::read(&file_path) {
            Ok(bytes) => {
                let content = match String::from_utf8(bytes) {
                    Ok(s) => s,
                    Err(e) => String::from_utf8_lossy(e.as_bytes()).into_owned(),
                };
                if !content.trim().is_empty() {
                    let rule_count = count_active_rules(&content);
                    let last_updated = prev
                        .map(|m| m.last_updated)
                        .filter(|&t| t > 0)
                        .unwrap_or_else(|| file_modified_millis(&file_path));
                    if enabled && rule_count > 0 {
                        lists.push(CategorizedRuleList {
                            id: id.to_string(),
                            category,
                            content,
                            is_trusted,
                        });
                    }
                    statuses.push(FilterListStatus {
                        id: id.to_string(),
                        name: name.to_string(),
                        rule_count,
                        last_updated,
                        enabled,
                        etag: prev.and_then(|m| m.etag.clone()),
                        last_modified: prev.and_then(|m| m.last_modified.clone()),
                    });
                } else {
                    statuses.push(FilterListStatus {
                        id: id.to_string(),
                        name: name.to_string(),
                        rule_count: 0,
                        last_updated: prev.map(|m| m.last_updated).unwrap_or(0),
                        enabled,
                        etag: None,
                        last_modified: None,
                    });
                }
            }
            Err(_) => {
                statuses.push(FilterListStatus {
                    id: id.to_string(),
                    name: name.to_string(),
                    rule_count: 0,
                    last_updated: prev.map(|m| m.last_updated).unwrap_or(0),
                    enabled,
                    etag: None,
                    last_modified: None,
                });
            }
        }
    };

    for spec in COMMUNITY_FILTER_LISTS {
        push_entry(spec.id, spec.name, spec.category, true);
    }
    for custom in &custom_entries {
        push_entry(&custom.id, &custom.name, FilterCategory::Ad, false);
    }

    (lists, statuses)
}

/// Synchronizes `metadata.json` `enabled` flags with `disabled_ids` (`ShieldConfig.disabled_filter_lists`).
pub fn sync_disabled_filter_lists(
    cache_dir: &Path,
    disabled_ids: &[String],
) -> std::io::Result<Vec<FilterListStatus>> {
    let (_, mut statuses) = read_cached_categorized_lists(cache_dir);
    for status in &mut statuses {
        status.enabled = !disabled_ids.iter().any(|d| d == &status.id);
    }
    save_filter_list_metadata(cache_dir, &statuses)?;
    Ok(statuses)
}

/// Persists filter list metadata statuses atomically, propagating any I/O error.
pub fn save_filter_list_metadata(
    cache_dir: &Path,
    statuses: &[FilterListStatus],
) -> std::io::Result<()> {
    fs::create_dir_all(cache_dir)?;
    let meta_json = serde_json::to_string_pretty(statuses)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    write_atomic(&cache_dir.join("metadata.json"), meta_json.as_bytes())
}

/// Updates and persists the `enabled` flag for a filter list ID in `metadata.json`.
pub fn set_filter_list_enabled(
    cache_dir: &Path,
    id: &str,
    enabled: bool,
) -> std::io::Result<Vec<FilterListStatus>> {
    let (_, mut statuses) = read_cached_categorized_lists(cache_dir);
    for status in &mut statuses {
        if status.id == id {
            status.enabled = enabled;
        }
    }
    save_filter_list_metadata(cache_dir, &statuses)?;
    Ok(statuses)
}

/// Backwards-compatible helper returning `(Vec<String>, Vec<FilterListStatus>)`.
pub fn read_cached_lists_from_disk(cache_dir: &Path) -> (Vec<String>, Vec<FilterListStatus>) {
    let (categorized, statuses) = read_cached_categorized_lists(cache_dir);
    let extra_rules = categorized.into_iter().map(|c| c.content).collect();
    (extra_rules, statuses)
}

/// Reads at most `max_bytes` from `reader` and returns `None` if the stream exceeds `max_bytes`.
/// Falls back to lossy UTF-8 decoding so ISO-8859-1 comment lines in filter lists are accepted.
pub(crate) fn read_bounded_utf8<R: Read>(reader: R, max_bytes: u64) -> Option<String> {
    let mut buf = Vec::new();
    let mut limited = reader.take(max_bytes.saturating_add(1));
    limited.read_to_end(&mut buf).ok()?;
    if buf.len() as u64 > max_bytes {
        return None;
    }
    match String::from_utf8(buf) {
        Ok(s) => Some(s),
        Err(e) => Some(String::from_utf8_lossy(e.as_bytes()).into_owned()),
    }
}

/// Atomically writes `data` to `target` via a synced temp file and OS atomic replace (`MoveFileExW` on Windows).
pub(crate) fn write_atomic(target: &Path, data: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = target.parent().filter(|p| !p.as_os_str().is_empty()) {
        if !parent.is_dir() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("parent directory does not exist: {}", parent.display()),
            ));
        }
    }
    aether_core::storage::write_bytes_atomic(target, data)
}

pub(super) fn file_modified_millis(path: &Path) -> u64 {
    fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}
