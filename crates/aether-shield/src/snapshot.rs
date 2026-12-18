//! Binary engine snapshot serialization/deserialization and embedded/community filter loading.

use std::collections::HashSet;
use std::path::Path;

use adblock::lists::{FilterSet, ParseOptions};
use adblock::Engine;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use aether_core::models::ShieldConfig;

use crate::updater::{
    self, count_active_rules, read_cached_categorized_lists_with_disabled, CategorizedRuleList,
    FilterCategory, FilterListStatus, COMMUNITY_FILTER_LISTS,
};
use crate::{
    scriptlets, ShieldEngine, ANNOYANCES_COOKIES, COSMETIC_RULES, EASYLIST_ADS,
    EASYPRIVACY_TRACKERS, MALWARE_PHISHING, TURKISH_REGIONAL_ADS,
};

pub(crate) const SNAPSHOT_MAGIC: &[u8; 8] = b"AETHSH04";
const SNAPSHOT_META_MAGIC: &[u8; 8] = b"AETHMD01";
const SNAPSHOT_TRAILER_LEN: usize = 32;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct SnapshotFileMeta {
    filename: String,
    exists: bool,
    len: u64,
    mtime_secs: u64,
    mtime_nanos: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct SnapshotWarmMeta {
    has_disk_meta: bool,
    lists_fp: [u8; 32],
    statuses: Vec<FilterListStatus>,
    files: Vec<SnapshotFileMeta>,
}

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
        read_cached_categorized_lists_with_disabled(cache_dir, disabled_ids)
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

    /// Hot-swaps the compiled `adblock::Engine`s atomically with newly downloaded community lists,
    /// releasing raw UTF-8 list text immediately after compilation to avoid retaining 10-25+ MB in RAM.
    pub fn apply_categorized_rules(
        &mut self,
        categorized: Vec<CategorizedRuleList>,
        statuses: Vec<FilterListStatus>,
    ) {
        let combined_statuses = Self::combine_filter_statuses(&self.config, statuses);
        let has_community = !categorized.is_empty();
        let lists_fp = cached_lists_fingerprint(&categorized, &combined_statuses);
        let compiled = compile_categorized_engines_owned(&self.config, categorized);

        self.ad_engine = compiled.ad_engine;
        self.tracker_engine = compiled.tracker_engine;
        self.malware_engine = compiled.malware_engine;
        self.annoyance_engine = compiled.annoyance_engine;
        self.has_compiled_community_lists = has_community;
        self.compiled_lists_fp = Some(lists_fp);
        self.filter_statuses = combined_statuses;
        self.total_rule_count = compiled.total_rules;
        self.rebuild_script_caches();
    }

    /// Backwards-compatible wrapper accepting untagged rule strings (inferred from `statuses` IDs).
    /// When `extra_rules` is empty while `statuses` reports active cached rules (e.g. all-304
    /// conditional refresh), loads from `cache_dir` if community lists are not yet compiled, or
    /// refreshes `filter_statuses` when already loaded.
    pub fn apply_downloaded_rules(
        &mut self,
        extra_rules: Vec<String>,
        mut statuses: Vec<FilterListStatus>,
    ) {
        if !self.config.disabled_filter_lists.is_empty() {
            for status in &mut statuses {
                if self
                    .config
                    .disabled_filter_lists
                    .iter()
                    .any(|d| d == &status.id)
                {
                    status.enabled = false;
                }
            }
        }
        if extra_rules.is_empty() && statuses.iter().any(|s| s.enabled && s.rule_count > 0) {
            if !self.has_compiled_community_lists {
                if let Some(cache_dir) = self.cache_dir.clone() {
                    let (categorized, _) = self
                        .load_filtered_cached_lists(&cache_dir, &self.config.disabled_filter_lists);
                    if !categorized.is_empty() {
                        self.apply_categorized_rules(categorized, statuses);
                        return;
                    }
                }
            }
            let embedded_count = count_embedded_rules(&self.config);
            let community_count: usize = if !self.has_compiled_community_lists {
                0
            } else {
                statuses
                    .iter()
                    .filter(|s| s.enabled)
                    .map(|s| s.rule_count)
                    .sum()
            };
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
            .filter_map(|(idx, content)| {
                let id = non_empty_ids
                    .get(idx)
                    .map(|s| s.id.clone())
                    .unwrap_or_else(|| format!("extra-{idx}"));
                if self.config.disabled_filter_lists.iter().any(|d| d == &id) {
                    return None;
                }
                let category = category_for_list_id(&id);
                let is_trusted =
                    !id.starts_with("custom-") && COMMUNITY_FILTER_LISTS.iter().any(|s| s.id == id);
                Some(CategorizedRuleList {
                    id,
                    category,
                    content,
                    is_trusted,
                })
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
        let (lists_fp, warm_statuses) = if let Some(fp) = self.compiled_lists_fp {
            let ws = self
                .filter_statuses
                .iter()
                .filter(|s| s.id != "aether-embedded")
                .cloned()
                .collect();
            (fp, ws)
        } else if let Some(ref cache_dir) = self.cache_dir {
            let (disk_lists, disk_statuses) =
                self.load_filtered_cached_lists(cache_dir, &self.config.disabled_filter_lists);
            let fp = cached_lists_fingerprint(&disk_lists, &disk_statuses);
            let ws = disk_statuses
                .into_iter()
                .filter(|s| s.id != "aether-embedded")
                .collect();
            (fp, ws)
        } else {
            let fp = cached_lists_fingerprint(&[], &self.filter_statuses);
            let ws = self
                .filter_statuses
                .iter()
                .filter(|s| s.id != "aether-embedded")
                .cloned()
                .collect();
            (fp, ws)
        };
        let (has_disk_meta, files) = if let Some(ref cache_dir) = self.cache_dir {
            let metas = updater::cached_metadata_filenames(cache_dir)
                .into_iter()
                .map(|name| collect_snapshot_file_meta(cache_dir, &name))
                .collect();
            (true, metas)
        } else {
            (false, Vec::new())
        };
        let warm_meta = SnapshotWarmMeta {
            has_disk_meta,
            lists_fp,
            statuses: warm_statuses,
            files,
        };
        let meta_bytes = serde_json::to_vec(&warm_meta).unwrap_or_default();

        let total_size = SNAPSHOT_MAGIC.len()
            + 8
            + blobs.iter().map(|b| 4 + b.len()).sum::<usize>()
            + SNAPSHOT_META_MAGIC.len()
            + 4
            + meta_bytes.len()
            + SNAPSHOT_TRAILER_LEN;
        let mut out = Vec::with_capacity(total_size);
        out.extend_from_slice(SNAPSHOT_MAGIC);
        out.extend_from_slice(&(self.total_rule_count as u64).to_le_bytes());
        for blob in &blobs {
            out.extend_from_slice(&(blob.len() as u32).to_le_bytes());
            out.extend_from_slice(blob);
        }
        out.extend_from_slice(SNAPSHOT_META_MAGIC);
        out.extend_from_slice(&(meta_bytes.len() as u32).to_le_bytes());
        out.extend_from_slice(&meta_bytes);

        let trailer = compute_snapshot_trailer_with_fp(
            &out,
            &self.config.custom_blocklist,
            &self.config.disabled_filter_lists,
            lists_fp,
        );
        out.extend_from_slice(&trailer);
        out
    }

    /// Restores all 4 compiled `adblock::Engine`s from a binary snapshot created by
    /// `serialize_engine_snapshot()`.
    pub fn load_engine_snapshot(&mut self, data: &[u8]) -> Result<(), String> {
        let parsed = parse_snapshot_bytes(data)?;
        let lists_fp = self
            .compiled_lists_fp
            .unwrap_or_else(|| cached_lists_fingerprint(&[], &self.filter_statuses));
        let expected_trailer = compute_snapshot_trailer_with_fp(
            parsed.payload,
            &self.config.custom_blocklist,
            &self.config.disabled_filter_lists,
            lists_fp,
        );
        if !ct_eq_32(parsed.trailer, &expected_trailer) {
            return Err("Snapshot integrity check failed or config changed".to_string());
        }

        self.install_parsed_snapshot(parsed.rule_count, &parsed.slices, false)
    }

    fn load_engine_snapshot_with_lists(
        &mut self,
        data: &[u8],
        cached_lists: &[CategorizedRuleList],
        filter_statuses: &[FilterListStatus],
    ) -> Result<[u8; 32], String> {
        let parsed = parse_snapshot_bytes(data)?;
        let lists_fp = cached_lists_fingerprint(cached_lists, filter_statuses);
        let expected_trailer = compute_snapshot_trailer_with_fp(
            parsed.payload,
            &self.config.custom_blocklist,
            &self.config.disabled_filter_lists,
            lists_fp,
        );
        if !ct_eq_32(parsed.trailer, &expected_trailer) {
            return Err("Snapshot integrity check failed or config changed".to_string());
        }

        self.install_parsed_snapshot(parsed.rule_count, &parsed.slices, false)?;
        Ok(lists_fp)
    }

    fn install_parsed_snapshot(
        &mut self,
        rule_count: usize,
        slices: &[&[u8]],
        fast_boot: bool,
    ) -> Result<(), String> {
        let shared_resources = scriptlets::SharedResourceStorage::standard();
        let mut ad_engine = Engine::default();
        ad_engine
            .deserialize(slices[0])
            .map_err(|e| format!("Failed to deserialize ad engine: {e:?}"))?;
        ad_engine.use_resource_storage(shared_resources.clone());

        let mut tracker_engine = Engine::default();
        tracker_engine
            .deserialize(slices[1])
            .map_err(|e| format!("Failed to deserialize tracker engine: {e:?}"))?;
        tracker_engine.use_resource_storage(shared_resources.clone());

        let mut malware_engine = Engine::default();
        malware_engine
            .deserialize(slices[2])
            .map_err(|e| format!("Failed to deserialize malware engine: {e:?}"))?;

        let mut annoyance_engine = Engine::default();
        annoyance_engine
            .deserialize(slices[3])
            .map_err(|e| format!("Failed to deserialize annoyance engine: {e:?}"))?;
        annoyance_engine.use_resource_storage(shared_resources);

        self.ad_engine = ad_engine;
        self.tracker_engine = tracker_engine;
        self.malware_engine = malware_engine;
        self.annoyance_engine = annoyance_engine;
        self.total_rule_count = rule_count;
        self.last_snapshot_fast_boot = fast_boot;
        self.rebuild_script_caches();
        Ok(())
    }

    /// Saves a binary engine snapshot atomically to `path`.
    pub fn save_snapshot_to_disk(&self, path: &Path) -> Result<(), String> {
        let bytes = self.serialize_engine_snapshot();
        updater::write_atomic(path, &bytes).map_err(|e| format!("Snapshot save failed: {e}"))
    }

    /// Loads a binary engine snapshot from `path`.
    /// On warm startup, if every cached `.txt` filter file and metadata file matches the
    /// `(len, mtime_secs, mtime_nanos)` recorded in the snapshot header and the snapshot's
    /// integrity trailer verifies cleanly, skips reading and SHA-256-hashing raw `.txt` files.
    pub fn load_snapshot_from_disk(&mut self, path: &Path) -> Result<(), String> {
        let backing = map_or_read_snapshot(path)?;
        let bytes = backing.as_bytes();
        if let Some(parent) = path.parent() {
            let parsed = parse_snapshot_bytes(bytes)?;
            if parsed.warm_meta.has_disk_meta
                && warm_meta_matches_disk(
                    &parsed.warm_meta,
                    parent,
                    &self.config.disabled_filter_lists,
                )
            {
                let expected_trailer = compute_snapshot_trailer_with_fp(
                    parsed.payload,
                    &self.config.custom_blocklist,
                    &self.config.disabled_filter_lists,
                    parsed.warm_meta.lists_fp,
                );
                if !ct_eq_32(parsed.trailer, &expected_trailer) {
                    return Err("Snapshot integrity check failed or config changed".to_string());
                }
                let lists_fp = parsed.warm_meta.lists_fp;
                let statuses = parsed.warm_meta.statuses;
                let has_community = statuses.iter().any(|s| s.enabled && s.rule_count > 0);
                self.install_parsed_snapshot(parsed.rule_count, &parsed.slices, true)?;
                self.cache_dir = Some(parent.to_path_buf());
                self.has_compiled_community_lists = has_community;
                self.compiled_lists_fp = Some(lists_fp);
                self.filter_statuses = Self::combine_filter_statuses(&self.config, statuses);
                return Ok(());
            }

            let (categorized, statuses) =
                self.load_filtered_cached_lists(parent, &self.config.disabled_filter_lists);
            let lists_fp = self.load_engine_snapshot_with_lists(bytes, &categorized, &statuses)?;
            self.cache_dir = Some(parent.to_path_buf());
            self.has_compiled_community_lists = !categorized.is_empty();
            self.compiled_lists_fp = Some(lists_fp);
            self.filter_statuses = Self::combine_filter_statuses(&self.config, statuses);
            // `categorized` raw filter list strings drop here instead of remaining in RAM.
        } else {
            self.load_engine_snapshot(bytes)?;
        }
        Ok(())
    }

    /// Returns `(total_active_rules, per_list_statuses)`.
    pub fn filter_lists_status(&self) -> (usize, Vec<FilterListStatus>) {
        (self.total_rule_count, self.filter_statuses.clone())
    }
}

const CAT_AD: usize = 0;
const CAT_TRACKER: usize = 1;
const CAT_MALWARE: usize = 2;
const CAT_ANNOYANCE: usize = 3;

fn category_slot(cat: FilterCategory) -> usize {
    match cat {
        FilterCategory::Ad => CAT_AD,
        FilterCategory::Tracker => CAT_TRACKER,
        FilterCategory::Malware => CAT_MALWARE,
        FilterCategory::Annoyance => CAT_ANNOYANCE,
    }
}

#[derive(Default)]
struct ExceptionBuckets {
    per_cat: [HashSet<String>; 4],
}

impl ExceptionBuckets {
    fn collect(&mut self, cat: FilterCategory, list_text: &str) {
        let slot = &mut self.per_cat[category_slot(cat)];
        for line in list_text.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with("@@") && !slot.contains(trimmed) {
                slot.insert(trimmed.to_string());
            }
        }
    }

    /// Builds a single deduplicated `@@` filter list for `target_cat` containing every unique
    /// exception from the other categories that is not already present in `target_cat`.
    fn cross_category_exceptions_for(&self, target_cat: FilterCategory) -> String {
        let target_idx = category_slot(target_cat);
        let own = &self.per_cat[target_idx];
        let mut seen: HashSet<&str> = HashSet::new();
        let mut out = String::new();
        for (idx, bucket) in self.per_cat.iter().enumerate() {
            if idx == target_idx {
                continue;
            }
            for rule in bucket {
                let s = rule.as_str();
                if !own.contains(s) && seen.insert(s) {
                    out.push_str(s);
                    out.push('\n');
                }
            }
        }
        out
    }
}

pub(crate) fn compile_categorized_engines(
    config: &ShieldConfig,
    extra_lists: &[CategorizedRuleList],
) -> CompiledEngines {
    compile_categorized_engines_owned(config, extra_lists.to_vec())
}

pub(crate) fn compile_categorized_engines_owned(
    config: &ShieldConfig,
    extra_lists: Vec<CategorizedRuleList>,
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
    let mut exceptions = ExceptionBuckets::default();
    let mut total_rules = 0usize;

    // Embedded Ads + Regional + Cosmetic (built-in -> trusted)
    total_rules += count_active_rules(EASYLIST_ADS);
    ad_set.add_filter_list(EASYLIST_ADS.to_string(), trusted_opts);
    exceptions.collect(FilterCategory::Ad, EASYLIST_ADS);
    total_rules += count_active_rules(TURKISH_REGIONAL_ADS);
    ad_set.add_filter_list(TURKISH_REGIONAL_ADS.to_string(), trusted_opts);
    exceptions.collect(FilterCategory::Ad, TURKISH_REGIONAL_ADS);
    total_rules += count_active_rules(COSMETIC_RULES);
    ad_set.add_filter_list(COSMETIC_RULES.to_string(), trusted_opts);

    // Embedded Trackers (built-in -> trusted)
    total_rules += count_active_rules(EASYPRIVACY_TRACKERS);
    tracker_set.add_filter_list(EASYPRIVACY_TRACKERS.to_string(), trusted_opts);
    exceptions.collect(FilterCategory::Tracker, EASYPRIVACY_TRACKERS);

    // Embedded Malware, Phishing & Cryptominers (built-in -> trusted)
    total_rules += count_active_rules(MALWARE_PHISHING);
    malware_set.add_filter_list(MALWARE_PHISHING.to_string(), trusted_opts);
    exceptions.collect(FilterCategory::Malware, MALWARE_PHISHING);

    // Embedded Annoyances & Cookie Banners (built-in -> trusted)
    total_rules += count_active_rules(ANNOYANCES_COOKIES);
    annoyance_set.add_filter_list(ANNOYANCES_COOKIES.to_string(), trusted_opts);
    exceptions.collect(FilterCategory::Annoyance, ANNOYANCES_COOKIES);

    // Downloaded / Cached Lists routed by category:
    // ONLY built-in bundled lists embedded in the binary receive `trusted_opts`.
    // ALL downloaded community lists and custom URLs (even if marked `is_trusted` or
    // matching `COMMUNITY_FILTER_LISTS`) receive `untrusted_opts` (`PermissionMask::default()`).
    for list in extra_lists {
        if list.content.trim().is_empty()
            || config.disabled_filter_lists.iter().any(|id| id == &list.id)
        {
            continue;
        }
        let is_official_community = list.is_trusted
            && !list.id.starts_with("custom-")
            && COMMUNITY_FILTER_LISTS.iter().any(|s| s.id == list.id);
        total_rules += count_active_rules(&list.content);
        if is_official_community {
            exceptions.collect(list.category, &list.content);
        }
        // Move `list.content` directly without cloning raw list text.
        let target_set = match list.category {
            FilterCategory::Ad => &mut ad_set,
            FilterCategory::Tracker => &mut tracker_set,
            FilterCategory::Malware => &mut malware_set,
            FilterCategory::Annoyance => &mut annoyance_set,
        };
        target_set.add_filter_list(list.content, untrusted_opts);
    }

    // User custom_blocklist -> Ad engine (untrusted `PermissionMask::default()`)
    // Never propagate `@@` exceptions from untrusted `custom_blocklist` into tracker/annoyance engines.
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
            ad_set.add_filter_list(custom_rules, untrusted_opts);
        }
    }

    // Propagate deduplicated cross-category `@@` exception rules across ad/tracker/annoyance engines.
    // Never propagate ad/tracker/annoyance exceptions into `malware_set` so EasyList allowlists
    // cannot accidentally bypass Safe Browsing malware rules.
    for (cat, target_set) in [
        (FilterCategory::Ad, &mut ad_set),
        (FilterCategory::Tracker, &mut tracker_set),
        (FilterCategory::Annoyance, &mut annoyance_set),
    ] {
        let cross_exc = exceptions.cross_category_exceptions_for(cat);
        if !cross_exc.is_empty() {
            target_set.add_filter_list(cross_exc, untrusted_opts);
        }
    }

    let shared_resources = scriptlets::SharedResourceStorage::standard();

    let mut ad_engine = Engine::new_with_filter_set(ad_set);
    ad_engine.use_resource_storage(shared_resources.clone());

    let mut tracker_engine = Engine::new_with_filter_set(tracker_set);
    tracker_engine.use_resource_storage(shared_resources.clone());

    let malware_engine = Engine::new_with_filter_set(malware_set);

    let mut annoyance_engine = Engine::new_with_filter_set(annoyance_set);
    annoyance_engine.use_resource_storage(shared_resources);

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
    hasher.update((custom_blocklist.len() as u64).to_le_bytes());
    for entry in custom_blocklist {
        hasher.update((entry.len() as u64).to_le_bytes());
        hasher.update(entry.as_bytes());
    }
    hasher.update((disabled_filter_lists.len() as u64).to_le_bytes());
    for entry in disabled_filter_lists {
        hasher.update((entry.len() as u64).to_le_bytes());
        hasher.update(entry.as_bytes());
    }
    hasher.finalize().into()
}

