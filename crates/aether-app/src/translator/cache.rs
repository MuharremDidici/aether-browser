//! In-memory LRU translation cache keyed by `(provider_group, source_lang, target_lang, text)`.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex};

const MAX_CACHE_ENTRIES: usize = 4000;
static CACHE_CLOCK: AtomicU64 = AtomicU64::new(1);

pub(super) const PROVIDER_GROUP_GOOGLE: &str = "google";
pub(super) const PROVIDER_GROUP_MYMEMORY: &str = "mymemory";

type CacheKey = (String, String, String, String);
type CacheValue = (String, Option<String>, u64);
type TranslationCacheMap = HashMap<CacheKey, CacheValue>;

static TRANSLATION_CACHE: LazyLock<Mutex<TranslationCacheMap>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// Clears all cached translations from the in-memory LRU translation cache.
pub fn clear_translation_cache() {
    if let Ok(mut map) = TRANSLATION_CACHE.lock() {
        map.clear();
    }
}

pub(super) fn cache_get(
    provider_group: &str,
    source_lang: &str,
    target_lang: &str,
    text: &str,
) -> Option<(String, Option<String>)> {
    let mut map = TRANSLATION_CACHE.lock().ok()?;
    let key = (
        provider_group.to_string(),
        source_lang.to_string(),
        target_lang.to_string(),
        text.to_string(),
    );
    let entry = map.get_mut(&key)?;
    entry.2 = CACHE_CLOCK.fetch_add(1, Ordering::Relaxed);
    Some((entry.0.clone(), entry.1.clone()))
}

pub(super) fn cache_put(
    provider_group: &str,
    source_lang: &str,
    target_lang: &str,
    text: &str,
    translated: String,
    detected_source_lang: Option<String>,
) {
    if let Ok(mut map) = TRANSLATION_CACHE.lock() {
        if map.len() >= MAX_CACHE_ENTRIES {
            // Half-evict the oldest entries by LRU touch counter (no sudden full-cache cliff).
            let mut ticks: Vec<u64> = map.values().map(|(_, _, t)| *t).collect();
            ticks.sort_unstable();
            let cutoff = ticks.get(ticks.len() / 2).copied().unwrap_or(u64::MAX);
            map.retain(|_, (_, _, t)| *t > cutoff);
        }
        let tick = CACHE_CLOCK.fetch_add(1, Ordering::Relaxed);
        map.insert(
            (
                provider_group.to_string(),
                source_lang.to_string(),
                target_lang.to_string(),
                text.to_string(),
            ),
            (translated, detected_source_lang, tick),
        );
    }
}
