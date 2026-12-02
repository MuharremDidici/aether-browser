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
use std::path::{Path, PathBuf};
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
    pub any_changed: bool,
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

enum ListOutcome {
    Downloaded {
        spec: CommunityFilterListSpec,
        content: String,
    },
    Cached {
        spec: CommunityFilterListSpec,
        file_path: PathBuf,
    },
    Missing,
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
    update_filter_lists_from_specs(cache_dir, COMMUNITY_FILTER_LISTS)
}

pub(crate) fn update_filter_lists_from_specs(
    cache_dir: &Path,
    specs: &[CommunityFilterListSpec],
) -> FilterUpdateResult {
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

    let mut outcomes = Vec::with_capacity(specs.len());
    let mut statuses = Vec::with_capacity(specs.len());
    let mut updated_count = 0usize;
    let mut failed_count = 0usize;
    let mut total_rules = 0usize;
    let mut any_changed = false;

    for spec in specs {
        let file_path = cache_dir.join(format!("{}.txt", spec.id));
        let prev = saved_meta.iter().find(|m| m.id == spec.id);
        let has_cached_file = file_path.is_file();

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
                // 304 Not Modified — reuse cached metadata & refresh timestamp without re-reading disk
                if has_cached_file {
                    let rule_count = cached_rule_count(prev, &file_path);
                    let now = now_millis();
                    statuses.push(FilterListStatus {
                        id: spec.id.to_string(),
                        name: spec.name.to_string(),
                        rule_count,
                        last_updated: now,
                        enabled: true,
                        etag: prev.and_then(|m| m.etag.clone()),
                        last_modified: prev.and_then(|m| m.last_modified.clone()),
                    });
                    outcomes.push(ListOutcome::Cached {
                        spec: *spec,
                        file_path,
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
                            statuses.push(FilterListStatus {
                                id: spec.id.to_string(),
                                name: spec.name.to_string(),
                                rule_count,
                                last_updated: now,
                                enabled: true,
                                etag,
                                last_modified,
                            });
                            outcomes.push(ListOutcome::Downloaded {
                                spec: *spec,
                                content: body,
                            });
                            total_rules += rule_count;
                            updated_count += 1;
                            any_changed = true;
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
        if has_cached_file {
            let rule_count = cached_rule_count(prev, &file_path);
            statuses.push(FilterListStatus {
                id: spec.id.to_string(),
                name: spec.name.to_string(),
                rule_count,
                last_updated: file_modified_millis(&file_path),
                enabled: true,
                etag: prev.and_then(|m| m.etag.clone()),
                last_modified: prev.and_then(|m| m.last_modified.clone()),
            });
            outcomes.push(ListOutcome::Cached {
                spec: *spec,
                file_path,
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
            outcomes.push(ListOutcome::Missing);
        }
    }

    if let Ok(meta_json) = serde_json::to_string_pretty(&statuses) {
        let _ = write_atomic(&cache_dir.join("metadata.json"), meta_json.as_bytes());
    }

    let mut extra_rules = Vec::new();
    let mut categorized_rules = Vec::new();
    if any_changed {
        for outcome in outcomes {
            match outcome {
                ListOutcome::Downloaded { spec, content } => {
                    extra_rules.push(content.clone());
                    categorized_rules.push(CategorizedRuleList {
                        id: spec.id.to_string(),
                        category: spec.category,
                        content,
                    });
                }
                ListOutcome::Cached { spec, file_path } => {
                    if let Ok(cached) = fs::read_to_string(&file_path) {
                        extra_rules.push(cached.clone());
                        categorized_rules.push(CategorizedRuleList {
                            id: spec.id.to_string(),
                            category: spec.category,
                            content: cached,
                        });
                    }
                }
                ListOutcome::Missing => {}
            }
        }
    }

    FilterUpdateResult {
        extra_rules,
        categorized_rules,
        statuses,
        total_rules,
        updated_count,
        failed_count,
        any_changed,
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
        let res1 = update_filter_lists_from_specs(&dir, &specs);
        assert!(res1.any_changed);
        assert_eq!(res1.updated_count, 2);
        assert_eq!(res1.failed_count, 0);
        assert_eq!(res1.total_rules, 3);
        assert_eq!(res1.extra_rules.len(), 2);
        assert_eq!(res1.categorized_rules.len(), 2);

        // 2. All 304 Not Modified: any_changed == false, skips full-file reload
        nm_a.store(true, AtomicOrdering::SeqCst);
        nm_b.store(true, AtomicOrdering::SeqCst);
        let res2 = update_filter_lists_from_specs(&dir, &specs);
        assert!(!res2.any_changed);
        assert_eq!(res2.updated_count, 2);
        assert_eq!(res2.failed_count, 0);
        assert_eq!(res2.total_rules, 3);
        assert!(res2.extra_rules.is_empty());
        assert!(res2.categorized_rules.is_empty());

        // 3. Mixed (list-a 200 OK, list-b 304): any_changed == true and BOTH lists included
        nm_a.store(false, AtomicOrdering::SeqCst);
        let res3 = update_filter_lists_from_specs(&dir, &specs);
        assert!(res3.any_changed);
        assert_eq!(res3.updated_count, 2);
        assert_eq!(res3.total_rules, 3);
        assert_eq!(res3.extra_rules.len(), 2);
        assert_eq!(res3.categorized_rules.len(), 2);

        handle.join().unwrap();
        let _ = fs::remove_dir_all(&dir);
    }
}
