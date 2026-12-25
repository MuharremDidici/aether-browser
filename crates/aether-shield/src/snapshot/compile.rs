//! Filter-list categorization, exception handling, rule hashing, and engine compilation.

#[cfg(test)]
use std::collections::HashSet;

use adblock::lists::{FilterSet, ParseOptions};
use adblock::Engine;
use sha2::{Digest, Sha256};

use aether_core::models::ShieldConfig;

use crate::updater::{
    count_active_rules, CategorizedRuleList, FilterCategory, FilterListStatus,
    COMMUNITY_FILTER_LISTS,
};
use crate::{
    scriptlets, ANNOYANCES_COOKIES, COSMETIC_RULES, EASYLIST_ADS, EASYPRIVACY_TRACKERS,
    MALWARE_PHISHING, TURKISH_REGIONAL_ADS,
};

pub(crate) struct CompiledEngines {
    pub(crate) content_engine: Engine,
    pub(crate) malware_engine: Engine,
    pub(crate) tracker_rule_hashes: Vec<u64>,
    pub(crate) annoyance_rule_hashes: Vec<u64>,
    pub(crate) total_rules: usize,
}

#[cfg(test)]
const CAT_AD: usize = 0;
#[cfg(test)]
const CAT_TRACKER: usize = 1;
#[cfg(test)]
const CAT_MALWARE: usize = 2;
#[cfg(test)]
const CAT_ANNOYANCE: usize = 3;

#[cfg(test)]
fn category_slot(cat: FilterCategory) -> usize {
    match cat {
        FilterCategory::Ad => CAT_AD,
        FilterCategory::Tracker => CAT_TRACKER,
        FilterCategory::Malware => CAT_MALWARE,
        FilterCategory::Annoyance => CAT_ANNOYANCE,
    }
}

#[cfg(test)]
#[derive(Default)]
pub(super) struct ExceptionBuckets {
    per_cat: [HashSet<String>; 4],
}

