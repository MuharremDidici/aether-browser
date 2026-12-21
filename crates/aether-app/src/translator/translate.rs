//! Public translation APIs with privacy enforcement, deduplication, caching, and bounded concurrency.

use super::cache::{cache_get, cache_put, PROVIDER_GROUP_GOOGLE};
use super::providers::{
    check_cancelled, translate_chunk_with_fallback, translate_single_with_fallback,
    PROVIDER_GOOGLE_FREE,
};
use super::types::{
    is_translatable_segment, normalize_lang_code, TranslateBatchItem, TranslateBatchResult,
    TranslateError, TranslateErrorCode, TranslateResult,
};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;

const BATCH_CHAR_LIMIT: usize = 2400;
const BATCH_MAX_ITEMS: usize = 40;
const MAX_BATCH_WORKERS: usize = 3;
const MAX_SINGLE_CHARS: usize = 12_000;

const PRIVATE_TRANSLATION_BLOCKED_ERR: &str =
    "External translation is disabled in Private mode to prevent page text from leaving your device.";
const FORGETFUL_TRANSLATION_BLOCKED_ERR: &str =
    "External translation is disabled on Forgetful domains to prevent page text from leaving your device.";

fn check_privacy(is_private: bool, is_forgetful: bool) -> Result<(), TranslateError> {
    if is_private {
        return Err(TranslateError::new(
            TranslateErrorCode::BlockedPrivate,
            PRIVATE_TRANSLATION_BLOCKED_ERR,
        ));
    }
    if is_forgetful {
        return Err(TranslateError::new(
            TranslateErrorCode::BlockedForgetful,
            FORGETFUL_TRANSLATION_BLOCKED_ERR,
        ));
    }
    Ok(())
}

fn cache_key_text(text: &str, format_html: bool) -> String {
    if format_html {
        format!("\0html\0{text}")
    } else {
        text.to_string()
    }
}

fn truncate_to_chars(text: &str, max_chars: usize) -> (String, bool) {
    let mut iter = text.char_indices();
    if let Some((byte_idx, _)) = iter.nth(max_chars) {
        (text[..byte_idx].to_string(), true)
    } else {
        (text.to_string(), false)
    }
}

fn majority_detected_lang(counts: &HashMap<String, usize>) -> Option<String> {
    counts
        .iter()
        .max_by(|(la, ca), (lb, cb)| ca.cmp(cb).then_with(|| lb.cmp(la)))
        .map(|(lang, _)| lang.clone())
}

/// Legacy compatibility helper retained for existing unit tests.
#[cfg_attr(not(test), allow(dead_code))]
pub fn split_batch_translation(blob: &str, expected_count: usize) -> Option<Vec<String>> {
    if expected_count == 0 {
        return Some(Vec::new());
    }
    let exact: Vec<&str> = blob.split("⟪AETHER_77⟫").collect();
    if exact.len() == expected_count {
        return Some(exact.into_iter().map(|s| s.trim().to_string()).collect());
    }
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

/// Translates a single text snippet with structured result metadata and explicit error codes.
/// Strictly blocks egress in Private Mode and on Forgetful Domains.
pub fn translate_single_detailed(
    text: &str,
    source_lang: &str,
    target_lang: &str,
    is_private: bool,
    is_forgetful: bool,
    cancel: Option<&AtomicBool>,
) -> Result<TranslateResult, TranslateError> {
    check_privacy(is_private, is_forgetful)?;
    check_cancelled(cancel)?;
    let norm_sl = normalize_lang_code(source_lang, true)?;
    let norm_tl = normalize_lang_code(target_lang, false)?;
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Ok(TranslateResult {
            translated_text: text.to_string(),
            detected_source_lang: (norm_sl != "auto").then_some(norm_sl),
            target_lang: norm_tl,
            provider: "none".to_string(),
            cached: false,
            truncated: false,
        });
    }
    let (bounded, truncated) = truncate_to_chars(trimmed, MAX_SINGLE_CHARS);
    let key_text = cache_key_text(&bounded, false);
    if let Some((cached_text, cached_det)) = cache_get(PROVIDER_GROUP_GOOGLE, &norm_sl, &norm_tl, &key_text) {
        return Ok(TranslateResult {
            translated_text: cached_text,
            detected_source_lang: cached_det,
            target_lang: norm_tl,
            provider: PROVIDER_GOOGLE_FREE.to_string(),
            cached: true,
            truncated,
        });
    }
    let outcome = translate_single_with_fallback(&bounded, &norm_sl, &norm_tl, false, cancel)?;
    let first = outcome.items.into_iter().next().ok_or_else(|| {
        TranslateError::new(
            TranslateErrorCode::ParseError,
            "Translation provider returned no result.",
        )
    })?;
    cache_put(
        outcome.provider_group,
        &norm_sl,
        &norm_tl,
        &key_text,
        first.text.clone(),
        first.detected_source_lang.clone(),
    );
    Ok(TranslateResult {
        translated_text: first.text,
        detected_source_lang: first.detected_source_lang,
        target_lang: norm_tl,
        provider: outcome.provider.to_string(),
        cached: false,
        truncated,
    })
}

