//! Lock-free pure-Rust CNAME uncloaking evaluator for Aether Shield.
//!
//! Evaluates pre-resolved canonical DNS CNAME chains against the compiled
//! `malware_engine` and `content_engine` (tracker rules) without performing any blocking DNS I/O
//! on the network hot path.

use adblock::request::Request;
use serde::{Deserialize, Serialize};
use std::sync::atomic::Ordering;

use crate::threat::{is_cryptominer, is_exempt_infrastructure_path_parts};
use crate::{
    is_local_host, is_local_host_fast, match_network_scheme_prefix, normalize_resource_type,
    parse_request_target_fast, parse_source_host_fast, same_registrable_domain_fast, ShieldEngine,
};

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CnameUncloakDecision {
    pub blocked: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub matched_cname: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rule: Option<String>,
    pub should_strip_set_cookie: bool,
}

impl ShieldEngine {
    /// Evaluates a resolved CNAME chain for `request_url` against `malware_engine` and
    /// `content_engine` (tracker rules) without blocking DNS lookups or acquiring any mutexes.
    ///
    /// Returns a [`CnameUncloakDecision`] indicating whether the request should be blocked
    /// and whether first-party `Set-Cookie` headers should be stripped due to CNAME cloaking.
    pub fn evaluate_cname_chain(
        &self,
        request_url: &str,
        source_url: &str,
        resource_type: &str,
        cname_chain: &[&str],
    ) -> CnameUncloakDecision {
        if !self.config.enabled || cname_chain.is_empty() {
            return CnameUncloakDecision::default();
        }

        let Some(req) = parse_request_target_fast(request_url) else {
            return CnameUncloakDecision::default();
        };
        if is_local_host_fast(req.host.as_ref(), req.is_preparsed_safe) {
            return CnameUncloakDecision::default();
        }

        let normalized_type = normalize_resource_type(resource_type);
        let is_main_frame = normalized_type == "document";

        let (parsed_source_host, source_is_preparsed_safe, source_whitelisted) =
            parse_source_host_fast(source_url, &self.whitelist);
        let (effective_source, effective_source_host) = match parsed_source_host.as_deref() {
            Some(src_host) => (source_url.trim(), src_host),
            None => ("", req.host.as_ref()),
        };

        let policy = self.effective_policy_for_host(effective_source_host);
        let should_check_malware =
            (self.config.safe_browsing && policy.block_malware) || policy.block_cryptominers;
        let should_check_trackers = !source_whitelisted && policy.enabled && policy.block_trackers;

        if !should_check_malware && !should_check_trackers {
            return CnameUncloakDecision::default();
        }

        let src_host_str = parsed_source_host.as_deref().unwrap_or("");
        let norm_path = req.normalized_path_cow();

        let mut candidates: Vec<(String, String, Request)> = Vec::with_capacity(cname_chain.len());
        for raw_cname in cname_chain {
            let Some(cname_host) = normalize_cname_target(raw_cname) else {
                continue;
            };
            if is_local_host(&cname_host) {
                continue;
            }
            let Some(uncloaked_url) = replace_url_host(req.normalized_url.as_ref(), &cname_host)
            else {
                continue;
            };

            let third_party =
                src_host_str.is_empty() || !same_registrable_domain_fast(&cname_host, src_host_str);

            let adblock_req = if req.is_preparsed_safe
                && source_is_preparsed_safe
                && cname_host.is_ascii()
                && uncloaked_url.is_ascii()
            {
                Request::preparsed(
                    &uncloaked_url,
                    &cname_host,
                    src_host_str,
                    normalized_type,
                    third_party,
                    "GET",
                )
            } else {
                match Request::new(&uncloaked_url, effective_source, normalized_type, "GET") {
                    Ok(r) => r,
                    Err(_) => continue,
                }
            };
            candidates.push((cname_host, uncloaked_url, adblock_req));
        }

        if candidates.is_empty() {
            return CnameUncloakDecision::default();
        }

        // 1. Malware & Cryptominer pass across all CNAME hops (never bypassed by whitelist).
        if should_check_malware {
            for (cname_host, uncloaked_url, adblock_req) in &candidates {
                let res = self.malware_engine.check_network_request(adblock_req);
                if res.should_block() {
                    let matched_rule = res.filter.as_ref().and_then(|f| f.raw_line.as_deref());
                    let cat = if is_cryptominer(uncloaked_url, matched_rule) {
                        "cryptominer"
                    } else {
                        "malware"
                    };
                    let allowed_by_toggle = match cat {
                        "cryptominer" => policy.block_cryptominers,
                        _ => policy.block_malware && self.config.safe_browsing,
                    };
                    if allowed_by_toggle && (!is_main_frame || cat == "malware") {
                        self.atomic_stats
                            .total_blocked
                            .fetch_add(1, Ordering::Relaxed);
                        if cat == "cryptominer" {
                            self.atomic_stats
                                .cryptominer_block_count
                                .fetch_add(1, Ordering::Relaxed);
                        } else {
                            self.atomic_stats
                                .malware_block_count
                                .fetch_add(1, Ordering::Relaxed);
                        }
                        return CnameUncloakDecision {
                            blocked: true,
                            matched_cname: Some(cname_host.clone()),
                            category: Some(cat.to_string()),
                            rule: matched_rule.map(str::to_string),
                            should_strip_set_cookie: true,
                        };
                    }
                }
            }
        }

        // 2. Tracker pass across all CNAME hops.
        if should_check_trackers {
            for (cname_host, _, adblock_req) in &candidates {
                if is_exempt_infrastructure_path_parts(
                    cname_host,
                    norm_path.as_ref(),
                    src_host_str,
                    normalized_type,
                ) {
                    continue;
                }
                let res = self.content_engine.check_network_request(adblock_req);
                if res.should_block() {
                    let matched_rule_ref = res.filter.as_ref().and_then(|f| f.raw_line.as_deref());
                    if !self.is_tracker_rule(matched_rule_ref) {
                        continue;
                    }
                    let matched_rule = matched_rule_ref.map(str::to_string);
                    if !is_main_frame {
                        self.atomic_stats
                            .total_blocked
                            .fetch_add(1, Ordering::Relaxed);
                        self.atomic_stats
                            .tracker_block_count
                            .fetch_add(1, Ordering::Relaxed);
                        return CnameUncloakDecision {
                            blocked: true,
                            matched_cname: Some(cname_host.clone()),
                            category: Some("tracker".to_string()),
                            rule: matched_rule,
                            should_strip_set_cookie: true,
                        };
                    }
                    // Top-level document navigation is not hard-blocked as a tracker,
                    // but Set-Cookie must still be stripped to neutralize CNAME cloaking.
                    return CnameUncloakDecision {
                        blocked: false,
                        matched_cname: Some(cname_host.clone()),
                        category: Some("tracker".to_string()),
                        rule: matched_rule,
                        should_strip_set_cookie: true,
                    };
                }
            }
        }

        CnameUncloakDecision::default()
    }
}