fn embedded_filters_fingerprint() -> &'static [u8; 32] {
    static DIGEST: std::sync::OnceLock<[u8; 32]> = std::sync::OnceLock::new();
    DIGEST.get_or_init(|| {
        let mut hasher = Sha256::new();
        hasher.update(b"aether-shield:embedded-filters:v1");
        let pkg_ver = env!("CARGO_PKG_VERSION").as_bytes();
        hasher.update((pkg_ver.len() as u64).to_le_bytes());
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
            hasher.update((bytes.len() as u64).to_le_bytes());
            hasher.update(bytes);
        }
        hasher.finalize().into()
    })
}

pub(crate) fn cached_lists_fingerprint(
    cached_lists: &[CategorizedRuleList],
    filter_statuses: &[FilterListStatus],
) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(b"aether-shield:cached-lists:v1");
    hasher.update((cached_lists.len() as u64).to_le_bytes());
    for list in cached_lists {
        hasher.update((list.id.len() as u64).to_le_bytes());
        hasher.update(list.id.as_bytes());
        let content_digest: [u8; 32] = Sha256::digest(list.content.as_bytes()).into();
        hasher.update(content_digest);
    }
    let meta_statuses: Vec<&FilterListStatus> = filter_statuses
        .iter()
        .filter(|s| s.id != "aether-embedded")
        .collect();
    hasher.update((meta_statuses.len() as u64).to_le_bytes());
    for status in meta_statuses {
        hasher.update((status.id.len() as u64).to_le_bytes());
        hasher.update(status.id.as_bytes());
        hasher.update([u8::from(status.enabled)]);
    }
    hasher.finalize().into()
}

