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
use std::net::{SocketAddr, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use aether_core::models::now_millis;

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

fn read_custom_entries(cache_dir: &Path) -> Vec<CustomFilterListEntry> {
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

/// Maximum redirect hops allowed when downloading a filter list.
const MAX_REDIRECT_HOPS: usize = 5;

/// Strictly validates a filter list URL as public `https://` with no userinfo,
/// non-zero port, and non-local/non-single-label host.
pub fn validate_filter_url_https_public(raw_url: &str) -> Result<url::Url, String> {
    let trimmed = raw_url.trim();
    if trimmed.is_empty()
        || trimmed
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || c == '"' || c == '\'')
    {
        return Err("Filter URL contains whitespace, quotes, or control characters".into());
    }
    let parsed = url::Url::parse(trimmed).map_err(|e| format!("Invalid URL: {e}"))?;
    if !parsed.scheme().eq_ignore_ascii_case("https") {
        return Err("Filter lists must use https://".into());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("Filter URLs must not contain embedded credentials".into());
    }
    if parsed.port() == Some(0) {
        return Err("Filter URL port cannot be 0".into());
    }
    let Some(host) = parsed
        .host_str()
        .filter(|h| !h.is_empty())
        .map(str::to_ascii_lowercase)
    else {
        return Err("Filter URL must include a host".into());
    };
    let bare_host = host.trim_matches(['[', ']']).trim_end_matches('.');
    if crate::is_local_host(bare_host)
        || (bare_host.parse::<std::net::IpAddr>().is_err() && !bare_host.contains('.'))
    {
        return Err("Private, single-label, or loopback filter URLs are blocked".into());
    }
    Ok(parsed)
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
        let _ = save_custom_entries(cache_dir, &entries);
    }
    let _ = fs::remove_file(cache_dir.join(format!("{id}.txt")));
    let mut meta: Vec<FilterListStatus> = fs::read_to_string(cache_dir.join("metadata.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    let meta_before = meta.len();
    meta.retain(|m| m.id != id);
    if meta.len() < meta_before || removed {
        let _ = save_filter_list_metadata(cache_dir, &meta);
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

struct OwnedFilterListSpec {
    id: String,
    name: String,
    url: String,
}

enum ListOutcome {
    Downloaded { content: String },
    Cached { file_path: PathBuf },
    Missing,
}

struct SingleFetchResult {
    status: FilterListStatus,
    outcome: ListOutcome,
    total_rules: usize,
    updated: bool,
    failed: bool,
    changed: bool,
    errors: Vec<String>,
}

fn cached_rule_count(prev: Option<&FilterListStatus>, file_path: &Path) -> usize {
    if let Some(count) = prev.map(|m| m.rule_count).filter(|&c| c > 0) {
        return count;
    }
    fs::read_to_string(file_path)
        .ok()
        .map(|s| count_active_rules(&s))
        .unwrap_or(0)
}

/// Downloads fresh community filter lists synchronously (intended for a background thread),
/// enforcing a 15 MiB cap per list, conditional `ETag`/`If-Modified-Since` caching,
/// 20s read timeout, and collision-free atomic disk writes.
pub fn update_filter_lists_sync(cache_dir: &Path) -> FilterUpdateResult {
    update_filter_lists_with_proxy_sync(cache_dir, None)
}

/// Downloads fresh community + registered custom filter lists synchronously (with bounded 4-worker concurrency),
/// optionally routing through `proxy_url` so Tor mode never leaks filter updates over clearnet.
pub fn update_filter_lists_with_proxy_sync(
    cache_dir: &Path,
    proxy_url: Option<&str>,
) -> FilterUpdateResult {
    let mut owned: Vec<OwnedFilterListSpec> = COMMUNITY_FILTER_LISTS
        .iter()
        .map(|s| OwnedFilterListSpec {
            id: s.id.to_string(),
            name: s.name.to_string(),
            url: s.url.to_string(),
        })
        .collect();
    for custom in read_custom_entries(cache_dir) {
        owned.push(OwnedFilterListSpec {
            id: custom.id,
            name: custom.name,
            url: custom.url,
        });
    }
    update_owned_specs_with_proxy(cache_dir, &owned, proxy_url)
}

#[derive(Debug, Clone)]
struct SsrfSafeShieldResolver {
    allowed_proxy: Option<(String, u16)>,
}

impl SsrfSafeShieldResolver {
    fn from_proxy_url(proxy_url: Option<&str>) -> Self {
        let allowed_proxy = proxy_url
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .and_then(extract_proxy_host_port);
        Self { allowed_proxy }
    }
}

fn parse_netloc_host_port(netloc: &str) -> Option<(String, u16)> {
    let trimmed = netloc.trim();
    let (host, port_str) = trimmed.rsplit_once(':')?;
    let port: u16 = port_str.parse().ok()?;
    let bare_host = host
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if bare_host.is_empty() {
        return None;
    }
    Some((bare_host, port))
}

fn extract_proxy_host_port(raw_proxy: &str) -> Option<(String, u16)> {
    let parsed = url::Url::parse(raw_proxy)
        .or_else(|_| url::Url::parse(&format!("http://{raw_proxy}")))
        .ok()?;
    let host = parsed
        .host_str()?
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim_end_matches('.')
        .to_ascii_lowercase();
    let port = parsed.port_or_known_default().unwrap_or(8080);
    Some((host, port))
}

impl ureq::Resolver for SsrfSafeShieldResolver {
    fn resolve(&self, netloc: &str) -> std::io::Result<Vec<SocketAddr>> {
        let addrs: Vec<SocketAddr> = netloc.to_socket_addrs()?.collect();
        if addrs.is_empty() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::AddrNotAvailable,
                "DNS resolution returned no socket addresses",
            ));
        }
        let is_configured_proxy = self.allowed_proxy.as_ref().is_some_and(|(ph, pp)| {
            parse_netloc_host_port(netloc).is_some_and(|(h, p)| h == *ph && p == *pp)
        });
        if !is_configured_proxy {
            for addr in &addrs {
                if crate::is_private_or_local_ip(addr.ip()) {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::PermissionDenied,
                        format!(
                            "SSRF protection blocked private/local resolved IP: {}",
                            addr.ip()
                        ),
                    ));
                }
            }
        }
        Ok(addrs)
    }
}

