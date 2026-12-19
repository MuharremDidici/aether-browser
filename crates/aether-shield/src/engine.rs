//! `ShieldEngine` lifecycle, configuration, per-site overrides, whitelist management,
//! policy resolution, and bounded telemetry statistics.

use std::collections::hash_map::RandomState;
use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasher, Hasher};
use std::sync::atomic::Ordering;
use std::sync::Mutex;

use adblock::Engine;
use aether_core::models::{ShieldConfig, ShieldStats, SiteShieldOverride};

use crate::cosmetic::extract_generic_selectors;
use crate::snapshot::{
    cached_lists_fingerprint, compile_categorized_engines, compile_categorized_engines_owned,
};
use crate::updater::{self, FilterListStatus, COMMUNITY_FILTER_LISTS};
use crate::url_utils::{is_local_host, matches_domain_set, normalize_hostname};
use crate::{
    EffectivePolicy, OriginBlockEntry, ShieldAtomicStats, ShieldDetailStats, ShieldEngine,
    ANNOYANCES_COOKIES, COSMETIC_RULES,
};

pub(crate) const MAX_PER_ORIGIN_BLOCKED_ENTRIES: usize = 2_000;
const PER_ORIGIN_EVICT_TARGET: usize = 1_500;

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
            compiled.content_engine,
            compiled.malware_engine,
            compiled.tracker_rule_hashes,
            compiled.annoyance_rule_hashes,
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
            Vec::new(),
            Vec::new(),
            filter_statuses,
            0,
        )
    }

    fn build_with_engines(
        config: ShieldConfig,
        content_engine: Engine,
        malware_engine: Engine,
        tracker_rule_hashes: Vec<u64>,
        annoyance_rule_hashes: Vec<u64>,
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
            content_engine,
            malware_engine,
            tracker_rule_hashes,
            annoyance_rule_hashes,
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
        let prev_annoyances_on = self.config.block_annoyances || self.config.block_cookie_banners;
        let next_annoyances_on = config.block_annoyances || config.block_cookie_banners;
        let category_toggles_changed = self.config.block_ads != config.block_ads
            || self.config.block_trackers != config.block_trackers
            || prev_annoyances_on != next_annoyances_on;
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
        if blocklist_changed || category_toggles_changed {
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
            self.content_engine = compiled.content_engine;
            self.malware_engine = compiled.malware_engine;
            self.tracker_rule_hashes = compiled.tracker_rule_hashes;
            self.annoyance_rule_hashes = compiled.annoyance_rule_hashes;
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

    pub(crate) fn is_tracker_rule(&self, rule: Option<&str>) -> bool {
        rule.map(|r| {
            self.tracker_rule_hashes
                .binary_search(&hash_rule_line(r))
                .is_ok()
        })
        .unwrap_or(false)
    }

    pub(crate) fn is_annoyance_rule(&self, rule: Option<&str>) -> bool {
        rule.map(|r| {
            self.annoyance_rule_hashes
                .binary_search(&hash_rule_line(r))
                .is_ok()
        })
        .unwrap_or(false)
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

    pub(crate) fn record_block(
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

pub(crate) fn hash_rule_line(line: &str) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in line.trim().as_bytes() {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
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
    let mut metrics: Vec<(u64, u64)> = detail
        .per_origin_blocked
        .values()
        .map(|entry| (entry.count, entry.last_seen))
        .collect();
    if evict_count < metrics.len() {
        metrics.select_nth_unstable(evict_count);
        let cutoff = metrics[evict_count];
        let mut removed = 0usize;
        detail.per_origin_blocked.retain(|_, entry| {
            if removed < evict_count && (entry.count, entry.last_seen) <= cutoff {
                removed += 1;
                false
            } else {
                true
            }
        });
    } else {
        detail.per_origin_blocked.clear();
    }
}

fn generate_session_seed() -> u64 {
    let mut hasher = RandomState::new().build_hasher();
    hasher.write_u32(std::process::id());
    hasher.write_u64(aether_core::models::now_millis());
    hasher.finish()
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