#[cfg(test)]
pub(crate) fn compute_snapshot_trailer(
    payload: &[u8],
    custom_blocklist: &[String],
    disabled_filter_lists: &[String],
) -> [u8; 32] {
    compute_snapshot_trailer_with_lists(payload, custom_blocklist, disabled_filter_lists, &[], &[])
}

const MMAP_MIN_BYTES: u64 = 4096;

enum SnapshotBacking {
    Mmap(memmap2::Mmap),
    Owned(Vec<u8>),
}

impl SnapshotBacking {
    fn as_bytes(&self) -> &[u8] {
        match self {
            Self::Mmap(mmap) => mmap.as_ref(),
            Self::Owned(bytes) => bytes.as_slice(),
        }
    }
}

fn map_or_read_snapshot(path: &Path) -> Result<SnapshotBacking, String> {
    let file = std::fs::File::open(path).map_err(|e| format!("Snapshot read failed: {e}"))?;
    let len = file
        .metadata()
        .map_err(|e| format!("Snapshot metadata failed: {e}"))?
        .len();
    if len >= MMAP_MIN_BYTES {
        // Safety: snapshot files are opened read-only for trailer verification and Engine
        // deserialization, and snapshot writes use atomic temp-file + rename (`write_atomic`).
        if let Ok(mmap) = unsafe { memmap2::Mmap::map(&file) } {
            return Ok(SnapshotBacking::Mmap(mmap));
        }
    }
    let bytes = std::fs::read(path).map_err(|e| format!("Snapshot read failed: {e}"))?;
    Ok(SnapshotBacking::Owned(bytes))
}

