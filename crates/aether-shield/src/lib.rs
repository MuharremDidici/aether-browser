//! Aether Shield — Multi-Category Ad, Tracker, Cryptominer, Malware, Phishing & Annoyance Blocker
//! powered by Brave's `adblock` (`adblock-rust`) engine + live community filter lists,
//! `$redirect` surrogate resources, 35+ uBO/Brave scriptlets, deterministic per-session +
//! per-eTLD+1 anti-fingerprinting (main frame + iframes), IDN homograph protection,
//! and binary engine snapshot caching.

pub mod scriptlets;
pub mod updater;

use std::collections::hash_map::RandomState;
use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasher, Hasher};
use std::path::Path;

use adblock::lists::{FilterSet, ParseOptions};
use adblock::request::Request;
use adblock::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine as _;
use serde::{Deserialize, Serialize};

use aether_core::models::{
    CertificateSummary, ShieldConfig, ShieldStats, SiteSecurityInfo, SiteShieldOverride,
};
pub use updater::{
    count_active_rules, read_cached_categorized_lists, read_cached_lists_from_disk,
    update_filter_lists_sync, CategorizedRuleList, CommunityFilterListSpec, FilterCategory,
    FilterListStatus, FilterUpdateResult, COMMUNITY_FILTER_LISTS, MAX_FILTER_LIST_BYTES,
};

const EASYLIST_ADS: &str = include_str!("../filters/easylist_ads.txt");
const EASYPRIVACY_TRACKERS: &str = include_str!("../filters/easyprivacy_trackers.txt");
const TURKISH_REGIONAL_ADS: &str = include_str!("../filters/turkish_regional_ads.txt");
const COSMETIC_RULES: &str = include_str!("../filters/cosmetic_rules.txt");
const MALWARE_PHISHING: &str = include_str!("../filters/malware_phishing.txt");
const ANNOYANCES_COOKIES: &str = include_str!("../filters/annoyances_cookies.txt");

const SNAPSHOT_MAGIC: &[u8; 8] = b"AETHSH02";
const MAX_PER_ORIGIN_BLOCKED_ENTRIES: usize = 2_000;
const PER_ORIGIN_EVICT_TARGET: usize = 1_500;

const CRYPTOMINER_MARKERS: &[&str] = &[
    "coinhive",
    "coin-hive",
    "authedmine",
    "cryptoloot",
    "crypto-loot",
    "cryptonight",
    "minero.cc",
    "webminepool",
    "webmine.cz",
    "ppoi.org",
    "jsecoin",
    "monerominer",
    "coinimp",
    "webminer",
    "deepminer",
    "ad-miner",
    "browsermine",
    "xmrig",
    "supportxmr",
    "minexmr",
    "nanopool",
    "cryptojacking",
];

const COOKIE_CMP_MARKERS: &[&str] = &[
    "cookielaw",
    "onetrust",
    "cookiebot",
    "privacy-mgmt",
    "quantcast",
    "consensu.org",
    "privacy-center",
    "iubenda",
    "usercentrics",
    "trustarc",
    "trustcommander",
    "osano",
    "termly",
    "cookieyes",
    "cookie-script",
    "consentmanager",
    "cookieconsent",
    "axept.io",
    "ketch",
    "didomi",
    "fundingchoices",
    "cmp",
];

/// Comprehensive Brave/Firefox-grade tracking query parameter list.
/// Preserves OAuth 2.0 / OIDC / application query params (`code`, `state`, `redirect_uri`, etc.).
const TRACKING_QUERY_PARAMS: &[&str] = &[
    "utm_source",
    "utm_medium",
    "utm_campaign",
    "utm_term",
    "utm_content",
    "utm_id",
    "utm_cid",
    "utm_reader",
    "utm_name",
    "utm_pubreferrer",
    "fbclid",
    "fb_action_ids",
    "fb_action_types",
    "fb_source",
    "gclid",
    "dclid",
    "gbraid",
    "wbraid",
    "msclkid",
    "mc_eid",
    "mc_cid",
    "yclid",
    "ysclid",
    "igshid",
    "igsh",
    "si",
    "_hsenc",
    "_hsmi",
    "hsctatracking",
    "mkt_tok",
    "oly_enc_id",
    "oly_anon_id",
    "vero_id",
    "twclid",
    "ttclid",
    "li_fat_id",
    "scid",
    "s_cid",
    "ref_src",
    "ref_url",
    "spm",
    "wickedid",
    "rb_clickid",
    "_openstat",
    "epik",
    "irclickid",
    "ndclid",
    "srsltid",
    "zanpid",
    "_gl",
    "_ga",
    "pk_campaign",
    "pk_kwd",
    "pk_source",
    "pk_medium",
    "pk_content",
    "mtm_campaign",
    "mtm_source",
    "mtm_medium",
    "mtm_kwd",
    "mtm_content",
    "sc_campaign",
    "sc_channel",
    "sc_content",
    "sc_medium",
    "sc_outcome",
    "sc_geo",
    "trk",
    "trkcampaign",
];

const BLOCKED_PROTOCOLS: &[&str] = &[
    "javascript",
    "vbscript",
    "file",
    "smb",
    "ms-msdt",
    "ms-officecmd",
    "search-ms",
    "shell",
    "ftp",
];