#[cfg(test)]
pub(crate) fn update_filter_lists_from_specs_allow_local_for_test(
    cache_dir: &Path,
    specs: &[CommunityFilterListSpec],
) -> FilterUpdateResult {
    let owned: Vec<OwnedFilterListSpec> = specs
        .iter()
        .map(|s| OwnedFilterListSpec {
            id: s.id.to_string(),
            name: s.name.to_string(),
            url: s.url.to_string(),
        })
        .collect();
    update_owned_specs_inner(cache_dir, &owned, None, false)
}

#[cfg(test)]
pub(crate) fn update_filter_lists_from_specs(
    cache_dir: &Path,
    specs: &[CommunityFilterListSpec],
) -> FilterUpdateResult {
    update_filter_lists_from_specs_with_proxy(cache_dir, specs, None)
}

#[cfg(test)]
pub(crate) fn update_filter_lists_from_specs_with_proxy(
    cache_dir: &Path,
    specs: &[CommunityFilterListSpec],
    proxy_url: Option<&str>,
) -> FilterUpdateResult {
    let owned: Vec<OwnedFilterListSpec> = specs
        .iter()
        .map(|s| OwnedFilterListSpec {
            id: s.id.to_string(),
            name: s.name.to_string(),
            url: s.url.to_string(),
        })
        .collect();
    update_owned_specs_with_proxy(cache_dir, &owned, proxy_url)
}

/// Validates a proxied target URL statically without issuing any local OS DNS lookup
/// (prevents clearnet DNS leaks in Tor/proxy mode). Relies on static IP/host validation and
/// `X-Aether-No-Lan: 1` enforcement inside the proxy.
fn validate_proxied_target_without_dns(raw_url: &str) -> Result<(), String> {
    let parsed = url::Url::parse(raw_url).map_err(|e| format!("Invalid URL: {e}"))?;
    let Some(host) = parsed.host_str().filter(|h| !h.is_empty()) else {
        return Err("Filter URL missing host".into());
    };
    let bare_host = host
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if let Ok(ip) = bare_host.parse::<std::net::IpAddr>() {
        if crate::is_private_or_local_ip(ip) {
            return Err(format!(
                "SSRF protection blocked private/local target IP: {ip}"
            ));
        }
        return Ok(());
    }
    if crate::is_local_host(&bare_host) {
        return Err(format!(
            "SSRF protection blocked private/local host: {bare_host}"
        ));
    }
    Ok(())
}

