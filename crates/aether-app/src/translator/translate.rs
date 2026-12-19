//! In-memory LRU translation cache and Google Translate single/batch client.

use super::ai_errors::format_ureq_error;
use super::net::active_translate_agent;
use serde_json::Value;
use std::collections::HashMap;
use std::io::Read;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex};

const MAX_CACHE_ENTRIES: usize = 4000;
const BATCH_CHAR_LIMIT: usize = 1800;
const BATCH_DELIM: &str = "\n⟪AETHER_77⟫\n";
const PRIVATE_TRANSLATION_BLOCKED_ERR: &str =
    "External translation is disabled in Private mode to prevent page text from leaving your device.";

static CACHE_CLOCK: AtomicU64 = AtomicU64::new(1);

type TranslationCacheMap = HashMap<(String, String), (String, u64)>;

// Maps (target_lang, source_text) -> (translated_text, last_used_tick) for LRU half-eviction
static TRANSLATION_CACHE: LazyLock<Mutex<TranslationCacheMap>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// Clears all cached translations from the in-memory LRU translation cache.
pub fn clear_translation_cache() {
    if let Ok(mut map) = TRANSLATION_CACHE.lock() {
        map.clear();
    }
}

pub(super) fn cache_get(lang: &str, text: &str) -> Option<String> {
    let mut map = TRANSLATION_CACHE.lock().ok()?;
    let entry = map.get_mut(&(lang.to_string(), text.to_string()))?;
    entry.1 = CACHE_CLOCK.fetch_add(1, Ordering::Relaxed);
    Some(entry.0.clone())
}

pub(super) fn cache_put(lang: &str, text: &str, translated: String) {
    if let Ok(mut map) = TRANSLATION_CACHE.lock() {
        if map.len() >= MAX_CACHE_ENTRIES {
            // Half-evict the oldest entries by LRU touch counter (no sudden full-cache cliff)
            let mut ticks: Vec<u64> = map.values().map(|(_, t)| *t).collect();
            ticks.sort_unstable();
            let cutoff = ticks.get(ticks.len() / 2).copied().unwrap_or(u64::MAX);
            map.retain(|_, (_, t)| *t > cutoff);
        }
        let tick = CACHE_CLOCK.fetch_add(1, Ordering::Relaxed);
        map.insert((lang.to_string(), text.to_string()), (translated, tick));
    }
}

/// Splits a batch-translated string back into individual segments, tolerating whitespace or
/// bracket variations inserted by translation backends around `AETHER_77`.
pub fn split_batch_translation(blob: &str, expected_count: usize) -> Option<Vec<String>> {
    if expected_count == 0 {
        return Some(Vec::new());
    }
    let exact: Vec<&str> = blob.split("⟪AETHER_77⟫").collect();
    if exact.len() == expected_count {
        return Some(exact.into_iter().map(|s| s.trim().to_string()).collect());
    }

    // Fallback: tolerate spaces inside delimiter, e.g. `⟪ AETHER_77 ⟫` or `<<AETHER_77>>` or `AETHER_77`
    let mut parts = Vec::new();
    let mut rest = blob;
    while let Some(pos) = rest.find("AETHER_77") {
        let before = rest[..pos].trim_end_matches(|c: char| {
            c.is_whitespace() || c == '⟪' || c == '<' || c == '[' || c == '('
        });
        parts.push(before.trim().to_string());
        let after = &rest[pos + "AETHER_77".len()..];
        rest = after.trim_start_matches(|c: char| {
            c.is_whitespace() || c == '⟫' || c == '>' || c == ']' || c == ')'
        });
    }
    parts.push(rest.trim().to_string());
    if parts.len() == expected_count {
        Some(parts)
    } else {
        None
    }
}

