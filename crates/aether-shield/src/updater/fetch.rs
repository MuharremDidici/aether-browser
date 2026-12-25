//! Concurrent community filter list downloading with ETag caching and redirect validation.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::Duration;

use aether_core::models::now_millis;

use super::validation::{
    validate_proxied_target_without_dns, SsrfSafeShieldResolver, MAX_REDIRECT_HOPS,
};
#[cfg(test)]
use super::CommunityFilterListSpec;
use super::{
    count_active_rules, file_modified_millis, read_bounded_utf8, save_filter_list_metadata,
    validate_filter_url_https_public, write_atomic, FilterListStatus, FilterUpdateResult,
    MAX_FILTER_LIST_BYTES,
};
use super::{read_custom_entries, COMMUNITY_FILTER_LISTS};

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

pub(super) fn redact_proxy_url(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Ok(mut parsed) = url::Url::parse(trimmed) {
        if !parsed.username().is_empty() || parsed.password().is_some() {
            let _ = parsed.set_username("***");
            let _ = parsed.set_password(Some("***"));
        }
        return parsed.to_string();
    }
    if let Some((scheme, rest)) = trimmed.split_once("://") {
        if let Some((_userinfo, host_part)) = rest.rsplit_once('@') {
            return format!("{scheme}://***:***@{host_part}");
        }
        return format!("{scheme}://<invalid-proxy>");
    }
    "<invalid-proxy>".to_string()
}

fn redact_error_with_proxy(raw_err: &str, proxy_url: Option<&str>) -> String {
    let mut out = raw_err.to_string();
    if let Some(raw_proxy) = proxy_url.map(str::trim).filter(|s| !s.is_empty()) {
        let safe_proxy = redact_proxy_url(raw_proxy);
        if out.contains(raw_proxy) {
            out = out.replace(raw_proxy, &safe_proxy);
        }
        if let Ok(parsed) = url::Url::parse(raw_proxy) {
            let user = parsed.username();
            if !user.is_empty() {
                out = out.replace(user, "***");
            }
            if let Some(pass) = parsed.password().filter(|p| !p.is_empty()) {
                out = out.replace(pass, "***");
            }
        }
    }
    // Also scrub any generic `scheme://userinfo@` sequence formatted by ureq errors.
    let mut scrubbed = String::with_capacity(out.len());
    let mut rest = out.as_str();
    while let Some(scheme_pos) = rest.find("://") {
        let after_scheme = &rest[scheme_pos + 3..];
        let seg_end = after_scheme
            .find(['/', ' ', '\t', '\r', '\n', ')', ']', '"', '\''])
            .unwrap_or(after_scheme.len());
        let authority = &after_scheme[..seg_end];
        if let Some(at_pos) = authority.rfind('@') {
            scrubbed.push_str(&rest[..scheme_pos + 3]);
            scrubbed.push_str("***:***");
            scrubbed.push_str(&authority[at_pos..]);
            rest = &after_scheme[seg_end..];
        } else {
            scrubbed.push_str(&rest[..scheme_pos + 3 + seg_end]);
            rest = &after_scheme[seg_end..];
        }
    }
    scrubbed.push_str(rest);
    scrubbed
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

fn fetch_single_spec(
    agent: &ureq::Agent,
    cache_dir: &Path,
    spec: &OwnedFilterListSpec,
    prev: Option<&FilterListStatus>,
    check_proxied_dns: bool,
    proxy_url: Option<&str>,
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
            Err(err) => {
                let safe_err = redact_error_with_proxy(&err.to_string(), proxy_url);
                break Err(format!(
                    "Failed to download filter list {}: {safe_err}",
                    spec.id
                ));
            }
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
                let safe_proxy = redact_proxy_url(raw_proxy);
                let safe_err = redact_error_with_proxy(&err.to_string(), Some(raw_proxy));
                errors.push(format!(
                    "Invalid filter updater proxy URL '{safe_proxy}': {safe_err}"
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
                let res = fetch_single_spec(
                    &agent,
                    cache_dir,
                    spec,
                    prev,
                    check_proxied_dns,
                    proxy_url,
                );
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redact_proxy_url_strips_userinfo_on_valid_and_malformed_urls() {
        let valid = redact_proxy_url("http://aether:secret-uuid@127.0.0.1:47189");
        assert!(!valid.contains("secret-uuid"));
        assert!(valid.contains("127.0.0.1:47189"));

        let malformed = redact_proxy_url("http://aether:secret-uuid@127.0.0.1:99999");
        assert!(!malformed.contains("secret-uuid"));
        assert!(malformed.contains("***"));

        let garbage = redact_proxy_url("not-a-url-secret-uuid");
        assert!(!garbage.contains("secret-uuid"));
        let err_redacted = redact_error_with_proxy(
            "transport error via http://aether:super-secret@127.0.0.1:47189 refused",
            Some("http://aether:super-secret@127.0.0.1:47189"),
        );
        assert!(!err_redacted.contains("super-secret"));
        assert!(err_redacted.contains("127.0.0.1:47189"));
        let generic_redacted = redact_error_with_proxy(
            "proxy failed socks5://bob:pw123@proxy.example:1080 timeout",
            None,
        );
        assert!(!generic_redacted.contains("pw123"));
        assert!(!generic_redacted.contains("bob:"));
    }
}