fn fetch_single_spec(
    agent: &ureq::Agent,
    cache_dir: &Path,
    spec: &OwnedFilterListSpec,
    prev: Option<&FilterListStatus>,
    check_proxied_dns: bool,
) -> SingleFetchResult {
    let mut local_errors = Vec::new();
    let file_path = cache_dir.join(format!("{}.txt", spec.id));
    let enabled = prev.map(|m| m.enabled).unwrap_or(true);
    let has_cached_file = file_path.is_file();

    if !enabled {
        let rule_count = if has_cached_file {
            cached_rule_count(prev, &file_path)
        } else {
            0
        };
        return SingleFetchResult {
            status: FilterListStatus {
                id: spec.id.clone(),
                name: spec.name.clone(),
                rule_count,
                last_updated: prev.map(|m| m.last_updated).unwrap_or(0),
                enabled: false,
                etag: prev.and_then(|m| m.etag.clone()),
                last_modified: prev.and_then(|m| m.last_modified.clone()),
            },
            outcome: ListOutcome::Missing,
            total_rules: 0,
            updated: false,
            failed: false,
            changed: false,
            errors: local_errors,
        };
    }

    if spec.id.starts_with("custom-") {
        if let Err(err) = validate_filter_url_https_public(&spec.url) {
            local_errors.push(format!("Blocked custom filter URL {}: {err}", spec.id));
            return cached_or_missing_failure(
                spec,
                prev,
                &file_path,
                has_cached_file,
                enabled,
                local_errors,
            );
        }
    }

    let mut current_url = spec.url.clone();
    let mut hops = 0usize;
    let outcome_resp = loop {
        if check_proxied_dns {
            if spec.id.starts_with("custom-") {
                if let Err(reason) = validate_filter_url_https_public(&current_url) {
                    break Err(format!(
                        "Blocked filter list {} via proxy: {reason}",
                        spec.id
                    ));
                }
            } else if let Err(reason) = validate_proxied_target_without_dns(&current_url) {
                break Err(format!(
                    "Blocked filter list {} via proxy: {reason}",
                    spec.id
                ));
            }
        }
        let mut req = agent
            .get(&current_url)
            .set("Accept-Encoding", "gzip")
            .set("X-Aether-No-Lan", "1");
        if hops == 0 && has_cached_file {
            if let Some(etag) = prev.and_then(|m| m.etag.as_deref()) {
                req = req.set("If-None-Match", etag);
            }
            if let Some(lm) = prev.and_then(|m| m.last_modified.as_deref()) {
                req = req.set("If-Modified-Since", lm);
            }
        }
        match req.call() {
            Ok(resp) if matches!(resp.status(), 301 | 302 | 303 | 307 | 308) => {
                if hops >= MAX_REDIRECT_HOPS {
                    break Err(format!(
                        "Filter list {} exceeded maximum redirects ({MAX_REDIRECT_HOPS})",
                        spec.id
                    ));
                }
                let Some(location) = resp
                    .header("Location")
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                else {
                    break Err(format!(
                        "Filter list {} returned redirect {} without Location header",
                        spec.id,
                        resp.status()
                    ));
                };
                let next_url = match url::Url::parse(&current_url).and_then(|b| b.join(location)) {
                    Ok(u) => u.to_string(),
                    Err(err) => {
                        break Err(format!(
                            "Filter list {} returned invalid redirect URL '{location}': {err}",
                            spec.id
                        ));
                    }
                };
                if let Err(reason) = validate_filter_url_https_public(&next_url) {
                    break Err(format!(
                        "Blocked redirect target for filter list {}: {reason}",
                        spec.id
                    ));
                }
                current_url = next_url;
                hops += 1;
            }
            Ok(resp) => break Ok(resp),
            Err(err) => break Err(format!("Failed to download filter list {}: {err}", spec.id)),
        }
    };

    match outcome_resp {
        Ok(resp) if resp.status() == 304 => {
            if has_cached_file {
                let rule_count = cached_rule_count(prev, &file_path);
                let now = now_millis();
                return SingleFetchResult {
                    status: FilterListStatus {
                        id: spec.id.clone(),
                        name: spec.name.clone(),
                        rule_count,
                        last_updated: now,
                        enabled,
                        etag: prev.and_then(|m| m.etag.clone()),
                        last_modified: prev.and_then(|m| m.last_modified.clone()),
                    },
                    outcome: ListOutcome::Cached { file_path },
                    total_rules: rule_count,
                    updated: true,
                    failed: false,
                    changed: false,
                    errors: local_errors,
                };
            }
        }
        Ok(resp) if (200..300).contains(&resp.status()) => {
            let etag = resp.header("ETag").map(String::from);
            let last_modified = resp.header("Last-Modified").map(String::from);

            let content_len_ok = resp
                .header("Content-Length")
                .and_then(|s| s.parse::<u64>().ok())
                .map(|len| len <= MAX_FILTER_LIST_BYTES)
                .unwrap_or(true);

            if content_len_ok {
                if let Some(body) = read_bounded_utf8(resp.into_reader(), MAX_FILTER_LIST_BYTES) {
                    if !body.trim().is_empty() {
                        match write_atomic(&file_path, body.as_bytes()) {
                            Ok(()) => {
                                let rule_count = count_active_rules(&body);
                                let now = now_millis();
                                return SingleFetchResult {
                                    status: FilterListStatus {
                                        id: spec.id.clone(),
                                        name: spec.name.clone(),
                                        rule_count,
                                        last_updated: now,
                                        enabled,
                                        etag,
                                        last_modified,
                                    },
                                    outcome: ListOutcome::Downloaded { content: body },
                                    total_rules: rule_count,
                                    updated: true,
                                    failed: false,
                                    changed: true,
                                    errors: local_errors,
                                };
                            }
                            Err(err) => {
                                local_errors.push(format!(
                                    "Failed to write filter list {}: {err}",
                                    file_path.display()
                                ));
                            }
                        }
                    } else {
                        local_errors.push(format!(
                            "Filter list {} response too short ({} bytes)",
                            spec.id,
                            body.len()
                        ));
                    }
                } else {
                    local_errors.push(format!(
                        "Filter list {} exceeded 15 MiB limit or invalid UTF-8",
                        spec.id
                    ));
                }
            } else {
                local_errors.push(format!(
                    "Filter list {} Content-Length exceeds 15 MiB limit",
                    spec.id
                ));
            }
        }
        Ok(resp) => {
            local_errors.push(format!(
                "Filter list {} returned HTTP {}",
                spec.id,
                resp.status()
            ));
        }
        Err(msg) => {
            local_errors.push(msg);
        }
    }

    cached_or_missing_failure(
        spec,
        prev,
        &file_path,
        has_cached_file,
        enabled,
        local_errors,
    )
}

