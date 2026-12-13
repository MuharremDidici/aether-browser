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

pub(crate) const SNAPSHOT_MAGIC: &[u8; 8] = b"AETHSH03";

pub(crate) struct CompiledEngines {
    pub(crate) ad_engine: Engine,
    pub(crate) tracker_engine: Engine,
    pub(crate) malware_engine: Engine,
    pub(crate) annoyance_engine: Engine,
    pub(crate) total_rules: usize,
}

impl ShieldEngine {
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
            let next_cursor = cursor
                .checked_add(len)
                .filter(|&end| end <= data.len())
                .ok_or_else(|| "Truncated snapshot engine payload".to_string())?;
            slices.push(&data[cursor..next_cursor]);
            cursor = next_cursor;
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
        let bytes =
            std::fs::read(path).map_err(|e| format!("Snapshot read failed: {e}"))?;
        self.load_engine_snapshot(&bytes)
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
    // ONLY official built-in community lists receive `trusted_opts`; custom URLs & unknown lists
    // are parsed with `untrusted_opts` (`PermissionMask::default()`).
    for list in extra_lists {
        if list.content.trim().is_empty() {
            continue;
        }
        let is_official_community = !list.id.starts_with("custom-")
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
    for exc in [&tracker_exceptions, &malware_exceptions, &annoyance_exceptions] {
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
        }];
        let untrusted_compiled = compile_categorized_engines(&cfg, &untrusted_lists);
        let res_custom = untrusted_compiled
            .ad_engine
            .url_cosmetic_resources("https://example.com/page");
        assert!(
            !res_custom.injected_script.contains("aetherReplaceFetchResponse"),
            "custom list must NOT inject trusted-replace-fetch-response: {}",
            res_custom.injected_script
        );
        assert!(
            !res_custom.injected_script.contains("aetherReplaceXhrResponse"),
            "custom list must NOT inject trusted-replace-xhr-response: {}",
            res_custom.injected_script
        );
        let res_blocklist = untrusted_compiled
            .ad_engine
            .url_cosmetic_resources("https://example.org/page");
        assert!(
            !res_blocklist.injected_script.contains("aetherReplaceFetchResponse"),
            "custom_blocklist must NOT inject trusted-replace-fetch-response"
        );
        assert!(
            !res_blocklist.injected_script.contains("aetherReplaceXhrResponse"),
            "custom_blocklist must NOT inject trusted-replace-xhr-response"
        );

        // 2. Built-in / official community list DOES inject trusted-replace-fetch-response
        let trusted_lists = vec![CategorizedRuleList {
            id: "ublock-filters".to_string(),
            category: FilterCategory::Ad,
            content: "example.com##+js(trusted-replace-fetch-response, foo, bar)\nexample.com##+js(trusted-replace-xhr-response, baz, qux)\n".to_string(),
        }];
        let trusted_compiled = compile_categorized_engines(&ShieldConfig::default(), &trusted_lists);
        let res_trusted = trusted_compiled
            .ad_engine
            .url_cosmetic_resources("https://example.com/page");
        assert!(
            res_trusted.injected_script.contains("aetherReplaceFetchResponse"),
            "official community list should inject trusted-replace-fetch-response: {}",
            res_trusted.injected_script
        );
        assert!(
            res_trusted.injected_script.contains("aetherReplaceXhrResponse"),
            "official community list should inject trusted-replace-xhr-response: {}",
            res_trusted.injected_script
        );
    }
}
