//! Space Router Engine for deterministic URL-to-Workspace routing with OAuth/SSO loop protection.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use regex::{Regex, RegexBuilder};
use serde::{Deserialize, Serialize};
use url::Url;

use crate::models::{SpaceRouteBehavior, SpaceRouteMatchType, SpaceRoutingRule};

const MAX_REGEX_PATTERN_LEN: usize = 512;
const MAX_REGEX_SIZE_BYTES: usize = 64 * 1024;
const MAX_GLOB_PATTERN_LEN: usize = 512;
const MAX_CACHED_REGEXES: usize = 256;

/// Built-in OAuth/SSO identity-provider hosts that must not bounce mid-flow to another Space.
const OAUTH_EXACT_HOSTS: &[&str] = &["accounts.google.com", "login.microsoftonline.com"];

/// Built-in OAuth/SSO wildcard domain suffixes (`*.okta.com`, `*.auth0.com`).
const OAUTH_SUFFIX_DOMAINS: &[&str] = &["okta.com", "auth0.com"];

/// Configuration controlling OAuth/SSO redirect-loop protection during Space routing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct OAuthGuardConfig {
    pub enabled: bool,
    /// When true, OAuth/SSO URLs bypass routing even when `opener_tab_id` is `None`.
    pub bypass_without_opener: bool,
    /// Optional additional SSO hostnames or suffix patterns (e.g. `"sso.company.com"` or `"*.onelogin.com"`).
    pub extra_sso_hosts: Vec<String>,
}

impl Default for OAuthGuardConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            bypass_without_opener: false,
            extra_sso_hosts: Vec::new(),
        }
    }
}

/// Decision returned by [`SpaceRouter::evaluate`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "kebab-case")]
pub enum SpaceRouteDecision {
    /// No enabled routing rule matched the URL (or URL scheme is non-routable).
    NoMatch,
    /// A rule matched, but the active workspace is already the rule's target.
    AlreadyInTarget {
        workspace_id: String,
        rule_id: String,
    },
    /// OAuth/SSO guard suppressed routing to avoid breaking cookie-jar login/redirect loops.
    BypassedOAuth {
        rule_id: Option<String>,
        target_workspace_id: Option<String>,
        reason: String,
    },
    /// The URL should be routed to `target_workspace_id` according to `behavior`.
    Route {
        rule_id: String,
        target_workspace_id: String,
        behavior: SpaceRouteBehavior,
        match_type: SpaceRouteMatchType,
    },
}

pub struct SpaceRouter;

impl SpaceRouter {
    /// Evaluates `rules` for `url` in `current_ws_id`, honoring priority ordering and OAuth/SSO protection.
    ///
    /// Priority order:
    /// 1. Higher `rule.priority` wins.
    /// 2. On equal priority, specificity ranks `Domain` > `Glob` > `Regex`.
    /// 3. On equal priority and match type, longer pattern wins, then lexicographically smaller `rule.id`.
    pub fn evaluate(
        url: &str,
        current_ws_id: &str,
        opener_tab_id: Option<&str>,
        rules: &[SpaceRoutingRule],
        oauth_guard: &OAuthGuardConfig,
    ) -> SpaceRouteDecision {
        let trimmed = url.trim();
        if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
            return SpaceRouteDecision::NoMatch;
        }
        let Ok(parsed) = Url::parse(trimmed) else {
            return SpaceRouteDecision::NoMatch;
        };
        let scheme = parsed.scheme().to_ascii_lowercase();
        if scheme != "http" && scheme != "https" {
            return SpaceRouteDecision::NoMatch;
        }
        let Some(host) = parsed.host_str().map(|h| h.to_ascii_lowercase()) else {
            return SpaceRouteDecision::NoMatch;
        };
        if host.is_empty() {
            return SpaceRouteDecision::NoMatch;
        }

        let best_rule = find_best_matching_rule(&parsed, &host, trimmed, rules);

