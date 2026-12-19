//! Single-pass network request blocking, malware/cryptominer evaluation,
//! rule categorization, and `$redirect` surrogate response assembly.

use adblock::request::Request;
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine as _;

use crate::scriptlets;
use crate::threat::{
    is_cookie_banner_request, is_cryptominer, is_exempt_infrastructure_path_parts,
};
use crate::url_utils::{
    is_local_host_fast, parse_request_target_fast, parse_source_host_fast,
    same_registrable_domain_fast,
};
use crate::{BlockDecision, ShieldEngine};

impl ShieldEngine {
    /// Backwards-compatible request check; treats `resource_type == "document"` as main frame.
    pub fn should_block(
        &self,
        url: &str,
        resource_type: &str,
        source_url: &str,
        tab_id: Option<&str>,
    ) -> BlockDecision {
        let normalized_type = normalize_resource_type(resource_type);
        let is_main_frame = normalized_type == "document";
        self.evaluate_network_request_normalized(
            url,
            normalized_type,
            source_url,
            tab_id,
            is_main_frame,
        )
    }

    /// Alias for `should_block`.
    pub fn check_request(
        &self,
        url: &str,
        resource_type: &str,
        source_url: &str,
        tab_id: Option<&str>,
    ) -> BlockDecision {
        self.should_block(url, resource_type, source_url, tab_id)
    }

    /// Evaluates an outbound network request with explicit `is_main_frame` distinction so
    /// third-party ad/tracker `<iframe>` (`subdocument`) requests ARE blocked while top-level
    /// documents are checked against Safe Browsing / Malware rules.
    pub fn check_request_with_frame(
        &self,
        url: &str,
        resource_type: &str,
        source_url: &str,
        tab_id: Option<&str>,
        is_main_frame: bool,
    ) -> BlockDecision {
        self.evaluate_network_request_fast(url, resource_type, source_url, tab_id, is_main_frame)
    }

    /// Single-pass network request decision helper.
    ///
    /// Performs URL validation, scheme/host normalization, local-host filtering, source
    /// allowlist & per-site override policy resolution, built-in privacy/malware/exemption
    /// checks, and `adblock-rust` filter matching in one normalized pass without redundant
    /// string allocations or repeated URL parses.
    pub fn evaluate_network_request_fast(
        &self,
        url: &str,
        resource_type: &str,
        source_url: &str,
        tab_id: Option<&str>,
        is_main_frame: bool,
    ) -> BlockDecision {
        let mut normalized_type = normalize_resource_type(resource_type);
        if !is_main_frame && normalized_type == "document" {
            normalized_type = "subdocument";
        }
        self.evaluate_network_request_normalized(
            url,
            normalized_type,
            source_url,
            tab_id,
            is_main_frame,
        )
    }

