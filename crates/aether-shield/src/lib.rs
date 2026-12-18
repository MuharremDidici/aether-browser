//! Aether Shield — Multi-Category Ad, Tracker, Cryptominer, Malware, Phishing & Annoyance Blocker
//! powered by Brave's `adblock` (`adblock-rust`) engine + live community filter lists,
//! `$redirect` surrogate resources, 35+ uBO/Brave scriptlets, deterministic per-session +
//! per-eTLD+1 anti-fingerprinting (main frame + iframes), IDN homograph protection,
//! and binary engine snapshot caching.

pub mod bounce;
pub mod cname;
pub mod cosmetic;
pub mod scriptlets;
pub mod snapshot;
pub mod threat;
pub mod updater;

use std::borrow::Cow;
use std::collections::hash_map::RandomState;
use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasher, Hasher};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use adblock::request::Request;
use adblock::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine as _;

use aether_core::models::{ShieldConfig, ShieldStats, SiteShieldOverride};
pub use bounce::{BounceTracker, DEFAULT_BOUNCE_WINDOW_MS};
pub use cname::CnameUncloakDecision;
pub use threat::{
    check_typosquatting, detect_suspicious_page_signals, is_safe_local_file_url,
    is_valid_view_source_url, sanitize_copied_url, SuspiciousPageReport, SuspiciousSignal,
    SuspiciousSignalKind, ThreatInfo, TyposquattingMatch,
};
pub use updater::{
    count_active_rules, custom_list_id_for_url, read_cached_categorized_lists,
    read_cached_lists_from_disk, register_custom_filter_url, save_filter_list_metadata,
    set_filter_list_enabled, unregister_custom_filter_url, update_filter_lists_sync,
    update_filter_lists_with_proxy_sync, CategorizedRuleList, CommunityFilterListSpec,
    CustomFilterListEntry, FilterCategory, FilterListStatus, FilterUpdateResult,
    COMMUNITY_FILTER_LISTS, MAX_FILTER_LIST_BYTES,
};

use cosmetic::extract_generic_selectors;
use snapshot::{
    cached_lists_fingerprint, compile_categorized_engines, compile_categorized_engines_owned,
};
use threat::{is_cookie_banner_request, is_cryptominer, is_exempt_infrastructure_path_parts};

pub(crate) const EASYLIST_ADS: &str = include_str!("../filters/easylist_ads.txt");
pub(crate) const EASYPRIVACY_TRACKERS: &str = include_str!("../filters/easyprivacy_trackers.txt");
pub(crate) const TURKISH_REGIONAL_ADS: &str = include_str!("../filters/turkish_regional_ads.txt");
pub(crate) const COSMETIC_RULES: &str = include_str!("../filters/cosmetic_rules.txt");
pub(crate) const MALWARE_PHISHING: &str = include_str!("../filters/malware_phishing.txt");
pub(crate) const ANNOYANCES_COOKIES: &str = include_str!("../filters/annoyances_cookies.txt");

const MAX_PER_ORIGIN_BLOCKED_ENTRIES: usize = 2_000;
const PER_ORIGIN_EVICT_TARGET: usize = 1_500;

#[derive(Debug, Clone)]
pub struct BlockDecision {
    pub blocked: bool,
    pub category: Option<String>,
    pub rule: Option<String>,
    pub redirect_mime: Option<String>,
    pub redirect_body: Option<String>,
    pub redirect_is_base64: bool,
}