        let has_opener = opener_tab_id.is_some_and(|id| !id.trim().is_empty());
        if oauth_guard.enabled && (has_opener || oauth_guard.bypass_without_opener) {
            if let Some(reason) = detect_oauth_sso_reason(&parsed, &host, oauth_guard) {
                return SpaceRouteDecision::BypassedOAuth {
                    rule_id: best_rule.map(|r| r.id.clone()),
                    target_workspace_id: best_rule.map(|r| r.target_workspace_id.clone()),
                    reason,
                };
            }
        }

        let Some(rule) = best_rule else {
            return SpaceRouteDecision::NoMatch;
        };

        if rule.target_workspace_id == current_ws_id {
            return SpaceRouteDecision::AlreadyInTarget {
                workspace_id: rule.target_workspace_id.clone(),
                rule_id: rule.id.clone(),
            };
        }

        SpaceRouteDecision::Route {
            rule_id: rule.id.clone(),
            target_workspace_id: rule.target_workspace_id.clone(),
            behavior: rule.behavior,
            match_type: rule.match_type,
        }
    }

    /// Returns `true` if `url` matches built-in or custom OAuth/SSO redirect indicators.
    pub fn is_oauth_or_sso_url(url: &str, oauth_guard: &OAuthGuardConfig) -> bool {
        let Ok(parsed) = Url::parse(url.trim()) else {
            return false;
        };
        let Some(host) = parsed.host_str().map(|h| h.to_ascii_lowercase()) else {
            return false;
        };
        detect_oauth_sso_reason(&parsed, &host, oauth_guard).is_some()
    }
}

fn detect_oauth_sso_reason(
    parsed: &Url,
    host_lower: &str,
    oauth_guard: &OAuthGuardConfig,
) -> Option<String> {
    for &exact in OAUTH_EXACT_HOSTS {
        if host_lower == exact {
            return Some(format!("oauth-host:{exact}"));
        }
    }
    for &suffix in OAUTH_SUFFIX_DOMAINS {
        if host_matches_subdomain_or_exact(host_lower, suffix, false) {
            return Some(format!("oauth-domain:*.{suffix}"));
        }
    }
    if host_lower == "github.com"
        && parsed
            .path()
            .to_ascii_lowercase()
            .starts_with("/login/oauth")
    {
        return Some("oauth-path:github.com/login/oauth".to_string());
    }
    for custom in &oauth_guard.extra_sso_hosts {
        let pat = custom.trim().to_ascii_lowercase();
        if pat.is_empty() {
            continue;
        }
        if let Some(suffix) = pat.strip_prefix("*.") {
            if host_matches_subdomain_or_exact(host_lower, suffix, false) {
                return Some(format!("oauth-custom-domain:{pat}"));
            }
        } else if host_lower == pat {
            return Some(format!("oauth-custom-host:{pat}"));
        }
    }
    let host_is_known_sso = || is_known_sso_host(host_lower, oauth_guard);
    if let Some(query) = parsed.query() {
        let q_lower = query.to_ascii_lowercase();
        if host_is_known_sso() && has_query_param_prefix(&q_lower, "redirect_uri=") {
            return Some("oauth-param:redirect_uri=".to_string());
        }
        if host_is_known_sso() && has_query_param_prefix(&q_lower, "samlrequest=") {
            return Some("sso-param:SAMLRequest=".to_string());
        }
    }
    if let Some(fragment) = parsed.fragment() {
        let f_lower = fragment.to_ascii_lowercase();
        if host_is_known_sso() && has_query_param_prefix(&f_lower, "redirect_uri=") {
            return Some("oauth-fragment:redirect_uri=".to_string());
        }
        if host_is_known_sso() && has_query_param_prefix(&f_lower, "samlrequest=") {
            return Some("sso-fragment:SAMLRequest=".to_string());
        }
    }
    None
}