#[cfg(test)]
impl ExceptionBuckets {
    pub(super) fn collect(&mut self, cat: FilterCategory, list_text: &str) {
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
    pub(super) fn cross_category_exceptions_for(&self, target_cat: FilterCategory) -> String {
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

fn collect_category_rule_hashes(list_text: &str, out: &mut Vec<u64>) {
    for line in list_text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty()
            || trimmed.starts_with('!')
            || trimmed.starts_with("@@")
            || trimmed.contains("##")
            || trimmed.contains("#@#")
            || trimmed.contains("#?#")
            || trimmed.contains("#$#")
        {
            continue;
        }
        out.push(crate::hash_rule_line(trimmed));
    }
}

fn extract_exception_rules(list_text: &str) -> String {
    let mut out = String::new();
    for line in list_text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("@@") {
            out.push_str(trimmed);
            out.push('\n');
        }
    }
    out
}

fn has_badfilter_option(trimmed: &str) -> bool {
    if trimmed.contains("##")
        || trimmed.contains("#@#")
        || trimmed.contains("#?#")
        || trimmed.contains("#$#")
        || trimmed.contains("#%#")
        || trimmed.contains("#+#")
        || trimmed.contains("#@?#")
        || trimmed.contains("#@$#")
        || trimmed.contains("#@+#")
    {
        return false;
    }
    let Some((_pattern, opts)) = trimmed.rsplit_once('$') else {
        return false;
    };
    opts.split(',')
        .any(|tok| tok.trim().eq_ignore_ascii_case("badfilter"))
}

fn is_untrusted_exception_or_badfilter(line: &str) -> bool {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.starts_with('!') {
        return false;
    }
    trimmed.starts_with("@@")
        || trimmed.contains("#@#")
        || trimmed.contains("#@$#")
        || trimmed.contains("#@?#")
        || trimmed.contains("#@+#")
        || trimmed.contains("#@%#")
        || has_badfilter_option(trimmed)
}

fn strip_exception_rules(list_text: &str) -> String {
    let mut out = String::with_capacity(list_text.len());
    for line in list_text.lines() {
        if !is_untrusted_exception_or_badfilter(line) {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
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
    let mut content_set = FilterSet::new(true);
    let mut malware_set = FilterSet::new(true);
    let mut tracker_rule_hashes: Vec<u64> = Vec::new();
    let mut annoyance_rule_hashes: Vec<u64> = Vec::new();
    let mut total_rules = 0usize;
    let include_ads = config.block_ads;
    let include_trackers = config.block_trackers;
    let include_annoyances = config.block_annoyances || config.block_cookie_banners;

    // Embedded Ads + Regional + Cosmetic (built-in -> trusted)
    total_rules += count_active_rules(EASYLIST_ADS);
    total_rules += count_active_rules(TURKISH_REGIONAL_ADS);
    total_rules += count_active_rules(COSMETIC_RULES);
    if include_ads {
        content_set.add_filter_list(EASYLIST_ADS.to_string(), trusted_opts);
        content_set.add_filter_list(TURKISH_REGIONAL_ADS.to_string(), trusted_opts);
        content_set.add_filter_list(COSMETIC_RULES.to_string(), trusted_opts);
    } else {
        let exc = extract_exception_rules(EASYLIST_ADS);
        if !exc.is_empty() {
            content_set.add_filter_list(exc, trusted_opts);
        }
    }

    // Embedded Trackers (built-in -> trusted)
    total_rules += count_active_rules(EASYPRIVACY_TRACKERS);
    if include_trackers {
        collect_category_rule_hashes(EASYPRIVACY_TRACKERS, &mut tracker_rule_hashes);
        content_set.add_filter_list(EASYPRIVACY_TRACKERS.to_string(), trusted_opts);
    } else {
        let exc = extract_exception_rules(EASYPRIVACY_TRACKERS);
        if !exc.is_empty() {
            content_set.add_filter_list(exc, trusted_opts);
        }
    }

    // Embedded Malware, Phishing & Cryptominers (separate Safe Browsing engine, never bypassed)
    total_rules += count_active_rules(MALWARE_PHISHING);
    malware_set.add_filter_list(MALWARE_PHISHING.to_string(), trusted_opts);

    // Embedded Annoyances & Cookie Banners (built-in -> trusted)
    total_rules += count_active_rules(ANNOYANCES_COOKIES);
    if include_annoyances {
        collect_category_rule_hashes(ANNOYANCES_COOKIES, &mut annoyance_rule_hashes);
        content_set.add_filter_list(ANNOYANCES_COOKIES.to_string(), trusted_opts);
    } else {
        let exc = extract_exception_rules(ANNOYANCES_COOKIES);
        if !exc.is_empty() {
            content_set.add_filter_list(exc, trusted_opts);
        }
    }

    // Downloaded / Cached Lists routed into unified `content_set` (or isolated `malware_set`):
    // ONLY built-in bundled lists embedded in the binary receive `trusted_opts`.
    // ALL downloaded community lists and custom URLs receive `untrusted_opts`.
    // Untrusted non-official lists also have `@@` exception rules stripped so they can never
    // weaken official ad, tracker, or annoyance protection.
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
        match list.category {
            FilterCategory::Malware => {
                let payload = if is_official_community {
                    list.content
                } else {
                    strip_exception_rules(&list.content)
                };
                if !payload.is_empty() {
                    malware_set.add_filter_list(payload, untrusted_opts);
                }
            }
            FilterCategory::Ad => {
                if include_ads {
                    let payload = if is_official_community {
                        list.content
                    } else {
                        strip_exception_rules(&list.content)
                    };
                    if !payload.is_empty() {
                        content_set.add_filter_list(payload, untrusted_opts);
                    }
                } else if is_official_community {
                    let exc = extract_exception_rules(&list.content);
                    if !exc.is_empty() {
                        content_set.add_filter_list(exc, untrusted_opts);
                    }
                }
            }
            FilterCategory::Tracker => {
                if include_trackers {
                    collect_category_rule_hashes(&list.content, &mut tracker_rule_hashes);
                    let payload = if is_official_community {
                        list.content
                    } else {
                        strip_exception_rules(&list.content)
                    };
                    if !payload.is_empty() {
                        content_set.add_filter_list(payload, untrusted_opts);
                    }
                } else if is_official_community {
                    let exc = extract_exception_rules(&list.content);
                    if !exc.is_empty() {
                        content_set.add_filter_list(exc, untrusted_opts);
                    }
                }
            }
            FilterCategory::Annoyance => {
                if include_annoyances {
                    collect_category_rule_hashes(&list.content, &mut annoyance_rule_hashes);
                    let payload = if is_official_community {
                        list.content
                    } else {
                        strip_exception_rules(&list.content)
                    };
                    if !payload.is_empty() {
                        content_set.add_filter_list(payload, untrusted_opts);
                    }
                } else if is_official_community {
                    let exc = extract_exception_rules(&list.content);
                    if !exc.is_empty() {
                        content_set.add_filter_list(exc, untrusted_opts);
                    }
                }
            }
        }
    }

    // User custom_blocklist -> unified content engine (untrusted `PermissionMask::default()`).
    // Strip `@@` exceptions so untrusted custom entries never bypass official tracker/annoyance
    // or Safe Browsing rules.
    if !config.custom_blocklist.is_empty() && include_ads {
        let mut custom_rules = String::new();
        for raw in &config.custom_blocklist {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                continue;
            }
            total_rules += 1;
            if is_untrusted_exception_or_badfilter(trimmed) {
                continue;
            }
            if !trimmed.contains('/')
                && !trimmed.contains('#')
                && !trimmed.starts_with("||")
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
            content_set.add_filter_list(custom_rules, untrusted_opts);
        }
    }

    tracker_rule_hashes.sort_unstable();
    tracker_rule_hashes.dedup();
    annoyance_rule_hashes.sort_unstable();
    annoyance_rule_hashes.dedup();

    let shared_resources = scriptlets::SharedResourceStorage::standard();
    let mut content_engine = Engine::new_with_filter_set(content_set);
    content_engine.use_resource_storage(shared_resources);
    let malware_engine = Engine::new_with_filter_set(malware_set);

    CompiledEngines {
        content_engine,
        malware_engine,
        tracker_rule_hashes,
        annoyance_rule_hashes,
        total_rules,
    }
}

pub(super) fn count_embedded_rules(config: &ShieldConfig) -> usize {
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

pub(super) fn custom_blocklist_fingerprint(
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

pub(super) fn embedded_filters_fingerprint() -> &'static [u8; 32] {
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