impl BlockDecision {
    /// Decodes the surrogate redirect body into raw response bytes (handles both UTF-8 text and base64 binary).
    pub fn redirect_bytes(&self) -> Option<Vec<u8>> {
        let body = self.redirect_body.as_ref()?;
        if self.redirect_is_base64 {
            B64.decode(body).ok()
        } else {
            Some(body.as_bytes().to_vec())
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct EffectivePolicy {
    pub(crate) enabled: bool,
    pub(crate) block_ads: bool,
    pub(crate) block_trackers: bool,
    pub(crate) block_cryptominers: bool,
    pub(crate) block_malware: bool,
    pub(crate) block_annoyances: bool,
    pub(crate) block_cookie_banners: bool,
    pub(crate) block_scripts: bool,
    pub(crate) anti_fingerprint: bool,
    pub(crate) block_third_party_cookies: bool,
    pub(crate) https_only: bool,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct OriginBlockEntry {
    pub(crate) count: u64,
    pub(crate) last_seen: u64,
}

#[derive(Debug, Default)]
pub(crate) struct ShieldAtomicStats {
    pub(crate) total_blocked: AtomicU64,
    pub(crate) ad_block_count: AtomicU64,
    pub(crate) tracker_block_count: AtomicU64,
    pub(crate) cryptominer_block_count: AtomicU64,
    pub(crate) malware_block_count: AtomicU64,
    pub(crate) https_upgrades: AtomicU64,
    pub(crate) tracking_params_stripped: AtomicU64,
    pub(crate) popups_blocked: AtomicU64,
    pub(crate) cookie_banners_blocked: AtomicU64,
    pub(crate) estimated_bytes_saved: AtomicU64,
    pub(crate) estimated_time_saved_ms: AtomicU64,
}

#[derive(Debug, Default)]
pub(crate) struct ShieldDetailStats {
    pub(crate) per_tab_blocked: HashMap<String, u64>,
    pub(crate) per_origin_blocked: HashMap<String, OriginBlockEntry>,
    pub(crate) origin_block_seq: u64,
}

#[cfg(test)]
#[derive(Debug, Clone)]
pub(crate) struct ParsedUrlParts<'a> {
    pub(crate) scheme: Cow<'a, str>,
    pub(crate) host: Cow<'a, str>,
    pub(crate) path: Cow<'a, str>,
}

pub struct ShieldEngine {
    pub(crate) config: ShieldConfig,
    pub(crate) atomic_stats: ShieldAtomicStats,
    pub(crate) detail_stats: Mutex<ShieldDetailStats>,
    pub(crate) ad_engine: Engine,
    pub(crate) tracker_engine: Engine,
    pub(crate) malware_engine: Engine,
    pub(crate) annoyance_engine: Engine,
    pub(crate) whitelist: HashSet<String>,
    pub(crate) site_overrides: HashMap<String, SiteShieldOverride>,
    pub(crate) generic_ad_selectors: Vec<String>,
    pub(crate) generic_annoyance_selectors: Vec<String>,
    pub(crate) has_compiled_community_lists: bool,
    pub(crate) compiled_lists_fp: Option<[u8; 32]>,
    pub(crate) filter_statuses: Vec<FilterListStatus>,
    pub(crate) cache_dir: Option<std::path::PathBuf>,
    pub(crate) total_rule_count: usize,
    pub(crate) session_seed: u64,
    pub(crate) cached_anti_fp_script: String,
    pub(crate) cached_wildcard_cosmetic_script: String,
    pub(crate) last_snapshot_fast_boot: bool,
}

impl ShieldEngine {
    pub fn new(config: ShieldConfig) -> Self {
        let compiled = compile_categorized_engines(&config, &[]);

        let mut filter_statuses = vec![FilterListStatus {
            id: "aether-embedded".to_string(),
            name: "Aether Built-in Core (Ads, Trackers, Malware, Cookies)".to_string(),
            rule_count: compiled.total_rules,
            last_updated: 0,
            enabled: true,
            etag: None,
            last_modified: None,
        }];
        for spec in COMMUNITY_FILTER_LISTS {
            filter_statuses.push(FilterListStatus {
                id: spec.id.to_string(),
                name: spec.name.to_string(),
                rule_count: 0,
                last_updated: 0,
                enabled: true,
                etag: None,
                last_modified: None,
            });
        }

        let mut engine = Self::build_with_engines(
            config,
            compiled.ad_engine,
            compiled.tracker_engine,
            compiled.malware_engine,
            compiled.annoyance_engine,
            filter_statuses,
            compiled.total_rules,
        );
        engine.rebuild_script_caches();
        engine
    }

    /// Creates an empty `ShieldEngine` without compiling embedded rulesets, intended for
    /// fast startup paths that immediately populate engines via `load_snapshot_from_disk`
    /// or `load_cached_lists`.
    pub fn new_empty(config: ShieldConfig) -> Self {
        let mut filter_statuses = vec![FilterListStatus {
            id: "aether-embedded".to_string(),
            name: "Aether Built-in Core (Ads, Trackers, Malware, Cookies)".to_string(),
            rule_count: 0,
            last_updated: 0,
            enabled: true,
            etag: None,
            last_modified: None,
        }];
        for spec in COMMUNITY_FILTER_LISTS {
            filter_statuses.push(FilterListStatus {
                id: spec.id.to_string(),
                name: spec.name.to_string(),
                rule_count: 0,
                last_updated: 0,
                enabled: true,
                etag: None,
                last_modified: None,
            });
        }

        Self::build_with_engines(
            config,
            Engine::default(),
            Engine::default(),
            Engine::default(),
            Engine::default(),
            filter_statuses,
            0,
        )
    }

    fn build_with_engines(
        config: ShieldConfig,
        ad_engine: Engine,
        tracker_engine: Engine,
        malware_engine: Engine,
        annoyance_engine: Engine,
        filter_statuses: Vec<FilterListStatus>,
        total_rule_count: usize,
    ) -> Self {
        let whitelist = build_whitelist(&config.custom_whitelist);
        let site_overrides = build_site_overrides(&config.site_overrides);
        let generic_ad_selectors = extract_generic_selectors(COSMETIC_RULES);
        let generic_annoyance_selectors = extract_generic_selectors(ANNOYANCES_COOKIES);

        Self {
            config,
            atomic_stats: ShieldAtomicStats::default(),
            detail_stats: Mutex::new(ShieldDetailStats::default()),
            ad_engine,
            tracker_engine,
            malware_engine,
            annoyance_engine,
            whitelist,
            site_overrides,
            generic_ad_selectors,
            generic_annoyance_selectors,
            has_compiled_community_lists: false,
            compiled_lists_fp: None,
            filter_statuses,
            cache_dir: None,
            total_rule_count,
            session_seed: generate_session_seed(),
            cached_anti_fp_script: String::new(),
            cached_wildcard_cosmetic_script: String::new(),
            last_snapshot_fast_boot: false,
        }
    }

    /// Returns `true` if the most recent `load_snapshot_from_disk` call used the fast
    /// `(len, mtime)` warm-boot path and skipped reading/hashing raw `.txt` filter files.
    pub fn last_snapshot_used_fast_boot(&self) -> bool {
        self.last_snapshot_fast_boot
    }

    pub fn session_seed(&self) -> u64 {
        self.session_seed
    }

    pub fn config(&self) -> &ShieldConfig {
        &self.config
    }

    pub fn update_config(&mut self, mut config: ShieldConfig) -> ShieldConfig {
        // Normalize custom_whitelist and site_overrides consistently
        let mut seen_wl = HashSet::new();
        config.custom_whitelist = config
            .custom_whitelist
            .into_iter()
            .map(|h| normalize_hostname(&h))
            .filter(|h| !h.is_empty() && seen_wl.insert(h.clone()))
            .collect();

        let normalized_overrides = build_site_overrides(&config.site_overrides);
        config.site_overrides = normalized_overrides.clone();

        let blocklist_changed = self.config.custom_blocklist != config.custom_blocklist
            || self.config.disabled_filter_lists != config.disabled_filter_lists;
        let disabled_changed = self.config.disabled_filter_lists != config.disabled_filter_lists;
        let scripts_changed = blocklist_changed
            || self.config.enabled != config.enabled
            || self.config.block_ads != config.block_ads
            || self.config.block_annoyances != config.block_annoyances
            || self.config.block_cookie_banners != config.block_cookie_banners
            || self.config.anti_fingerprint != config.anti_fingerprint
            || self.config.custom_whitelist != config.custom_whitelist
            || self.config.site_overrides != config.site_overrides;

        self.whitelist = build_whitelist(&config.custom_whitelist);
        self.site_overrides = normalized_overrides;
        if blocklist_changed {
            let mut disk_lists = Vec::new();
            if let Some(cache_dir) = self.cache_dir.clone() {
                if disabled_changed {
                    let _ = updater::sync_disabled_filter_lists(
                        &cache_dir,
                        &config.disabled_filter_lists,
                    );
                }
                let (categorized, statuses) =
                    self.load_filtered_cached_lists(&cache_dir, &config.disabled_filter_lists);
                self.filter_statuses = Self::combine_filter_statuses(&config, statuses);
                disk_lists = categorized;
            }
            self.has_compiled_community_lists = !disk_lists.is_empty();
            self.compiled_lists_fp = if disk_lists.is_empty() && self.cache_dir.is_none() {
                None
            } else {
                Some(cached_lists_fingerprint(&disk_lists, &self.filter_statuses))
            };
            // Raw filter text is moved into compilation and freed immediately afterwards.
            let compiled = compile_categorized_engines_owned(&config, disk_lists);
            self.ad_engine = compiled.ad_engine;
            self.tracker_engine = compiled.tracker_engine;
            self.malware_engine = compiled.malware_engine;
            self.annoyance_engine = compiled.annoyance_engine;
            self.total_rule_count = compiled.total_rules;
        }
        self.config = config;
        if scripts_changed {
            self.rebuild_script_caches();
        }
        self.config.clone()
    }

    /// Sets or updates a per-site Shield override keyed by normalized hostname.
    pub fn set_site_override(
        &mut self,
        mut site_override: SiteShieldOverride,
    ) -> SiteShieldOverride {
        let host = normalize_hostname(&site_override.host);
        site_override.host = host.clone();
        if !host.is_empty() {
            self.site_overrides
                .insert(host.clone(), site_override.clone());
            self.config
                .site_overrides
                .insert(host, site_override.clone());
            self.rebuild_script_caches();
        }
        site_override
    }

    /// Removes a per-site Shield override.
    pub fn remove_site_override(&mut self, host_or_url: &str) -> bool {
        let host = normalize_hostname(host_or_url);
        if host.is_empty() {
            return false;
        }
        self.config.site_overrides.remove(&host);
        let removed = self.site_overrides.remove(&host).is_some();
        if removed {
            self.rebuild_script_caches();
        }
        removed
    }

    /// Returns whether HTTPS-Only upgrades should apply for the given URL.
    pub fn is_https_only_for(&self, url: &str) -> bool {
        let host = normalize_hostname(url);
        if host.is_empty() || is_local_host(&host) || self.is_whitelisted_host(&host) {
            return false;
        }
        let pol = self.effective_policy_for_host(&host);
        pol.enabled && pol.https_only
    }

    /// Returns whether 3rd-party cookies should be blocked on the given top-level URL.
    pub fn should_block_third_party_cookies(&self, url: &str) -> bool {
        let host = normalize_hostname(url);
        if self.is_whitelisted_host(&host) {
            return false;
        }
        let pol = self.effective_policy_for_host(&host);
        pol.enabled && pol.block_third_party_cookies
    }

    pub fn stats(&self) -> ShieldStats {
        let per_tab_blocked = self
            .detail_stats
            .lock()
            .map(|d| d.per_tab_blocked.clone())
            .unwrap_or_default();
        ShieldStats {
            total_blocked: self.atomic_stats.total_blocked.load(Ordering::Relaxed),
            ad_block_count: self.atomic_stats.ad_block_count.load(Ordering::Relaxed),
            tracker_block_count: self
                .atomic_stats
                .tracker_block_count
                .load(Ordering::Relaxed),
            cryptominer_block_count: self
                .atomic_stats
                .cryptominer_block_count
                .load(Ordering::Relaxed),
            malware_block_count: self
                .atomic_stats
                .malware_block_count
                .load(Ordering::Relaxed),
            https_upgrades: self.atomic_stats.https_upgrades.load(Ordering::Relaxed),
            tracking_params_stripped: self
                .atomic_stats
                .tracking_params_stripped
                .load(Ordering::Relaxed),
            popups_blocked: self.atomic_stats.popups_blocked.load(Ordering::Relaxed),
            cookie_banners_blocked: self
                .atomic_stats
                .cookie_banners_blocked
                .load(Ordering::Relaxed),
            estimated_bytes_saved: self
                .atomic_stats
                .estimated_bytes_saved
                .load(Ordering::Relaxed),
            estimated_time_saved_ms: self
                .atomic_stats
                .estimated_time_saved_ms
                .load(Ordering::Relaxed),
            per_tab_blocked,
        }
    }

    pub fn reset_stats(&mut self) {
        self.atomic_stats.total_blocked.store(0, Ordering::Relaxed);
        self.atomic_stats.ad_block_count.store(0, Ordering::Relaxed);
        self.atomic_stats
            .tracker_block_count
            .store(0, Ordering::Relaxed);
        self.atomic_stats
            .cryptominer_block_count
            .store(0, Ordering::Relaxed);
        self.atomic_stats
            .malware_block_count
            .store(0, Ordering::Relaxed);
        self.atomic_stats.https_upgrades.store(0, Ordering::Relaxed);
        self.atomic_stats
            .tracking_params_stripped
            .store(0, Ordering::Relaxed);
        self.atomic_stats.popups_blocked.store(0, Ordering::Relaxed);
        self.atomic_stats
            .cookie_banners_blocked
            .store(0, Ordering::Relaxed);
        self.atomic_stats
            .estimated_bytes_saved
            .store(0, Ordering::Relaxed);
        self.atomic_stats
            .estimated_time_saved_ms
            .store(0, Ordering::Relaxed);
        if let Ok(mut detail) = self.detail_stats.lock() {
            detail.per_tab_blocked.clear();
            detail.per_origin_blocked.clear();
            detail.origin_block_seq = 0;
        }
    }

    /// Removes a closed tab's blocked-request entry from `stats.per_tab_blocked`.
    pub fn prune_tab(&mut self, tab_id: &str) {
        if let Ok(mut detail) = self.detail_stats.lock() {
            detail.per_tab_blocked.remove(tab_id);
        }
    }

    pub fn record_https_upgrade(&self) {
        self.atomic_stats
            .https_upgrades
            .fetch_add(1, Ordering::Relaxed);
    }

    pub fn record_popup_blocked(&self) {
        self.atomic_stats
            .popups_blocked
            .fetch_add(1, Ordering::Relaxed);
        self.atomic_stats
            .total_blocked
            .fetch_add(1, Ordering::Relaxed);
    }

    pub fn record_cookie_banner_blocked(&self) {
        self.atomic_stats
            .cookie_banners_blocked
            .fetch_add(1, Ordering::Relaxed);
    }

    /// Toggles per-origin whitelist status with strict hostname normalization.
    /// Returns `true` if now whitelisted.
    pub fn toggle_whitelist(&mut self, origin_or_host: &str) -> bool {
        let host = normalize_hostname(origin_or_host);
        if host.is_empty() {
            return false;
        }

        let added = if self.whitelist.remove(&host) {
            self.config
                .custom_whitelist
                .retain(|h| normalize_hostname(h) != host);
            false
        } else {
            self.whitelist.insert(host.clone());
            if !self
                .config
                .custom_whitelist
                .iter()
                .any(|h| normalize_hostname(h) == host)
            {
                self.config.custom_whitelist.push(host);
            }
            true
        };
        self.rebuild_script_caches();
        added
    }

    pub fn is_whitelisted(&self, origin_or_host: &str) -> bool {
        let host = normalize_hostname(origin_or_host);
        self.is_whitelisted_host(&host)
    }

    pub(crate) fn is_whitelisted_host(&self, host: &str) -> bool {
        if host.is_empty() {
            return false;
        }
        matches_domain_set(host, &self.whitelist)
    }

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

        // 2. Ad engine
        if policy.block_ads {
            let res = self.ad_engine.check_network_request(&request);
            if res.should_block() {
                let matched_rule = res.filter.as_ref().and_then(|f| f.raw_line.clone());
                self.record_block("ad", tab_id, effective_source_host, false);
                return build_block_decision(
                    "ad",
                    matched_rule,
                    res.redirect.as_deref(),
                    req.normalized_url.as_ref(),
                    normalized_type,
                    true,
                );
            }
        }

        // 3. Tracker engine
        if policy.block_trackers {
            let res = self.tracker_engine.check_network_request(&request);
            if res.should_block() {
                let matched_rule = res.filter.as_ref().and_then(|f| f.raw_line.clone());
                self.record_block("tracker", tab_id, effective_source_host, false);
                return build_block_decision(
                    "tracker",
                    matched_rule,
                    res.redirect.as_deref(),
                    req.normalized_url.as_ref(),
                    normalized_type,
                    true,
                );
            }
        }

        // 4. Annoyance & Cookie Consent Banner engine
        if policy.block_annoyances || policy.block_cookie_banners {
            let res = self.annoyance_engine.check_network_request(&request);
            if res.should_block() {
                let matched_rule = res.filter.as_ref().and_then(|f| f.raw_line.as_deref());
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
            }
        }

        allow_decision()
    }

    pub(crate) fn global_policy(&self) -> EffectivePolicy {
        EffectivePolicy {
            enabled: self.config.enabled,
            block_ads: self.config.block_ads,
            block_trackers: self.config.block_trackers,
            block_cryptominers: self.config.block_cryptominers,
            block_malware: self.config.block_malware,
            block_annoyances: self.config.block_annoyances,
            block_cookie_banners: self.config.block_cookie_banners,
            block_scripts: false,
            anti_fingerprint: self.config.anti_fingerprint,
            block_third_party_cookies: self.config.block_third_party_cookies,
            https_only: self.config.https_only,
        }
    }

    #[cfg(test)]
    pub(crate) fn effective_policy_for(&self, url_or_host: &str) -> EffectivePolicy {
        let host = normalize_hostname(url_or_host);
        self.effective_policy_for_host(&host)
    }

    pub(crate) fn effective_policy_for_host(&self, host: &str) -> EffectivePolicy {
        let mut pol = self.global_policy();
        if host.is_empty() || self.site_overrides.is_empty() {
            return pol;
        }
        if let Some(ov) = lookup_site_override(host, &self.site_overrides) {
            pol.enabled = self.config.enabled && ov.enabled;
            pol.block_ads = ov.block_ads;
            pol.block_trackers = ov.block_trackers;
            pol.block_scripts = ov.block_scripts;
            pol.anti_fingerprint = ov.anti_fingerprint;
            pol.block_third_party_cookies = ov.block_third_party_cookies;
            pol.https_only = ov.https_only;
        }
        pol
    }

    fn record_block(
        &self,
        category: &str,
        tab_id: Option<&str>,
        origin_host: &str,
        is_cookie_banner: bool,
    ) {
        self.atomic_stats
            .total_blocked
            .fetch_add(1, Ordering::Relaxed);
        if is_cookie_banner {
            self.atomic_stats
                .cookie_banners_blocked
                .fetch_add(1, Ordering::Relaxed);
        }
        let (bytes, time_ms) = match category {
            "ad" => {
                self.atomic_stats
                    .ad_block_count
                    .fetch_add(1, Ordering::Relaxed);
                (85_000, 45)
            }
            "tracker" => {
                self.atomic_stats
                    .tracker_block_count
                    .fetch_add(1, Ordering::Relaxed);
                (22_000, 18)
            }
            "cryptominer" => {
                self.atomic_stats
                    .cryptominer_block_count
                    .fetch_add(1, Ordering::Relaxed);
                (240_000, 350)
            }
            "malware" => {
                self.atomic_stats
                    .malware_block_count
                    .fetch_add(1, Ordering::Relaxed);
                (60_000, 30)
            }
            "cookie" | "annoyance" => (35_000, 22),
            _ => {
                self.atomic_stats
                    .ad_block_count
                    .fetch_add(1, Ordering::Relaxed);
                (40_000, 25)
            }
        };

        self.atomic_stats
            .estimated_bytes_saved
            .fetch_add(bytes, Ordering::Relaxed);
        self.atomic_stats
            .estimated_time_saved_ms
            .fetch_add(time_ms, Ordering::Relaxed);

        if tab_id.is_some() || !origin_host.is_empty() {
            let mut detail = self.detail_stats.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(id) = tab_id {
                if let Some(count) = detail.per_tab_blocked.get_mut(id) {
                    *count += 1;
                } else {
                    detail.per_tab_blocked.insert(id.to_string(), 1);
                }
            }

            if !origin_host.is_empty() {
                detail.origin_block_seq = detail.origin_block_seq.wrapping_add(1);
                let seq = detail.origin_block_seq;
                if let Some(entry) = detail.per_origin_blocked.get_mut(origin_host) {
                    entry.count += 1;
                    entry.last_seen = seq;
                } else {
                    if detail.per_origin_blocked.len() >= MAX_PER_ORIGIN_BLOCKED_ENTRIES {
                        evict_per_origin_blocked_in(&mut detail);
                    }
                    detail.per_origin_blocked.insert(
                        origin_host.to_string(),
                        OriginBlockEntry {
                            count: 1,
                            last_seen: seq,
                        },
                    );
                }
            }
        }
    }
}

fn evict_per_origin_blocked_in(detail: &mut ShieldDetailStats) {
    if detail.per_origin_blocked.len() < MAX_PER_ORIGIN_BLOCKED_ENTRIES {
        return;
    }
    let evict_count = detail
        .per_origin_blocked
        .len()
        .saturating_sub(PER_ORIGIN_EVICT_TARGET)
        .max(1);
    let mut ranked: Vec<(u64, u64, String)> = detail
        .per_origin_blocked
        .iter()
        .map(|(host, entry)| (entry.count, entry.last_seen, host.clone()))
        .collect();
    if evict_count < ranked.len() {
        ranked.select_nth_unstable_by_key(evict_count, |item| (item.0, item.1));
    }
    for (_, _, host) in ranked.into_iter().take(evict_count) {
        detail.per_origin_blocked.remove(&host);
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

fn generate_session_seed() -> u64 {
    let mut hasher = RandomState::new().build_hasher();
    hasher.write_u32(std::process::id());
    hasher.write_u64(aether_core::models::now_millis());
    hasher.finish()
}

pub(crate) fn host_matches_domain(host: &str, domain: &str) -> bool {
    if host == domain {
        return true;
    }
    let prefix_len = host.len().checked_sub(domain.len() + 1);
    matches!(prefix_len, Some(idx) if host.as_bytes().get(idx) == Some(&b'.') && host.ends_with(domain))
}

pub(crate) fn contains_ascii_ignore_case(haystack: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    let hb = haystack.as_bytes();
    let nb = needle.as_bytes();
    if hb.len() < nb.len() {
        return false;
    }
    hb.windows(nb.len()).any(|w| w.eq_ignore_ascii_case(nb))
}

#[inline]
fn ascii_lowercase_cow(s: &str) -> Cow<'_, str> {
    if s.bytes().any(|b| b.is_ascii_uppercase()) {
        Cow::Owned(s.to_ascii_lowercase())
    } else {
        Cow::Borrowed(s)
    }
}

/// Returns `true` if `host` looks like an obfuscated numeric IPv4 (octal, integer,
/// shorthand, or hex) that standard `Ipv4Addr::from_str` rejects and requires `Url::parse`.
fn is_obfuscated_numeric_host(host: &str) -> bool {
    if host.is_empty() {
        return false;
    }
    let is_all_digits_dots = host.bytes().all(|b| b.is_ascii_digit() || b == b'.');
    let has_hex_label = host
        .split('.')
        .any(|lbl| lbl.starts_with("0x") || lbl.starts_with("0X"));
    (is_all_digits_dots || has_hex_label) && host.parse::<std::net::Ipv4Addr>().is_err()
}

/// Fast, zero-`Url::parse` host extractor for ASCII `http(s)://` and `ws(s)://` URLs.
/// Borrows directly when already lowercase ASCII and falls back to `None` when userinfo (`@`),
/// IPv6 brackets, obfuscated numeric IPv4 authorities, or non-ASCII IDNA are present.
pub(crate) fn extract_host_fast_cow<'a>(raw_url: &'a str) -> Option<Cow<'a, str>> {
    extract_host_and_dot_fast_cow(raw_url).map(|(host, _)| host)
}

#[inline]
fn extract_host_and_dot_fast_cow<'a>(raw_url: &'a str) -> Option<(Cow<'a, str>, bool)> {
    let trimmed = raw_url.trim();
    if !trimmed.is_ascii() {
        return None;
    }
    let (scheme_len, _, _) = match_network_scheme_prefix(trimmed)?;
    let after_scheme = &trimmed[scheme_len..];

    let auth_end = after_scheme
        .as_bytes()
        .iter()
        .position(|&b| matches!(b, b'/' | b'?' | b'#'))
        .unwrap_or(after_scheme.len());
    let authority = &after_scheme[..auth_end];
    if authority.is_empty()
        || authority.contains('@')
        || authority.starts_with('[')
        || authority.bytes().any(|b| b.is_ascii_whitespace())
    {
        return None;
    }
    let raw_host = match authority.find(':') {
        Some(idx) => &authority[..idx],
        None => authority,
    };
    let has_trailing_dot = raw_host.ends_with('.');
    let host = raw_host.trim_end_matches('.');
    if host.is_empty() || is_obfuscated_numeric_host(host) {
        return None;
    }
    Some((ascii_lowercase_cow(host), has_trailing_dot))
}