/// Sends text via POST form body (avoids 414 URI Too Long and URL/proxy query logging).
fn call_google_translate(text: &str, target_lang: &str) -> Result<String, String> {
    let encoded_tl: String = url::form_urlencoded::byte_serialize(target_lang.as_bytes()).collect();
    let endpoint = format!(
        "https://translate.googleapis.com/translate_a/single?client=gtx&sl=auto&tl={encoded_tl}&dt=t"
    );

    let response = active_translate_agent()
        .post(&endpoint)
        .set(
            "User-Agent",
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36",
        )
        .set("X-Aether-No-Lan", "1")
        .send_form(&[("q", text)])
        .map_err(|e| {
            format!(
                "Translation request failed: {}",
                format_ureq_error(&endpoint, e)
            )
        })?;

    let mut body = String::new();
    response
        .into_reader()
        .take(512 * 1024)
        .read_to_string(&mut body)
        .map_err(|e| format!("Failed reading translation response: {e}"))?;

    let json: Value =
        serde_json::from_str(&body).map_err(|e| format!("Invalid translation JSON: {e}"))?;

    let mut out = String::new();
    if let Some(sentences) = json.get(0).and_then(|v| v.as_array()) {
        for seg in sentences {
            if let Some(piece) = seg.get(0).and_then(|v| v.as_str()) {
                out.push_str(piece);
            }
        }
    }
    if out.is_empty() {
        Ok(text.to_string())
    } else {
        Ok(out)
    }
}

/// Translates a single text snippet. Blocked in Private mode to prevent page text egress.
pub fn translate_single_scoped(
    text: &str,
    target_lang: &str,
    is_private: bool,
) -> Result<String, String> {
    if is_private {
        return Err(PRIVATE_TRANSLATION_BLOCKED_ERR.into());
    }
    let trimmed = text.trim();
    if trimmed.is_empty() || target_lang.trim().is_empty() {
        return Ok(text.to_string());
    }
    if let Some(cached) = cache_get(target_lang, trimmed) {
        return Ok(cached);
    }
    let translated = call_google_translate(trimmed, target_lang)?;
    cache_put(target_lang, trimmed, translated.clone());
    Ok(translated)
}

/// Translates a batch of DOM text strings in order, batching up to ~1800 chars per POST request.
/// Blocked in Private mode to prevent page text egress.
pub fn translate_batch_scoped(
    texts: Vec<String>,
    target_lang: &str,
    is_private: bool,
) -> Result<Vec<String>, String> {
    if is_private {
        return Err(PRIVATE_TRANSLATION_BLOCKED_ERR.into());
    }
    if texts.is_empty() || target_lang.trim().is_empty() {
        return Ok(texts);
    }

    let mut results = vec![String::new(); texts.len()];
    let mut pending_indices: Vec<usize> = Vec::new();

    for (idx, text) in texts.iter().enumerate() {
        let trimmed = text.trim();
        if trimmed.len() < 2 {
            results[idx] = text.clone();
            continue;
        }
        if let Some(cached) = cache_get(target_lang, trimmed) {
            results[idx] = cached;
            continue;
        }
        pending_indices.push(idx);
    }

    let mut chunk_indices: Vec<usize> = Vec::new();
    let mut chunk_chars = 0usize;

    let flush_chunk = |indices: &[usize], results: &mut [String]| -> Result<(), String> {
        if indices.is_empty() {
            return Ok(());
        }
        if indices.len() == 1 {
            let i = indices[0];
            let translated = translate_single_scoped(&texts[i], target_lang, is_private)?;
            results[i] = translated;
            return Ok(());
        }

        let joined = indices
            .iter()
            .map(|&i| texts[i].trim())
            .collect::<Vec<_>>()
            .join(BATCH_DELIM);

        let translated_blob = call_google_translate(&joined, target_lang)?;

        if let Some(parts) = split_batch_translation(&translated_blob, indices.len()) {
            for (&i, clean) in indices.iter().zip(parts) {
                cache_put(target_lang, texts[i].trim(), clean.clone());
                results[i] = clean;
            }
        } else {
            let mut failed_count = 0usize;
            let mut last_err: Option<String> = None;
            for &i in indices {
                match translate_single_scoped(&texts[i], target_lang, is_private) {
                    Ok(single) => results[i] = single,
                    Err(err) => {
                        failed_count += 1;
                        last_err = Some(err);
                    }
                }
            }
            if failed_count > 0 {
                return Err(format!(
                    "Batch translation fallback failed for {failed_count}/{} segments: {}",
                    indices.len(),
                    last_err.unwrap_or_else(|| "unknown error".into())
                ));
            }
        }
        Ok(())
    };

    for idx in pending_indices {
        let len = texts[idx].trim().len() + BATCH_DELIM.len();
        if !chunk_indices.is_empty() && chunk_chars + len > BATCH_CHAR_LIMIT {
            flush_chunk(&chunk_indices, &mut results)?;
            chunk_indices.clear();
            chunk_chars = 0;
        }
        chunk_indices.push(idx);
        chunk_chars += len;
    }
    flush_chunk(&chunk_indices, &mut results)?;

    Ok(results)
}