const PROTECTED_BRANDS: &[&str] = &[
    "google",
    "paypal",
    "apple",
    "microsoft",
    "amazon",
    "github",
    "netflix",
    "facebook",
    "instagram",
    "twitter",
    "binance",
    "coinbase",
    "metamask",
    "ledger",
    "steam",
    "steamcommunity",
    "discord",
    "icloud",
    "outlook",
    "dropbox",
    "cloudflare",
    "garanti",
    "ziraat",
    "akbank",
    "isbank",
    "turkiye",
    "edevlet",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreatInfo {
    pub kind: String,
    pub reason: String,
    pub host: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rule: Option<String>,
}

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
struct EffectivePolicy {
    enabled: bool,
    block_ads: bool,
    block_trackers: bool,
    block_cryptominers: bool,
    block_malware: bool,
    block_annoyances: bool,
    block_cookie_banners: bool,
    block_scripts: bool,
    anti_fingerprint: bool,
    block_third_party_cookies: bool,
    https_only: bool,
}

#[derive(Debug, Clone, Copy)]
struct OriginBlockEntry {
    count: u64,
    last_seen: u64,
}

#[derive(Debug, Clone)]
struct ParsedUrlParts {
    scheme: String,
    host: String,
    path: String,
}

pub struct ShieldEngine {
    config: ShieldConfig,
    stats: ShieldStats,
    ad_engine: Engine,
    tracker_engine: Engine,
    malware_engine: Engine,
    annoyance_engine: Engine,
    whitelist: HashSet<String>,
    site_overrides: HashMap<String, SiteShieldOverride>,
    generic_ad_selectors: Vec<String>,
    generic_annoyance_selectors: Vec<String>,
    per_origin_blocked: HashMap<String, OriginBlockEntry>,
    origin_block_seq: u64,
    cached_lists: Vec<CategorizedRuleList>,
    filter_statuses: Vec<FilterListStatus>,
    total_rule_count: usize,
    session_seed: u64,
}

impl ShieldEngine {
    pub fn new(config: ShieldConfig) -> Self {
        let whitelist = build_whitelist(&config.custom_whitelist);
        let site_overrides = build_site_overrides(&config.site_overrides);
        let generic_ad_selectors = extract_generic_selectors(COSMETIC_RULES);
        let generic_annoyance_selectors = extract_generic_selectors(ANNOYANCES_COOKIES);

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

        Self {
            config,
            stats: ShieldStats::default(),
            ad_engine: compiled.ad_engine,
            tracker_engine: compiled.tracker_engine,
            malware_engine: compiled.malware_engine,
            annoyance_engine: compiled.annoyance_engine,
            whitelist,
            site_overrides,
            generic_ad_selectors,
            generic_annoyance_selectors,
            per_origin_blocked: HashMap::new(),
            origin_block_seq: 0,
            cached_lists: Vec::new(),
            filter_statuses,
            total_rule_count: compiled.total_rules,
            session_seed: generate_session_seed(),
        }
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

        self.whitelist = build_whitelist(&config.custom_whitelist);
        self.site_overrides = normalized_overrides;
        let compiled = compile_categorized_engines(&config, &self.cached_lists);
        self.ad_engine = compiled.ad_engine;
        self.tracker_engine = compiled.tracker_engine;
        self.malware_engine = compiled.malware_engine;
        self.annoyance_engine = compiled.annoyance_engine;
        self.total_rule_count = compiled.total_rules;
        self.config = config;
        self.config.clone()
    }

    /// Sets or updates a per-site Shield override keyed by normalized hostname.
    pub fn set_site_override(&mut self, mut site_override: SiteShieldOverride) -> SiteShieldOverride {
        let host = normalize_hostname(&site_override.host);
        site_override.host = host.clone();
        if !host.is_empty() {
            self.site_overrides
                .insert(host.clone(), site_override.clone());
            self.config
                .site_overrides
                .insert(host, site_override.clone());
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
        self.site_overrides.remove(&host).is_some()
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

    /// Loads cached community filter lists from `cache_dir` + embedded fallback rules
    /// and compiles them into multi-category `adblock::Engine` instances.
    pub fn load_cached_lists(&mut self, cache_dir: &Path) -> usize {
        let (categorized, statuses) = read_cached_categorized_lists(cache_dir);
        self.apply_categorized_rules(categorized, statuses);
        self.total_rule_count
    }

    /// Hot-swaps the compiled `adblock::Engine`s atomically with newly downloaded community lists.
    pub fn apply_categorized_rules(
        &mut self,
        categorized: Vec<CategorizedRuleList>,
        statuses: Vec<FilterListStatus>,
    ) {
        let embedded_count = count_embedded_rules(&self.config);
        let compiled = compile_categorized_engines(&self.config, &categorized);

        let mut combined_statuses = Vec::with_capacity(statuses.len() + 1);
        combined_statuses.push(FilterListStatus {
            id: "aether-embedded".to_string(),
            name: "Aether Built-in Core (Ads, Trackers, Malware, Cookies)".to_string(),
            rule_count: embedded_count,
            last_updated: 0,
            enabled: true,
            etag: None,
            last_modified: None,
        });
        combined_statuses.extend(statuses);

        self.ad_engine = compiled.ad_engine;
        self.tracker_engine = compiled.tracker_engine;
        self.malware_engine = compiled.malware_engine;
        self.annoyance_engine = compiled.annoyance_engine;
        self.cached_lists = categorized;
        self.filter_statuses = combined_statuses;
        self.total_rule_count = compiled.total_rules;
    }

    /// Backwards-compatible wrapper accepting untagged rule strings (inferred from `statuses` IDs).
    /// When `extra_rules` is empty while `statuses` reports active cached rules (e.g. all-304
    /// conditional refresh), refreshes `filter_statuses` without recompiling existing engines.
    pub fn apply_downloaded_rules(
        &mut self,
        extra_rules: Vec<String>,
        statuses: Vec<FilterListStatus>,
    ) {
        if extra_rules.is_empty() && statuses.iter().any(|s| s.rule_count > 0) {
            let embedded_count = count_embedded_rules(&self.config);
            let community_count: usize = statuses.iter().map(|s| s.rule_count).sum();
            let mut combined_statuses = Vec::with_capacity(statuses.len() + 1);
            combined_statuses.push(FilterListStatus {
                id: "aether-embedded".to_string(),
                name: "Aether Built-in Core (Ads, Trackers, Malware, Cookies)".to_string(),
                rule_count: embedded_count,
                last_updated: 0,
                enabled: true,
                etag: None,
                last_modified: None,
            });
            combined_statuses.extend(statuses);
            self.filter_statuses = combined_statuses;
            if self.total_rule_count < embedded_count + community_count {
                self.total_rule_count = embedded_count + community_count;
            }
            return;
        }

        let non_empty_ids: Vec<&FilterListStatus> =
            statuses.iter().filter(|s| s.rule_count > 0).collect();

        let categorized: Vec<CategorizedRuleList> = extra_rules
            .into_iter()
            .enumerate()
            .map(|(idx, content)| {
                let id = non_empty_ids
                    .get(idx)
                    .map(|s| s.id.clone())
                    .unwrap_or_else(|| format!("extra-{idx}"));
                let category = category_for_list_id(&id);
                CategorizedRuleList {
                    id,
                    category,
                    content,
                }
            })
            .collect();

        self.apply_categorized_rules(categorized, statuses);
    }

    /// Serializes all 4 compiled `adblock::Engine`s into a single binary snapshot for `<5ms` startups.
    pub fn serialize_engine_snapshot(&self) -> Vec<u8> {
        let blobs = [
            self.ad_engine.serialize(),
            self.tracker_engine.serialize(),
            self.malware_engine.serialize(),
            self.annoyance_engine.serialize(),
        ];
        let total_size =
            SNAPSHOT_MAGIC.len() + 8 + blobs.iter().map(|b| 4 + b.len()).sum::<usize>();
        let mut out = Vec::with_capacity(total_size);
        out.extend_from_slice(SNAPSHOT_MAGIC);
        out.extend_from_slice(&(self.total_rule_count as u64).to_le_bytes());
        for blob in &blobs {
            out.extend_from_slice(&(blob.len() as u32).to_le_bytes());
            out.extend_from_slice(blob);
        }
        out
    }

    /// Restores all 4 compiled `adblock::Engine`s from a binary snapshot created by
    /// `serialize_engine_snapshot()`.
    pub fn load_engine_snapshot(&mut self, data: &[u8]) -> Result<(), String> {
        if data.len() < SNAPSHOT_MAGIC.len() + 8 || &data[..SNAPSHOT_MAGIC.len()] != SNAPSHOT_MAGIC
        {
            return Err("Invalid Aether Shield snapshot header".to_string());
        }
        let mut cursor = SNAPSHOT_MAGIC.len();
        let rule_count = u64::from_le_bytes(
            data[cursor..cursor + 8]
                .try_into()
                .map_err(|_| "Truncated snapshot rule count".to_string())?,
        ) as usize;
        cursor += 8;

        let mut slices: Vec<&[u8]> = Vec::with_capacity(4);
        for _ in 0..4 {
            if cursor + 4 > data.len() {
                return Err("Truncated snapshot engine length".to_string());
            }
            let len = u32::from_le_bytes(
                data[cursor..cursor + 4]
                    .try_into()
                    .map_err(|_| "Invalid snapshot length".to_string())?,
            ) as usize;
            cursor += 4;
            if cursor + len > data.len() {
                return Err("Truncated snapshot engine payload".to_string());
            }
            slices.push(&data[cursor..cursor + len]);
            cursor += len;
        }

        let resources = scriptlets::standard_ubo_scriptlets();
        let mut ad_engine = Engine::default();
        ad_engine
            .deserialize(slices[0])
            .map_err(|e| format!("Failed to deserialize ad engine: {e:?}"))?;
        ad_engine.use_resources(resources.clone());

        let mut tracker_engine = Engine::default();
        tracker_engine
            .deserialize(slices[1])
            .map_err(|e| format!("Failed to deserialize tracker engine: {e:?}"))?;
        tracker_engine.use_resources(resources.clone());

        let mut malware_engine = Engine::default();
        malware_engine
            .deserialize(slices[2])
            .map_err(|e| format!("Failed to deserialize malware engine: {e:?}"))?;

        let mut annoyance_engine = Engine::default();
        annoyance_engine
            .deserialize(slices[3])
            .map_err(|e| format!("Failed to deserialize annoyance engine: {e:?}"))?;
        annoyance_engine.use_resources(resources);

        self.ad_engine = ad_engine;
        self.tracker_engine = tracker_engine;
        self.malware_engine = malware_engine;
        self.annoyance_engine = annoyance_engine;
        self.total_rule_count = rule_count;
        Ok(())
    }

    /// Saves a binary engine snapshot atomically to `path`.
    pub fn save_snapshot_to_disk(&self, path: &Path) -> Result<(), String> {
        let bytes = self.serialize_engine_snapshot();
        updater::write_atomic(path, &bytes).map_err(|e| format!("Snapshot save failed: {e}"))
    }

    /// Loads a binary engine snapshot from `path`.
    pub fn load_snapshot_from_disk(&mut self, path: &Path) -> Result<(), String> {
        let bytes =
            std::fs::read(path).map_err(|e| format!("Snapshot read failed: {e}"))?;
        self.load_engine_snapshot(&bytes)
    }

    /// Returns `(total_active_rules, per_list_statuses)`.
    pub fn filter_lists_status(&self) -> (usize, Vec<FilterListStatus>) {
        (self.total_rule_count, self.filter_statuses.clone())
    }

    pub fn stats(&self) -> ShieldStats {
        self.stats.clone()
    }

    pub fn reset_stats(&mut self) {
        self.stats = ShieldStats::default();
        self.per_origin_blocked.clear();
        self.origin_block_seq = 0;
    }

    /// Removes a closed tab's blocked-request entry from `stats.per_tab_blocked`.
    pub fn prune_tab(&mut self, tab_id: &str) {
        self.stats.per_tab_blocked.remove(tab_id);
    }

    pub fn record_https_upgrade(&mut self) {
        self.stats.https_upgrades += 1;
    }

    pub fn record_popup_blocked(&mut self) {
        self.stats.popups_blocked += 1;
        self.stats.total_blocked += 1;
    }

    pub fn record_cookie_banner_blocked(&mut self) {
        self.stats.cookie_banners_blocked += 1;
    }

    /// Toggles per-origin whitelist status with strict hostname normalization.
    /// Returns `true` if now whitelisted.
    pub fn toggle_whitelist(&mut self, origin_or_host: &str) -> bool {
        let host = normalize_hostname(origin_or_host);
        if host.is_empty() {
            return false;
        }

        if self.whitelist.remove(&host) {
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
        }
    }

    pub fn is_whitelisted(&self, origin_or_host: &str) -> bool {
        let host = normalize_hostname(origin_or_host);
        self.is_whitelisted_host(&host)
    }

    fn is_whitelisted_host(&self, host: &str) -> bool {
        if host.is_empty() {
            return false;
        }
        matches_domain_set(host, &self.whitelist)
    }

    /// Checks a top-level navigation URL for malware/phishing/badware threats AND
    /// IDN/punycode homograph spoofing or credential-in-URL phishing.
    pub fn check_main_frame_threat(&self, url: &str) -> Option<ThreatInfo> {
        if !self.config.enabled || !self.config.safe_browsing {
            return None;
        }
        if self.is_whitelisted(url) {
            return None;
        }
        let parsed = url::Url::parse(url).ok()?;
        let scheme = parsed.scheme();
        if scheme != "http" && scheme != "https" {
            return None;
        }
        let host = parsed.host_str()?.trim_end_matches('.').to_ascii_lowercase();
        if host.is_empty() || is_local_host(&host) {
            return None;
        }

        // 1. Deceptive userinfo credential-in-URL phishing (e.g. https://google.com@evil.xyz)
        if !parsed.username().is_empty() {
            let user_lower = parsed.username().to_ascii_lowercase();
            if user_lower.contains('.')
                || PROTECTED_BRANDS.iter().any(|b| user_lower.contains(b))
            {
                return Some(ThreatInfo {
                    kind: "phishing".to_string(),
                    reason: format!(
                        "Deceptive URL credentials ('{}@{}') attempting to spoof destination",
                        parsed.username(),
                        host
                    ),
                    host,
                    rule: Some("aether:userinfo-phish-guard".to_string()),
                });
            }
        }

        // 2. IDN / Punycode Homograph Spoofing Detector
        if let Some(reason) = detect_idn_homograph(&host, url) {
            return Some(ThreatInfo {
                kind: "homograph".to_string(),
                reason,
                host,
                rule: Some("aether:idn-homograph-guard".to_string()),
            });
        }

        // 3. Curated & Community Malware / Phishing / Badware Engine
        if self.config.block_malware {
            if let Ok(req) = Request::new(url, url, "document", "GET") {
                let res = self.malware_engine.check_network_request(&req);
                if res.should_block() {
                    let matched_rule = res.filter.as_ref().and_then(|f| f.raw_line.clone());
                    let kind = if is_cryptominer(url, matched_rule.as_deref()) {
                        "cryptominer"
                    } else if url.to_ascii_lowercase().contains("phish") {
                        "phishing"
                    } else {
                        "malware"
                    };
                    return Some(ThreatInfo {
                        kind: kind.to_string(),
                        reason: format!("Blocked by Aether Safe Browsing ({kind} domain: {host})"),
                        host,
                        rule: matched_rule.or_else(|| Some("aether:malware-list".to_string())),
                    });
                }
            }
        }

        None
    }

    /// Backwards-compatible request check; treats `resource_type == "document"` as main frame.
    pub fn should_block(
        &mut self,
        url: &str,
        resource_type: &str,
        source_url: &str,
        tab_id: Option<&str>,
    ) -> BlockDecision {
        let is_main_frame = normalize_resource_type(resource_type) == "document";
        self.check_request_with_frame(url, resource_type, source_url, tab_id, is_main_frame)
    }

    /// Alias for `should_block`.
    pub fn check_request(
        &mut self,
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
        &mut self,
        url: &str,
        resource_type: &str,
        source_url: &str,
        tab_id: Option<&str>,
        is_main_frame: bool,
    ) -> BlockDecision {
        if !self.config.enabled {
            return allow_decision();
        }

        if !url.starts_with("http://")
            && !url.starts_with("https://")
            && !url.starts_with("ws://")
            && !url.starts_with("wss://")
        {
            return allow_decision();
        }

        // Parse source_url once when HTTP(S); otherwise fall back to bare-host/non-HTTP(S) whitelist check.
        let source_is_http =
            source_url.starts_with("http://") || source_url.starts_with("https://");
        let parsed_source_host: Option<String> = if source_is_http {
            let src_host = parse_url_parts(source_url)
                .map(|parts| parts.host)
                .unwrap_or_else(|| normalize_hostname(source_url));
            if self.is_whitelisted_host(&src_host) {
                return allow_decision();
            }
            Some(src_host)
        } else {
            if !source_url.is_empty() && self.is_whitelisted(source_url) {
                return allow_decision();
            }
            None
        };

        // Parse request URL once into scheme/host/path parts used across whitelist, exemption, and policy checks.
        let Some(req_parts) = parse_url_parts(url) else {
            return allow_decision();
        };
        if !matches!(req_parts.scheme.as_str(), "http" | "https" | "ws" | "wss")
            || req_parts.host.is_empty()
            || is_local_host(&req_parts.host)
            || self.is_whitelisted_host(&req_parts.host)
        {
            return allow_decision();
        }

        // Strict path-only exemption for standard ACME/OIDC `.well-known` and WAF challenges
        // (NEVER substring match query params, and NEVER exempt `/cdn-cgi/rum` or `/cdn-cgi/beacon` telemetry!)
        if is_exempt_infrastructure_path_parts(&req_parts.host, &req_parts.path) {
            return allow_decision();
        }

        let (effective_source, effective_source_host) = match parsed_source_host.as_deref() {
            Some(src_host) => (source_url, src_host),
            None => (url, req_parts.host.as_str()),
        };

        let policy = self.effective_policy_for_host(effective_source_host);
        if !policy.enabled {
            return allow_decision();
        }

        let mut normalized_type = normalize_resource_type(resource_type);
        if !is_main_frame && normalized_type == "document" {
            normalized_type = "subdocument";
        }

        // Per-site "Block All Scripts" override
        if !is_main_frame && normalized_type == "script" && policy.block_scripts {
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

        let request = match Request::new(url, effective_source, normalized_type, "GET") {
            Ok(r) => r,
            Err(_) => return allow_decision(),
        };

        // 1. Malware & Cryptominer engine (applies to BOTH main_frame and subresources)
        if policy.block_malware || policy.block_cryptominers {
            let res = self.malware_engine.check_network_request(&request);
            if res.should_block() {
                let matched_rule = res.filter.as_ref().and_then(|f| f.raw_line.clone());
                let cat = if is_cryptominer(url, matched_rule.as_deref()) {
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
                        matched_rule,
                        res.redirect.as_deref(),
                        url,
                        normalized_type,
                        false, // never serve surrogate for malware
                    );
                }
            }
        }

        // Top-level main_frame document navigations are never blocked by ad/tracker/annoyance lists
        if is_main_frame {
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
                    url,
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
                    url,
                    normalized_type,
                    true,
                );
            }
        }

        // 4. Annoyance & Cookie Consent Banner engine
        if policy.block_annoyances || policy.block_cookie_banners {
            let res = self.annoyance_engine.check_network_request(&request);
            if res.should_block() {
                let matched_rule = res.filter.as_ref().and_then(|f| f.raw_line.clone());
                let is_cookie_cmp = is_cookie_banner_request(url, matched_rule.as_deref());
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
                        matched_rule,
                        res.redirect.as_deref(),
                        url,
                        normalized_type,
                        true,
                    );
                }
            }
        }

        allow_decision()
    }

    /// Generates the JavaScript injection script for a page (works across BOTH main frame AND iframes):
    /// 1. Full `adblock-rust` cosmetic CSS hiding + uBO `##+js(...)` scriptlets (ads + annoyances/cookies).
    /// 2. Generic, domain-agnostic HTML5 video ad-skipper (0% idle CPU).
    /// 3. Deterministic per-session + per-eTLD+1 Anti-Fingerprinting (main frame + all iframes).
    pub fn cosmetic_script(&self, url: &str) -> String {
        if !self.config.enabled {
            return String::new();
        }
        let is_wildcard = url.is_empty() || url == "*";
        let policy = if is_wildcard {
            self.global_policy()
        } else {
            let host = normalize_hostname(url);
            if self.is_whitelisted_host(&host) {
                return String::new();
            }
            self.effective_policy_for_host(&host)
        };
        if !policy.enabled {
            return String::new();
        }

        let mut parts: Vec<String> = Vec::new();
        let is_http = url.starts_with("http://") || url.starts_with("https://");

        // 1. Cosmetic CSS & uBO ##+js(...) Scriptlets
        if policy.block_ads || policy.block_annoyances || policy.block_cookie_banners {
            let mut selectors: Vec<String> = Vec::new();
            let mut seen: HashSet<String> = HashSet::new();
            let mut generichide = false;
            let mut exceptions: HashSet<String> = HashSet::new();
            let mut scriptlet_blocks: Vec<String> = Vec::new();

            if is_http {
                if policy.block_ads {
                    let res = self.ad_engine.url_cosmetic_resources(url);
                    generichide |= res.generichide;
                    exceptions.extend(res.exceptions);
                    if !res.injected_script.trim().is_empty() {
                        scriptlet_blocks.push(res.injected_script);
                    }
                    for sel in res.hide_selectors {
                        if !exceptions.contains(&sel) && seen.insert(sel.clone()) {
                            selectors.push(sel);
                        }
                    }
                }
                if policy.block_annoyances || policy.block_cookie_banners {
                    let res = self.annoyance_engine.url_cosmetic_resources(url);
                    exceptions.extend(res.exceptions);
                    if !res.injected_script.trim().is_empty() {
                        scriptlet_blocks.push(res.injected_script);
                    }
                    for sel in res.hide_selectors {
                        if !exceptions.contains(&sel) && seen.insert(sel.clone()) {
                            selectors.push(sel);
                        }
                    }
                }
            }

            // Inject matching uBO ##+js(...) scriptlets across main frame AND iframes
            if !scriptlet_blocks.is_empty() {
                let joined = scriptlet_blocks.join("\n");
                parts.push(format!(
                    "(function(){{\n  try {{\n    if (document.contentType && !document.contentType.includes('html')) return;\n{joined}\n  }} catch (_) {{}}\n}})();"
                ));
            }

            if !generichide {
                if policy.block_ads {
                    for sel in &self.generic_ad_selectors {
                        if !exceptions.contains(sel) && seen.insert(sel.clone()) {
                            selectors.push(sel.clone());
                        }
                    }
                }
                if policy.block_cookie_banners || policy.block_annoyances {
                    for sel in &self.generic_annoyance_selectors {
                        if !exceptions.contains(sel) && seen.insert(sel.clone()) {
                            selectors.push(sel.clone());
                        }
                    }
                }
            }

            if !selectors.is_empty() {
                let css_rule = format!(
                    "{} {{ display: none !important; visibility: hidden !important; height: 0 !important; min-height: 0 !important; }}",
                    selectors.join(", ")
                );
                let css_json = serde_json::to_string(&css_rule).unwrap_or_else(|_| "\"\"".into());
                let excluded_cosmetic_json = if is_wildcard {
                    let excluded = self.cosmetic_excluded_hosts();
                    serde_json::to_string(&excluded).unwrap_or_else(|_| "[]".into())
                } else {
                    "[]".to_string()
                };
                // Runs in BOTH main frame AND subframes (removes `window !== window.top` bypass!)
                parts.push(format!(
                    r#"(function(){{
  try {{
    if (document.contentType && !document.contentType.includes('html')) return;
    var excluded = {excluded_cosmetic_json};
    if (excluded.length > 0) {{
      var h = ((location && location.hostname) || '').toLowerCase();
      for (var i = 0; i < excluded.length; i++) {{
        var d = excluded[i];
        if (h === d || (h.length > d.length && h.endsWith('.' + d))) return;
      }}
    }}
    var css = {css_json};
    var inject = function() {{
      try {{
        var el = document.getElementById('aether-cosmetic-shield');
        if (el) {{ el.textContent = css; return; }}
        var style = document.createElement('style');
        style.id = 'aether-cosmetic-shield';
        style.textContent = css;
        (document.head || document.documentElement).appendChild(style);
      }} catch (_) {{}}
    }};
    if (document.head || document.documentElement) inject();
    else document.addEventListener('DOMContentLoaded', inject, {{ once: true }});
  }} catch (_) {{}}
}})();"#
                ));
            }

            if policy.block_ads {
                parts.push(GENERIC_VIDEO_AD_SKIPPER_JS.to_string());
            }
        }

        // 2. Deterministic Per-Session + Per-eTLD+1 Anti-Fingerprinting (main frame + all iframes)
        if policy.anti_fingerprint {
            let excluded = self.anti_fp_excluded_hosts();
            parts.push(scriptlets::build_anti_fingerprint_script_with_exclusions(
                self.session_seed,
                &excluded,
            ));
        }

        parts.join("\n")
    }

    /// Returns true if `Sec-GPC: 1` should be attached to top-level document navigations for `url`.
    /// Disabled on whitelisted sites and auth/SSO/challenge hosts where extra/GPC headers break login.
    pub fn should_send_gpc_for(&self, url: &str) -> bool {
        if !self.config.enabled {
            return false;
        }
        let host = normalize_hostname(url);
        if self.is_whitelisted_host(&host) {
            return false;
        }
        let policy = self.effective_policy_for_host(&host);
        if !policy.enabled || !(policy.anti_fingerprint || policy.block_trackers) {
            return false;
        }
        !is_gpc_sensitive_auth_host(&host)
    }

    fn anti_fp_excluded_hosts(&self) -> Vec<String> {
        let mut set: HashSet<String> = self.whitelist.iter().cloned().collect();
        for (host, ov) in &self.site_overrides {
            if !ov.enabled || !ov.anti_fingerprint {
                set.insert(host.clone());
            }
        }
        let mut out: Vec<String> = set.into_iter().collect();
        out.sort();
        out
    }

    fn cosmetic_excluded_hosts(&self) -> Vec<String> {
        let mut set: HashSet<String> = self.whitelist.iter().cloned().collect();
        for (host, ov) in &self.site_overrides {
            if !ov.enabled {
                set.insert(host.clone());
            }
        }
        let mut out: Vec<String> = set.into_iter().collect();
        out.sort();
        out
    }

    /// Computes `SiteSecurityInfo` for a URL without fabricating fake TLS certificate data.
    pub fn site_security_info(&self, url: &str, tab_id: Option<&str>) -> SiteSecurityInfo {
        self.site_security_info_with_cert(url, tab_id, None)
    }

    /// Computes `SiteSecurityInfo` with optional verified certificate metadata from WebView2.
    pub fn site_security_info_with_cert(
        &self,
        url: &str,
        tab_id: Option<&str>,
        certificate: Option<CertificateSummary>,
    ) -> SiteSecurityInfo {
        let mut info = SiteSecurityInfo::from_url(url);
        let host = normalize_hostname(url);
        info.is_whitelisted = !host.is_empty() && matches_domain_set(&host, &self.whitelist);

        let tab_blocked = tab_id
            .and_then(|id| self.stats.per_tab_blocked.get(id).copied())
            .unwrap_or(0);
        let origin_blocked = self
            .per_origin_blocked
            .get(&host)
            .map(|e| e.count)
            .unwrap_or(0);
        info.blocked_on_page = if tab_blocked > 0 {
            tab_blocked
        } else {
            origin_blocked
        };

        // Honest certificate reporting: never fabricate issuer/protocol/validity!
        info.certificate = certificate;
        if let Some(ref cert) = info.certificate {
            if !cert.is_verified || cert.cert_error.is_some() {
                info.state = "dangerous".to_string();
            }
        }

        info
    }

    /// Strictly validates whether a navigation URL uses an allowed, safe protocol.
    /// Blocks `javascript:`, `file:`, `vbscript:`, `ms-msdt:`, `search-ms:`, `data:text/html`, etc.
    /// Allows `http:`, `https:`, `aether:`, `about:blank`, `blob:`.
    pub fn is_url_allowed(&self, raw_url: &str) -> bool {
        let trimmed = raw_url.trim();
        if trimmed.is_empty() {
            return false;
        }
        if trimmed.eq_ignore_ascii_case("about:blank") {
            return true;
        }
        let lower = trimmed.to_ascii_lowercase();
        if lower.starts_with("data:") {
            // Strictly block executable/HTML/SVG data URIs (e.g. data:text/html, data:image/svg+xml)
            let safe_image = lower.starts_with("data:image/png;")
                || lower.starts_with("data:image/jpeg;")
                || lower.starts_with("data:image/gif;")
                || lower.starts_with("data:image/webp;");
            return safe_image;
        }

        match url::Url::parse(trimmed) {
            Ok(parsed) => {
                let scheme = parsed.scheme().to_ascii_lowercase();
                if BLOCKED_PROTOCOLS.contains(&scheme.as_str()) {
                    return false;
                }
                match scheme.as_str() {
                    "https" | "http" | "aether" => true,
                    "blob" => {
                        let inner = trimmed.strip_prefix("blob:").unwrap_or("");
                        inner.starts_with("https://")
                            || inner.starts_with("http://")
                            || inner.starts_with("aether://")
                    }
                    "about" => trimmed.eq_ignore_ascii_case("about:blank"),
                    _ => false,
                }
            }
            Err(_) => false,
        }
    }

    /// Sanitizes a URL: rejects dangerous schemes, upgrades `http://` -> `https://` when
    /// `https_only` is enabled (unless local/whitelisted/overridden), and strips known tracking
    /// query parameters. Returns `(sanitized_url, stripped_param_count)`.
    pub fn sanitize_url_with_count(&mut self, raw_url: &str) -> (String, usize) {
        let cleaned: String = raw_url
            .chars()
            .filter(|c| !c.is_control())
            .collect::<String>()
            .trim()
            .to_string();

        if cleaned.is_empty() || cleaned.eq_ignore_ascii_case("about:blank") {
            return ("about:blank".to_string(), 0);
        }

        let lower = cleaned.to_ascii_lowercase();
        for proto in BLOCKED_PROTOCOLS {
            if lower.starts_with(&format!("{proto}:")) {
                return ("about:blank".to_string(), 0);
            }
        }
        if lower.starts_with("data:") {
            return if self.is_url_allowed(&cleaned) {
                (cleaned, 0)
            } else {
                ("about:blank".to_string(), 0)
            };
        }

        let candidate = if cleaned.contains("://")
            || lower.starts_with("about:")
            || lower.starts_with("blob:")
        {
            cleaned
        } else {
            format!("https://{cleaned}")
        };

        if !self.is_url_allowed(&candidate) {
            return ("about:blank".to_string(), 0);
        }

        let mut parsed = match url::Url::parse(&candidate) {
            Ok(u) => u,
            Err(_) => return ("about:blank".to_string(), 0),
        };

        let host = parsed
            .host_str()
            .map(normalize_host_str)
            .unwrap_or_default();
        let policy = self.effective_policy_for_host(&host);

        // HTTPS-Only upgrade (respects whitelist & per-site override)
        if policy.enabled
            && policy.https_only
            && parsed.scheme() == "http"
            && !is_local_host(&host)
            && !matches_domain_set(&host, &self.whitelist)
            && parsed.set_scheme("https").is_ok()
        {
            self.stats.https_upgrades += 1;
        }

        let mut stripped_count: usize = 0;

        // Strip universal tracking query parameters (preserving OAuth 2.0 / OIDC / app params)
        if policy.enabled && self.config.strip_tracking_params && parsed.query().is_some() {
            let original_pairs: Vec<(String, String)> = parsed
                .query_pairs()
                .map(|(k, v)| (k.into_owned(), v.into_owned()))
                .collect();

            let mut kept: Vec<(String, String)> = Vec::with_capacity(original_pairs.len());

            for (k, v) in original_pairs {
                let kl = k.to_ascii_lowercase();
                if is_tracking_query_param(&kl) {
                    stripped_count += 1;
                } else {
                    kept.push((k, v));
                }
            }

            if stripped_count > 0 {
                self.stats.tracking_params_stripped += stripped_count as u64;
                if kept.is_empty() {
                    parsed.set_query(None);
                } else {
                    let mut serializer = url::form_urlencoded::Serializer::new(String::new());
                    for (k, v) in kept {
                        serializer.append_pair(&k, &v);
                    }
                    parsed.set_query(Some(&serializer.finish()));
                }
            }
        }

        (parsed.to_string(), stripped_count)
    }

    /// Backwards-compatible wrapper returning only the sanitized URL string.
    pub fn sanitize_url(&mut self, raw_url: &str) -> String {
        self.sanitize_url_with_count(raw_url).0
    }

    fn global_policy(&self) -> EffectivePolicy {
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

    #[allow(dead_code)]
    fn effective_policy_for(&self, url_or_host: &str) -> EffectivePolicy {
        let host = normalize_hostname(url_or_host);
        self.effective_policy_for_host(&host)
    }

    fn effective_policy_for_host(&self, host: &str) -> EffectivePolicy {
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
        &mut self,
        category: &str,
        tab_id: Option<&str>,
        origin_host: &str,
        is_cookie_banner: bool,
    ) {
        self.stats.total_blocked += 1;
        if is_cookie_banner {
            self.stats.cookie_banners_blocked += 1;
        }
        let (bytes, time_ms) = match category {
            "ad" => {
                self.stats.ad_block_count += 1;
                (85_000, 45)
            }
            "tracker" => {
                self.stats.tracker_block_count += 1;
                (22_000, 18)
            }
            "cryptominer" => {
                self.stats.cryptominer_block_count += 1;
                (240_000, 350)
            }
            "malware" => {
                self.stats.malware_block_count += 1;
                (60_000, 30)
            }
            "cookie" | "annoyance" => (35_000, 22),
            _ => {
                self.stats.ad_block_count += 1;
                (40_000, 25)
            }
        };

        self.stats.estimated_bytes_saved += bytes;
        self.stats.estimated_time_saved_ms += time_ms;

        if let Some(id) = tab_id {
            *self.stats.per_tab_blocked.entry(id.to_string()).or_insert(0) += 1;
        }

        if !origin_host.is_empty() {
            self.origin_block_seq = self.origin_block_seq.wrapping_add(1);
            let seq = self.origin_block_seq;
            if let Some(entry) = self.per_origin_blocked.get_mut(origin_host) {
                entry.count += 1;
                entry.last_seen = seq;
            } else {
                if self.per_origin_blocked.len() >= MAX_PER_ORIGIN_BLOCKED_ENTRIES {
                    self.evict_per_origin_blocked();
                }
                self.per_origin_blocked.insert(
                    origin_host.to_string(),
                    OriginBlockEntry {
                        count: 1,
                        last_seen: seq,
                    },
                );
            }
        }
    }

    fn evict_per_origin_blocked(&mut self) {
        if self.per_origin_blocked.len() < MAX_PER_ORIGIN_BLOCKED_ENTRIES {
            return;
        }
        let evict_count = self
            .per_origin_blocked
            .len()
            .saturating_sub(PER_ORIGIN_EVICT_TARGET)
            .max(1);
        let mut ranked: Vec<(u64, u64, String)> = self
            .per_origin_blocked
            .iter()
            .map(|(host, entry)| (entry.count, entry.last_seen, host.clone()))
            .collect();
        if evict_count < ranked.len() {
            ranked.select_nth_unstable_by_key(evict_count, |item| (item.0, item.1));
        }
        for (_, _, host) in ranked.into_iter().take(evict_count) {
            self.per_origin_blocked.remove(&host);
        }
    }
}