struct ParsedSnapshot<'a> {
    payload: &'a [u8],
    trailer: &'a [u8],
    rule_count: usize,
    slices: Vec<&'a [u8]>,
    warm_meta: SnapshotWarmMeta,
}

fn parse_snapshot_bytes(data: &[u8]) -> Result<ParsedSnapshot<'_>, String> {
    if data.len() < SNAPSHOT_MAGIC.len() + 8 + SNAPSHOT_TRAILER_LEN {
        return Err("Invalid or truncated Aether Shield snapshot".to_string());
    }
    let payload_len = data.len() - SNAPSHOT_TRAILER_LEN;
    let (payload, trailer) = data.split_at(payload_len);
    if &payload[..SNAPSHOT_MAGIC.len()] != SNAPSHOT_MAGIC {
        return Err("Invalid Aether Shield snapshot header".to_string());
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

    if cursor + SNAPSHOT_META_MAGIC.len() + 4 > payload_len {
        return Err("Truncated snapshot warm-boot metadata header".to_string());
    }
    if &payload[cursor..cursor + SNAPSHOT_META_MAGIC.len()] != SNAPSHOT_META_MAGIC {
        return Err("Invalid snapshot warm-boot metadata header".to_string());
    }
    cursor += SNAPSHOT_META_MAGIC.len();
    let meta_len = u32::from_le_bytes(
        payload[cursor..cursor + 4]
            .try_into()
            .map_err(|_| "Invalid snapshot metadata length".to_string())?,
    ) as usize;
    cursor += 4;
    let meta_end = cursor
        .checked_add(meta_len)
        .filter(|&end| end <= payload_len)
        .ok_or_else(|| "Truncated snapshot metadata payload".to_string())?;
    let warm_meta: SnapshotWarmMeta = serde_json::from_slice(&payload[cursor..meta_end])
        .map_err(|e| format!("Corrupt snapshot metadata: {e}"))?;
    cursor = meta_end;

    if cursor != payload_len {
        return Err("Unexpected trailing bytes in snapshot payload".to_string());
    }

    Ok(ParsedSnapshot {
        payload,
        trailer,
        rule_count,
        slices,
        warm_meta,
    })
}