fn normalize_cname_target(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_end_matches('.');
    if trimmed.is_empty() || trimmed.contains(['/', '?', '#', '@', ' ']) || trimmed.starts_with('[')
    {
        return None;
    }
    let host_only = match trimmed.find(':') {
        Some(idx) => &trimmed[..idx],
        None => trimmed,
    };
    if host_only.is_empty() {
        return None;
    }
    if host_only.is_ascii() {
        Some(host_only.to_ascii_lowercase())
    } else {
        url::Url::parse(&format!("https://{host_only}"))
            .ok()
            .and_then(|u| {
                u.host_str()
                    .map(|h| h.trim_end_matches('.').to_ascii_lowercase())
            })
    }
}

fn replace_url_host(normalized_url: &str, cname_host: &str) -> Option<String> {
    if normalized_url.is_ascii() && cname_host.is_ascii() {
        if let Some((scheme_len, _, _)) = match_network_scheme_prefix(normalized_url) {
            let rest = &normalized_url[scheme_len..];
            let auth_end = rest
                .as_bytes()
                .iter()
                .position(|&b| matches!(b, b'/' | b'?' | b'#'))
                .unwrap_or(rest.len());
            let authority = &rest[..auth_end];
            if !authority.is_empty() && !authority.contains('@') && !authority.starts_with('[') {
                let port_suffix = authority.find(':').map(|i| &authority[i..]).unwrap_or("");
                let after_auth = &rest[auth_end..];
                let mut out = String::with_capacity(
                    scheme_len + cname_host.len() + port_suffix.len() + after_auth.len(),
                );
                out.push_str(&normalized_url[..scheme_len]);
                out.push_str(cname_host);
                out.push_str(port_suffix);
                out.push_str(after_auth);
                return Some(out);
            }
        }
    }
    let mut parsed = url::Url::parse(normalized_url).ok()?;
    parsed.set_host(Some(cname_host)).ok()?;
    Some(parsed.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use aether_core::models::ShieldConfig;

    #[test]
    fn cname_uncloaking_blocks_cloaked_tracker_and_strips_set_cookie() {
        let engine = ShieldEngine::new(ShieldConfig::default());

        // First-party metrics subdomain cloaking a known tracker domain
        let decision = engine.evaluate_cname_chain(
            "https://metrics.publisher.example/collect?v=1",
            "https://publisher.example/article",
            "xmlhttprequest",
            &[
                "edge.publisher.example.cdn.net",
                "www.google-analytics.com.",
            ],
        );
        assert!(decision.blocked);
        assert_eq!(
            decision.matched_cname.as_deref(),
            Some("www.google-analytics.com")
        );
        assert_eq!(decision.category.as_deref(), Some("tracker"));
        assert!(decision.should_strip_set_cookie);
    }

    #[test]
    fn cname_uncloaking_blocks_malware_even_on_whitelisted_source_and_main_frame() {
        let mut cfg = ShieldConfig::default();
        cfg.custom_whitelist.push("publisher.example".to_string());
        let engine = ShieldEngine::new(cfg);

        let decision = engine.evaluate_cname_chain(
            "https://download.publisher.example/",
            "https://publisher.example/",
            "document",
            &["malware-test.aether.invalid"],
        );
        assert!(decision.blocked);
        assert_eq!(
            decision.matched_cname.as_deref(),
            Some("malware-test.aether.invalid")
        );
        assert_eq!(decision.category.as_deref(), Some("malware"));
        assert!(decision.should_strip_set_cookie);
    }

    #[test]
    fn cname_uncloaking_allows_legitimate_cdn_and_respects_whitelist_for_trackers() {
        let mut cfg = ShieldConfig::default();
        cfg.custom_whitelist.push("whitelisted.example".to_string());
        let engine = ShieldEngine::new(cfg);

        let benign = engine.evaluate_cname_chain(
            "https://static.publisher.example/app.js",
            "https://publisher.example/",
            "script",
            &["d123456.cloudfront.net"],
        );
        assert!(!benign.blocked);
        assert!(benign.matched_cname.is_none());
        assert!(!benign.should_strip_set_cookie);

        let whitelisted = engine.evaluate_cname_chain(
            "https://metrics.whitelisted.example/collect",
            "https://whitelisted.example/",
            "script",
            &["www.google-analytics.com"],
        );
        assert!(!whitelisted.blocked);
        assert!(!whitelisted.should_strip_set_cookie);
    }

    #[test]
    fn cname_uncloaking_strips_cookie_without_blocking_main_frame_tracker() {
        let engine = ShieldEngine::new(ShieldConfig::default());

        let decision = engine.evaluate_cname_chain(
            "https://metrics.publisher.example/",
            "https://publisher.example/",
            "document",
            &["www.google-analytics.com"],
        );
        assert!(!decision.blocked);
        assert_eq!(
            decision.matched_cname.as_deref(),
            Some("www.google-analytics.com")
        );
        assert_eq!(decision.category.as_deref(), Some("tracker"));
        assert!(decision.should_strip_set_cookie);
    }

    #[test]
    fn cname_uncloaking_ignores_local_and_empty_chains() {
        let engine = ShieldEngine::new(ShieldConfig::default());

        let empty = engine.evaluate_cname_chain(
            "https://metrics.publisher.example/a.js",
            "https://publisher.example/",
            "script",
            &[],
        );
        assert_eq!(empty, CnameUncloakDecision::default());

        let local = engine.evaluate_cname_chain(
            "https://metrics.publisher.example/a.js",
            "https://publisher.example/",
            "script",
            &["localhost", "127.0.0.1"],
        );
        assert_eq!(local, CnameUncloakDecision::default());
    }
}