fn is_known_sso_host(host_lower: &str, oauth_guard: &OAuthGuardConfig) -> bool {
    oauth_guard.extra_sso_hosts.iter().any(|c| {
        let pat = c.trim().to_ascii_lowercase();
        if pat.is_empty() {
            return false;
        }
        if let Some(suffix) = pat.strip_prefix("*.") {
            host_matches_subdomain_or_exact(host_lower, suffix, false)
        } else {
            host_lower == pat
        }
    }) || OAUTH_EXACT_HOSTS.contains(&host_lower)
        || OAUTH_SUFFIX_DOMAINS
            .iter()
            .any(|suffix| host_matches_subdomain_or_exact(host_lower, suffix, false))
        || host_matches_subdomain_or_exact(host_lower, "onelogin.com", false)
        || host_matches_subdomain_or_exact(host_lower, "duosecurity.com", false)
        || host_matches_subdomain_or_exact(host_lower, "pingidentity.com", false)
        || host_matches_subdomain_or_exact(host_lower, "login.microsoft.com", false)
        || host_matches_subdomain_or_exact(host_lower, "login.live.com", false)
        || host_matches_subdomain_or_exact(host_lower, "appleid.apple.com", false)
}

fn has_query_param_prefix(query_lower: &str, needle: &str) -> bool {
    query_lower.split('&').any(|part| {
        part.starts_with(needle)
            || part
                .strip_prefix('?')
                .is_some_and(|p| p.starts_with(needle))
    })
}

fn match_type_rank(kind: SpaceRouteMatchType) -> u8 {
    match kind {
        SpaceRouteMatchType::Domain => 3,
        SpaceRouteMatchType::Glob => 2,
        SpaceRouteMatchType::Regex => 1,
    }
}

fn find_best_matching_rule<'a>(
    parsed: &Url,
    host_lower: &str,
    full_url: &str,
    rules: &'a [SpaceRoutingRule],
) -> Option<&'a SpaceRoutingRule> {
    let mut best: Option<&'a SpaceRoutingRule> = None;
    for rule in rules {
        if !rule.enabled
            || rule.target_workspace_id.trim().is_empty()
            || rule.pattern.trim().is_empty()
        {
            continue;
        }
        if !rule_matches(parsed, host_lower, full_url, rule) {
            continue;
        }
        best = match best {
            None => Some(rule),
            Some(prev) => {
                let candidate_key = (
                    rule.priority,
                    match_type_rank(rule.match_type),
                    rule.pattern.len(),
                );
                let prev_key = (
                    prev.priority,
                    match_type_rank(prev.match_type),
                    prev.pattern.len(),
                );
                if candidate_key > prev_key || (candidate_key == prev_key && rule.id < prev.id) {
                    Some(rule)
                } else {
                    Some(prev)
                }
            }
        };
    }
    best
}

fn rule_matches(parsed: &Url, host_lower: &str, full_url: &str, rule: &SpaceRoutingRule) -> bool {
    let pat = rule.pattern.trim();
    match rule.match_type {
        SpaceRouteMatchType::Domain => match_domain_pattern(host_lower, pat),
        SpaceRouteMatchType::Glob => match_glob_url(parsed, host_lower, full_url, pat),
        SpaceRouteMatchType::Regex => match_regex_url(full_url, pat),
    }
}

fn host_matches_subdomain_or_exact(host: &str, domain: &str, allow_exact: bool) -> bool {
    if domain.is_empty() {
        return false;
    }
    if host == domain {
        return allow_exact;
    }
    host.len() > domain.len()
        && host.ends_with(domain)
        && host.as_bytes()[host.len() - domain.len() - 1] == b'.'
}

fn match_domain_pattern(host_lower: &str, pattern: &str) -> bool {
    let mut pat = pattern.trim().to_ascii_lowercase();
    if let Some(stripped) = pat
        .strip_prefix("https://")
        .or_else(|| pat.strip_prefix("http://"))
    {
        pat = stripped.to_string();
    }
    if let Some((h, _)) = pat.split_once('/') {
        pat = h.to_string();
    }
    if let Some(rest) = pat.strip_prefix('[') {
        if let Some((ipv6_inner, _after)) = rest.split_once(']') {
            pat = format!("[{ipv6_inner}]");
        } else {
            return false;
        }
    } else if let Some((h, _)) = pat.split_once(':') {
        pat = h.to_string();
    }
    let pat = pat.trim_end_matches('.');
    if pat.is_empty() {
        return false;
    }
    if let Some(suffix) = pat.strip_prefix("*.") {
        host_matches_subdomain_or_exact(host_lower, suffix, false)
    } else {
        let norm_host = host_lower.trim_end_matches('.');
        if pat.starts_with('[') && pat.ends_with(']') {
            let norm_pat = pat;
            let host_bracketed = if norm_host.starts_with('[') {
                norm_host.to_string()
            } else {
                format!("[{norm_host}]")
            };
            host_bracketed == norm_pat
        } else {
            host_matches_subdomain_or_exact(norm_host, pat, true)
        }
    }
}