fn ct_eq_32(a: &[u8], b: &[u8; 32]) -> bool {
    a.len() == 32
        && a.iter()
            .zip(b.iter())
            .fold(0u8, |acc, (x, y)| acc | (x ^ y))
            == 0
}

fn collect_snapshot_file_meta(dir: &Path, filename: &str) -> SnapshotFileMeta {
    let path = dir.join(filename);
    match std::fs::metadata(&path) {
        Ok(meta) => {
            let (mtime_secs, mtime_nanos) = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| (d.as_secs(), d.subsec_nanos()))
                .unwrap_or((0, 0));
            SnapshotFileMeta {
                filename: filename.to_string(),
                exists: true,
                len: meta.len(),
                mtime_secs,
                mtime_nanos,
            }
        }
        Err(_) => SnapshotFileMeta {
            filename: filename.to_string(),
            exists: false,
            len: 0,
            mtime_secs: 0,
            mtime_nanos: 0,
        },
    }
}

fn warm_meta_matches_disk(
    warm_meta: &SnapshotWarmMeta,
    dir: &Path,
    disabled_ids: &[String],
) -> bool {
    if !warm_meta.has_disk_meta || warm_meta.files.is_empty() {
        return false;
    }
    for status in &warm_meta.statuses {
        if disabled_ids.iter().any(|d| d == &status.id) && status.enabled {
            return false;
        }
    }
    warm_meta.files.iter().all(|expected| {
        let current = collect_snapshot_file_meta(dir, &expected.filename);
        current.exists == expected.exists
            && current.len == expected.len
            && current.mtime_secs == expected.mtime_secs
            && current.mtime_nanos == expected.mtime_nanos
    })
}