struct CompiledEngines {
    ad_engine: Engine,
    tracker_engine: Engine,
    malware_engine: Engine,
    annoyance_engine: Engine,
    total_rules: usize,
}

fn compile_categorized_engines(
    config: &ShieldConfig,
    extra_lists: &[CategorizedRuleList],
) -> CompiledEngines {
    let opts = ParseOptions::default();
    let mut ad_set = FilterSet::new(true);
    let mut tracker_set = FilterSet::new(true);
    let mut malware_set = FilterSet::new(true);
    let mut annoyance_set = FilterSet::new(true);
    let mut total_rules = 0usize;

    // Embedded Ads + Regional + Cosmetic
    total_rules += count_active_rules(EASYLIST_ADS);
    ad_set.add_filter_list(EASYLIST_ADS.to_string(), opts);
    total_rules += count_active_rules(TURKISH_REGIONAL_ADS);
    ad_set.add_filter_list(TURKISH_REGIONAL_ADS.to_string(), opts);
    total_rules += count_active_rules(COSMETIC_RULES);
    ad_set.add_filter_list(COSMETIC_RULES.to_string(), opts);

    // Embedded Trackers (filter out cryptominer/malware sections which live in MALWARE_PHISHING)
    total_rules += count_active_rules(EASYPRIVACY_TRACKERS);
    tracker_set.add_filter_list(EASYPRIVACY_TRACKERS.to_string(), opts);

    // Embedded Malware, Phishing & Cryptominers
    total_rules += count_active_rules(MALWARE_PHISHING);
    malware_set.add_filter_list(MALWARE_PHISHING.to_string(), opts);

    // Embedded Annoyances & Cookie Banners
    total_rules += count_active_rules(ANNOYANCES_COOKIES);
    annoyance_set.add_filter_list(ANNOYANCES_COOKIES.to_string(), opts);

    // Downloaded / Cached Community Lists routed by category
    for list in extra_lists {
        if list.content.trim().is_empty() {
            continue;
        }
        total_rules += count_active_rules(&list.content);
        match list.category {
            FilterCategory::Ad => {
                ad_set.add_filter_list(list.content.clone(), opts);
            }
            FilterCategory::Tracker => {
                tracker_set.add_filter_list(list.content.clone(), opts);
            }
            FilterCategory::Malware => {
                malware_set.add_filter_list(list.content.clone(), opts);
            }
            FilterCategory::Annoyance => {
                annoyance_set.add_filter_list(list.content.clone(), opts);
            }
        }
    }

    // User custom_blocklist -> Ad engine
    if !config.custom_blocklist.is_empty() {
        let mut custom_rules = String::new();
        for raw in &config.custom_blocklist {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                continue;
            }
            total_rules += 1;
            if !trimmed.contains('/')
                && !trimmed.contains('#')
                && !trimmed.starts_with("||")
                && !trimmed.starts_with("@@")
                && trimmed.contains('.')
            {
                custom_rules.push_str("||");
                custom_rules.push_str(trimmed);
                custom_rules.push_str("^\n");
            } else {
                custom_rules.push_str(trimmed);
                custom_rules.push('\n');
            }
        }
        if !custom_rules.is_empty() {
            ad_set.add_filter_list(custom_rules, opts);
        }
    }

    let resources = scriptlets::standard_ubo_scriptlets();

    let mut ad_engine = Engine::new_with_filter_set(ad_set);
    ad_engine.use_resources(resources.clone());

    let mut tracker_engine = Engine::new_with_filter_set(tracker_set);
    tracker_engine.use_resources(resources.clone());

    let malware_engine = Engine::new_with_filter_set(malware_set);

    let mut annoyance_engine = Engine::new_with_filter_set(annoyance_set);
    annoyance_engine.use_resources(resources);

    CompiledEngines {
        ad_engine,
        tracker_engine,
        malware_engine,
        annoyance_engine,
        total_rules,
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

fn count_embedded_rules(config: &ShieldConfig) -> usize {
    count_active_rules(EASYLIST_ADS)
        + count_active_rules(TURKISH_REGIONAL_ADS)
        + count_active_rules(COSMETIC_RULES)
        + count_active_rules(EASYPRIVACY_TRACKERS)
        + count_active_rules(MALWARE_PHISHING)
        + count_active_rules(ANNOYANCES_COOKIES)
        + config
            .custom_blocklist
            .iter()
            .filter(|s| !s.trim().is_empty())
            .count()
}

fn category_for_list_id(id: &str) -> FilterCategory {
    if let Some(spec) = COMMUNITY_FILTER_LISTS.iter().find(|s| s.id == id) {
        return spec.category;
    }
    let lower = id.to_ascii_lowercase();
    if lower.contains("malware") || lower.contains("badware") || lower.contains("phish") {
        FilterCategory::Malware
    } else if lower.contains("privacy") || lower.contains("track") || lower.contains("peter-lowe") {
        FilterCategory::Tracker
    } else if lower.contains("annoy") || lower.contains("cookie") {
        FilterCategory::Annoyance
    } else {
        FilterCategory::Ad
    }
}

fn generate_session_seed() -> u64 {
    let mut hasher = RandomState::new().build_hasher();
    hasher.write_u32(std::process::id());
    hasher.write_u64(aether_core::models::now_millis());
    hasher.finish()
}

fn is_tracking_query_param(lower_key: &str) -> bool {
    lower_key.starts_with("utm_")
        || lower_key.starts_with("hsa_")
        || TRACKING_QUERY_PARAMS.contains(&lower_key)
}

fn host_matches_domain(host: &str, domain: &str) -> bool {
    if host == domain {
        return true;
    }
    let prefix_len = host.len().checked_sub(domain.len() + 1);
    matches!(prefix_len, Some(idx) if host.as_bytes().get(idx) == Some(&b'.') && host.ends_with(domain))
}

fn is_gpc_sensitive_auth_host(host: &str) -> bool {
    const AUTH_HOSTS: &[&str] = &[
        "x.com",
        "twitter.com",
        "arkoselabs.com",
        "funcaptcha.com",
        "accounts.google.com",
        "appleid.apple.com",
        "login.microsoftonline.com",
    ];
    !host.is_empty() && AUTH_HOSTS.iter().any(|d| host_matches_domain(host, d))
}

fn parse_url_parts(raw_url: &str) -> Option<ParsedUrlParts> {
    let parsed = url::Url::parse(raw_url).ok()?;
    let scheme = parsed.scheme().to_ascii_lowercase();
    let host = parsed
        .host_str()
        .map(normalize_host_str)
        .unwrap_or_default();
    let path = parsed.path().to_ascii_lowercase();
    Some(ParsedUrlParts { scheme, host, path })
}

/// Strictly checks ONLY the parsed URL host and path (never query string or fragment) for
/// standard ACME/OIDC `.well-known/`, WAF/CAPTCHA challenges, and critical SSO/onboarding paths.
#[allow(dead_code)]
fn is_exempt_infrastructure_path(raw_url: &str) -> bool {
    let Some(parts) = parse_url_parts(raw_url) else {
        return false;
    };
    is_exempt_infrastructure_path_parts(&parts.host, &parts.path)
}

fn is_exempt_infrastructure_path_parts(host: &str, path: &str) -> bool {
    if path.starts_with("/.well-known/")
        || path.starts_with("/cdn-cgi/challenge-platform/")
        || path.starts_with("/cdn-cgi/turnstile/")
        || path.starts_with("/cdn-cgi/l/chk_")
    {
        return true;
    }

    // Challenge / CAPTCHA providers (never match query params)
    const CHALLENGE_HOSTS: &[&str] = &[
        "arkoselabs.com",
        "funcaptcha.com",
        "challenges.cloudflare.com",
        "hcaptcha.com",
        "recaptcha.net",
    ];
    if CHALLENGE_HOSTS.iter().any(|d| host_matches_domain(host, d)) {
        return true;
    }
    if (host == "www.google.com" || host == "google.com") && path.starts_with("/recaptcha/") {
        return true;
    }

    // Identity / SSO providers
    if host == "accounts.google.com"
        && (path.starts_with("/gsi/")
            || path.starts_with("/o/oauth2/")
            || path.starts_with("/v3/signin/")
            || path.starts_with("/_/signin/")
            || path.starts_with("/servicelogin")
            || path.starts_with("/checkcookie")
            || path.starts_with("/accountchooser"))
    {
        return true;
    }
    if host_matches_domain(host, "appleid.apple.com")
        || host_matches_domain(host, "appleid.cdn-apple.com")
        || host_matches_domain(host, "login.microsoftonline.com")
    {
        return true;
    }

    // X / Twitter auth, onboarding & guest-session endpoints (prevents EasyPrivacy breakages)
    if host_matches_domain(host, "x.com") || host_matches_domain(host, "twitter.com") {
        const X_AUTH_PREFIXES: &[&str] = &[
            "/i/flow/",
            "/i/js_inst",
            "/1.1/onboarding/",
            "/i/api/1.1/onboarding/",
            "/1.1/guest/activate",
            "/i/api/1.1/guest/activate",
            "/i/api/1.1/graphql/user_flow.json",
            "/1.1/graphql/user_flow.json",
            "/i/api/1.1/graphql/app_context.json",
            "/1.1/graphql/app_context.json",
            "/i/api/1.1/flow/viewer.json",
            "/i/oauth",
            "/oauth/",
            "/account/access",
        ];
        if X_AUTH_PREFIXES.iter().any(|p| path.starts_with(p)) {
            return true;
        }
    }

    false
}

fn is_cryptominer(url: &str, matched_rule: Option<&str>) -> bool {
    let lower_url = url.to_ascii_lowercase();
    let lower_rule = matched_rule.unwrap_or("").to_ascii_lowercase();
    CRYPTOMINER_MARKERS
        .iter()
        .any(|m| lower_url.contains(m) || lower_rule.contains(m))
}

fn is_cookie_banner_request(url: &str, matched_rule: Option<&str>) -> bool {
    let lower_url = url.to_ascii_lowercase();
    let lower_rule = matched_rule.unwrap_or("").to_ascii_lowercase();
    COOKIE_CMP_MARKERS
        .iter()
        .any(|m| lower_url.contains(m) || lower_rule.contains(m))
}

fn extract_generic_selectors(rules: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in rules.lines() {
        let trimmed = line.trim();
        if let Some(sel) = trimmed.strip_prefix("##") {
            let s = sel.trim();
            if !s.is_empty() && !s.starts_with("+js(") {
                out.push(s.to_string());
            }
        }
    }
    out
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

fn normalize_host_str(host: &str) -> String {
    host.trim_end_matches('.').to_ascii_lowercase()
}

fn normalize_hostname(input: &str) -> String {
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

fn is_local_host(host: &str) -> bool {
    host == "localhost"
        || host == "127.0.0.1"
        || host == "[::1]"
        || host == "::1"
        || host.ends_with(".localhost")
        || host.ends_with(".local")
}

fn matches_domain_set(hostname: &str, set: &HashSet<String>) -> bool {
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
    match raw.to_ascii_lowercase().as_str() {
        "mainframe" | "main_frame" | "document" => "document",
        "subframe" | "sub_frame" | "subdocument" | "iframe" => "subdocument",
        "script" => "script",
        "stylesheet" | "css" => "stylesheet",
        "image" | "img" => "image",
        "font" => "font",
        "xhr" | "fetch" | "xmlhttprequest" => "xmlhttprequest",
        "media" => "media",
        "websocket" => "websocket",
        "ping" | "beacon" => "ping",
        "object" => "object",
        _ => "other",
    }
}

// ============================================================================
// IDN / Punycode Homograph Spoofing Detector (RFC 3492 + Confusable Skeleton)
// ============================================================================

fn detect_idn_homograph(ascii_host: &str, raw_url: &str) -> Option<String> {
    let mut decoded_labels = Vec::new();
    let mut has_punycode = false;

    for label in ascii_host.split('.') {
        if let Some(encoded) = label.strip_prefix("xn--") {
            has_punycode = true;
            if let Some(decoded) = decode_punycode_label(encoded) {
                if has_mixed_confusable_scripts(&decoded) {
                    return Some(format!(
                        "IDN homograph spoofing detected: mixed scripts in '{label}' (decodes to '{decoded}')"
                    ));
                }
                decoded_labels.push(decoded);
            } else {
                decoded_labels.push(label.to_string());
            }
        } else {
            decoded_labels.push(label.to_string());
        }
    }

    // Also inspect raw URL host if non-ASCII Unicode was passed directly
    if !has_punycode {
        if let Some(raw_host) = raw_url
            .split("://")
            .nth(1)
            .and_then(|s| s.split(['/', '?', '#']).next())
            .and_then(|s| s.rsplit('@').next())
            .and_then(|s| s.split(':').next())
        {
            if !raw_host.is_ascii() {
                for label in raw_host.split('.') {
                    if has_mixed_confusable_scripts(label) {
                        return Some(format!(
                            "IDN homograph spoofing detected: mixed scripts in '{label}'"
                        ));
                    }
                }
                has_punycode = true;
                decoded_labels = raw_host.split('.').map(String::from).collect();
            }
        }
    }

    if !has_punycode {
        return None;
    }

    // Check pure-Cyrillic / pure-Greek whole-label confusable spoofing against protected brands
    for label in &decoded_labels {
        if label.is_ascii() {
            continue;
        }
        let skeleton = confusable_skeleton(label);
        if PROTECTED_BRANDS.iter().any(|&brand| skeleton == brand) {
            return Some(format!(
                "IDN homograph spoofing detected: '{label}' mimics protected brand '{skeleton}'"
            ));
        }
    }

    None
}

fn has_mixed_confusable_scripts(label: &str) -> bool {
    let mut has_latin = false;
    let mut has_cyrillic = false;
    let mut has_greek = false;
    for ch in label.chars() {
        if ch.is_ascii_alphabetic() {
            has_latin = true;
        } else if ('\u{0400}'..='\u{04FF}').contains(&ch) {
            has_cyrillic = true;
        } else if ('\u{0370}'..='\u{03FF}').contains(&ch) {
            has_greek = true;
        }
    }
    (has_latin && has_cyrillic) || (has_latin && has_greek) || (has_cyrillic && has_greek)
}

fn confusable_skeleton(label: &str) -> String {
    label
        .chars()
        .map(|c| match c {
            // Cyrillic lookalikes -> ASCII Latin
            'а' | 'А' => 'a',
            'с' | 'С' => 'c',
            'е' | 'Е' => 'e',
            'і' | 'І' | 'ӏ' => 'i',
            'ј' | 'Ј' => 'j',
            'о' | 'О' => 'o',
            'р' | 'Р' => 'p',
            'ѕ' | 'Ѕ' => 's',
            'х' | 'Х' => 'x',
            'у' | 'У' => 'y',
            'к' | 'К' => 'k',
            'м' | 'М' => 'm',
            'т' | 'Т' => 't',
            'н' | 'Н' => 'h',
            'в' | 'В' => 'b',
            'ԁ' => 'd',
            'ɡ' => 'g',
            'ⅼ' => 'l',
            // Greek lookalikes -> ASCII Latin
            'α' | 'Α' => 'a',
            'ε' | 'Ε' => 'e',
            'ι' | 'Ι' => 'i',
            'ο' | 'Ο' => 'o',
            'ρ' | 'Ρ' => 'p',
            'ν' => 'v',
            'χ' | 'Χ' => 'x',
            'κ' | 'Κ' => 'k',
            'τ' | 'Τ' => 't',
            other => other.to_ascii_lowercase(),
        })
        .collect()
}

/// Pure-Rust RFC 3492 Punycode label decoder (input is the part after `xn--`).
fn decode_punycode_label(input: &str) -> Option<String> {
    const BASE: u32 = 36;
    const TMIN: u32 = 1;
    const TMAX: u32 = 26;
    const SKEW: u32 = 38;
    const DAMP: u32 = 700;
    const INITIAL_BIAS: u32 = 72;
    const INITIAL_N: u32 = 128;

    let mut output: Vec<char> = Vec::new();
    let bytes = input.as_bytes();
    let delim = bytes.iter().rposition(|&b| b == b'-');
    let mut idx = if let Some(d) = delim {
        for &b in &bytes[..d] {
            if !b.is_ascii() {
                return None;
            }
            output.push(b as char);
        }
        d + 1
    } else {
        0
    };

    let mut n = INITIAL_N;
    let mut i: u32 = 0;
    let mut bias = INITIAL_BIAS;

    while idx < bytes.len() {
        let oldi = i;
        let mut w: u32 = 1;
        let mut k = BASE;
        loop {
            if idx >= bytes.len() {
                return None;
            }
            let b = bytes[idx];
            idx += 1;
            let digit = match b {
                b'a'..=b'z' => (b - b'a') as u32,
                b'A'..=b'Z' => (b - b'A') as u32,
                b'0'..=b'9' => (b - b'0') as u32 + 26,
                _ => return None,
            };
            i = i.checked_add(digit.checked_mul(w)?)?;
            let t = if k <= bias {
                TMIN
            } else if k >= bias + TMAX {
                TMAX
            } else {
                k - bias
            };
            if digit < t {
                break;
            }
            w = w.checked_mul(BASE - t)?;
            k += BASE;
        }

        let out_len = (output.len() as u32) + 1;
        let mut delta = if oldi == 0 {
            (i - oldi) / DAMP
        } else {
            (i - oldi) / 2
        };
        delta += delta / out_len;
        let mut k_adapt = 0;
        while delta > ((BASE - TMIN) * TMAX) / 2 {
            delta /= BASE - TMIN;
            k_adapt += BASE;
        }
        bias = k_adapt + (((BASE - TMIN + 1) * delta) / (delta + SKEW));

        n = n.checked_add(i / out_len)?;
        i %= out_len;
        let ch = char::from_u32(n)?;
        output.insert(i as usize, ch);
        i += 1;
    }

    Some(output.into_iter().collect())
}

/// 100% domain-agnostic, zero-idle-CPU generic HTML5 video ad-skipper.
const GENERIC_VIDEO_AD_SKIPPER_JS: &str = r#"(function(){
  try {
    if (document.contentType && !document.contentType.includes('html')) return;
    if (window.__aetherVideoAdSkipper) return;
    Object.defineProperty(window, '__aetherVideoAdSkipper', { value: true, enumerable: false });

    var AD_CONTAINER_SEL = '[class*="ad-showing"], [class*="ad-interrupting"]';
    var SKIP_BTN_SEL = 'button[class*="skip-ad"], button[class*="ad-skip"], .ytp-skip-ad-button, .ytp-ad-skip-button-modern, .ytp-ad-skip-button, .ytp-ad-overlay-close-button';

    var activeTimer = null;
    var savedMuteState = null;
    var savedPlaybackRate = null;
    var trackedVideo = null;

    var clickSkipButtons = function() {
      var btns = document.querySelectorAll(SKIP_BTN_SEL);
      for (var i = 0; i < btns.length; i++) {
        try {
          var btn = btns[i];
          if (btn.offsetParent !== null) {
            btn.click();
            btn.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true }));
          }
        } catch (_) {}
      }
    };

    var tickAdState = function() {
      clickSkipButtons();
      var adContainer = document.querySelector(AD_CONTAINER_SEL);
      if (adContainer) {
        var videos = adContainer.querySelectorAll('video');
        var list = videos.length > 0 ? videos : document.querySelectorAll('video');
        for (var j = 0; j < list.length; j++) {
          var video = list[j];
          try {
            if (savedMuteState === null) {
              savedMuteState = Boolean(video.muted);
              savedPlaybackRate = video.playbackRate || 1;
              trackedVideo = video;
            }
            video.muted = true;
            if (isFinite(video.duration) && video.duration > 0) {
              video.currentTime = video.duration;
            } else {
              video.playbackRate = 16;
            }
          } catch (_) {}
        }
        if (!activeTimer) {
          activeTimer = setInterval(tickAdState, 250);
        }
      } else {
        if (activeTimer) {
          clearInterval(activeTimer);
          activeTimer = null;
        }
        if (savedMuteState !== null) {
          if (trackedVideo) {
            try {
              trackedVideo.muted = savedMuteState;
              trackedVideo.playbackRate = savedPlaybackRate || 1;
            } catch (_) {}
          }
          savedMuteState = null;
          savedPlaybackRate = null;
          trackedVideo = null;
        }
      }
    };

    var observer = new MutationObserver(tickAdState);
    var start = function() {
      tickAdState();
      if (document.body) {
        observer.observe(document.body, {
          childList: true,
          subtree: true,
          attributes: true,
          attributeFilter: ['class']
        });
      }
    };

    if (document.body) start();
    else document.addEventListener('DOMContentLoaded', start, { once: true });
  } catch (_) {}
})();"#;