/// Returns `(prefix_len, canonical_scheme_prefix, is_lowercase_scheme)` for `https://`, `http://`, `wss://`, `ws://`.
#[inline]
fn match_network_scheme_prefix(s: &str) -> Option<(usize, &'static str, bool)> {
    let bytes = s.as_bytes();
    if bytes.len() >= 8 && bytes[..8].eq_ignore_ascii_case(b"https://") {
        Some((8, "https://", bytes[..5] == *b"https"))
    } else if bytes.len() >= 7 && bytes[..7].eq_ignore_ascii_case(b"http://") {
        Some((7, "http://", bytes[..4] == *b"http"))
    } else if bytes.len() >= 6 && bytes[..6].eq_ignore_ascii_case(b"wss://") {
        Some((6, "wss://", bytes[..3] == *b"wss"))
    } else if bytes.len() >= 5 && bytes[..5].eq_ignore_ascii_case(b"ws://") {
        Some((5, "ws://", bytes[..2] == *b"ws"))
    } else {
        None
    }
}

struct NormalizedRequestTarget<'a> {
    normalized_url: Cow<'a, str>,
    host: Cow<'a, str>,
    raw_path: Cow<'a, str>,
    is_preparsed_safe: bool,
}

impl<'a> NormalizedRequestTarget<'a> {
    #[inline]
    fn normalized_path_cow(&self) -> Cow<'_, str> {
        ascii_lowercase_cow(self.raw_path.as_ref())
    }
}

fn normalize_scheme_cow<'a>(
    trimmed: &'a str,
    scheme_len: usize,
    canonical_prefix: &'static str,
    is_lower_scheme: bool,
) -> Cow<'a, str> {
    if is_lower_scheme {
        Cow::Borrowed(trimmed)
    } else {
        let mut s = String::with_capacity(trimmed.len());
        s.push_str(canonical_prefix);
        s.push_str(&trimmed[scheme_len..]);
        Cow::Owned(s)
    }
}

fn parse_request_target_fast<'a>(raw_url: &'a str) -> Option<NormalizedRequestTarget<'a>> {
    let trimmed = raw_url.trim();
    let (scheme_len, canonical_prefix, is_lower_scheme) = match_network_scheme_prefix(trimmed)?;

    if trimmed.is_ascii() {
        let rest = &trimmed[scheme_len..];
        let auth_end = rest
            .as_bytes()
            .iter()
            .position(|&b| matches!(b, b'/' | b'?' | b'#'))
            .unwrap_or(rest.len());
        let authority = &rest[..auth_end];
        if !authority.is_empty()
            && !authority.contains('@')
            && !authority.starts_with('[')
            && !authority.bytes().any(|b| b.is_ascii_whitespace())
        {
            let raw_host = match authority.find(':') {
                Some(idx) => &authority[..idx],
                None => authority,
            };
            let has_trailing_dot = raw_host.ends_with('.');
            let host = raw_host.trim_end_matches('.');
            if !host.is_empty() && !is_obfuscated_numeric_host(host) {
                let after_auth = &rest[auth_end..];
                let path_end = after_auth
                    .as_bytes()
                    .iter()
                    .position(|&b| matches!(b, b'?' | b'#'))
                    .unwrap_or(after_auth.len());
                let raw_path = &after_auth[..path_end];
                let path_slice = if raw_path.is_empty() { "/" } else { raw_path };
                return Some(NormalizedRequestTarget {
                    normalized_url: normalize_scheme_cow(
                        trimmed,
                        scheme_len,
                        canonical_prefix,
                        is_lower_scheme,
                    ),
                    host: ascii_lowercase_cow(host),
                    raw_path: Cow::Borrowed(path_slice),
                    is_preparsed_safe: !has_trailing_dot,
                });
            }
        }
    }

    let normalized_url =
        normalize_scheme_cow(trimmed, scheme_len, canonical_prefix, is_lower_scheme);
    let parsed = url::Url::parse(normalized_url.as_ref()).ok()?;
    if !matches!(parsed.scheme(), "http" | "https" | "ws" | "wss") {
        return None;
    }
    let host = normalize_host_str(parsed.host_str()?);
    if host.is_empty() {
        return None;
    }
    let path = parsed.path().to_ascii_lowercase();
    Some(NormalizedRequestTarget {
        normalized_url,
        host: Cow::Owned(host),
        raw_path: Cow::Owned(path),
        is_preparsed_safe: false,
    })
}