fn cached_or_missing_failure(
    spec: &OwnedFilterListSpec,
    prev: Option<&FilterListStatus>,
    file_path: &Path,
    has_cached_file: bool,
    enabled: bool,
    local_errors: Vec<String>,
) -> SingleFetchResult {
    if has_cached_file {
        let rule_count = cached_rule_count(prev, file_path);
        SingleFetchResult {
            status: FilterListStatus {
                id: spec.id.clone(),
                name: spec.name.clone(),
                rule_count,
                last_updated: file_modified_millis(file_path),
                enabled,
                etag: prev.and_then(|m| m.etag.clone()),
                last_modified: prev.and_then(|m| m.last_modified.clone()),
            },
            outcome: ListOutcome::Cached {
                file_path: file_path.to_path_buf(),
            },
            total_rules: rule_count,
            updated: false,
            failed: true,
            changed: false,
            errors: local_errors,
        }
    } else {
        SingleFetchResult {
            status: FilterListStatus {
                id: spec.id.clone(),
                name: spec.name.clone(),
                rule_count: 0,
                last_updated: 0,
                enabled,
                etag: None,
                last_modified: None,
            },
            outcome: ListOutcome::Missing,
            total_rules: 0,
            updated: false,
            failed: true,
            changed: false,
            errors: local_errors,
        }
    }
}

fn update_owned_specs_with_proxy(
    cache_dir: &Path,
    specs: &[OwnedFilterListSpec],
    proxy_url: Option<&str>,
) -> FilterUpdateResult {
    update_owned_specs_inner(cache_dir, specs, proxy_url, true)
}