fn match_glob_url(parsed: &Url, host_lower: &str, full_url: &str, pattern: &str) -> bool {
    let pat = pattern.trim();
    if pat.is_empty() || pat.len() > MAX_GLOB_PATTERN_LEN {
        return false;
    }
    let pat_lower = pat.to_ascii_lowercase();
    if pat_lower.contains("://") {
        glob_match(&pat_lower, &full_url.to_ascii_lowercase())
    } else {
        let mut host_and_path = String::with_capacity(host_lower.len() + parsed.path().len() + 16);
        host_and_path.push_str(host_lower);
        if let Some(port) = parsed.port() {
            host_and_path.push(':');
            host_and_path.push_str(&port.to_string());
        }
        host_and_path.push_str(&parsed.path().to_ascii_lowercase());
        if let Some(q) = parsed.query() {
            host_and_path.push('?');
            host_and_path.push_str(&q.to_ascii_lowercase());
        }
        glob_match(&pat_lower, &host_and_path)
            || (!pat_lower.contains('/') && glob_match(&pat_lower, host_lower))
    }
}

/// Linear-space two-pointer glob matcher supporting `*` and `?` without exponential backtracking.
fn glob_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let (mut star_pi, mut star_ti) = (None, 0usize);

    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star_pi = Some(pi);
            star_ti = ti;
            pi += 1;
        } else if let Some(sp) = star_pi {
            pi = sp + 1;
            star_ti += 1;
            ti = star_ti;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

fn match_regex_url(full_url: &str, pattern: &str) -> bool {
    let pat = pattern.trim();
    if pat.is_empty() || pat.len() > MAX_REGEX_PATTERN_LEN {
        return false;
    }
    static REGEX_CACHE: OnceLock<Mutex<HashMap<String, Option<Regex>>>> = OnceLock::new();
    let cache = REGEX_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = cache.lock() {
        if let Some(cached) = guard.get(pat) {
            return cached.as_ref().is_some_and(|re| re.is_match(full_url));
        }
    }
    let compiled = RegexBuilder::new(pat)
        .size_limit(MAX_REGEX_SIZE_BYTES)
        .build()
        .ok();
    let matched = compiled.as_ref().is_some_and(|re| re.is_match(full_url));
    if let Ok(mut guard) = cache.lock() {
        if guard.len() >= MAX_CACHED_REGEXES && !guard.contains_key(pat) {
            guard.clear();
        }
        guard.insert(pat.to_string(), compiled);
    }
    matched
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(
        id: &str,
        target: &str,
        match_type: SpaceRouteMatchType,
        pattern: &str,
        behavior: SpaceRouteBehavior,
        priority: i32,
    ) -> SpaceRoutingRule {
        SpaceRoutingRule {
            id: id.into(),
            target_workspace_id: target.into(),
            match_type,
            pattern: pattern.into(),
            behavior,
            enabled: true,
            priority,
            label: None,
        }
    }

    #[test]
    fn domain_glob_regex_priority_and_already_in_target() {
        let rules = vec![
            rule(
                "r-regex",
                "ws-research",
                SpaceRouteMatchType::Regex,
                r"^https://docs\.rs/.*$",
                SpaceRouteBehavior::OpenInBackground,
                10,
            ),
            rule(
                "r-glob",
                "ws-work",
                SpaceRouteMatchType::Glob,
                "github.com/myorg/*",
                SpaceRouteBehavior::SwitchAndOpen,
                10,
            ),
            rule(
                "r-domain",
                "ws-default",
                SpaceRouteMatchType::Domain,
                "github.com",
                SpaceRouteBehavior::Ask,
                10,
            ),
            rule(
                "r-high-glob",
                "ws-work",
                SpaceRouteMatchType::Glob,
                "*.atlassian.net/*",
                SpaceRouteBehavior::SwitchAndOpen,
                50,
            ),
        ];
        let guard = OAuthGuardConfig::default();

        // Same priority (10): Domain outranks Glob on github.com/myorg/repo
        let d1 = SpaceRouter::evaluate(
            "https://github.com/myorg/repo",
            "ws-research",
            None,
            &rules,
            &guard,
        );
        assert_eq!(
            d1,
            SpaceRouteDecision::Route {
                rule_id: "r-domain".into(),
                target_workspace_id: "ws-default".into(),
                behavior: SpaceRouteBehavior::Ask,
                match_type: SpaceRouteMatchType::Domain,
            }
        );

        // Already in target workspace
        let d_same = SpaceRouter::evaluate(
            "https://github.com/myorg/repo",
            "ws-default",
            None,
            &rules,
            &guard,
        );
        assert_eq!(
            d_same,
            SpaceRouteDecision::AlreadyInTarget {
                workspace_id: "ws-default".into(),
                rule_id: "r-domain".into(),
            }
        );

        // Higher priority glob wins
        let d_jira = SpaceRouter::evaluate(
            "https://team.atlassian.net/browse/AE-1",
            "ws-default",
            None,
            &rules,
            &guard,
        );
        assert_eq!(
            d_jira,
            SpaceRouteDecision::Route {
                rule_id: "r-high-glob".into(),
                target_workspace_id: "ws-work".into(),
                behavior: SpaceRouteBehavior::SwitchAndOpen,
                match_type: SpaceRouteMatchType::Glob,
            }
        );

        // Regex match
        let d_docs = SpaceRouter::evaluate(
            "https://docs.rs/regex/latest",
            "ws-default",
            None,
            &rules,
            &guard,
        );
        assert_eq!(
            d_docs,
            SpaceRouteDecision::Route {
                rule_id: "r-regex".into(),
                target_workspace_id: "ws-research".into(),
                behavior: SpaceRouteBehavior::OpenInBackground,
                match_type: SpaceRouteMatchType::Regex,
            }
        );

        // Non-routable schemes return NoMatch
        assert_eq!(
            SpaceRouter::evaluate("aether://settings", "ws-default", None, &rules, &guard),
            SpaceRouteDecision::NoMatch
        );
        assert_eq!(
            SpaceRouter::evaluate("javascript:alert(1)", "ws-default", None, &rules, &guard),
            SpaceRouteDecision::NoMatch
        );
    }

    #[test]
    fn oauth_sso_guard_prevents_redirect_loops_across_all_patterns() {
        let rules = vec![
            rule(
                "r-all",
                "ws-work",
                SpaceRouteMatchType::Glob,
                "*",
                SpaceRouteBehavior::SwitchAndOpen,
                1,
            ),
            rule(
                "r-google",
                "ws-personal",
                SpaceRouteMatchType::Domain,
                "accounts.google.com",
                SpaceRouteBehavior::SwitchAndOpen,
                100,
            ),
        ];
        let guard = OAuthGuardConfig {
            extra_sso_hosts: vec!["sso.example.com".into(), "idp.example.com".into()],
            ..Default::default()
        };

        let sso_urls = [
            "https://accounts.google.com/o/oauth2/v2/auth?client_id=123",
            "https://login.microsoftonline.com/common/oauth2/v2.0/authorize",
            "https://github.com/login/oauth/authorize?client_id=abc",
            "https://acme.okta.com/app/slack/sso/saml",
            "https://dev-tenant.auth0.com/authorize?scope=openid",
            "https://sso.example.com/auth?foo=1&redirect_uri=https%3A%2F%2Fapp.example.com%2Fcb",
            "https://idp.example.com/saml?SAMLRequest=PHNhbWxw",
            "https://sso.example.com/cb#redirect_uri=https%3A%2F%2Fapp.example.com%2Fcb",
        ];

        for u in sso_urls {
            let decision = SpaceRouter::evaluate(u, "ws-work", Some("tab-42"), &rules, &guard);
            assert!(
                matches!(decision, SpaceRouteDecision::BypassedOAuth { .. }),
                "expected BypassedOAuth for {u}, got {decision:?}"
            );
        }

        // Disabled guard allows explicit rule match
        let disabled_guard = OAuthGuardConfig {
            enabled: false,
            ..Default::default()
        };
        let routed = SpaceRouter::evaluate(
            "https://accounts.google.com/signin",
            "ws-work",
            Some("tab-42"),
            &rules,
            &disabled_guard,
        );
        assert!(matches!(routed, SpaceRouteDecision::Route { .. }));
    }

    #[test]
    fn invalid_regex_and_wildcard_subdomain_matching_are_safe() {
        let rules = vec![
            rule(
                "r-bad-re",
                "ws-work",
                SpaceRouteMatchType::Regex,
                "([unclosed",
                SpaceRouteBehavior::SwitchAndOpen,
                100,
            ),
            rule(
                "r-wild",
                "ws-work",
                SpaceRouteMatchType::Domain,
                "*.internal.dev",
                SpaceRouteBehavior::SwitchAndOpen,
                10,
            ),
        ];
        let guard = OAuthGuardConfig::default();

        // Bad regex never panics and falls through cleanly
        assert_eq!(
            SpaceRouter::evaluate(
                "https://api.internal.dev/v1",
                "ws-default",
                None,
                &rules,
                &guard
            ),
            SpaceRouteDecision::Route {
                rule_id: "r-wild".into(),
                target_workspace_id: "ws-work".into(),
                behavior: SpaceRouteBehavior::SwitchAndOpen,
                match_type: SpaceRouteMatchType::Domain,
            }
        );

        // `*.internal.dev` matches subdomains, not bare `internal.dev`
        assert_eq!(
            SpaceRouter::evaluate("https://internal.dev/", "ws-default", None, &rules, &guard),
            SpaceRouteDecision::NoMatch
        );
    }

    #[test]
    fn oauth_bypass_ignores_arbitrary_hosts_and_matches_bracketed_ipv6() {
        let rules = vec![
            rule(
                "r-all",
                "ws-work",
                SpaceRouteMatchType::Glob,
                "*",
                SpaceRouteBehavior::SwitchAndOpen,
                1,
            ),
            rule(
                "r-v6",
                "ws-lab",
                SpaceRouteMatchType::Domain,
                "[::1]:8443",
                SpaceRouteBehavior::SwitchAndOpen,
                50,
            ),
        ];
        let guard = OAuthGuardConfig::default();

        // Arbitrary hosts (even with generic login./auth./sso./idp. prefixes) must NOT bypass Space routing.
        for non_sso in [
            "https://evil-shop.example/checkout?redirect_uri=https%3A%2F%2Ffoo.example",
            "https://login.evil.example/cb?redirect_uri=https%3A%2F%2Ffoo.example",
            "https://auth.evil.example/cb?SAMLRequest=PHNhbWxw",
            "https://sso.evil.example/cb#redirect_uri=https%3A%2F%2Ffoo.example",
            "https://idp.evil.example/cb#SAMLRequest=PHNhbWxw",
        ] {
            let decision =
                SpaceRouter::evaluate(non_sso, "ws-personal", Some("tab-1"), &rules, &guard);
            assert!(
                matches!(decision, SpaceRouteDecision::Route { .. }),
                "expected Route for untrusted host {non_sso}, got {decision:?}"
            );
        }

        // Bracketed IPv6 domain rule with port matches cleanly.
        let v6_decision = SpaceRouter::evaluate(
            "https://[::1]:8443/app",
            "ws-personal",
            None,
            &rules,
            &guard,
        );
        assert_eq!(
            v6_decision,
            SpaceRouteDecision::Route {
                rule_id: "r-v6".into(),
                target_workspace_id: "ws-lab".into(),
                behavior: SpaceRouteBehavior::SwitchAndOpen,
                match_type: SpaceRouteMatchType::Domain,
            }
        );
    }
}