    fn evaluate_network_request_normalized(
        &self,
        url: &str,
        normalized_type: &'static str,
        source_url: &str,
        tab_id: Option<&str>,
        is_main_frame: bool,
    ) -> BlockDecision {
        if !self.config.enabled {
            return allow_decision();
        }

        // Single-pass request URL validation and host/path extraction (borrowing when ASCII lowercase).
        let Some(req) = parse_request_target_fast(url) else {
            return allow_decision();
        };
        if is_local_host_fast(req.host.as_ref(), req.is_preparsed_safe) {
            return allow_decision();
        }

        // Single-pass source host extraction + allowlist lookup.
        let (parsed_source_host, source_is_preparsed_safe, source_whitelisted) =
            parse_source_host_fast(source_url, &self.whitelist);

        let (effective_source, effective_source_host) = match parsed_source_host.as_deref() {
            Some(src_host) => (source_url.trim(), src_host),
            None => ("", req.host.as_ref()),
        };

        let policy = self.effective_policy_for_host(effective_source_host);

        // Per-site "Block All Scripts" override (skipped for whitelisted or disabled-override sites)
        if !source_whitelisted
            && policy.enabled
            && !is_main_frame
            && normalized_type == "script"
            && policy.block_scripts
        {
            self.record_block("ad", tab_id, effective_source_host, false);
            return BlockDecision {
                blocked: true,
                category: Some("script".to_string()),
                rule: Some("aether:site-override:block-scripts".to_string()),
                redirect_mime: Some("application/javascript; charset=utf-8".to_string()),
                redirect_body: Some("(function(){})();".to_string()),
                redirect_is_base64: false,
            };
        }

        let should_check_malware =
            (self.config.safe_browsing && policy.block_malware) || policy.block_cryptominers;
        let should_check_subresource_lists = !source_whitelisted
            && policy.enabled
            && !is_main_frame
            && (policy.block_ads
                || policy.block_trackers
                || policy.block_annoyances
                || policy.block_cookie_banners);

        if !should_check_malware && !should_check_subresource_lists {
            return allow_decision();
        }

        let request = if req.is_preparsed_safe && source_is_preparsed_safe {
            let src_host_str = parsed_source_host.as_deref().unwrap_or("");
            let third_party = src_host_str.is_empty()
                || !same_registrable_domain_fast(req.host.as_ref(), src_host_str);
            Request::preparsed(
                req.normalized_url.as_ref(),
                req.host.as_ref(),
                src_host_str,
                normalized_type,
                third_party,
                "GET",
            )
        } else {
            match Request::new(
                req.normalized_url.as_ref(),
                effective_source,
                normalized_type,
                "GET",
            ) {
                Ok(r) => r,
                Err(_) => return allow_decision(),
            }
        };

        // 1. Malware & Cryptominer engine (evaluates BEFORE whitelist/override early-allow and
        // `.well-known/` exemption so adblock whitelisting never disables Safe Browsing for
        // third-party subresources or malware payloads).
        if should_check_malware {
            let res = self.malware_engine.check_network_request(&request);
            if res.should_block() {
                let matched_rule = res.filter.as_ref().and_then(|f| f.raw_line.as_deref());
                let cat = if is_cryptominer(req.normalized_url.as_ref(), matched_rule) {
                    "cryptominer"
                } else {
                    "malware"
                };
                let allowed_by_toggle = match cat {
                    "cryptominer" => policy.block_cryptominers,
                    _ => policy.block_malware && self.config.safe_browsing,
                };
                if allowed_by_toggle && (!is_main_frame || cat == "malware") {
                    self.record_block(cat, tab_id, effective_source_host, false);
                    return build_block_decision(
                        cat,
                        matched_rule.map(str::to_string),
                        res.redirect.as_deref(),
                        req.normalized_url.as_ref(),
                        normalized_type,
                        false, // never serve surrogate for malware
                    );
                }
            }
        }

        if !should_check_subresource_lists {
            return allow_decision();
        }

        // Strict path-only exemption for standard ACME/OIDC `.well-known`, WAF challenges & SSO
        let norm_path = req.normalized_path_cow();
        if is_exempt_infrastructure_path_parts(
            req.host.as_ref(),
            norm_path.as_ref(),
            parsed_source_host.as_deref().unwrap_or(""),
            normalized_type,
        ) {
            return allow_decision();
        }

        // 2. Unified content engine (ads, trackers, annoyances & cookie banners in a single pass).
        let res = self.content_engine.check_network_request(&request);
        if res.should_block() {
            let matched_rule = res.filter.as_ref().and_then(|f| f.raw_line.as_deref());
            if self.is_tracker_rule(matched_rule) {
                if policy.block_trackers {
                    self.record_block("tracker", tab_id, effective_source_host, false);
                    return build_block_decision(
                        "tracker",
                        matched_rule.map(str::to_string),
                        res.redirect.as_deref(),
                        req.normalized_url.as_ref(),
                        normalized_type,
                        true,
                    );
                }
            } else if self.is_annoyance_rule(matched_rule) {
                let is_cookie_cmp =
                    is_cookie_banner_request(req.normalized_url.as_ref(), matched_rule);
                let should_enforce = if is_cookie_cmp {
                    policy.block_cookie_banners
                } else {
                    policy.block_annoyances
                };
                if should_enforce {
                    let cat = if is_cookie_cmp { "cookie" } else { "annoyance" };
                    self.record_block(cat, tab_id, effective_source_host, is_cookie_cmp);
                    return build_block_decision(
                        cat,
                        matched_rule.map(str::to_string),
                        res.redirect.as_deref(),
                        req.normalized_url.as_ref(),
                        normalized_type,
                        true,
                    );
                }
            } else if policy.block_ads {
                self.record_block("ad", tab_id, effective_source_host, false);
                return build_block_decision(
                    "ad",
                    matched_rule.map(str::to_string),
                    res.redirect.as_deref(),
                    req.normalized_url.as_ref(),
                    normalized_type,
                    true,
                );
            }
        }

        allow_decision()
    }
}