fn update_owned_specs_inner(
    cache_dir: &Path,
    specs: &[OwnedFilterListSpec],
    proxy_url: Option<&str>,
    enforce_ssrf_resolver: bool,
) -> FilterUpdateResult {
    let mut errors = Vec::new();
    if let Err(err) = fs::create_dir_all(cache_dir) {
        errors.push(format!(
            "Failed to create filter cache directory {}: {err}",
            cache_dir.display()
        ));
        return FilterUpdateResult {
            extra_rules: Vec::new(),
            statuses: Vec::new(),
            total_rules: 0,
            updated_count: 0,
            failed_count: specs.len(),
            any_changed: false,
            errors,
        };
    }

    let saved_meta: Vec<FilterListStatus> = fs::read_to_string(cache_dir.join("metadata.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();

    let mut agent_builder = ureq::AgentBuilder::new()
        .redirects(0)
        .timeout_connect(Duration::from_secs(8))
        .timeout_read(Duration::from_secs(20))
        .timeout(Duration::from_secs(25))
        .user_agent("AetherBrowser/2.0");

    if enforce_ssrf_resolver {
        agent_builder = agent_builder.resolver(SsrfSafeShieldResolver::from_proxy_url(proxy_url));
    }

    if let Some(raw_proxy) = proxy_url.map(str::trim).filter(|s| !s.is_empty()) {
        match ureq::Proxy::new(raw_proxy) {
            Ok(proxy) => {
                agent_builder = agent_builder.proxy(proxy);
            }
            Err(err) => {
                // Fail closed: NEVER fall back to direct clearnet when a proxy URL is invalid.
                errors.push(format!(
                    "Invalid filter updater proxy URL '{raw_proxy}': {err}"
                ));
                let statuses = specs
                    .iter()
                    .map(|spec| {
                        let prev = saved_meta.iter().find(|m| m.id == spec.id);
                        FilterListStatus {
                            id: spec.id.clone(),
                            name: spec.name.clone(),
                            rule_count: prev.map(|m| m.rule_count).unwrap_or(0),
                            last_updated: prev.map(|m| m.last_updated).unwrap_or(0),
                            enabled: prev.map(|m| m.enabled).unwrap_or(true),
                            etag: prev.and_then(|m| m.etag.clone()),
                            last_modified: prev.and_then(|m| m.last_modified.clone()),
                        }
                    })
                    .collect();
                return FilterUpdateResult {
                    extra_rules: Vec::new(),
                    statuses,
                    total_rules: 0,
                    updated_count: 0,
                    failed_count: specs.len(),
                    any_changed: false,
                    errors,
                };
            }
        }
    }

    let check_proxied_dns =
        enforce_ssrf_resolver && proxy_url.map(str::trim).is_some_and(|s| !s.is_empty());
    let agent = agent_builder.build();
    let next_idx = std::sync::atomic::AtomicUsize::new(0);
    let results_mutex = std::sync::Mutex::new(Vec::<(usize, SingleFetchResult)>::with_capacity(
        specs.len(),
    ));
    let worker_count = specs.len().clamp(1, 4);

    std::thread::scope(|scope| {
        for _ in 0..worker_count {
            scope.spawn(|| loop {
                let idx = next_idx.fetch_add(1, Ordering::Relaxed);
                if idx >= specs.len() {
                    break;
                }
                let spec = &specs[idx];
                let prev = saved_meta.iter().find(|m| m.id == spec.id);
                let res = fetch_single_spec(&agent, cache_dir, spec, prev, check_proxied_dns);
                if let Ok(mut guard) = results_mutex.lock() {
                    guard.push((idx, res));
                }
            });
        }
    });

    let mut indexed = results_mutex.into_inner().unwrap_or_default();
    indexed.sort_by_key(|(idx, _)| *idx);

    let mut outcomes = Vec::with_capacity(specs.len());
    let mut statuses = Vec::with_capacity(specs.len());
    let mut updated_count = 0usize;
    let mut failed_count = 0usize;
    let mut total_rules = 0usize;
    let mut any_changed = false;

    for (_, item) in indexed {
        statuses.push(item.status);
        outcomes.push(item.outcome);
        total_rules += item.total_rules;
        if item.updated {
            updated_count += 1;
        }
        if item.failed {
            failed_count += 1;
        }
        if item.changed {
            any_changed = true;
        }
        errors.extend(item.errors);
    }

    let mut extra_rules = Vec::new();
    if any_changed {
        for (status, outcome) in statuses.iter_mut().zip(outcomes) {
            if !status.enabled || status.rule_count == 0 {
                continue;
            }
            match outcome {
                ListOutcome::Downloaded { content } => {
                    extra_rules.push(content);
                }
                ListOutcome::Cached { file_path } => {
                    if let Ok(cached) = fs::read_to_string(&file_path) {
                        extra_rules.push(cached);
                    } else {
                        status.rule_count = 0;
                    }
                }
                ListOutcome::Missing => {
                    status.rule_count = 0;
                }
            }
        }
        total_rules = statuses
            .iter()
            .filter(|s| s.enabled)
            .map(|s| s.rule_count)
            .sum();
    }

    if let Err(err) = save_filter_list_metadata(cache_dir, &statuses) {
        errors.push(format!("Failed to persist filter metadata.json: {err}"));
    }

    FilterUpdateResult {
        extra_rules,
        statuses,
        total_rules,
        updated_count,
        failed_count,
        any_changed,
        errors,
    }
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

fn file_modified_millis(path: &Path) -> u64 {
    fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::net::TcpListener;
    use std::sync::{
        atomic::{AtomicBool, Ordering as AtomicOrdering},
        Arc,
    };

    fn spawn_mock_filter_server(
        not_modified_list_a: Arc<AtomicBool>,
        not_modified_list_b: Arc<AtomicBool>,
        requests_to_handle: usize,
    ) -> (String, std::thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = std::thread::spawn(move || {
            for _ in 0..requests_to_handle {
                let (mut stream, _) = listener.accept().unwrap();
                let mut buf = [0u8; 2048];
                let n = stream.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let first_line = req.lines().next().unwrap_or("");
                let is_b = first_line.contains("/b.txt");
                let return_304 = if is_b {
                    not_modified_list_b.load(AtomicOrdering::SeqCst)
                } else {
                    not_modified_list_a.load(AtomicOrdering::SeqCst)
                };

                if return_304 {
                    let resp = "HTTP/1.1 304 Not Modified\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                    let _ = stream.write_all(resp.as_bytes());
                } else {
                    let body = if is_b {
                        "! List B\n||tracker-b.example^\n||tracker-b2.example^\n! padding to exceed sixty four bytes threshold cleanly\n"
                    } else {
                        "! List A\n||ad-a.example^\n! padding to exceed sixty four bytes threshold cleanly for test\n"
                    };
                    let etag = if is_b { "\"b-v1\"" } else { "\"a-v1\"" };
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nETag: {etag}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = stream.write_all(resp.as_bytes());
                }
            }
        });
        (format!("http://{addr}"), handle)
    }

    #[test]
    fn tracks_any_changed_and_skips_reload_when_all_304() {
        let dir = std::env::temp_dir().join(format!(
            "aether-updater-304-{}",
            aether_core::models::now_millis()
        ));
        fs::create_dir_all(&dir).unwrap();

        let nm_a = Arc::new(AtomicBool::new(false));
        let nm_b = Arc::new(AtomicBool::new(false));
        // 3 runs x 2 lists = 6 requests
        let (base_url, handle) = spawn_mock_filter_server(nm_a.clone(), nm_b.clone(), 6);

        let url_a: &'static str = Box::leak(format!("{base_url}/a.txt").into_boxed_str());
        let url_b: &'static str = Box::leak(format!("{base_url}/b.txt").into_boxed_str());
        let specs = [
            CommunityFilterListSpec {
                id: "list-a",
                name: "List A",
                url: url_a,
                category: FilterCategory::Ad,
            },
            CommunityFilterListSpec {
                id: "list-b",
                name: "List B",
                url: url_b,
                category: FilterCategory::Tracker,
            },
        ];

        // 1. Initial 200 OK download: any_changed == true, rules populated
        let res1 = update_filter_lists_from_specs_allow_local_for_test(&dir, &specs);
        assert!(res1.any_changed);
        assert_eq!(res1.updated_count, 2);
        assert_eq!(res1.failed_count, 0);
        assert_eq!(res1.total_rules, 3);
        assert_eq!(res1.extra_rules.len(), 2);
        let cat1 = res1.into_categorized_rules();
        assert_eq!(cat1.len(), 2);
        assert_eq!(cat1[0].id, "list-a");
        assert_eq!(cat1[1].id, "list-b");

        // 2. All 304 Not Modified: any_changed == false, skips full-file reload
        nm_a.store(true, AtomicOrdering::SeqCst);
        nm_b.store(true, AtomicOrdering::SeqCst);
        let res2 = update_filter_lists_from_specs_allow_local_for_test(&dir, &specs);
        assert!(!res2.any_changed);
        assert_eq!(res2.updated_count, 2);
        assert_eq!(res2.failed_count, 0);
        assert_eq!(res2.total_rules, 3);
        assert!(res2.extra_rules.is_empty());
        assert!(res2.into_categorized_rules().is_empty());

        // 3. Mixed (list-a 200 OK, list-b 304): any_changed == true and BOTH lists included
        nm_a.store(false, AtomicOrdering::SeqCst);
        let res3 = update_filter_lists_from_specs_allow_local_for_test(&dir, &specs);
        assert!(res3.any_changed);
        assert_eq!(res3.updated_count, 2);
        assert_eq!(res3.total_rules, 3);
        assert_eq!(res3.extra_rules.len(), 2);
        assert_eq!(res3.into_categorized_rules().len(), 2);

        handle.join().unwrap();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn serde_renames_updated_at_and_persists_enabled_flags_and_proxy_routing() {
        let legacy_json = r#"{"id":"easylist","name":"EasyList","ruleCount":10,"lastUpdated":555,"enabled":false}"#;
        let parsed: FilterListStatus = serde_json::from_str(legacy_json).unwrap();
        assert_eq!(parsed.last_updated, 555);
        assert!(!parsed.enabled);
        let serialized = serde_json::to_string(&parsed).unwrap();
        assert!(serialized.contains("\"updatedAt\":555"));
        assert!(!serialized.contains("\"lastUpdated\""));

        let dir = std::env::temp_dir().join(format!(
            "aether-updater-enabled-{}",
            aether_core::models::now_millis()
        ));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("easylist.txt"), "! EasyList\n||ad.example^\n").unwrap();
        fs::write(
            dir.join("easyprivacy.txt"),
            "! EasyPrivacy\n||trk.example^\n",
        )
        .unwrap();

        let statuses = set_filter_list_enabled(&dir, "easylist", false).unwrap();
        assert!(
            !statuses
                .iter()
                .find(|s| s.id == "easylist")
                .unwrap()
                .enabled
        );
        assert!(
            statuses
                .iter()
                .find(|s| s.id == "easyprivacy")
                .unwrap()
                .enabled
        );

        let (lists, reloaded_statuses) = read_cached_categorized_lists(&dir);
        assert!(
            !reloaded_statuses
                .iter()
                .find(|s| s.id == "easylist")
                .unwrap()
                .enabled
        );
        assert!(!lists.iter().any(|l| l.id == "easylist"));
        assert!(lists.iter().any(|l| l.id == "easyprivacy"));

        // Invalid proxy URL must fail closed without touching network
        let specs = [CommunityFilterListSpec {
            id: "easyprivacy",
            name: "EasyPrivacy",
            url: "http://127.0.0.1:1/never-reached",
            category: FilterCategory::Tracker,
        }];
        let bad_proxy_res =
            update_filter_lists_from_specs_with_proxy(&dir, &specs, Some("not a proxy url :::"));
        assert_eq!(bad_proxy_res.failed_count, 1);
        assert!(!bad_proxy_res.errors.is_empty());

        // Mock HTTP proxy receives the request when proxy_url is provided
        let proxy_listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let proxy_addr = proxy_listener.local_addr().unwrap();
        let proxy_seen = Arc::new(AtomicBool::new(false));
        let proxy_seen_srv = Arc::clone(&proxy_seen);
        let proxy_handle = std::thread::spawn(move || {
            let (mut stream, _) = proxy_listener.accept().unwrap();
            let mut buf = [0u8; 2048];
            let n = stream.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]);
            if req.contains("http://example.invalid/proxy-list.txt") {
                proxy_seen_srv.store(true, AtomicOrdering::SeqCst);
            }
            let body = "! Proxy List\n||proxied-ad.example^\n! padding to exceed sixty four bytes threshold cleanly for proxy test\n";
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(resp.as_bytes());
        });

        let proxy_specs = [CommunityFilterListSpec {
            id: "proxy-test",
            name: "Proxy Test",
            url: "http://example.invalid/proxy-list.txt",
            category: FilterCategory::Ad,
        }];
        let proxy_url = format!("http://{proxy_addr}");
        let res = update_filter_lists_from_specs_with_proxy(&dir, &proxy_specs, Some(&proxy_url));
        proxy_handle.join().unwrap();
        assert!(proxy_seen.load(AtomicOrdering::SeqCst));
        assert_eq!(res.updated_count, 1);
        assert!(res.any_changed);

        // write_atomic propagates errors when target parent is invalid/non-writable
        let bad_target = dir.join("missing_subdir").join("file.txt");
        assert!(write_atomic(&bad_target, b"data").is_err());

        // Custom filter URL validation blocks private/HTTP/IPv4-mapped/CGNAT/userinfo/single-label and roundtrips public HTTPS
        assert!(register_custom_filter_url(&dir, "http://example.com/list.txt").is_err());
        assert!(register_custom_filter_url(&dir, "https://127.0.0.1/list.txt").is_err());
        assert!(register_custom_filter_url(&dir, "https://[::ffff:127.0.0.1]/list.txt").is_err());
        assert!(register_custom_filter_url(&dir, "https://100.64.0.1/list.txt").is_err());
        assert!(
            register_custom_filter_url(&dir, "https://user:pass@filters.example.org/list.txt")
                .is_err()
        );
        assert!(register_custom_filter_url(&dir, "https://intranet/list.txt").is_err());
        let reg =
            register_custom_filter_url(&dir, "https://filters.example.org/custom.txt").unwrap();
        assert!(reg.id.starts_with("custom-"));
        assert!(unregister_custom_filter_url(
            &dir,
            "https://filters.example.org/custom.txt"
        ));
        assert!(!unregister_custom_filter_url(
            &dir,
            "https://filters.example.org/custom.txt"
        ));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn ssrf_safe_resolver_blocks_private_ips_and_allows_only_configured_proxy() {
        use ureq::Resolver;

        let direct = SsrfSafeShieldResolver::from_proxy_url(None);
        assert!(direct.resolve("127.0.0.1:443").is_err());
        assert!(direct.resolve("169.254.169.254:80").is_err());
        assert!(direct.resolve("198.18.0.1:443").is_err());
        assert!(direct.resolve("100.64.0.1:443").is_err());
        assert!(direct.resolve("[::1]:443").is_err());
        assert!(direct.resolve("[fd00:ec2::254]:80").is_err());
        assert!(direct.resolve("[64:ff9b::10.0.0.1]:443").is_err());
        assert!(direct.resolve("1.1.1.1:443").is_ok());

        let proxied = SsrfSafeShieldResolver::from_proxy_url(Some("http://127.0.0.1:47189"));
        // Configured local proxy host+port is allowed, but other local ports/IPs remain blocked
        assert!(proxied.resolve("127.0.0.1:47189").is_ok());
        assert!(proxied.resolve("127.0.0.1:80").is_err());
        assert!(proxied.resolve("169.254.169.254:80").is_err());
    }

    #[test]
    fn updater_blocks_direct_loopback_and_unsafe_redirect_targets() {
        let dir = std::env::temp_dir().join(format!(
            "aether-updater-ssrf-{}",
            aether_core::models::now_millis()
        ));
        fs::create_dir_all(&dir).unwrap();

        // 1. Direct loopback target is blocked by SsrfSafeShieldResolver before connecting
        let local_listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let local_addr = local_listener.local_addr().unwrap();
        let local_url: &'static str =
            Box::leak(format!("http://{local_addr}/evil.txt").into_boxed_str());
        let direct_specs = [CommunityFilterListSpec {
            id: "ssrf-direct",
            name: "SSRF Direct",
            url: local_url,
            category: FilterCategory::Ad,
        }];
        let direct_res = update_filter_lists_from_specs(&dir, &direct_specs);
        assert_eq!(direct_res.failed_count, 1);
        assert!(
            direct_res
                .errors
                .iter()
                .any(|e| e.contains("SSRF protection blocked")),
            "expected SSRF error, got: {:?}",
            direct_res.errors
        );
        drop(local_listener);

        // 2. Redirect to non-https or private target via proxy is blocked BEFORE following
        let redirect_proxy = TcpListener::bind("127.0.0.1:0").unwrap();
        let rp_addr = redirect_proxy.local_addr().unwrap();
        let target_hit = Arc::new(AtomicBool::new(false));
        let target_hit_srv = Arc::clone(&target_hit);
        let rp_handle = std::thread::spawn(move || {
            for _ in 0..1 {
                let (mut stream, _) = redirect_proxy.accept().unwrap();
                let mut buf = [0u8; 2048];
                let n = stream.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                if req.contains("/secret-metadata") {
                    target_hit_srv.store(true, AtomicOrdering::SeqCst);
                }
                let resp = "HTTP/1.1 302 Found\r\nLocation: http://169.254.169.254/secret-metadata\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                let _ = stream.write_all(resp.as_bytes());
            }
        });

        let redir_specs = [CommunityFilterListSpec {
            id: "redir-test",
            name: "Redirect Test",
            url: "http://example.invalid/start.txt",
            category: FilterCategory::Ad,
        }];
        let rp_url = format!("http://{rp_addr}");
        let redir_res =
            update_filter_lists_from_specs_with_proxy(&dir, &redir_specs, Some(&rp_url));
        rp_handle.join().unwrap();
        assert!(!target_hit.load(AtomicOrdering::SeqCst));
        assert_eq!(redir_res.failed_count, 1);
        assert!(
            redir_res
                .errors
                .iter()
                .any(|e| e.contains("Blocked redirect target")),
            "expected blocked redirect error, got: {:?}",
            redir_res.errors
        );

        assert!(
            validate_filter_url_https_public("https://easylist.to/easylist/easylist.txt").is_ok()
        );
        assert!(
            validate_filter_url_https_public("http://easylist.to/easylist/easylist.txt").is_err()
        );
        assert!(validate_filter_url_https_public("https://user@easylist.to/a.txt").is_err());
        assert!(validate_filter_url_https_public("https://easylist.to:0/a.txt").is_err());
        assert!(validate_filter_url_https_public("https://metadata.azure.com/latest").is_err());

        // 3. Proxied request targeting localhost/private IP is blocked before hitting proxy
        let blocked_proxy = TcpListener::bind("127.0.0.1:0").unwrap();
        let bp_addr = blocked_proxy.local_addr().unwrap();
        let bp_url = format!("http://{bp_addr}");
        let proxied_ssrf_specs = [CommunityFilterListSpec {
            id: "ssrf-proxied-local",
            name: "SSRF Proxied Local",
            url: "http://127.0.0.1:8080/evil.txt",
            category: FilterCategory::Ad,
        }];
        let proxied_ssrf_res =
            update_filter_lists_from_specs_with_proxy(&dir, &proxied_ssrf_specs, Some(&bp_url));
        assert_eq!(proxied_ssrf_res.failed_count, 1);
        assert!(
            proxied_ssrf_res
                .errors
                .iter()
                .any(|e| e.contains("SSRF protection blocked")),
            "expected proxied SSRF error, got: {:?}",
            proxied_ssrf_res.errors
        );
        drop(blocked_proxy);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn custom_list_id_validation_rejects_tampered_ids_and_metadata_reflects_missing_cache() {
        assert!(is_valid_custom_list_id("custom-0123456789abcdef"));
        assert!(!is_valid_custom_list_id("easylist"));
        assert!(!is_valid_custom_list_id("custom-0123456789abcde"));
        assert!(!is_valid_custom_list_id("custom-0123456789ABCDEF"));
        assert!(!is_valid_custom_list_id("custom-../easylist1234"));

        let dir = std::env::temp_dir().join(format!(
            "aether-updater-custom-id-{}",
            aether_core::models::now_millis()
        ));
        fs::create_dir_all(&dir).unwrap();
        let tampered = serde_json::json!([
            { "id": "easylist", "name": "Tampered", "url": "https://filters.example.org/a.txt" },
            { "id": "../escape", "name": "Traversal", "url": "https://filters.example.org/b.txt" },
            { "id": "custom-0123456789abcdef", "name": "Valid", "url": "https://filters.example.org/c.txt" },
            { "id": "custom-fedcba9876543210", "name": "BadScheme", "url": "http://filters.example.org/d.txt" }
        ]);
        fs::write(
            dir.join("custom_lists.json"),
            serde_json::to_string(&tampered).unwrap(),
        )
        .unwrap();
        fs::write(
            dir.join("custom-0123456789abcdef.txt"),
            "||custom-valid.example^\n",
        )
        .unwrap();

        let (lists, _) = read_cached_categorized_lists(&dir);
        assert_eq!(lists.len(), 1);
        assert_eq!(lists[0].id, "custom-0123456789abcdef");
        assert!(!lists[0].is_trusted);

        // If a cached 304 file disappears before final read, metadata.json written afterward records ruleCount=0
        let nm_a = Arc::new(AtomicBool::new(false));
        let nm_b = Arc::new(AtomicBool::new(false));
        let (base_url, handle) = spawn_mock_filter_server(nm_a.clone(), nm_b.clone(), 2);
        let url_a: &'static str = Box::leak(format!("{base_url}/a.txt").into_boxed_str());
        let url_b: &'static str = Box::leak(format!("{base_url}/b.txt").into_boxed_str());
        let specs = [
            CommunityFilterListSpec {
                id: "list-a",
                name: "List A",
                url: url_a,
                category: FilterCategory::Ad,
            },
            CommunityFilterListSpec {
                id: "list-b",
                name: "List B",
                url: url_b,
                category: FilterCategory::Tracker,
            },
        ];
        // Pre-seed stale metadata claiming list-b has rules, without list-b.txt on disk
        save_filter_list_metadata(
            &dir,
            &[FilterListStatus {
                id: "list-b".into(),
                name: "List B".into(),
                rule_count: 99,
                last_updated: 1,
                enabled: true,
                etag: None,
                last_modified: None,
            }],
        )
        .unwrap();
        let res = update_filter_lists_from_specs_allow_local_for_test(&dir, &specs);
        assert!(res.any_changed);
        let meta_on_disk: Vec<FilterListStatus> =
            serde_json::from_str(&fs::read_to_string(dir.join("metadata.json")).unwrap()).unwrap();
        assert_eq!(
            meta_on_disk
                .iter()
                .find(|s| s.id == "list-a")
                .unwrap()
                .rule_count,
            res.statuses
                .iter()
                .find(|s| s.id == "list-a")
                .unwrap()
                .rule_count
        );
        assert_eq!(
            meta_on_disk
                .iter()
                .find(|s| s.id == "list-b")
                .unwrap()
                .rule_count,
            res.statuses
                .iter()
                .find(|s| s.id == "list-b")
                .unwrap()
                .rule_count
        );

        handle.join().unwrap();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn proxied_validation_skips_os_dns_and_read_bounded_utf8_handles_latin1() {
        assert!(validate_proxied_target_without_dns("https://easylist.to/easylist.txt").is_ok());
        assert!(validate_proxied_target_without_dns("https://127.0.0.1/a.txt").is_err());
        assert!(
            validate_proxied_target_without_dns("https://metadata.google.internal/a.txt").is_err()
        );

        // Latin-1 / ISO-8859-1 comment bytes (0xE9 = 'é') must not fail list ingestion
        let latin1: &[u8] = b"! Liste fran\xe9aise\n||ad.example^\n";
        let decoded = read_bounded_utf8(latin1, 1024).expect("lossy UTF-8 should succeed");
        assert!(decoded.contains("||ad.example^"));
    }
}
