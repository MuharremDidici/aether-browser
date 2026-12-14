//! Binary engine snapshot serialization/deserialization and embedded/community filter loading.

use std::path::Path;

use adblock::lists::{FilterSet, ParseOptions};
use adblock::Engine;

use aether_core::models::ShieldConfig;

use crate::updater::{
    self, count_active_rules, read_cached_categorized_lists, CategorizedRuleList, FilterCategory,
    FilterListStatus, COMMUNITY_FILTER_LISTS,
};
use crate::{
    scriptlets, ShieldEngine, ANNOYANCES_COOKIES, COSMETIC_RULES, EASYLIST_ADS,
    EASYPRIVACY_TRACKERS, MALWARE_PHISHING, TURKISH_REGIONAL_ADS,
};

pub(crate) const SNAPSHOT_MAGIC: &[u8; 8] = b"AETHSH04";
const SNAPSHOT_TRAILER_LEN: usize = 32;

pub(crate) struct CompiledEngines {
    pub(crate) ad_engine: Engine,
    pub(crate) tracker_engine: Engine,
    pub(crate) malware_engine: Engine,
    pub(crate) annoyance_engine: Engine,
    pub(crate) total_rules: usize,
}

impl ShieldEngine {
    pub(crate) fn load_filtered_cached_lists(
        &self,
        cache_dir: &Path,
        disabled_ids: &[String],
    ) -> (Vec<CategorizedRuleList>, Vec<FilterListStatus>) {
        let (mut categorized, mut statuses) = read_cached_categorized_lists(cache_dir);
        if !disabled_ids.is_empty() {
            categorized.retain(|l| !disabled_ids.iter().any(|d| d == &l.id));
            for status in &mut statuses {
                if disabled_ids.iter().any(|d| d == &status.id) {
                    status.enabled = false;
                }
            }
        }
        (categorized, statuses)
    }

    pub(crate) fn combine_filter_statuses(
        config: &ShieldConfig,
        statuses: Vec<FilterListStatus>,
    ) -> Vec<FilterListStatus> {
        let embedded_count = count_embedded_rules(config);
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
        combined_statuses
    }

    /// Loads cached community filter lists from `cache_dir` + embedded fallback rules
    /// and compiles them into multi-category `adblock::Engine` instances.
    pub fn load_cached_lists(&mut self, cache_dir: &Path) -> usize {
        self.cache_dir = Some(cache_dir.to_path_buf());
        let (categorized, statuses) =
            self.load_filtered_cached_lists(cache_dir, &self.config.disabled_filter_lists);
        self.apply_categorized_rules(categorized, statuses);
        self.total_rule_count
    }

    /// Hot-swaps the compiled `adblock::Engine`s atomically with newly downloaded community lists.
    pub fn apply_categorized_rules(
        &mut self,
        categorized: Vec<CategorizedRuleList>,
        statuses: Vec<FilterListStatus>,
    ) {
        let compiled = compile_categorized_engines(&self.config, &categorized);
        let combined_statuses = Self::combine_filter_statuses(&self.config, statuses);

        self.ad_engine = compiled.ad_engine;
        self.tracker_engine = compiled.tracker_engine;
        self.malware_engine = compiled.malware_engine;
        self.annoyance_engine = compiled.annoyance_engine;
        self.cached_lists = categorized;
        self.filter_statuses = combined_statuses;
        self.total_rule_count = compiled.total_rules;
        self.rebuild_script_caches();
    }

