//! Aether Shield — Multi-Category Ad, Tracker, Cryptominer, Malware, Phishing & Annoyance Blocker
//! powered by Brave's `adblock` (`adblock-rust`) engine + live community filter lists,
//! `$redirect` surrogate resources, 35+ uBO/Brave scriptlets, deterministic per-session +
//! per-eTLD+1 anti-fingerprinting (main frame + iframes), IDN homograph protection,
//! and binary engine snapshot caching.

pub mod bounce;
pub mod cname;
pub mod cosmetic;
mod engine;
mod matching;
pub mod scriptlets;
pub mod snapshot;
pub mod threat;
pub mod updater;
mod url_utils;

#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet};
use std::sync::atomic::AtomicU64;
use std::sync::Mutex;

use adblock::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine as _;

use aether_core::models::{ShieldConfig, SiteShieldOverride};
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
pub use url_utils::{is_private_or_local_ip, is_private_or_local_ipv4};

pub(crate) use engine::hash_rule_line;
pub(crate) use matching::normalize_resource_type;
#[cfg(test)]
pub(crate) use url_utils::parse_url_parts;
pub(crate) use url_utils::{
    contains_ascii_ignore_case, host_matches_domain, is_local_host, is_local_host_fast,
    match_network_scheme_prefix, matches_domain_set, normalize_host_str, normalize_hostname,
    parse_request_target_fast, parse_source_host_fast, registrable_domain_slice,
    same_registrable_domain_fast,
};

pub(crate) const EASYLIST_ADS: &str = include_str!("../filters/easylist_ads.txt");
pub(crate) const EASYPRIVACY_TRACKERS: &str = include_str!("../filters/easyprivacy_trackers.txt");
pub(crate) const TURKISH_REGIONAL_ADS: &str = include_str!("../filters/turkish_regional_ads.txt");
pub(crate) const COSMETIC_RULES: &str = include_str!("../filters/cosmetic_rules.txt");
pub(crate) const MALWARE_PHISHING: &str = include_str!("../filters/malware_phishing.txt");
pub(crate) const ANNOYANCES_COOKIES: &str = include_str!("../filters/annoyances_cookies.txt");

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

pub struct ShieldEngine {
    pub(crate) config: ShieldConfig,
    pub(crate) atomic_stats: ShieldAtomicStats,
    pub(crate) detail_stats: Mutex<ShieldDetailStats>,
    pub(crate) content_engine: Engine,
    pub(crate) malware_engine: Engine,
    pub(crate) tracker_rule_hashes: Vec<u64>,
    pub(crate) annoyance_rule_hashes: Vec<u64>,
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