fn parse_source_host_fast<'a>(
    source_url: &'a str,
    whitelist: &HashSet<String>,
) -> (Option<Cow<'a, str>>, bool, bool) {
    let trimmed = source_url.trim();
    if trimmed.is_empty() {
        return (None, true, false);
    }
    let is_http =
        match_network_scheme_prefix(trimmed).is_some_and(|(len, _, _)| len == 7 || len == 8);
    if is_http {
        if let Some((src_host, has_trailing_dot)) = extract_host_and_dot_fast_cow(trimmed) {
            let wl = !whitelist.is_empty() && matches_domain_set(src_host.as_ref(), whitelist);
            return (Some(src_host), !has_trailing_dot, wl);
        }
        let norm = normalize_hostname(trimmed);
        let wl = !whitelist.is_empty() && matches_domain_set(&norm, whitelist);
        return (Some(Cow::Owned(norm)), false, wl);
    }

    if whitelist.is_empty()
        || trimmed.eq_ignore_ascii_case("about:blank")
        || trimmed.starts_with("aether://")
        || trimmed.starts_with("data:")
        || trimmed.starts_with("blob:")
    {
        return (None, true, false);
    }
    let norm = normalize_hostname(trimmed);
    let wl = !norm.is_empty() && matches_domain_set(&norm, whitelist);
    (None, false, wl)
}

#[inline]
fn last_two_labels(host: &str) -> &str {
    if let Some(last_dot) = host.rfind('.') {
        if let Some(prev_dot) = host[..last_dot].rfind('.') {
            return &host[prev_dot + 1..];
        }
    }
    host
}

fn registrable_domain_slice(host: &str) -> Option<&str> {
    if host.is_empty() || !host.contains('.') {
        return Some(host);
    }
    if let Some(ps) = aether_core::net::public_suffix_for_host(host) {
        if host == ps {
            return None;
        }
        if let Some(prefix_len) = host.len().checked_sub(ps.len() + 1) {
            if host.as_bytes().get(prefix_len) == Some(&b'.') && host.ends_with(ps) {
                let prefix = &host[..prefix_len];
                let start = prefix.rfind('.').map(|i| i + 1).unwrap_or(0);
                if start < prefix.len() {
                    return Some(&host[start..]);
                }
            }
        }
    }
    Some(last_two_labels(host))
}

fn same_registrable_domain_fast(host_a: &str, host_b: &str) -> bool {
    if host_a.is_empty() || host_b.is_empty() {
        return false;
    }
    if host_a == host_b {
        return true;
    }
    let a_is_ip_like =
        host_a.contains(':') || host_a.bytes().all(|b| b.is_ascii_digit() || b == b'.');
    let b_is_ip_like =
        host_b.contains(':') || host_b.bytes().all(|b| b.is_ascii_digit() || b == b'.');
    if a_is_ip_like || b_is_ip_like {
        return false;
    }
    if last_two_labels(host_a) != last_two_labels(host_b) {
        return false;
    }
    matches!(
        (registrable_domain_slice(host_a), registrable_domain_slice(host_b)),
        (Some(a), Some(b)) if a == b
    )
}

#[cfg(test)]
pub(crate) fn extract_host_fast(raw_url: &str) -> Option<String> {
    extract_host_fast_cow(raw_url).map(Cow::into_owned)
}

#[cfg(test)]
pub(crate) fn parse_url_parts<'a>(raw_url: &'a str) -> Option<ParsedUrlParts<'a>> {
    let trimmed = raw_url.trim();
    if trimmed.is_ascii() {
        let (scheme, rest) = if let Some(r) = trimmed.strip_prefix("https://") {
            ("https", r)
        } else if let Some(r) = trimmed.strip_prefix("http://") {
            ("http", r)
        } else if let Some(r) = trimmed.strip_prefix("wss://") {
            ("wss", r)
        } else if let Some(r) = trimmed.strip_prefix("ws://") {
            ("ws", r)
        } else {
            ("", "")
        };
        if !scheme.is_empty() {
            let auth_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
            let authority = &rest[..auth_end];
            if !authority.is_empty()
                && !authority.contains('@')
                && !authority.starts_with('[')
                && !authority.bytes().any(|b| b.is_ascii_whitespace())
            {
                let host = authority
                    .split(':')
                    .next()
                    .unwrap_or("")
                    .trim_end_matches('.');
                if !host.is_empty() && !is_obfuscated_numeric_host(host) {
                    let after_auth = &rest[auth_end..];
                    let path_end = after_auth.find(['?', '#']).unwrap_or(after_auth.len());
                    let raw_path = &after_auth[..path_end];
                    let path = if raw_path.is_empty() {
                        Cow::Borrowed("/")
                    } else {
                        ascii_lowercase_cow(raw_path)
                    };
                    return Some(ParsedUrlParts {
                        scheme: Cow::Borrowed(scheme),
                        host: ascii_lowercase_cow(host),
                        path,
                    });
                }
            }
        }
    }

    let parsed = url::Url::parse(raw_url).ok()?;
    let scheme = Cow::Owned(parsed.scheme().to_ascii_lowercase());
    let host = Cow::Owned(
        parsed
            .host_str()
            .map(normalize_host_str)
            .unwrap_or_default(),
    );
    let path = Cow::Owned(parsed.path().to_ascii_lowercase());
    Some(ParsedUrlParts { scheme, host, path })
}

fn build_whitelist(items: &[String]) -> HashSet<String> {
    items
        .iter()
        .map(|s| normalize_hostname(s))
        .filter(|s| !s.is_empty())
        .collect()
}

fn build_site_overrides(
    raw: &HashMap<String, SiteShieldOverride>,
) -> HashMap<String, SiteShieldOverride> {
    let mut out = HashMap::with_capacity(raw.len());
    for (k, v) in raw {
        let host = normalize_hostname(if v.host.is_empty() { k } else { &v.host });
        if !host.is_empty() {
            let mut normalized = v.clone();
            normalized.host = host.clone();
            out.insert(host, normalized);
        }
    }
    out
}

fn lookup_site_override<'a>(
    hostname: &str,
    map: &'a HashMap<String, SiteShieldOverride>,
) -> Option<&'a SiteShieldOverride> {
    if let Some(ov) = map.get(hostname) {
        return Some(ov);
    }
    let mut remaining = hostname;
    while let Some(idx) = remaining.find('.') {
        remaining = &remaining[idx + 1..];
        if let Some(ov) = map.get(remaining) {
            return Some(ov);
        }
    }
    None
}

pub(crate) fn normalize_host_str(host: &str) -> String {
    host.trim_end_matches('.').to_ascii_lowercase()
}