fn build_block_decision(
    category: &str,
    matched_rule: Option<String>,
    engine_redirect: Option<&str>,
    url: &str,
    resource_type: &str,
    allow_fallback_surrogate: bool,
) -> BlockDecision {
    let mut redirect_mime = None;
    let mut redirect_body = None;
    let mut redirect_is_base64 = false;

    if let Some(data_url) = engine_redirect {
        if let Some((mime, bytes)) = scriptlets::decode_adblock_redirect_data_url(data_url) {
            if mime.starts_with("image/") || mime.starts_with("application/octet-stream") {
                redirect_body = Some(B64.encode(&bytes));
                redirect_is_base64 = true;
            } else if let Ok(text) = String::from_utf8(bytes.clone()) {
                redirect_body = Some(text);
                redirect_is_base64 = false;
            } else {
                redirect_body = Some(B64.encode(&bytes));
                redirect_is_base64 = true;
            }
            redirect_mime = Some(mime);
        }
    } else if allow_fallback_surrogate {
        if let Some((mime, bytes)) = scriptlets::fallback_surrogate_for_request(url, resource_type)
        {
            if mime.starts_with("image/") {
                redirect_body = Some(B64.encode(&bytes));
                redirect_is_base64 = true;
            } else if let Ok(text) = String::from_utf8(bytes) {
                redirect_body = Some(text);
                redirect_is_base64 = false;
            }
            redirect_mime = Some(mime);
        }
    }

    BlockDecision {
        blocked: true,
        category: Some(category.to_string()),
        rule: matched_rule.or_else(|| Some(format!("adblock-rust:{category}"))),
        redirect_mime,
        redirect_body,
        redirect_is_base64,
    }
}

fn allow_decision() -> BlockDecision {
    BlockDecision {
        blocked: false,
        category: None,
        rule: None,
        redirect_mime: None,
        redirect_body: None,
        redirect_is_base64: false,
    }
}

pub(crate) fn normalize_resource_type(raw: &str) -> &'static str {
    if raw.eq_ignore_ascii_case("mainframe")
        || raw.eq_ignore_ascii_case("main_frame")
        || raw.eq_ignore_ascii_case("document")
    {
        "document"
    } else if raw.eq_ignore_ascii_case("subframe")
        || raw.eq_ignore_ascii_case("sub_frame")
        || raw.eq_ignore_ascii_case("subdocument")
        || raw.eq_ignore_ascii_case("iframe")
    {
        "subdocument"
    } else if raw.eq_ignore_ascii_case("script") {
        "script"
    } else if raw.eq_ignore_ascii_case("stylesheet") || raw.eq_ignore_ascii_case("css") {
        "stylesheet"
    } else if raw.eq_ignore_ascii_case("image") || raw.eq_ignore_ascii_case("img") {
        "image"
    } else if raw.eq_ignore_ascii_case("font") {
        "font"
    } else if raw.eq_ignore_ascii_case("xhr")
        || raw.eq_ignore_ascii_case("fetch")
        || raw.eq_ignore_ascii_case("xmlhttprequest")
    {
        "xmlhttprequest"
    } else if raw.eq_ignore_ascii_case("media") {
        "media"
    } else if raw.eq_ignore_ascii_case("websocket") {
        "websocket"
    } else if raw.eq_ignore_ascii_case("ping") || raw.eq_ignore_ascii_case("beacon") {
        "ping"
    } else if raw.eq_ignore_ascii_case("object") {
        "object"
    } else {
        "other"
    }
}