    /// Backwards-compatible wrapper accepting untagged rule strings (inferred from `statuses` IDs).
    /// When `extra_rules` is empty while `statuses` reports active cached rules (e.g. all-304
    /// conditional refresh), refreshes `filter_statuses` without recompiling existing engines.
    pub fn apply_downloaded_rules(
        &mut self,
        extra_rules: Vec<String>,
        statuses: Vec<FilterListStatus>,
    ) {
        if extra_rules.is_empty() && statuses.iter().any(|s| s.enabled && s.rule_count > 0) {
            let embedded_count = count_embedded_rules(&self.config);
            let community_count: usize = statuses
                .iter()
                .filter(|s| s.enabled)
                .map(|s| s.rule_count)
                .sum();
            self.filter_statuses = Self::combine_filter_statuses(&self.config, statuses);
            if self.total_rule_count < embedded_count + community_count {
                self.total_rule_count = embedded_count + community_count;
            }
            return;
        }

        let non_empty_ids: Vec<&FilterListStatus> = statuses
            .iter()
            .filter(|s| s.enabled && s.rule_count > 0)
            .collect();

        let categorized: Vec<CategorizedRuleList> = extra_rules
            .into_iter()
            .enumerate()
            .map(|(idx, content)| {
                let id = non_empty_ids
                    .get(idx)
                    .map(|s| s.id.clone())
                    .unwrap_or_else(|| format!("extra-{idx}"));
                let category = category_for_list_id(&id);
                let is_trusted =
                    !id.starts_with("custom-") && COMMUNITY_FILTER_LISTS.iter().any(|s| s.id == id);
                CategorizedRuleList {
                    id,
                    category,
                    content,
                    is_trusted,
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
        let total_size = SNAPSHOT_MAGIC.len()
            + 8
            + blobs.iter().map(|b| 4 + b.len()).sum::<usize>()
            + SNAPSHOT_TRAILER_LEN;
        let mut out = Vec::with_capacity(total_size);
        out.extend_from_slice(SNAPSHOT_MAGIC);
        out.extend_from_slice(&(self.total_rule_count as u64).to_le_bytes());
        for blob in &blobs {
            out.extend_from_slice(&(blob.len() as u32).to_le_bytes());
            out.extend_from_slice(blob);
        }
        let trailer = compute_snapshot_trailer(
            &out,
            &self.config.custom_blocklist,
            &self.config.disabled_filter_lists,
        );
        out.extend_from_slice(&trailer);
        out
    }

    /// Restores all 4 compiled `adblock::Engine`s from a binary snapshot created by
    /// `serialize_engine_snapshot()`.
    pub fn load_engine_snapshot(&mut self, data: &[u8]) -> Result<(), String> {
        if data.len() < SNAPSHOT_MAGIC.len() + 8 + SNAPSHOT_TRAILER_LEN {
            return Err("Invalid or truncated Aether Shield snapshot".to_string());
        }
        let payload_len = data.len() - SNAPSHOT_TRAILER_LEN;
        let (payload, trailer) = data.split_at(payload_len);
        if &payload[..SNAPSHOT_MAGIC.len()] != SNAPSHOT_MAGIC {
            return Err("Invalid Aether Shield snapshot header".to_string());
        }
        let expected_trailer = compute_snapshot_trailer(
            payload,
            &self.config.custom_blocklist,
            &self.config.disabled_filter_lists,
        );
        let diff = trailer
            .iter()
            .zip(expected_trailer.iter())
            .fold(0u8, |acc, (a, b)| acc | (a ^ b));
        if diff != 0 {
            return Err("Snapshot integrity check failed or config changed".to_string());
        }

        let mut cursor = SNAPSHOT_MAGIC.len();
        let rule_count = u64::from_le_bytes(
            payload[cursor..cursor + 8]
                .try_into()
                .map_err(|_| "Truncated snapshot rule count".to_string())?,
        ) as usize;
        cursor += 8;

        let mut slices: Vec<&[u8]> = Vec::with_capacity(4);
        for _ in 0..4 {
            if cursor + 4 > payload_len {
                return Err("Truncated snapshot engine length".to_string());
            }
            let len = u32::from_le_bytes(
                payload[cursor..cursor + 4]
                    .try_into()
                    .map_err(|_| "Invalid snapshot length".to_string())?,
            ) as usize;
            cursor += 4;
            let next_cursor = cursor
                .checked_add(len)
                .filter(|&end| end <= payload_len)
                .ok_or_else(|| "Truncated snapshot engine payload".to_string())?;
            slices.push(&payload[cursor..next_cursor]);
            cursor = next_cursor;
        }
        if cursor != payload_len {
            return Err("Unexpected trailing bytes in snapshot payload".to_string());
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
        self.rebuild_script_caches();
        Ok(())
    }

    /// Saves a binary engine snapshot atomically to `path`.
    pub fn save_snapshot_to_disk(&self, path: &Path) -> Result<(), String> {
        let bytes = self.serialize_engine_snapshot();
        updater::write_atomic(path, &bytes).map_err(|e| format!("Snapshot save failed: {e}"))
    }

    /// Loads a binary engine snapshot from `path`.
    pub fn load_snapshot_from_disk(&mut self, path: &Path) -> Result<(), String> {
        let bytes = std::fs::read(path).map_err(|e| format!("Snapshot read failed: {e}"))?;
        self.load_engine_snapshot(&bytes)?;
        if let Some(parent) = path.parent() {
            self.cache_dir = Some(parent.to_path_buf());
            let (categorized, statuses) =
                self.load_filtered_cached_lists(parent, &self.config.disabled_filter_lists);
            self.cached_lists = categorized;
            self.filter_statuses = Self::combine_filter_statuses(&self.config, statuses);
        }
        Ok(())
    }

    /// Returns `(total_active_rules, per_list_statuses)`.
    pub fn filter_lists_status(&self) -> (usize, Vec<FilterListStatus>) {
        (self.total_rule_count, self.filter_statuses.clone())
    }
}

fn collect_exception_rules(list_text: &str, out: &mut String) {
    for line in list_text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("@@") {
            out.push_str(trimmed);
            out.push('\n');
        }
    }
}

pub(crate) fn compile_categorized_engines(
    config: &ShieldConfig,
    extra_lists: &[CategorizedRuleList],
) -> CompiledEngines {
    let untrusted_opts = ParseOptions::default();
    let trusted_opts = ParseOptions {
        permissions: scriptlets::TRUSTED_SCRIPTLET_PERMISSION,
        ..ParseOptions::default()
    };
    let mut ad_set = FilterSet::new(true);
    let mut tracker_set = FilterSet::new(true);
    let mut malware_set = FilterSet::new(true);
    let mut annoyance_set = FilterSet::new(true);
    let mut ad_exceptions = String::new();
    let mut tracker_exceptions = String::new();
    let mut malware_exceptions = String::new();
    let mut annoyance_exceptions = String::new();
    let mut total_rules = 0usize;

    // Embedded Ads + Regional + Cosmetic (built-in -> trusted)
    total_rules += count_active_rules(EASYLIST_ADS);
    ad_set.add_filter_list(EASYLIST_ADS.to_string(), trusted_opts);
    collect_exception_rules(EASYLIST_ADS, &mut ad_exceptions);
    total_rules += count_active_rules(TURKISH_REGIONAL_ADS);
    ad_set.add_filter_list(TURKISH_REGIONAL_ADS.to_string(), trusted_opts);
    collect_exception_rules(TURKISH_REGIONAL_ADS, &mut ad_exceptions);
    total_rules += count_active_rules(COSMETIC_RULES);
    ad_set.add_filter_list(COSMETIC_RULES.to_string(), trusted_opts);

    // Embedded Trackers (built-in -> trusted)
    total_rules += count_active_rules(EASYPRIVACY_TRACKERS);
    tracker_set.add_filter_list(EASYPRIVACY_TRACKERS.to_string(), trusted_opts);
    collect_exception_rules(EASYPRIVACY_TRACKERS, &mut tracker_exceptions);

    // Embedded Malware, Phishing & Cryptominers (built-in -> trusted)
    total_rules += count_active_rules(MALWARE_PHISHING);
    malware_set.add_filter_list(MALWARE_PHISHING.to_string(), trusted_opts);
    collect_exception_rules(MALWARE_PHISHING, &mut malware_exceptions);

    // Embedded Annoyances & Cookie Banners (built-in -> trusted)
    total_rules += count_active_rules(ANNOYANCES_COOKIES);
    annoyance_set.add_filter_list(ANNOYANCES_COOKIES.to_string(), trusted_opts);
    collect_exception_rules(ANNOYANCES_COOKIES, &mut annoyance_exceptions);

    // Downloaded / Cached Lists routed by category:
    // ONLY lists with explicit `is_trusted == true` AND matching an official community list ID
    // receive `trusted_opts`; custom URLs & untrusted lists get `untrusted_opts` (`PermissionMask::default()`).
    for list in extra_lists {
        if list.content.trim().is_empty()
            || config.disabled_filter_lists.iter().any(|id| id == &list.id)
        {
            continue;
        }
        let is_official_community = list.is_trusted
            && !list.id.starts_with("custom-")
            && COMMUNITY_FILTER_LISTS.iter().any(|s| s.id == list.id);
        let list_opts = if is_official_community {
            trusted_opts
        } else {
            untrusted_opts
        };
        total_rules += count_active_rules(&list.content);
        match list.category {
            FilterCategory::Ad => {
                collect_exception_rules(&list.content, &mut ad_exceptions);
                ad_set.add_filter_list(list.content.clone(), list_opts);
            }
            FilterCategory::Tracker => {
                collect_exception_rules(&list.content, &mut tracker_exceptions);
                tracker_set.add_filter_list(list.content.clone(), list_opts);
            }
            FilterCategory::Malware => {
                collect_exception_rules(&list.content, &mut malware_exceptions);
                malware_set.add_filter_list(list.content.clone(), list_opts);
            }
            FilterCategory::Annoyance => {
                collect_exception_rules(&list.content, &mut annoyance_exceptions);
                annoyance_set.add_filter_list(list.content.clone(), list_opts);
            }
        }
    }

    // User custom_blocklist -> Ad engine (untrusted `PermissionMask::default()`)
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
            collect_exception_rules(&custom_rules, &mut ad_exceptions);
            ad_set.add_filter_list(custom_rules, untrusted_opts);
        }
    }

    // Propagate cross-category `@@` exception rules across ad/tracker/annoyance engines.
    // Never propagate ad/tracker/annoyance exceptions into `malware_set` so EasyList allowlists
    // cannot accidentally bypass Safe Browsing malware rules.
    for exc in [
        &tracker_exceptions,
        &malware_exceptions,
        &annoyance_exceptions,
    ] {
        if !exc.is_empty() {
            ad_set.add_filter_list(exc.to_string(), untrusted_opts);
        }
    }
    for exc in [&ad_exceptions, &malware_exceptions, &annoyance_exceptions] {
        if !exc.is_empty() {
            tracker_set.add_filter_list(exc.to_string(), untrusted_opts);
        }
    }
    for exc in [&ad_exceptions, &tracker_exceptions, &malware_exceptions] {
        if !exc.is_empty() {
            annoyance_set.add_filter_list(exc.to_string(), untrusted_opts);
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

pub(crate) fn category_for_list_id(id: &str) -> FilterCategory {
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

fn custom_blocklist_fingerprint(
    custom_blocklist: &[String],
    disabled_filter_lists: &[String],
) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(b"aether-shield:custom-blocklist:v1");
    hasher.update(&(custom_blocklist.len() as u64).to_le_bytes());
    for entry in custom_blocklist {
        hasher.update(&(entry.len() as u64).to_le_bytes());
        hasher.update(entry.as_bytes());
    }
    hasher.update(&(disabled_filter_lists.len() as u64).to_le_bytes());
    for entry in disabled_filter_lists {
        hasher.update(&(entry.len() as u64).to_le_bytes());
        hasher.update(entry.as_bytes());
    }
    hasher.finalize()
}

fn embedded_filters_fingerprint() -> &'static [u8; 32] {
    static DIGEST: std::sync::OnceLock<[u8; 32]> = std::sync::OnceLock::new();
    DIGEST.get_or_init(|| {
        let mut hasher = Sha256::new();
        hasher.update(b"aether-shield:embedded-filters:v1");
        let pkg_ver = env!("CARGO_PKG_VERSION").as_bytes();
        hasher.update(&(pkg_ver.len() as u64).to_le_bytes());
        hasher.update(pkg_ver);
        for embedded in [
            EASYLIST_ADS,
            EASYPRIVACY_TRACKERS,
            TURKISH_REGIONAL_ADS,
            COSMETIC_RULES,
            MALWARE_PHISHING,
            ANNOYANCES_COOKIES,
        ] {
            let bytes = embedded.as_bytes();
            hasher.update(&(bytes.len() as u64).to_le_bytes());
            hasher.update(bytes);
        }
        hasher.finalize()
    })
}

pub(crate) fn compute_snapshot_trailer(
    payload: &[u8],
    custom_blocklist: &[String],
    disabled_filter_lists: &[String],
) -> [u8; 32] {
    let config_fp = custom_blocklist_fingerprint(custom_blocklist, disabled_filter_lists);
    let embedded_fp = embedded_filters_fingerprint();
    let mut hasher = Sha256::new();
    hasher.update(payload);
    hasher.update(&config_fp);
    hasher.update(embedded_fp);
    hasher.finalize()
}

/// Self-contained FIPS 180-4 SHA-256 implementation for snapshot integrity trailers.
struct Sha256 {
    state: [u32; 8],
    buf: [u8; 64],
    buf_len: usize,
    total_bytes: u64,
}

impl Sha256 {
    fn new() -> Self {
        Self {
            state: [
                0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
                0x5be0cd19,
            ],
            buf: [0u8; 64],
            buf_len: 0,
            total_bytes: 0,
        }
    }

    fn update(&mut self, mut data: &[u8]) {
        self.total_bytes = self.total_bytes.saturating_add(data.len() as u64);
        if self.buf_len > 0 {
            let take = (64 - self.buf_len).min(data.len());
            self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&data[..take]);
            self.buf_len += take;
            data = &data[take..];
            if self.buf_len == 64 {
                let block = self.buf;
                self.compress(&block);
                self.buf_len = 0;
            }
        }
        while data.len() >= 64 {
            let mut block = [0u8; 64];
            block.copy_from_slice(&data[..64]);
            self.compress(&block);
            data = &data[64..];
        }
        if !data.is_empty() {
            self.buf[..data.len()].copy_from_slice(data);
            self.buf_len = data.len();
        }
    }

    fn finalize(mut self) -> [u8; 32] {
        let bit_len = self.total_bytes.saturating_mul(8);
        self.buf[self.buf_len] = 0x80;
        self.buf_len += 1;
        if self.buf_len > 56 {
            self.buf[self.buf_len..64].fill(0);
            let block = self.buf;
            self.compress(&block);
            self.buf_len = 0;
        }
        self.buf[self.buf_len..56].fill(0);
        self.buf[56..64].copy_from_slice(&bit_len.to_be_bytes());
        let block = self.buf;
        self.compress(&block);

        let mut out = [0u8; 32];
        for (idx, word) in self.state.iter().enumerate() {
            out[idx * 4..idx * 4 + 4].copy_from_slice(&word.to_be_bytes());
        }
        out
    }

    fn compress(&mut self, block: &[u8; 64]) {
        const K: [u32; 64] = [
            0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
            0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
            0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
            0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
            0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
            0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
            0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
            0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
            0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
            0xc67178f2,
        ];

        let mut w = [0u32; 64];
        for (i, chunk) in block.as_chunks::<4>().0.iter().enumerate() {
            w[i] = u32::from_be_bytes(*chunk);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = self.state;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        self.state[0] = self.state[0].wrapping_add(a);
        self.state[1] = self.state[1].wrapping_add(b);
        self.state[2] = self.state[2].wrapping_add(c);
        self.state[3] = self.state[3].wrapping_add(d);
        self.state[4] = self.state[4].wrapping_add(e);
        self.state[5] = self.state[5].wrapping_add(f);
        self.state[6] = self.state[6].wrapping_add(g);
        self.state[7] = self.state[7].wrapping_add(h);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_lists_cannot_activate_trusted_scriptlets_while_official_lists_can() {
        // 1. Custom filter list (custom-*) and custom_blocklist must NOT inject trusted-replace-fetch-response
        let cfg = ShieldConfig {
            custom_blocklist: vec![
                "example.org##+js(trusted-replace-fetch-response, a, b)".to_string(),
                "example.org##+js(trusted-replace-xhr-response, a, b)".to_string(),
            ],
            ..Default::default()
        };
        let untrusted_lists = vec![CategorizedRuleList {
            id: "custom-deadbeef01234567".to_string(),
            category: FilterCategory::Ad,
            content: concat!(
                "example.com##+js(trusted-replace-fetch-response, foo, bar)\n",
                "example.com##+js(trusted-replace-xhr-response, foo, bar)\n",
            )
            .to_string(),
            is_trusted: false,
        }];
        let untrusted_compiled = compile_categorized_engines(&cfg, &untrusted_lists);
        let res_custom = untrusted_compiled
            .ad_engine
            .url_cosmetic_resources("https://example.com/page");
        assert!(
            !res_custom
                .injected_script
                .contains("aetherReplaceFetchResponse"),
            "custom list must NOT inject trusted-replace-fetch-response: {}",
            res_custom.injected_script
        );
        assert!(
            !res_custom
                .injected_script
                .contains("aetherReplaceXhrResponse"),
            "custom list must NOT inject trusted-replace-xhr-response: {}",
            res_custom.injected_script
        );
        let res_blocklist = untrusted_compiled
            .ad_engine
            .url_cosmetic_resources("https://example.org/page");
        assert!(
            !res_blocklist
                .injected_script
                .contains("aetherReplaceFetchResponse"),
            "custom_blocklist must NOT inject trusted-replace-fetch-response"
        );
        assert!(
            !res_blocklist
                .injected_script
                .contains("aetherReplaceXhrResponse"),
            "custom_blocklist must NOT inject trusted-replace-xhr-response"
        );

        // 2. Built-in / official community list DOES inject trusted-replace-fetch-response
        let trusted_lists = vec![CategorizedRuleList {
            id: "ublock-filters".to_string(),
            category: FilterCategory::Ad,
            content: "example.com##+js(trusted-replace-fetch-response, foo, bar)\nexample.com##+js(trusted-replace-xhr-response, baz, qux)\n".to_string(),
            is_trusted: true,
        }];
        let trusted_compiled =
            compile_categorized_engines(&ShieldConfig::default(), &trusted_lists);
        let res_trusted = trusted_compiled
            .ad_engine
            .url_cosmetic_resources("https://example.com/page");
        assert!(
            res_trusted
                .injected_script
                .contains("aetherReplaceFetchResponse"),
            "official community list should inject trusted-replace-fetch-response: {}",
            res_trusted.injected_script
        );
        assert!(
            res_trusted
                .injected_script
                .contains("aetherReplaceXhrResponse"),
            "official community list should inject trusted-replace-xhr-response: {}",
            res_trusted.injected_script
        );

        // 3. Even if `id` matches an official list, `is_trusted: false` denies trusted scriptlets
        let spoofed_id_list = vec![CategorizedRuleList {
            id: "ublock-filters".to_string(),
            category: FilterCategory::Ad,
            content: "example.com##+js(trusted-replace-fetch-response, foo, bar)\n".to_string(),
            is_trusted: false,
        }];
        let spoofed_compiled =
            compile_categorized_engines(&ShieldConfig::default(), &spoofed_id_list);
        assert!(!spoofed_compiled
            .ad_engine
            .url_cosmetic_resources("https://example.com/page")
            .injected_script
            .contains("aetherReplaceFetchResponse"));
    }

    #[test]
    fn snapshot_trailer_binds_embedded_filter_digest_and_pkg_version() {
        let payload = b"AETHSH04sample";
        let trailer = compute_snapshot_trailer(payload, &[], &[]);
        // Without embedded_filters_fingerprint, a plain payload+config digest would differ
        let config_fp = custom_blocklist_fingerprint(&[], &[]);
        let mut legacy = Sha256::new();
        legacy.update(payload);
        legacy.update(&config_fp);
        assert_ne!(trailer, legacy.finalize());
    }

    #[test]
    fn rsec21_sha256_matches_nist_test_vectors() {
        let to_hex =
            |bytes: [u8; 32]| -> String { bytes.iter().map(|b| format!("{b:02x}")).collect() };
        let mut empty = Sha256::new();
        empty.update(b"");
        assert_eq!(
            to_hex(empty.finalize()),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );

        let mut abc = Sha256::new();
        abc.update(b"abc");
        assert_eq!(
            to_hex(abc.finalize()),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn rsec21_snapshot_rejects_corrupted_truncated_trailing_stale_and_old_version() {
        assert_eq!(SNAPSHOT_MAGIC, b"AETHSH04");
        let source = ShieldEngine::new(ShieldConfig::default());
        let snapshot = source.serialize_engine_snapshot();

        // 1. Valid snapshot loads cleanly
        let mut ok_target = ShieldEngine::new_empty(ShieldConfig::default());
        assert!(ok_target.load_engine_snapshot(&snapshot).is_ok());

        // 2. Truncated snapshot rejected
        let mut target = ShieldEngine::new_empty(ShieldConfig::default());
        assert!(target
            .load_engine_snapshot(&snapshot[..snapshot.len() - 1])
            .is_err());
        assert!(target.load_engine_snapshot(&snapshot[..16]).is_err());

        // 3. Corrupted payload byte rejected
        let mut flipped_payload = snapshot.clone();
        flipped_payload[12] ^= 0xFF;
        assert!(target.load_engine_snapshot(&flipped_payload).is_err());

        // 4. Corrupted trailer byte rejected
        let mut flipped_trailer = snapshot.clone();
        let last = flipped_trailer.len() - 1;
        flipped_trailer[last] ^= 0x01;
        assert!(target.load_engine_snapshot(&flipped_trailer).is_err());

        // 5. Trailing bytes rejected (both raw append and forged trailer with trailing bytes)
        let mut raw_trailing = snapshot.clone();
        raw_trailing.extend_from_slice(&[0xDE, 0xAD, 0xBE, 0xEF]);
        assert!(target.load_engine_snapshot(&raw_trailing).is_err());

        let payload_len = snapshot.len() - SNAPSHOT_TRAILER_LEN;
        let mut forged_payload = snapshot[..payload_len].to_vec();
        forged_payload.extend_from_slice(&[1, 2, 3, 4]);
        let forged_trailer = compute_snapshot_trailer(&forged_payload, &[], &[]);
        forged_payload.extend_from_slice(&forged_trailer);
        assert!(target.load_engine_snapshot(&forged_payload).is_err());

        // 6. Old snapshot version rejected
        let mut old_magic = snapshot.clone();
        old_magic[..8].copy_from_slice(b"AETHSH03");
        assert!(target.load_engine_snapshot(&old_magic).is_err());

        // 7. Config-stale snapshot (different custom_blocklist) rejected
        let stale_cfg = ShieldConfig {
            custom_blocklist: vec!["||extra-custom-ad.example^".to_string()],
            ..Default::default()
        };
        let mut stale_target = ShieldEngine::new_empty(stale_cfg);
        assert!(stale_target.load_engine_snapshot(&snapshot).is_err());
    }

    #[test]
    fn snapshot_restore_rehydrates_cached_lists_and_statuses_across_update_config() {
        let dir = std::env::temp_dir().join(format!(
            "aether-shield-snap-rehydrate-{}",
            aether_core::models::now_millis()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("easylist.txt"), "||community-cached-ad.example^\n").unwrap();
        let snap_path = dir.join("shield_snapshot.bin");

        let mut source = ShieldEngine::new_empty(ShieldConfig::default());
        source.load_cached_lists(&dir);
        source.save_snapshot_to_disk(&snap_path).unwrap();

        let mut restored = ShieldEngine::new_empty(ShieldConfig::default());
        restored.load_snapshot_from_disk(&snap_path).unwrap();
        let (_, statuses) = restored.filter_lists_status();
        let easylist_status = statuses.iter().find(|s| s.id == "easylist").unwrap();
        assert_eq!(easylist_status.rule_count, 1);

        // Updating custom_blocklist must NOT wipe the community list loaded via snapshot
        let mut next_cfg = restored.config().clone();
        next_cfg.custom_blocklist = vec!["||user-added-rule.example^".to_string()];
        restored.update_config(next_cfg);

        assert!(
            restored
                .check_request_with_frame(
                    "https://community-cached-ad.example/banner.js",
                    "script",
                    "https://news.example/",
                    None,
                    false,
                )
                .blocked
        );
        assert!(
            restored
                .check_request_with_frame(
                    "https://user-added-rule.example/pop.js",
                    "script",
                    "https://news.example/",
                    None,
                    false,
                )
                .blocked
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn apply_downloaded_rules_skips_disabled_cached_lists_without_zip_misalignment() {
        let mut shield = ShieldEngine::new(ShieldConfig::default());
        let statuses = vec![
            FilterListStatus {
                id: "easylist".to_string(),
                name: "EasyList".to_string(),
                rule_count: 10,
                last_updated: 1,
                enabled: false, // disabled, but has cached rule_count > 0
                etag: None,
                last_modified: None,
            },
            FilterListStatus {
                id: "urlhaus-malware".to_string(),
                name: "URLHaus Malware Domains".to_string(),
                rule_count: 1,
                last_updated: 2,
                enabled: true,
                etag: None,
                last_modified: None,
            },
        ];
        // extra_rules contains ONLY the enabled list's rules (urlhaus-malware)
        shield.apply_downloaded_rules(vec!["||misalign-malware.example^".to_string()], statuses);

        // Must be mapped to Malware category (urlhaus-malware), NOT Ad (easylist)
        let res = shield.check_request_with_frame(
            "https://misalign-malware.example/payload.js",
            "script",
            "https://news.example/",
            None,
            false,
        );
        assert!(res.blocked);
        assert_eq!(res.category.as_deref(), Some("malware"));
    }
}