#[cfg(test)]
mod tests {
    use super::*;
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
        let mut shield = ShieldEngine::new(ShieldConfig::default());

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
        let mut shield = ShieldEngine::new(ShieldConfig::default());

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
        assert!(
            restored
                .check_main_frame_threat("https://malware-test.aether.invalid/")
                .is_some()
        );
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

        // Pure Cyrillic "раураl" / "аррӏе" or Cyrillic "аpple"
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

        // Blocked dangerous protocols
        assert!(!shield.is_url_allowed("javascript:alert(1)"));
        assert!(!shield.is_url_allowed("file:///C:/Windows/win.ini"));
        assert!(!shield.is_url_allowed("vbscript:msgbox(1)"));
        assert!(!shield.is_url_allowed("ms-msdt:/id"));
        assert!(!shield.is_url_allowed("search-ms:query=test"));
        assert!(!shield.is_url_allowed("data:text/html,<script>alert(1)</script>"));
        assert!(!shield.is_url_allowed("data:image/svg+xml,<svg onload=alert(1)>"));
        assert!(!shield.is_url_allowed("about:srcdoc"));

        // Tracking param stripping returns accurate count and preserves OAuth params
        let oauth_url = "http://auth.example.org/authorize?client_id=abc&code=xyz&state=s1&utm_source=x&fbclid=1&si=abc&gclid=9";
        let (clean, stripped) = shield.sanitize_url_with_count(oauth_url);
        assert_eq!(stripped, 4);
        assert!(clean.starts_with("https://auth.example.org/authorize?"));
        assert!(clean.contains("code=xyz"));
        assert!(clean.contains("state=s1"));
        assert!(!clean.contains("utm_source"));
        assert!(!clean.contains("fbclid"));
        assert!(!clean.contains("si=abc"));
        assert!(!clean.contains("gclid"));
        assert_eq!(shield.stats().tracking_params_stripped, 4);
        assert_eq!(shield.stats().https_upgrades, 1);
    }

    #[test]
    fn anti_fingerprint_and_cosmetic_protect_iframes_and_have_35_plus_scriptlets() {
        assert!(scriptlets::standard_ubo_scriptlets().len() >= 45);

        let shield = ShieldEngine::new(ShieldConfig::default());
        assert!(shield.config().anti_fingerprint);

        let script = shield.cosmetic_script("https://www.youtube.com/watch?v=abc");
        // Must NOT bail out inside iframes!
        assert!(!script.contains("if (window !== window.top) return;"));
        assert!(script.contains("__aetherAntiFpV2"));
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
        cfg.custom_whitelist.push("custom-bypass.example".to_string());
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
            src_parts.host,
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
            is_exempt_infrastructure_path_parts(&exempt_parts.host, &exempt_parts.path)
        );
        assert!(is_exempt_infrastructure_path_parts(
            &exempt_parts.host,
            &exempt_parts.path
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

        assert!(shield.per_origin_blocked.len() <= MAX_PER_ORIGIN_BLOCKED_ENTRIES);
        assert_eq!(
            shield
                .per_origin_blocked
                .get("frequent.example")
                .map(|e| e.count),
            Some(25),
            "High-hit origin should be retained over 1-hit entries"
        );
        assert!(
            shield
                .per_origin_blocked
                .contains_key(&format!("origin-{}.example", MAX_PER_ORIGIN_BLOCKED_ENTRIES + 449)),
            "Most recent origin should be present"
        );
    }
}
