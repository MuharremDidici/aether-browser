//! Binary engine snapshot serialization/deserialization and embedded/community filter loading.

mod compile;
mod format;
#[cfg(test)]
mod tests;

use std::path::Path;

use adblock::Engine;

use aether_core::models::ShieldConfig;

use self::compile::count_embedded_rules;
use self::format::{
    collect_snapshot_file_meta, compute_snapshot_trailer_with_fp, ct_eq_32, map_or_read_snapshot,
    parse_snapshot_bytes, warm_meta_matches_disk, ParsedSnapshot, SnapshotWarmMeta,
    SNAPSHOT_META_MAGIC, SNAPSHOT_TRAILER_LEN,
};
use crate::updater::{
    self, read_cached_categorized_lists_with_disabled, CategorizedRuleList, FilterListStatus,
    COMMUNITY_FILTER_LISTS,
};
use crate::{scriptlets, ShieldEngine};

pub(crate) use self::compile::{
    cached_lists_fingerprint, category_for_list_id, compile_categorized_engines,
    compile_categorized_engines_owned,
};
pub(crate) use self::format::SNAPSHOT_MAGIC;

fn config_toggle_mask(config: &ShieldConfig) -> u8 {
    u8::from(config.block_ads)
        | (u8::from(config.block_trackers) << 1)
        | (u8::from(config.block_annoyances || config.block_cookie_banners) << 2)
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

        self.content_engine = compiled.content_engine;
        self.malware_engine = compiled.malware_engine;
        self.tracker_rule_hashes = compiled.tracker_rule_hashes;
        self.annoyance_rule_hashes = compiled.annoyance_rule_hashes;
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

    /// Serializes compiled `content_engine` + `malware_engine` and sorted category rule hashes
    /// into a single binary snapshot for `<5ms` startups.
    pub fn serialize_engine_snapshot(&self) -> Vec<u8> {
        let blobs = [
            self.content_engine.serialize(),
            self.malware_engine.serialize(),
        ];
        let toggle_mask = config_toggle_mask(&self.config);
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
            + 1
            + blobs.iter().map(|b| 4 + b.len()).sum::<usize>()
            + 4
            + self.tracker_rule_hashes.len() * 8
            + 4
            + self.annoyance_rule_hashes.len() * 8
            + SNAPSHOT_META_MAGIC.len()
            + 4
            + meta_bytes.len()
            + SNAPSHOT_TRAILER_LEN;
        let mut out = Vec::with_capacity(total_size);
        out.extend_from_slice(SNAPSHOT_MAGIC);
        out.extend_from_slice(&(self.total_rule_count as u64).to_le_bytes());
        out.push(toggle_mask);
        for blob in &blobs {
            out.extend_from_slice(&(blob.len() as u32).to_le_bytes());
            out.extend_from_slice(blob);
        }
        out.extend_from_slice(&(self.tracker_rule_hashes.len() as u32).to_le_bytes());
        for &h in &self.tracker_rule_hashes {
            out.extend_from_slice(&h.to_le_bytes());
        }
        out.extend_from_slice(&(self.annoyance_rule_hashes.len() as u32).to_le_bytes());
        for &h in &self.annoyance_rule_hashes {
            out.extend_from_slice(&h.to_le_bytes());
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

    /// Restores compiled `content_engine` + `malware_engine` from a binary snapshot created by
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

        self.install_parsed_snapshot(&parsed, false)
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

        self.install_parsed_snapshot(&parsed, false)?;
        Ok(lists_fp)
    }

    fn install_parsed_snapshot(
        &mut self,
        parsed: &ParsedSnapshot<'_>,
        fast_boot: bool,
    ) -> Result<(), String> {
        if parsed.toggle_mask != config_toggle_mask(&self.config) {
            return Err("Snapshot category toggle mask changed".to_string());
        }
        let shared_resources = scriptlets::SharedResourceStorage::standard();
        let mut content_engine = Engine::default();
        content_engine
            .deserialize(parsed.slices[0])
            .map_err(|e| format!("Failed to deserialize content engine: {e:?}"))?;
        content_engine.use_resource_storage(shared_resources);

        let mut malware_engine = Engine::default();
        malware_engine
            .deserialize(parsed.slices[1])
            .map_err(|e| format!("Failed to deserialize malware engine: {e:?}"))?;

        self.content_engine = content_engine;
        self.malware_engine = malware_engine;
        self.tracker_rule_hashes = parsed.tracker_rule_hashes.clone();
        self.annoyance_rule_hashes = parsed.annoyance_rule_hashes.clone();
        self.total_rule_count = parsed.rule_count;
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
                let statuses = parsed.warm_meta.statuses.clone();
                let has_community = statuses.iter().any(|s| s.enabled && s.rule_count > 0);
                self.install_parsed_snapshot(&parsed, true)?;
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