#[cfg(test)]
pub(crate) fn compute_snapshot_trailer_with_lists(
    payload: &[u8],
    custom_blocklist: &[String],
    disabled_filter_lists: &[String],
    cached_lists: &[CategorizedRuleList],
    filter_statuses: &[FilterListStatus],
) -> [u8; 32] {
    let lists_fp = cached_lists_fingerprint(cached_lists, filter_statuses);
    compute_snapshot_trailer_with_fp(payload, custom_blocklist, disabled_filter_lists, lists_fp)
}

fn compute_snapshot_trailer_with_fp(
    payload: &[u8],
    custom_blocklist: &[String],
    disabled_filter_lists: &[String],
    lists_fp: [u8; 32],
) -> [u8; 32] {
    let config_fp = custom_blocklist_fingerprint(custom_blocklist, disabled_filter_lists);
    let embedded_fp = embedded_filters_fingerprint();
    let mut hasher = Sha256::new();
    hasher.update(payload);
    hasher.update(config_fp);
    hasher.update(embedded_fp);
    hasher.update(lists_fp);
    hasher.finalize().into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_community_and_custom_lists_cannot_activate_trusted_scriptlets() {
        // 1. Custom filter list (custom-*) and custom_blocklist must NOT inject trusted scriptlets
        let cfg = ShieldConfig {
            custom_blocklist: vec![
                "example.org##+js(trusted-replace-fetch-response, a, b)".to_string(),
                "example.org##+js(trusted-replace-xhr-response, a, b)".to_string(),
                "example.org##+js(trusted-set-cookie, consent, accepted)".to_string(),
            ],
            ..Default::default()
        };
        let untrusted_lists = vec![CategorizedRuleList {
            id: "custom-deadbeef01234567".to_string(),
            category: FilterCategory::Ad,
            content: concat!(
                "example.com##+js(trusted-replace-fetch-response, foo, bar)\n",
                "example.com##+js(trusted-replace-xhr-response, foo, bar)\n",
                "example.com##+js(trusted-set-cookie, evil, 1)\n",
                "example.com##+js(set-attr, div, data-x, 1)\n",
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
        assert!(
            !res_custom.injected_script.contains("aetherSetCookie"),
            "custom list must NOT inject trusted-set-cookie: {}",
            res_custom.injected_script
        );
        assert!(
            !res_custom.injected_script.contains("aetherSetAttr"),
            "custom list must NOT inject set-attr: {}",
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
        assert!(
            !res_blocklist.injected_script.contains("aetherSetCookie"),
            "custom_blocklist must NOT inject trusted-set-cookie"
        );

        // 2. Unsigned remote community lists (even if `is_trusted: true` and matching
        // `COMMUNITY_FILTER_LISTS`) MUST also receive `PermissionMask::default()` and NEVER
        // execute trusted scriptlets.
        let remote_community_lists = vec![
            CategorizedRuleList {
                id: "ublock-filters".to_string(),
                category: FilterCategory::Ad,
                content: concat!(
                    "example.com##+js(trusted-replace-fetch-response, foo, bar)\n",
                    "example.com##+js(trusted-replace-xhr-response, baz, qux)\n",
                    "example.com##+js(trusted-set-cookie, session, hijack)\n",
                    "example.com##+js(set-local-storage-item, token, evil)\n",
                    "example.com##+js(set-constant, harmless, true)\n",
                )
                .to_string(),
                is_trusted: true,
            },
            CategorizedRuleList {
                id: "ublock-annoyances-cookies".to_string(),
                category: FilterCategory::Annoyance,
                content: "example.com##+js(trusted-set-cookie, gdpr, 1)\n".to_string(),
                is_trusted: true,
            },
        ];
        let remote_compiled =
            compile_categorized_engines(&ShieldConfig::default(), &remote_community_lists);
        let res_remote_ad = remote_compiled
            .ad_engine
            .url_cosmetic_resources("https://example.com/page");
        assert!(!res_remote_ad
            .injected_script
            .contains("aetherReplaceFetchResponse"));
        assert!(!res_remote_ad
            .injected_script
            .contains("aetherReplaceXhrResponse"));
        assert!(!res_remote_ad.injected_script.contains("aetherSetCookie"));
        assert!(!res_remote_ad
            .injected_script
            .contains("aetherSetLocalStorageItem"));
        // Untrusted standard scriptlets (like set-constant) still work on community lists
        assert!(res_remote_ad.injected_script.contains("aetherSetConstant"));
        let res_remote_ann = remote_compiled
            .annoyance_engine
            .url_cosmetic_resources("https://example.com/page");
        assert!(!res_remote_ann.injected_script.contains("aetherSetCookie"));

        // 3. Built-in embedded FilterSet compiled with `TRUSTED_SCRIPTLET_PERMISSION` CAN inject them
        let mut embedded_set = FilterSet::new(true);
        embedded_set.add_filter_list(
            "example.com##+js(trusted-replace-fetch-response, foo, bar)\nexample.com##+js(trusted-set-cookie, consent, accepted)\n".to_string(),
            ParseOptions {
                permissions: scriptlets::TRUSTED_SCRIPTLET_PERMISSION,
                ..ParseOptions::default()
            },
        );
        let mut embedded_engine = Engine::new_with_filter_set(embedded_set);
        embedded_engine.use_resources(scriptlets::standard_ubo_scriptlets());
        let res_embedded = embedded_engine.url_cosmetic_resources("https://example.com/page");
        assert!(res_embedded
            .injected_script
            .contains("aetherReplaceFetchResponse"));
        assert!(res_embedded.injected_script.contains("aetherSetCookie"));
    }

    #[test]
    fn snapshot_trailer_binds_embedded_filter_digest_and_pkg_version() {
        let payload = b"AETHSH04sample";
        let trailer = compute_snapshot_trailer(payload, &[], &[]);
        // Without embedded_filters_fingerprint, a plain payload+config digest would differ
        let config_fp = custom_blocklist_fingerprint(&[], &[]);
        let mut legacy = Sha256::new();
        legacy.update(payload);
        legacy.update(config_fp);
        let legacy_digest: [u8; 32] = legacy.finalize().into();
        assert_ne!(trailer, legacy_digest);
    }

    #[test]
    fn rsec21_sha256_matches_nist_test_vectors() {
        let to_hex =
            |bytes: [u8; 32]| -> String { bytes.iter().map(|b| format!("{b:02x}")).collect() };
        let mut empty = Sha256::new();
        empty.update(b"");
        assert_eq!(
            to_hex(empty.finalize().into()),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );

        let mut abc = Sha256::new();
        abc.update(b"abc");
        assert_eq!(
            to_hex(abc.finalize().into()),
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

    #[test]
    fn untrusted_exception_rules_do_not_bypass_tracker_or_annoyance_engines() {
        let cfg = ShieldConfig {
            custom_blocklist: vec!["@@||doubleclick.net^".to_string()],
            ..Default::default()
        };
        let untrusted_lists = vec![CategorizedRuleList {
            id: "custom-0123456789abcdef".to_string(),
            category: FilterCategory::Ad,
            content: "@@||google-analytics.com^\n".to_string(),
            is_trusted: false,
        }];
        let compiled = compile_categorized_engines(&cfg, &untrusted_lists);
        let req_trk = adblock::request::Request::new(
            "https://www.google-analytics.com/analytics.js",
            "https://news.example/",
            "script",
            "GET",
        )
        .unwrap();
        assert!(
            compiled
                .tracker_engine
                .check_network_request(&req_trk)
                .should_block(),
            "untrusted custom @@ exception must not disable tracker engine"
        );
    }

    #[test]
    fn snapshot_trailer_detects_disk_list_and_metadata_changes_and_304_loads_cache() {
        let dir = std::env::temp_dir().join(format!(
            "aether-shield-snap-disk-{}",
            aether_core::models::now_millis()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("easylist.txt"), "||disk-ad-v1.example^\n").unwrap();
        let snap_path = dir.join("shield_snapshot.bin");

        let mut source = ShieldEngine::new_empty(ShieldConfig::default());
        source.load_cached_lists(&dir);
        source.save_snapshot_to_disk(&snap_path).unwrap();

        // Mutating cached .txt file invalidates snapshot trailer
        std::fs::write(dir.join("easylist.txt"), "||disk-ad-v2.example^\n").unwrap();
        let mut target = ShieldEngine::new_empty(ShieldConfig::default());
        assert!(target.load_snapshot_from_disk(&snap_path).is_err());

        // Restore v1, re-save, then toggle metadata.json enabled=false -> invalidates snapshot
        std::fs::write(dir.join("easylist.txt"), "||disk-ad-v1.example^\n").unwrap();
        source.save_snapshot_to_disk(&snap_path).unwrap();
        crate::updater::set_filter_list_enabled(&dir, "easylist", false).unwrap();
        assert!(target.load_snapshot_from_disk(&snap_path).is_err());

        // Re-enable and verify 304 apply_downloaded_rules loads cached lists when cached_lists is empty
        crate::updater::set_filter_list_enabled(&dir, "easylist", true).unwrap();
        let mut fresh = ShieldEngine::new_empty(ShieldConfig::default());
        fresh.cache_dir = Some(dir.clone());
        let (_, statuses) = crate::updater::read_cached_categorized_lists(&dir);
        fresh.apply_downloaded_rules(Vec::new(), statuses);
        assert!(
            fresh
                .check_request_with_frame(
                    "https://disk-ad-v1.example/ad.js",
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
    fn warm_boot_skips_raw_file_hashing_when_metadata_matches_and_falls_back_on_change() {
        let dir = std::env::temp_dir().join(format!(
            "aether-shield-warm-boot-{}",
            aether_core::models::now_millis()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("easylist.txt"), "||warm-boot-ad.example^\n").unwrap();
        let snap_path = dir.join("shield_snapshot.bin");

        let mut source = ShieldEngine::new_empty(ShieldConfig::default());
        source.load_cached_lists(&dir);
        source.save_snapshot_to_disk(&snap_path).unwrap();

        // Warm load with matching (len, mtime) takes fast path without hashing raw .txt files
        let mut warm = ShieldEngine::new_empty(ShieldConfig::default());
        warm.load_snapshot_from_disk(&snap_path).unwrap();
        assert!(warm.last_snapshot_used_fast_boot());
        assert!(
            warm.check_request_with_frame(
                "https://warm-boot-ad.example/ad.js",
                "script",
                "https://news.example/",
                None,
                false,
            )
            .blocked
        );

        // Changing a .txt file triggers fallback full hash check and rejects the stale snapshot
        std::fs::write(
            dir.join("easylist.txt"),
            "||warm-boot-ad-changed-len.example^\n",
        )
        .unwrap();
        let mut stale = ShieldEngine::new_empty(ShieldConfig::default());
        assert!(stale.load_snapshot_from_disk(&snap_path).is_err());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn shield_releases_raw_filter_lists_after_compile_and_deduplicates_exceptions() {
        // 1. Verify ExceptionBuckets deduplicates identical `@@` rules across categories
        let mut buckets = ExceptionBuckets::default();
        buckets.collect(
            FilterCategory::Ad,
            "@@||shared.example^\n@@||shared.example^\n@@||ad-only.example^\n||blocked.example^\n",
        );
        buckets.collect(
            FilterCategory::Tracker,
            "@@||shared.example^\n@@||tracker-only.example^\n",
        );
        buckets.collect(FilterCategory::Annoyance, "@@||tracker-only.example^\n");

        let for_ad = buckets.cross_category_exceptions_for(FilterCategory::Ad);
        // `shared.example` is already in Ad, and `tracker-only.example` appears in both Tracker
        // and Annoyance — it must be emitted strictly ONCE.
        assert!(!for_ad.contains("@@||shared.example^"));
        assert_eq!(for_ad.matches("@@||tracker-only.example^").count(), 1);

        // 2. Verify ShieldEngine compiles large raw list text, retains only a 32-byte fingerprint,
        // still serializes valid snapshots, and reloads from `cache_dir` cleanly when rules change.
        let dir = std::env::temp_dir().join(format!(
            "aether-shield-mem-release-{}",
            aether_core::models::now_millis()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let mut big_list = String::from("||mem-release-ad.example^\n");
        for i in 0..2000 {
            big_list.push_str(&format!("||filler-ad-{i}.example^\n"));
        }
        std::fs::write(dir.join("easylist.txt"), &big_list).unwrap();
        let snap_path = dir.join("shield_snapshot.bin");

        let mut engine = ShieldEngine::new_empty(ShieldConfig::default());
        let total = engine.load_cached_lists(&dir);
        assert!(total > 2000);
        assert!(engine.has_compiled_community_lists);
        assert!(engine.compiled_lists_fp.is_some());
        assert!(
            engine
                .check_request_with_frame(
                    "https://mem-release-ad.example/script.js",
                    "script",
                    "https://news.example/",
                    None,
                    false,
                )
                .blocked
        );

        // Snapshot serialization succeeds using the stored 32-byte fingerprint without retained raw lists
        engine.save_snapshot_to_disk(&snap_path).unwrap();
        let mut restored = ShieldEngine::new_empty(ShieldConfig::default());
        restored.load_snapshot_from_disk(&snap_path).unwrap();
        assert!(restored.has_compiled_community_lists);
        assert_eq!(restored.compiled_lists_fp, engine.compiled_lists_fp);

        // Editing custom_blocklist reloads cached lists transiently from disk, compiles, and releases again
        let mut next_cfg = restored.config().clone();
        next_cfg.custom_blocklist = vec!["||reloaded-custom.example^".to_string()];
        restored.update_config(next_cfg);
        assert!(restored.has_compiled_community_lists);
        assert!(
            restored
                .check_request_with_frame(
                    "https://mem-release-ad.example/script.js",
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
                    "https://reloaded-custom.example/pop.js",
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
    fn mmap_snapshot_load_and_small_file_fallback_work_cleanly() {
        let dir = std::env::temp_dir().join(format!(
            "aether-shield-mmap-{}",
            aether_core::models::now_millis()
        ));
        std::fs::create_dir_all(&dir).unwrap();

        // Real compiled engine snapshot exceeds MMAP_MIN_BYTES and loads via memmap2::Mmap
        let source = ShieldEngine::new(ShieldConfig::default());
        let snap_path = dir.join("full_snapshot.bin");
        source.save_snapshot_to_disk(&snap_path).unwrap();
        let file_len = std::fs::metadata(&snap_path).unwrap().len();
        assert!(
            file_len >= MMAP_MIN_BYTES,
            "expected compiled snapshot >= {MMAP_MIN_BYTES} bytes, got {file_len}"
        );
        let backing = map_or_read_snapshot(&snap_path).unwrap();
        assert!(
            matches!(backing, SnapshotBacking::Mmap(_)),
            "expected non-empty snapshot >= 4KiB to use Mmap"
        );
        drop(backing);

        let mut restored = ShieldEngine::new_empty(ShieldConfig::default());
        restored.load_snapshot_from_disk(&snap_path).unwrap();
        assert!(
            restored
                .check_request_with_frame(
                    "https://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js",
                    "script",
                    "https://news.example.org/",
                    None,
                    false,
                )
                .blocked
        );

        // Small corrupt/test buffer (< MMAP_MIN_BYTES) falls back cleanly to std::fs::read
        let small_path = dir.join("small_corrupt.bin");
        std::fs::write(&small_path, b"AETHSH04tiny").unwrap();
        let small_backing = map_or_read_snapshot(&small_path).unwrap();
        assert!(matches!(small_backing, SnapshotBacking::Owned(_)));
        assert!(restored.load_snapshot_from_disk(&small_path).is_err());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