pub(crate) fn normalize_hostname(input: &str) -> String {
    if let Some(fast) = extract_host_fast_cow(input) {
        return fast.into_owned();
    }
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
            return normalize_host_str(host);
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

pub(crate) fn is_local_host(host: &str) -> bool {
    is_local_host_fast(host, false)
}

pub(crate) fn is_local_host_fast(host: &str, skip_obfuscated_check: bool) -> bool {
    let bare = host.trim_matches(['[', ']']).trim_end_matches('.');
    if bare == "localhost"
        || bare == "127.0.0.1"
        || bare == "::1"
        || bare == "localdomain"
        || bare == "metadata.google.internal"
        || bare == "metadata.goog"
        || bare == "instance-data"
        || bare == "metadata.azure.com"
        || bare.ends_with(".localhost")
        || bare.ends_with(".local")
        || bare.ends_with(".lan")
        || bare.ends_with(".internal")
        || bare.ends_with(".home")
        || bare.ends_with(".home.arpa")
        || bare.ends_with(".corp")
        || bare.ends_with(".intranet")
        || bare.ends_with(".localdomain")
        || bare.ends_with(".metadata.google.internal")
        || bare.ends_with(".metadata.goog")
        || bare.ends_with(".instance-data")
        || bare.ends_with(".metadata.azure.com")
    {
        return true;
    }
    if bare.as_bytes().first().is_some_and(|b| b.is_ascii_digit()) || bare.contains(':') {
        if let Ok(ip) = bare.parse::<std::net::IpAddr>() {
            return is_private_or_local_ip(ip);
        }
    }
    if !skip_obfuscated_check && is_obfuscated_numeric_host(bare) {
        if let Ok(parsed) = url::Url::parse(&format!("http://{bare}")) {
            if let Some(norm) = parsed.host_str() {
                if let Ok(ip) = norm.parse::<std::net::IpAddr>() {
                    return is_private_or_local_ip(ip);
                }
            }
        }
    }
    false
}

pub fn is_private_or_local_ipv4(v4: std::net::Ipv4Addr) -> bool {
    aether_core::net::is_blocked_ipv4(v4)
}

pub fn is_private_or_local_ip(ip: std::net::IpAddr) -> bool {
    aether_core::net::is_ssrf_blocked_ip(ip)
}

pub(crate) fn matches_domain_set(hostname: &str, set: &HashSet<String>) -> bool {
    if set.is_empty() {
        return false;
    }
    if set.contains(hostname) {
        return true;
    }
    let mut remaining = hostname;
    while let Some(idx) = remaining.find('.') {
        remaining = &remaining[idx + 1..];
        if set.contains(remaining) {
            return true;
        }
    }
    false
}

fn normalize_resource_type(raw: &str) -> &'static str {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::snapshot::SNAPSHOT_MAGIC;
    use crate::threat::{is_exempt_infrastructure_path, is_exempt_infrastructure_path_parts};
    use std::fs;
    use std::time::Instant;

    #[test]
    fn multi_category_toggles_and_iframe_blocking() {
        let mut shield = ShieldEngine::new(ShieldConfig::default());

        // Third-party ad iframe (`is_main_frame = false`, resource_type = "document") MUST be blocked!
        let iframe_ad = shield.check_request_with_frame(
            "https://googleads.g.doubleclick.net/pagead/ads?client=ca-pub-123",
            "document",
            "https://news.example.org/",
            Some("t1"),
            false,
        );
        assert!(iframe_ad.blocked);
        assert_eq!(iframe_ad.category.as_deref(), Some("ad"));
        assert_eq!(
            iframe_ad.redirect_mime.as_deref(),
            Some("text/html; charset=utf-8")
        );

        // Main-frame navigation to tracker/ad host is NOT blocked (only malware blocks main_frame)
        let main_tracker = shield.check_request_with_frame(
            "https://analytics.google.com/analytics/web/",
            "document",
            "https://analytics.google.com/",
            None,
            true,
        );
        assert!(!main_tracker.blocked);

        // Main-frame malware IS blocked without surrogate
        let main_malware = shield.check_request_with_frame(
            "https://malware-test.aether.invalid/",
            "document",
            "https://malware-test.aether.invalid/",
            None,
            true,
        );
        assert!(main_malware.blocked);
        assert_eq!(main_malware.category.as_deref(), Some("malware"));
        assert!(main_malware.redirect_body.is_none());

        // Cookie consent CMP blocked and counted in cookie_banners_blocked
        let cmp = shield.check_request_with_frame(
            "https://cdn.cookielaw.org/scripttemplates/otSDKStub.js",
            "script",
            "https://news.example.org/",
            Some("t1"),
            false,
        );
        assert!(cmp.blocked);
        assert_eq!(cmp.category.as_deref(), Some("cookie"));
        assert!(shield.stats().cookie_banners_blocked >= 1);

        // Disabling block_trackers allows trackers while still blocking ads
        let mut cfg = shield.config().clone();
        cfg.block_trackers = false;
        shield.update_config(cfg);
        assert!(
            !shield
                .should_block(
                    "https://www.google-analytics.com/g/collect?v=2",
                    "ping",
                    "https://news.example.org/",
                    None,
                )
                .blocked
        );
        assert!(
            shield
                .should_block(
                    "https://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js",
                    "script",
                    "https://news.example.org/",
                    None,
                )
                .blocked
        );
    }

    #[test]
    fn redirect_surrogates_prevent_breakage_on_blocked_scripts_and_images() {
        let shield = ShieldEngine::new(ShieldConfig::default());

        let adsby = shield.should_block(
            "https://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js",
            "script",
            "https://publisher.example.org/",
            None,
        );
        assert!(adsby.blocked);
        assert_eq!(
            adsby.redirect_mime.as_deref(),
            Some("application/javascript; charset=utf-8")
        );
        assert!(adsby
            .redirect_body
            .as_deref()
            .unwrap_or("")
            .contains("adsbygoogle"));

        let pixel = shield.should_block(
            "https://doubleclick.net/pixel.gif",
            "image",
            "https://publisher.example.org/",
            None,
        );
        assert!(pixel.blocked);
        assert_eq!(pixel.redirect_mime.as_deref(), Some("image/gif"));
        assert!(pixel.redirect_is_base64);
        let gif_bytes = pixel.redirect_bytes().unwrap();
        assert!(gif_bytes.starts_with(b"GIF89a"));
    }

    #[test]
    fn path_only_well_known_exemption_blocks_query_string_bypass() {
        let shield = ShieldEngine::new(ShieldConfig::default());

        // Legitimate path-prefix .well-known allowed
        assert!(
            !shield
                .should_block(
                    "https://example.org/.well-known/openid-configuration",
                    "xhr",
                    "https://example.org/",
                    None,
                )
                .blocked
        );
        // Legitimate Turnstile challenge path allowed
        assert!(
            !shield
                .should_block(
                    "https://example.org/cdn-cgi/challenge-platform/h/b/orchestrate/chl_page/v1",
                    "script",
                    "https://example.org/",
                    None,
                )
                .blocked
        );

        // Query-string bypass attempt MUST still be blocked!
        assert!(
            shield
                .should_block(
                    "https://doubleclick.net/ad.js?bypass=/.well-known/",
                    "script",
                    "https://publisher.example.org/",
                    None,
                )
                .blocked
        );
        assert!(
            shield
                .should_block(
                    "https://doubleclick.net/ad.js?x=/cdn-cgi/",
                    "script",
                    "https://publisher.example.org/",
                    None,
                )
                .blocked
        );
    }

    #[test]
    fn binary_engine_snapshot_roundtrip_is_fast_and_preserves_blocking() {
        let shield = ShieldEngine::new(ShieldConfig::default());
        let snapshot = shield.serialize_engine_snapshot();
        assert!(snapshot.starts_with(SNAPSHOT_MAGIC));

        let mut restored = ShieldEngine::new(ShieldConfig::default());
        let start = Instant::now();
        restored.load_engine_snapshot(&snapshot).unwrap();
        let elapsed = start.elapsed();
        assert!(elapsed.as_millis() < 250, "Snapshot load took {elapsed:?}");

        assert!(
            restored
                .should_block(
                    "https://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js",
                    "script",
                    "https://example.org/",
                    None,
                )
                .blocked
        );
        assert!(restored
            .check_main_frame_threat("https://malware-test.aether.invalid/")
            .is_some());
    }

    #[test]
    fn safe_browsing_and_idn_homograph_detection() {
        let shield = ShieldEngine::new(ShieldConfig::default());

        // Curated malware domain
        let malware = shield.check_main_frame_threat("https://paypal-account-limited-verify.xyz/");
        assert!(malware.is_some());

        // Cyrillic 'а' (U+0430) spoofing "apple.com" -> xn--pple-43d.com
        let mixed_script = shield.check_main_frame_threat("https://xn--pple-43d.com/login");
        assert!(mixed_script.is_some());
        assert_eq!(mixed_script.unwrap().kind, "homograph");

        // Pure Cyrillic "аррӏе.com" (xn--80ak6aa92e.com) detected via confusable skeleton
        let cyrillic_apple = shield.check_main_frame_threat("https://xn--80ak6aa92e.com/login");
        assert!(cyrillic_apple.is_some());
        assert_eq!(cyrillic_apple.unwrap().kind, "homograph");

        // Userinfo credential phishing
        let userinfo = shield.check_main_frame_threat("https://google.com@evil.example/login");
        assert!(userinfo.is_some());
        assert_eq!(userinfo.unwrap().kind, "phishing");

        // Normal legitimate domain passes cleanly
        assert!(shield
            .check_main_frame_threat("https://www.github.com/rust-lang")
            .is_none());
    }

    #[test]
    fn site_overrides_and_normalized_whitelist_work_accurately() {
        let mut shield = ShieldEngine::new(ShieldConfig::default());

        // Normalized whitelist prevents duplicates
        assert!(shield.toggle_whitelist("https://Example.COM/page"));
        assert!(shield.is_whitelisted("example.com"));
        assert!(!shield.toggle_whitelist("example.com"));
        assert!(!shield.is_whitelisted("https://example.com"));

        // Per-site override: disable ads blocking on one host, block all scripts on another
        let mut relaxed = SiteShieldOverride::for_host("https://relaxed.example.org");
        relaxed.block_ads = false;
        shield.set_site_override(relaxed);
        assert!(
            !shield
                .should_block(
                    "https://doubleclick.net/ad.js",
                    "script",
                    "https://relaxed.example.org/article",
                    None,
                )
                .blocked
        );

        let mut strict = SiteShieldOverride::for_host("strict.example.org");
        strict.block_scripts = true;
        shield.set_site_override(strict);
        let script_dec = shield.should_block(
            "https://strict.example.org/app.js",
            "script",
            "https://strict.example.org/",
            None,
        );
        assert!(script_dec.blocked);
        assert_eq!(script_dec.category.as_deref(), Some("script"));
    }

    #[test]
    fn strict_url_validation_and_tracking_param_stripping() {
        let mut shield = ShieldEngine::new(ShieldConfig::default());

        // Allowed protocols
        assert!(shield.is_url_allowed("https://example.com"));
        assert!(shield.is_url_allowed("http://localhost:8080"));
        assert!(shield.is_url_allowed("aether://newtab"));
        assert!(shield.is_url_allowed("about:blank"));
        assert!(shield.is_url_allowed("blob:https://example.com/uuid"));
        assert!(shield.is_url_allowed("BLOB:HTTPS://example.com/uuid"));

        // Blocked dangerous protocols
        assert!(!shield.is_url_allowed("javascript:alert(1)"));
        assert_eq!(shield.sanitize_url("tel:12345"), "about:blank");
        assert_eq!(shield.sanitize_url("jscript:80/evil"), "about:blank");
        assert!(!shield.is_url_allowed("file:///C:/Windows/win.ini"));
        assert!(!shield.is_url_allowed("vbscript:msgbox(1)"));
        assert!(!shield.is_url_allowed("ms-msdt:/id"));
        assert!(!shield.is_url_allowed("search-ms:query=test"));
        assert!(!shield.is_url_allowed("data:text/html,<script>alert(1)</script>"));
        assert!(!shield.is_url_allowed("data:image/svg+xml,<svg onload=alert(1)>"));
        assert!(!shield.is_url_allowed("about:srcdoc"));

        // view-source: only allowed when wrapping a valid single http(s):// URL
        assert!(is_valid_view_source_url(
            "view-source:https://example.com/page"
        ));
        assert!(shield.is_url_allowed("view-source:https://example.com/page"));
        assert!(shield.is_url_allowed("view-source:http://localhost:8080/"));
        assert!(!is_valid_view_source_url("view-source:javascript:alert(1)"));
        assert!(!is_valid_view_source_url(
            "view-source:file:///C:/Windows/win.ini"
        ));
        assert!(!is_valid_view_source_url(
            "view-source:data:text/html,<h1>x</h1>"
        ));
        assert!(!is_valid_view_source_url(
            "view-source:view-source:https://example.com"
        ));
        assert!(!shield.is_url_allowed("view-source:javascript:alert(1)"));
        assert!(!shield.is_url_allowed("view-source:view-source:https://example.com"));
        assert_eq!(
            shield.sanitize_url("view-source:javascript:alert(1)"),
            "about:blank"
        );

        // Local safe file URL helper allows viewable docs/images while is_url_allowed keeps file:// blocked
        assert!(is_safe_local_file_url("file:///C:/Users/demo/report.pdf"));
        assert!(is_safe_local_file_url("file:///C:/Users/demo/index.HTML"));
        assert!(is_safe_local_file_url("file:///C:/Users/demo/photo.webp"));
        assert!(is_safe_local_file_url("file:///C:/Users/demo/notes.txt"));
        assert!(!is_safe_local_file_url("file:///C:/Users/demo/evil.exe"));
        assert!(!is_safe_local_file_url(
            "file://smb-server/share/report.pdf"
        ));
        assert!(!is_safe_local_file_url(
            "file:///C:/Users/demo/../secret.txt"
        ));
        assert!(!is_safe_local_file_url(
            "file:///C:/Users/demo%2f..%2fsecret.txt"
        ));
        assert!(!is_safe_local_file_url(
            "file:///C:/Users/demo%5c..%5csecret.txt"
        ));
        assert!(!shield.is_url_allowed("file:///C:/Users/demo/report.pdf"));

        // Tracking param stripping returns accurate count and preserves OAuth / non-share params
        let oauth_url = "http://auth.example.org/authorize?client_id=abc&code=xyz&state=s1&utm_source=x&fbclid=1&si=abc&gclid=9";
        let (clean, stripped) = shield.sanitize_url_with_count(oauth_url);
        assert_eq!(stripped, 3);
        assert!(clean.starts_with("https://auth.example.org/authorize?"));
        assert!(clean.contains("code=xyz"));
        assert!(clean.contains("state=s1"));
        assert!(clean.contains("si=abc"));
        assert!(!clean.contains("utm_source"));
        assert!(!clean.contains("fbclid"));
        assert!(!clean.contains("gclid"));
        assert_eq!(shield.stats().tracking_params_stripped, 3);
        assert_eq!(shield.stats().https_upgrades, 1);

        // `?si=` is stripped on share hosts such as YouTube
        let yt_url = "https://www.youtube.com/watch?v=abc123&si=sharetoken&utm_source=yt";
        let (yt_clean, yt_stripped) = shield.sanitize_url_with_count(yt_url);
        assert_eq!(yt_stripped, 2);
        assert!(yt_clean.contains("v=abc123"));
        assert!(!yt_clean.contains("si="));
        assert!(!yt_clean.contains("utm_source"));
        assert_eq!(shield.stats().tracking_params_stripped, 5);
    }

    #[test]
    fn anti_fingerprint_and_cosmetic_protect_iframes_and_have_35_plus_scriptlets() {
        assert!(scriptlets::standard_ubo_scriptlets().len() >= 45);

        let shield = ShieldEngine::new(ShieldConfig::default());
        assert!(shield.config().anti_fingerprint);

        let script = shield.cosmetic_script("https://www.youtube.com/watch?v=abc");
        // Must NOT bail out inside iframes!
        assert!(!script.contains("if (window !== window.top) return;"));
        assert!(!script.contains("__aetherAntiFpV2"));
        assert!(!script.contains("__aetherMasked"));
        assert!(!script.contains("__aetherFarbled"));
        assert!(script.contains("globalPrivacyControl"));
        assert!(script.contains("toDataURL"));
        assert!(script.contains("toBlob"));
        assert!(script.contains("OffscreenCanvas"));
        assert!(script.contains("measureText"));
        assert!(script.contains("readPixels"));
        assert!(script.contains("getSupportedExtensions"));
        assert!(script.contains("copyFromChannel"));
        assert!(script.contains("AnalyserNode"));
        assert!(script.contains("userAgentData"));
        assert!(script.contains("getBattery"));
        assert!(script.contains("getGamepads"));
        assert!(script.contains("enumerateDevices"));
        assert!(script.contains("speechSynthesis"));
        assert!(script.contains("globalPrivacyControl"));
        assert!(script.contains("aetherJsonPrune"));
    }

    #[test]
    fn site_security_info_does_not_fabricate_certificates() {
        let shield = ShieldEngine::new(ShieldConfig::default());
        let info = shield.site_security_info("https://example.com", None);
        assert!(info.is_https);
        assert!(info.certificate.is_none());
        assert_eq!(info.state, "secure");

        let bad_cert = aether_core::models::CertificateSummary {
            subject_name: "wrong.example".to_string(),
            issuer_name: "Untrusted Root".to_string(),
            valid_start: 1_700_000_000,
            valid_expiry: 1_710_000_000,
            fingerprint: "AA:BB".to_string(),
            protocol: Some("TLS 1.3".to_string()),
            is_verified: false,
            cert_error: Some("ERR_CERT_COMMON_NAME_INVALID".to_string()),
        };
        let warn_info =
            shield.site_security_info_with_cert("https://example.com", None, Some(bad_cert));
        assert_eq!(warn_info.state, "warning");
        assert!(warn_info.certificate.is_some());
    }

    #[test]
    fn bounded_reader_rejects_oversized_filter_lists() {
        let small = b"! EasyList\n||ad.example.com^\n";
        assert!(updater::read_bounded_utf8(&small[..], 1024).is_some());
        assert!(updater::read_bounded_utf8(&small[..], 10).is_none());
    }

    #[test]
    fn loads_cached_filter_lists_and_reports_status() {
        let dir = std::env::temp_dir().join(format!(
            "aether-shield-cache-{}",
            aether_core::models::now_millis()
        ));
        fs::create_dir_all(&dir).unwrap();

        let sample_list =
            "! Sample EasyList\n||dynamic-community-ad.example.net^\n||dynamic-tracker.example.org^\n";
        fs::write(dir.join("easylist.txt"), sample_list).unwrap();

        let mut shield = ShieldEngine::new(ShieldConfig::default());
        let (initial_total, _) = shield.filter_lists_status();
        assert!(initial_total > 400);

        let loaded_total = shield.load_cached_lists(&dir);
        assert_eq!(loaded_total, initial_total + 2);
        assert!(
            shield
                .should_block(
                    "https://dynamic-community-ad.example.net/ad.js",
                    "script",
                    "https://news.example.com/",
                    None,
                )
                .blocked
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn auth_and_challenge_endpoints_are_exempt_from_tracker_blocking() {
        let dir = std::env::temp_dir().join(format!(
            "aether-shield-auth-{}",
            aether_core::models::now_millis()
        ));
        fs::create_dir_all(&dir).unwrap();
        let privacy_rules = concat!(
            "||x.com/i/api/1.1/graphql/user_flow.json\n",
            "||x.com/i/api/1.1/graphql/app_context.json\n",
            "||api.x.com/1.1/onboarding/\n",
            "||arkoselabs.com/metrics/\n",
            "||accounts.google.com/gsi/log\n",
            "||doubleclick.net^\n",
        );
        fs::write(dir.join("easyprivacy.txt"), privacy_rules).unwrap();

        let mut shield = ShieldEngine::new(ShieldConfig::default());
        shield.load_cached_lists(&dir);

        let exempt_urls = [
            "https://x.com/i/api/1.1/graphql/user_flow.json",
            "https://x.com/i/api/1.1/graphql/app_context.json",
            "https://api.x.com/1.1/onboarding/task.json",
            "https://client-api.arkoselabs.com/metrics/event",
            "https://accounts.google.com/gsi/log",
        ];
        for url in exempt_urls {
            assert!(
                !shield
                    .check_request_with_frame(url, "xhr", "https://x.com/i/flow/login", None, false)
                    .blocked,
                "Expected auth/challenge endpoint to be exempt: {url}"
            );
        }

        assert!(
            shield
                .check_request_with_frame(
                    "https://stats.doubleclick.net/collect",
                    "xhr",
                    "https://news.example.com/",
                    None,
                    false
                )
                .blocked
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn gpc_and_anti_fp_respect_auth_hosts_and_user_whitelist() {
        let mut cfg = ShieldConfig::default();
        cfg.custom_whitelist
            .push("custom-bypass.example".to_string());
        let shield = ShieldEngine::new(cfg);

        assert!(!shield.should_send_gpc_for("https://x.com/i/flow/login"));
        assert!(!shield.should_send_gpc_for("https://api.x.com/1.1/onboarding/task.json"));
        assert!(!shield.should_send_gpc_for("https://accounts.google.com/o/oauth2/v2/auth"));
        assert!(!shield.should_send_gpc_for("https://custom-bypass.example/account"));
        assert!(shield.should_send_gpc_for("https://example.com/article"));

        let wildcard_script = shield.cosmetic_script("*");
        assert!(wildcard_script.contains("custom-bypass.example"));
    }

    #[test]
    fn single_parse_helpers_match_full_url_checks_and_frame_logic() {
        let mut cfg = ShieldConfig::default();
        cfg.custom_whitelist.push("whitelisted.example".to_string());
        let mut shield = ShieldEngine::new(cfg);

        let mut relaxed = SiteShieldOverride::for_host("relaxed.example");
        relaxed.block_ads = false;
        shield.set_site_override(relaxed);

        // Equivalent whitelist & policy evaluation via parsed host parts
        let src_parts = parse_url_parts("HTTPS://Sub.Whitelisted.Example./article?a=1").unwrap();
        assert_eq!(src_parts.scheme, "https");
        assert_eq!(src_parts.host, "sub.whitelisted.example");
        assert_eq!(src_parts.path, "/article");
        assert_eq!(
            src_parts.host.as_ref(),
            normalize_hostname("HTTPS://Sub.Whitelisted.Example./article?a=1")
        );
        assert!(shield.is_whitelisted_host(&src_parts.host));
        assert!(shield.is_whitelisted("HTTPS://Sub.Whitelisted.Example./article?a=1"));

        // Whitelisted source allows ad subresource
        assert!(
            !shield
                .check_request_with_frame(
                    "https://doubleclick.net/ad.js",
                    "script",
                    "https://sub.whitelisted.example/page",
                    Some("t1"),
                    false,
                )
                .blocked
        );

        // Override on relaxed.example disables ads while keeping trackers
        let pol_str = shield.effective_policy_for("https://relaxed.example/news");
        let pol_host = shield.effective_policy_for_host("relaxed.example");
        assert_eq!(pol_str.block_ads, pol_host.block_ads);
        assert!(!pol_host.block_ads);
        assert!(
            !shield
                .check_request_with_frame(
                    "https://doubleclick.net/ad.js",
                    "script",
                    "https://relaxed.example/news",
                    Some("t1"),
                    false,
                )
                .blocked
        );

        // Exempt infrastructure path matches case-insensitively on path only
        let exempt_url = "https://Accounts.Google.com/GSI/status";
        let exempt_parts = parse_url_parts(exempt_url).unwrap();
        assert_eq!(
            is_exempt_infrastructure_path(exempt_url),
            is_exempt_infrastructure_path_parts(
                &exempt_parts.host,
                &exempt_parts.path,
                &exempt_parts.host,
                "document"
            )
        );
        assert!(is_exempt_infrastructure_path_parts(
            &exempt_parts.host,
            &exempt_parts.path,
            &exempt_parts.host,
            "document"
        ));

        // Non-HTTP(S) source falls back to request host for policy & stats
        let blocked_empty_src = shield.check_request_with_frame(
            "https://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js",
            "script",
            "about:blank",
            Some("t-fallback"),
            false,
        );
        assert!(blocked_empty_src.blocked);
        assert_eq!(
            shield
                .detail_stats
                .lock()
                .unwrap()
                .per_origin_blocked
                .get("pagead2.googlesyndication.com")
                .map(|e| e.count),
            Some(1)
        );
    }

    #[test]
    fn prune_tab_removes_closed_tab_and_per_origin_blocked_is_bounded() {
        let mut shield = ShieldEngine::new(ShieldConfig::default());

        shield.record_block("ad", Some("tab-1"), "alpha.example", false);
        shield.record_block("ad", Some("tab-2"), "beta.example", false);
        assert_eq!(shield.stats().per_tab_blocked.get("tab-1"), Some(&1));
        assert_eq!(shield.stats().per_tab_blocked.get("tab-2"), Some(&1));

        shield.prune_tab("tab-1");
        assert!(!shield.stats().per_tab_blocked.contains_key("tab-1"));
        assert_eq!(shield.stats().per_tab_blocked.get("tab-2"), Some(&1));
        // Pruning an already-absent tab is a no-op
        shield.prune_tab("tab-missing");

        // Record a hot origin with many hits, then exceed MAX_PER_ORIGIN_BLOCKED_ENTRIES
        for _ in 0..25 {
            shield.record_block("ad", None, "frequent.example", false);
        }
        for i in 0..(MAX_PER_ORIGIN_BLOCKED_ENTRIES + 450) {
            let origin = format!("origin-{i}.example");
            shield.record_block("tracker", None, &origin, false);
        }

        let detail = shield.detail_stats.lock().unwrap();
        assert!(detail.per_origin_blocked.len() <= MAX_PER_ORIGIN_BLOCKED_ENTRIES);
        assert_eq!(
            detail
                .per_origin_blocked
                .get("frequent.example")
                .map(|e| e.count),
            Some(25),
            "High-hit origin should be retained over 1-hit entries"
        );
        assert!(
            detail.per_origin_blocked.contains_key(&format!(
                "origin-{}.example",
                MAX_PER_ORIGIN_BLOCKED_ENTRIES + 449
            )),
            "Most recent origin should be present"
        );
    }

    #[test]
    fn shared_read_only_check_request_is_thread_safe_and_updates_atomic_stats() {
        let shield = ShieldEngine::new(ShieldConfig::default());
        std::thread::scope(|s| {
            for idx in 0..4 {
                let sh = &shield;
                s.spawn(move || {
                    for _ in 0..10 {
                        let allowed = sh.should_block(
                            "https://example.com/app.js",
                            "script",
                            "https://example.com/",
                            Some("tab-allow"),
                        );
                        assert!(!allowed.blocked);
                        let blocked = sh.check_request_with_frame(
                            "https://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js",
                            "script",
                            "https://news.example.com/",
                            Some(&format!("tab-{idx}")),
                            false,
                        );
                        assert!(blocked.blocked);
                    }
                });
            }
        });
        let stats = shield.stats();
        assert_eq!(stats.total_blocked, 40);
        assert_eq!(stats.ad_block_count, 40);
        assert_eq!(stats.per_tab_blocked.len(), 4);
    }

    #[test]
    fn cosmetic_script_cache_invalidates_on_whitelist_and_delta_skips_generic_boilerplate() {
        let mut shield = ShieldEngine::new(ShieldConfig::default());
        let initial_wildcard = shield.cosmetic_script("*");
        assert!(initial_wildcard.contains("globalPrivacyControl"));
        assert!(!initial_wildcard.contains("__aetherAntiFpV2"));
        assert!(!shield.cached_anti_fp_script.contains("__aether"));
        assert!(!initial_wildcard.contains("safe.example.org"));

        shield.toggle_whitelist("safe.example.org");
        let updated_wildcard = shield.cosmetic_script("*");
        assert!(updated_wildcard.contains("safe.example.org"));
        assert!(shield
            .cosmetic_script("https://safe.example.org/")
            .is_empty());
        assert!(shield
            .site_cosmetic_delta_script("https://safe.example.org/")
            .is_empty());

        let yt_delta = shield.site_cosmetic_delta_script("https://www.youtube.com/watch?v=abc");
        assert!(!yt_delta.is_empty());
        assert!(!yt_delta.contains("globalPrivacyControl"));
        assert!(!yt_delta.contains("aether-cosmetic-shield\""));
    }

    #[test]
    fn update_config_skips_rebuilds_when_blocklist_and_scripts_are_unchanged() {
        let mut shield = ShieldEngine::new(ShieldConfig::default());
        let initial_ptr = shield.cached_wildcard_cosmetic_script.as_ptr();
        let initial_len = shield.cached_wildcard_cosmetic_script.len();
        assert!(
            shield
                .check_request_with_frame(
                    "https://www.google-analytics.com/analytics.js",
                    "script",
                    "https://news.example/",
                    None,
                    false,
                )
                .blocked
        );

        // Toggle only tracker blocking: neither custom_blocklist nor script flags changed.
        let mut next = shield.config().clone();
        next.block_trackers = false;
        shield.update_config(next.clone());
        assert_eq!(shield.cached_wildcard_cosmetic_script.as_ptr(), initial_ptr);
        assert_eq!(shield.cached_wildcard_cosmetic_script.len(), initial_len);
        assert!(
            !shield
                .check_request_with_frame(
                    "https://www.google-analytics.com/analytics.js",
                    "script",
                    "https://news.example/",
                    None,
                    false,
                )
                .blocked
        );

        // Adding a custom blocklist rule triggers engine recompilation and takes effect.
        next.custom_blocklist = vec!["||custom-blocked-only.example^".to_string()];
        shield.update_config(next);
        assert!(
            shield
                .check_request_with_frame(
                    "https://custom-blocked-only.example/banner.js",
                    "script",
                    "https://news.example/",
                    None,
                    false,
                )
                .blocked
        );
    }

    #[test]
    fn fast_host_extractor_handles_ports_trailing_dots_and_fallbacks() {
        assert_eq!(
            extract_host_fast("https://Sub.Example.COM:8443/path?x=1#top").as_deref(),
            Some("sub.example.com")
        );
        assert_eq!(
            extract_host_fast("http://localhost.:3000/app").as_deref(),
            Some("localhost")
        );
        assert_eq!(extract_host_fast("https://user@evil.com/"), None);
        assert_eq!(extract_host_fast("http://[::1]:8080/"), None);
        assert_eq!(extract_host_fast("aether://settings"), None);
        assert_eq!(normalize_hostname("http://[::1]:8080/"), "[::1]");
    }

    #[test]
    fn malware_blocks_well_known_and_cross_engine_exceptions_apply() {
        let cfg = ShieldConfig {
            custom_blocklist: vec!["@@||custom-untrusted-exempt.example/ok.js^".to_string()],
            ..Default::default()
        };
        let mut shield = ShieldEngine::new(cfg);
        shield.apply_categorized_rules(
            vec![
                updater::CategorizedRuleList {
                    id: "easylist".to_string(),
                    category: updater::FilterCategory::Ad,
                    content: "@@||cross-exempt.example/ok.js^".to_string(),
                    is_trusted: true,
                },
                updater::CategorizedRuleList {
                    id: "urlhaus-malware".to_string(),
                    category: updater::FilterCategory::Malware,
                    content: "||test.malware.test^".to_string(),
                    is_trusted: true,
                },
                updater::CategorizedRuleList {
                    id: "easyprivacy".to_string(),
                    category: updater::FilterCategory::Tracker,
                    content: "||cross-exempt.example^\n||custom-untrusted-exempt.example^"
                        .to_string(),
                    is_trusted: true,
                },
            ],
            vec![
                FilterListStatus {
                    id: "easylist".to_string(),
                    name: "EasyList".to_string(),
                    rule_count: 1,
                    last_updated: 0,
                    enabled: true,
                    etag: None,
                    last_modified: None,
                },
                FilterListStatus {
                    id: "urlhaus-malware".to_string(),
                    name: "URLHaus Malware Domains".to_string(),
                    rule_count: 1,
                    last_updated: 0,
                    enabled: true,
                    etag: None,
                    last_modified: None,
                },
                FilterListStatus {
                    id: "easyprivacy".to_string(),
                    name: "EasyPrivacy".to_string(),
                    rule_count: 2,
                    last_updated: 0,
                    enabled: true,
                    etag: None,
                    last_modified: None,
                },
            ],
        );

        // Safe Browsing / malware engine must evaluate BEFORE `.well-known/` exemption
        let wk_res = shield.check_request_with_frame(
            "https://test.malware.test/.well-known/openid-configuration",
            "xhr",
            "https://news.example/",
            None,
            false,
        );
        assert!(wk_res.blocked);
        assert_eq!(wk_res.category.as_deref(), Some("malware"));

        // Non-exempt script under cross-exempt tracker domain is blocked;
        // official trusted `@@` rule in easylist (ad_engine) exempts `/ok.js` across tracker_engine.
        let blocked_tracker = shield.check_request_with_frame(
            "https://cross-exempt.example/track.js",
            "script",
            "https://news.example/",
            None,
            false,
        );
        assert!(blocked_tracker.blocked);

        let allowed = shield.check_request_with_frame(
            "https://cross-exempt.example/ok.js",
            "script",
            "https://news.example/",
            None,
            false,
        );
        assert!(!allowed.blocked);

        // Untrusted `custom_blocklist` `@@` rule must NOT exempt tracker_engine
        let still_blocked_by_tracker = shield.check_request_with_frame(
            "https://custom-untrusted-exempt.example/ok.js",
            "script",
            "https://news.example/",
            None,
            false,
        );
        assert!(still_blocked_by_tracker.blocked);

        // EasyList `@@` exception in custom_blocklist/ad_engine must NEVER bypass Safe Browsing malware rules
        let cfg_mal = ShieldConfig {
            custom_blocklist: vec!["@@||test.malware.test^".to_string()],
            ..Default::default()
        };
        let mut shield_mal = ShieldEngine::new(cfg_mal);
        shield_mal.apply_categorized_rules(
            vec![updater::CategorizedRuleList {
                id: "urlhaus-malware".to_string(),
                category: updater::FilterCategory::Malware,
                content: "||test.malware.test^".to_string(),
                is_trusted: true,
            }],
            vec![FilterListStatus {
                id: "urlhaus-malware".to_string(),
                name: "URLHaus Malware Domains".to_string(),
                rule_count: 1,
                last_updated: 0,
                enabled: true,
                etag: None,
                last_modified: None,
            }],
        );
        assert!(
            shield_mal
                .check_request_with_frame(
                    "https://test.malware.test/payload.js",
                    "script",
                    "https://news.example/",
                    None,
                    false,
                )
                .blocked
        );
    }

    #[test]
    fn new_empty_restores_snapshot_without_precompile() {
        let source = ShieldEngine::new(ShieldConfig::default());
        let expected_rules = source.filter_lists_status().0;
        let snapshot_bytes = source.serialize_engine_snapshot();

        let mut restored = ShieldEngine::new_empty(ShieldConfig::default());
        assert_eq!(restored.filter_lists_status().0, 0);
        restored
            .load_engine_snapshot(&snapshot_bytes)
            .expect("snapshot loads into new_empty engine");

        assert_eq!(restored.filter_lists_status().0, expected_rules);
        assert!(
            restored
                .check_request_with_frame(
                    "https://doubleclick.net/ad.js",
                    "script",
                    "https://news.example/",
                    None,
                    false,
                )
                .blocked
        );
        assert!(restored
            .cosmetic_script("*")
            .contains("globalPrivacyControl"));
        assert!(!restored.cached_anti_fp_script.contains("__aether"));
    }

    #[test]
    fn private_and_reserved_ip_ranges_cover_all_non_public_v4_and_v6() {
        for blocked in [
            "127.0.0.1",
            "10.0.0.1",
            "172.16.0.1",
            "192.168.1.1",
            "169.254.169.254",
            "100.100.100.200",
            "100.64.0.1",
            "192.0.0.1",
            "192.0.2.1",
            "198.18.0.1",
            "198.19.255.254",
            "198.51.100.1",
            "203.0.113.1",
            "240.0.0.1",
            "255.255.255.255",
            "::1",
            "::",
            "fe80::1",
            "fc00::1",
            "fd00:ec2::254",
            "::ffff:127.0.0.1",
            "::ffff:198.18.0.1",
            "::127.0.0.1",
            "::1.1.1.1",
            "::ffff:0:10.0.0.1",
            "64:ff9b::10.0.0.1",
            "64:ff9b::1.1.1.1",
            "2002:7f00:0001::1",
            "2001:0000:4136:e378::1",
            "2001:db8::1",
        ] {
            let ip: std::net::IpAddr = blocked.parse().unwrap();
            assert!(
                is_private_or_local_ip(ip),
                "expected reserved/non-public IP to be blocked: {blocked}"
            );
        }

        for allowed in [
            "1.1.1.1",
            "8.8.8.8",
            "93.184.216.34",
            "2606:4700:4700::1111",
            "2001:4860:4860::8888",
            "::ffff:1.1.1.1",
        ] {
            let ip: std::net::IpAddr = allowed.parse().unwrap();
            assert!(
                !is_private_or_local_ip(ip),
                "expected public IP to be allowed: {allowed}"
            );
        }

        assert!(is_local_host("metadata.azure.com"));
        assert!(is_local_host("198.18.0.1"));
        assert!(!is_local_host("easylist.to"));
    }

    #[test]
    fn rsec14_third_party_well_known_and_cdn_cgi_scripts_cannot_bypass_blocking() {
        let shield = ShieldEngine::new(ShieldConfig {
            custom_blocklist: vec![
                "||example.org/.well-known/evil.js^".to_string(),
                "||doubleclick.net^".to_string(),
            ],
            ..Default::default()
        });

        // Third-party ad/tracker script hiding under /.well-known/evil.js MUST be blocked
        assert!(
            shield
                .check_request_with_frame(
                    "https://doubleclick.net/.well-known/evil.js",
                    "script",
                    "https://publisher.example.org/",
                    None,
                    false,
                )
                .blocked
        );
        // Third-party tracker under standard /.well-known/openid-configuration MUST be blocked
        assert!(
            shield
                .check_request_with_frame(
                    "https://doubleclick.net/.well-known/openid-configuration",
                    "script",
                    "https://publisher.example.org/",
                    None,
                    false,
                )
                .blocked
        );
        assert!(
            shield
                .check_request_with_frame(
                    "https://doubleclick.net/.well-known/openid-configuration",
                    "xhr",
                    "https://publisher.example.org/",
                    None,
                    false,
                )
                .blocked
        );
        // Non-standard first-party /.well-known/evil.js MUST NOT be exempt
        assert!(
            shield
                .check_request_with_frame(
                    "https://example.org/.well-known/evil.js",
                    "script",
                    "https://example.org/",
                    None,
                    false,
                )
                .blocked
        );
        // Third-party /cdn-cgi/challenge-platform/ on non-Cloudflare host MUST be blocked
        assert!(
            shield
                .check_request_with_frame(
                    "https://doubleclick.net/cdn-cgi/challenge-platform/ad.js",
                    "script",
                    "https://publisher.example.org/",
                    None,
                    false,
                )
                .blocked
        );
    }

    #[test]
    fn rsec15_whitelist_does_not_disable_safe_browsing_or_cryptominer_protection() {
        let mut shield = ShieldEngine::new(ShieldConfig::default());
        assert!(shield.toggle_whitelist("publisher.example"));

        // Adblock whitelist allows third-party ads on the whitelisted site
        assert!(
            !shield
                .check_request_with_frame(
                    "https://doubleclick.net/ad.js",
                    "script",
                    "https://publisher.example/article",
                    None,
                    false,
                )
                .blocked
        );

        // Adblock whitelist MUST NOT allow third-party malware subresources
        let malware = shield.check_request_with_frame(
            "https://malware-test.aether.invalid/payload.js",
            "script",
            "https://publisher.example/article",
            None,
            false,
        );
        assert!(malware.blocked);
        assert_eq!(malware.category.as_deref(), Some("malware"));
        assert!(malware.redirect_body.is_none());

        // Adblock whitelist MUST NOT allow third-party cryptominers while block_cryptominers=true
        let miner = shield.check_request_with_frame(
            "https://coinhive.com/lib/coinhive.min.js",
            "script",
            "https://publisher.example/article",
            None,
            false,
        );
        assert!(miner.blocked);
        assert_eq!(miner.category.as_deref(), Some("cryptominer"));

        // Main-frame navigation from whitelisted site to malware domain is blocked
        let nav = shield.check_request_with_frame(
            "https://malware-test.aether.invalid/",
            "document",
            "https://publisher.example/article",
            None,
            true,
        );
        assert!(nav.blocked);
        assert_eq!(nav.category.as_deref(), Some("malware"));

        // Respects safe_browsing=false and block_cryptominers=false toggles consistently
        let mut cfg = shield.config().clone();
        cfg.safe_browsing = false;
        shield.update_config(cfg.clone());
        assert!(
            !shield
                .check_request_with_frame(
                    "https://malware-test.aether.invalid/payload.js",
                    "script",
                    "https://publisher.example/article",
                    None,
                    false,
                )
                .blocked
        );
        assert!(
            shield
                .check_request_with_frame(
                    "https://coinhive.com/lib/coinhive.min.js",
                    "script",
                    "https://publisher.example/article",
                    None,
                    false,
                )
                .blocked
        );

        cfg.block_cryptominers = false;
        shield.update_config(cfg);
        assert!(
            !shield
                .check_request_with_frame(
                    "https://coinhive.com/lib/coinhive.min.js",
                    "script",
                    "https://publisher.example/article",
                    None,
                    false,
                )
                .blocked
        );
    }

    #[test]
    fn rsec22_embedded_filter_lists_have_no_duplicates() {
        let mut seen = HashSet::new();
        for (name, content) in [
            ("easylist_ads.txt", EASYLIST_ADS),
            ("easyprivacy_trackers.txt", EASYPRIVACY_TRACKERS),
            ("turkish_regional_ads.txt", TURKISH_REGIONAL_ADS),
        ] {
            for (idx, line) in content.lines().enumerate() {
                let rule = line.trim();
                if rule.is_empty() || rule.starts_with('!') {
                    continue;
                }
                assert!(
                    seen.insert(rule),
                    "Duplicate filter rule '{rule}' found at {name}:{}",
                    idx + 1
                );
            }
        }
    }

    #[test]
    fn whitelisted_main_frame_still_runs_malware_and_threat_checks() {
        let mut shield = ShieldEngine::new(ShieldConfig::default());
        assert!(shield.toggle_whitelist("malware-test.aether.invalid"));
        assert!(shield.toggle_whitelist("google.com"));

        // check_main_frame_threat must NOT bypass Safe Browsing / phishing / homograph checks
        let threat_malware = shield.check_main_frame_threat("https://malware-test.aether.invalid/");
        assert!(threat_malware.is_some());
        assert_eq!(threat_malware.unwrap().kind, "malware");

        let threat_phish = shield.check_main_frame_threat("https://google.com@evil.example/");
        assert!(threat_phish.is_some());
        assert_eq!(threat_phish.unwrap().kind, "phishing");

        // check_request_with_frame on main frame must NOT skip malware check even when whitelisted
        let nav = shield.check_request_with_frame(
            "https://malware-test.aether.invalid/",
            "document",
            "https://malware-test.aether.invalid/",
            None,
            true,
        );
        assert!(nav.blocked);
        assert_eq!(nav.category.as_deref(), Some("malware"));
    }

    #[test]
    fn opaque_source_applies_third_party_rules_and_disabled_filter_lists_honored() {
        let dir = std::env::temp_dir().join(format!(
            "aether-shield-disabled-{}",
            aether_core::models::now_millis()
        ));
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("easylist.txt"),
            "||third-party-only.example^$third-party\n",
        )
        .unwrap();
        fs::write(dir.join("easyprivacy.txt"), "||disabled-tracker.example^\n").unwrap();

        let mut cfg = ShieldConfig {
            disabled_filter_lists: vec!["easyprivacy".to_string()],
            ..Default::default()
        };
        let mut shield = ShieldEngine::new(cfg.clone());
        shield.load_cached_lists(&dir);

        // Opaque source ("about:blank" / "") must treat request as third-party
        let blocked_tp = shield.check_request_with_frame(
            "https://third-party-only.example/ad.js",
            "script",
            "about:blank",
            None,
            false,
        );
        assert!(blocked_tp.blocked);

        // Disabled filter list must NOT block during load_cached_lists
        assert!(
            !shield
                .check_request_with_frame(
                    "https://disabled-tracker.example/t.js",
                    "script",
                    "https://news.example/",
                    None,
                    false,
                )
                .blocked
        );
        let (_, statuses) = shield.filter_lists_status();
        let ep_status = statuses.iter().find(|s| s.id == "easyprivacy").unwrap();
        assert!(!ep_status.enabled);

        // Re-enabling via update_config reloads and enforces the list
        cfg.disabled_filter_lists.clear();
        shield.update_config(cfg);
        assert!(
            shield
                .check_request_with_frame(
                    "https://disabled-tracker.example/t.js",
                    "script",
                    "https://news.example/",
                    None,
                    false,
                )
                .blocked
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn obfuscated_numeric_ip_authorities_fall_back_to_url_parse_for_local_host() {
        let octal = parse_url_parts("http://0177.0.0.1:8080/admin").unwrap();
        assert_eq!(octal.host.as_ref(), "127.0.0.1");
        assert!(is_local_host(&octal.host));

        let decimal = parse_url_parts("https://2130706433/secret").unwrap();
        assert_eq!(decimal.host.as_ref(), "127.0.0.1");
        assert!(is_local_host(&decimal.host));

        let hex = parse_url_parts("http://0x7f000001/").unwrap();
        assert_eq!(hex.host.as_ref(), "127.0.0.1");
        assert!(is_local_host(&hex.host));

        assert!(is_local_host("0177.0.0.1"));
        assert!(is_local_host("2130706433"));
    }
}