/// Translates a batch of segments using native repeated-`q` arrays, intra-batch deduplication,
/// LRU caching, and bounded concurrent chunk workers while preserving partial successes.
pub fn translate_batch_detailed(
    texts: Vec<String>,
    source_lang: &str,
    target_lang: &str,
    is_private: bool,
    is_forgetful: bool,
    format_html: bool,
    cancel: Option<&AtomicBool>,
) -> Result<TranslateBatchResult, TranslateError> {
    check_privacy(is_private, is_forgetful)?;
    check_cancelled(cancel)?;
    let norm_sl = normalize_lang_code(source_lang, true)?;
    let norm_tl = normalize_lang_code(target_lang, false)?;

    let mut items: Vec<TranslateBatchItem> = texts
        .iter()
        .map(|orig| TranslateBatchItem {
            translated_text: orig.clone(),
            detected_source_lang: None,
            ok: false,
            error: None,
        })
        .collect();

    if texts.is_empty() {
        return Ok(TranslateBatchResult {
            items,
            detected_source_lang: (norm_sl != "auto").then_some(norm_sl),
            provider: PROVIDER_GOOGLE_FREE.to_string(),
            translated_count: 0,
            failed_count: 0,
            skipped_count: 0,
            first_error: None,
        });
    }

    let mut unique_indices: HashMap<String, Vec<usize>> = HashMap::new();
    let mut unique_order: Vec<String> = Vec::new();
    let mut skipped_count = 0usize;
    let mut translated_count = 0usize;
    let mut lang_counts: HashMap<String, usize> = HashMap::new();

    for (idx, raw) in texts.iter().enumerate() {
        let trimmed = raw.trim();
        if !format_html && !is_translatable_segment(trimmed) {
            items[idx].ok = true;
            skipped_count += 1;
            continue;
        }
        if format_html && trimmed.is_empty() {
            items[idx].ok = true;
            skipped_count += 1;
            continue;
        }
        let key_text = cache_key_text(trimmed, format_html);
        if let Some((cached_text, cached_det)) =
            cache_get(PROVIDER_GROUP_GOOGLE, &norm_sl, &norm_tl, &key_text)
        {
            if let Some(ref det) = cached_det {
                *lang_counts.entry(det.clone()).or_insert(0) += 1;
            }
            items[idx] = TranslateBatchItem {
                translated_text: cached_text,
                detected_source_lang: cached_det,
                ok: true,
                error: None,
            };
            translated_count += 1;
            continue;
        }
        unique_indices
            .entry(trimmed.to_string())
            .and_modify(|v| v.push(idx))
            .or_insert_with(|| {
                unique_order.push(trimmed.to_string());
                vec![idx]
            });
    }

    // Pack deduplicated strings into bounded POST chunks.
    let mut chunks: Vec<Vec<usize>> = Vec::new();
    let mut current: Vec<usize> = Vec::new();
    let mut current_chars = 0usize;
    for (u_idx, text) in unique_order.iter().enumerate() {
        let len = text.chars().count();
        if !current.is_empty()
            && (current.len() >= BATCH_MAX_ITEMS || current_chars + len > BATCH_CHAR_LIMIT)
        {
            chunks.push(std::mem::take(&mut current));
            current_chars = 0;
        }
        current.push(u_idx);
        current_chars += len;
    }
    if !current.is_empty() {
        chunks.push(current);
    }

    let next_chunk = AtomicUsize::new(0);
    let chunk_results: Mutex<Vec<(Vec<usize>, Result<super::providers::ProviderOutcome, TranslateError>)>> =
        Mutex::new(Vec::with_capacity(chunks.len()));

    let worker_count = chunks.len().min(MAX_BATCH_WORKERS).max(1);
    std::thread::scope(|scope| {
        for _ in 0..worker_count {
            scope.spawn(|| loop {
                if cancel.is_some_and(|c| c.load(Ordering::Acquire)) {
                    break;
                }
                let ci = next_chunk.fetch_add(1, Ordering::AcqRel);
                if ci >= chunks.len() {
                    break;
                }
                let u_list = &chunks[ci];
                let refs: Vec<&str> = u_list.iter().map(|&ui| unique_order[ui].as_str()).collect();
                let res = translate_chunk_with_fallback(
                    &refs,
                    &norm_sl,
                    &norm_tl,
                    format_html,
                    cancel,
                );
                if let Ok(mut guard) = chunk_results.lock() {
                    guard.push((u_list.clone(), res));
                }
            });
        }
    });

    if !chunks.is_empty() && cancel.is_some_and(|c| c.load(Ordering::Acquire)) {
        return Err(TranslateError::new(
            TranslateErrorCode::Cancelled,
            "Translation cancelled.",
        ));
    }

    let mut failed_count = 0usize;
    let mut first_error: Option<TranslateError> = None;
    let mut provider_used: &'static str = PROVIDER_GOOGLE_FREE;

    let completed = chunk_results
        .into_inner()
        .unwrap_or_else(|e| e.into_inner());
    for (u_list, res) in completed {
        match res {
            Ok(outcome) => {
                provider_used = outcome.provider;
                for (ui, item_out) in u_list.into_iter().zip(outcome.items.into_iter()) {
                    let src_text = &unique_order[ui];
                    let key_text = cache_key_text(src_text, format_html);
                    cache_put(
                        outcome.provider_group,
                        &norm_sl,
                        &norm_tl,
                        &key_text,
                        item_out.text.clone(),
                        item_out.detected_source_lang.clone(),
                    );
                    if let Some(ref det) = item_out.detected_source_lang {
                        *lang_counts.entry(det.clone()).or_insert(0) += 1;
                    }
                    if let Some(orig_positions) = unique_indices.get(src_text) {
                        for &pos in orig_positions {
                            items[pos] = TranslateBatchItem {
                                translated_text: item_out.text.clone(),
                                detected_source_lang: item_out.detected_source_lang.clone(),
                                ok: true,
                                error: None,
                            };
                            translated_count += 1;
                        }
                    }
                }
            }
            Err(err) => {
                if first_error.is_none() {
                    first_error = Some(err.clone());
                }
                for ui in u_list {
                    let src_text = &unique_order[ui];
                    if let Some(orig_positions) = unique_indices.get(src_text) {
                        for &pos in orig_positions {
                            items[pos].ok = false;
                            items[pos].error = Some(err.clone());
                            failed_count += 1;
                        }
                    }
                }
            }
        }
    }

    let detected_source_lang =
        majority_detected_lang(&lang_counts).or_else(|| (norm_sl != "auto").then_some(norm_sl));

    Ok(TranslateBatchResult {
        items,
        detected_source_lang,
        provider: provider_used.to_string(),
        translated_count,
        failed_count,
        skipped_count,
        first_error,
    })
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
    if text.trim().is_empty() || target_lang.trim().is_empty() {
        return Ok(text.to_string());
    }
    translate_single_detailed(text, "auto", target_lang, false, false, None)
        .map(|res| res.translated_text)
        .map_err(|err| err.message)
}

/// Translates a batch of DOM text strings in order. Blocked in Private mode to prevent page text egress.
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
    let batch = translate_batch_detailed(texts, "auto", target_lang, false, false, false, None)
        .map_err(|err| err.message)?;
    if batch.translated_count == 0 && batch.failed_count > 0 {
        let msg = batch
            .first_error
            .map(|e| e.message)
            .unwrap_or_else(|| "Translation batch failed".to_string());
        return Err(msg);
    }
    Ok(batch
        .items
        .into_iter()
        .map(|item| item.translated_text)
        .collect())
}
