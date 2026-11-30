//! Real native in-place page & selection translator powered by `ureq` (pure-Rust TLS)
//! with an in-memory translation cache and smart chunk batching.

use serde_json::Value;
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

const MAX_CACHE_ENTRIES: usize = 4000;
const BATCH_CHAR_LIMIT: usize = 1800;
const BATCH_DELIM: &str = "\n⟪AETHER_77⟫\n";

static TRANSLATION_CACHE: LazyLock<Mutex<HashMap<(String, String), String>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn cache_get(lang: &str, text: &str) -> Option<String> {
    TRANSLATION_CACHE
        .lock()
        .ok()?
        .get(&(lang.to_string(), text.to_string()))
        .cloned()
}

fn cache_put(lang: &str, text: &str, translated: String) {
    if let Ok(mut map) = TRANSLATION_CACHE.lock() {
        if map.len() >= MAX_CACHE_ENTRIES {
            map.clear();
        }
        map.insert((lang.to_string(), text.to_string()), translated);
    }
}

fn call_google_translate(text: &str, target_lang: &str) -> Result<String, String> {
    let encoded_q: String = url::form_urlencoded::byte_serialize(text.as_bytes()).collect();
    let encoded_tl: String = url::form_urlencoded::byte_serialize(target_lang.as_bytes()).collect();
    let endpoint = format!(
        "https://translate.googleapis.com/translate_a/single?client=gtx&sl=auto&tl={encoded_tl}&dt=t&q={encoded_q}"
    );

    let response = ureq::get(&endpoint)
        .set("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36")
        .timeout(Duration::from_secs(12))
        .call()
        .map_err(|e| format!("Translation request failed: {e}"))?;

    let json: Value = response
        .into_json()
        .map_err(|e| format!("Invalid translation JSON: {e}"))?;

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

/// Translates a single text snippet with in-memory caching.
pub fn translate_single(text: &str, target_lang: &str) -> Result<String, String> {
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

/// Translates a batch of DOM text strings in order, batching up to ~1800 chars per request.
pub fn translate_batch(texts: Vec<String>, target_lang: &str) -> Result<Vec<String>, String> {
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
        } else {
            pending_indices.push(idx);
        }
    }

    let mut chunk_indices: Vec<usize> = Vec::new();
    let mut chunk_chars = 0usize;

    let flush_chunk = |indices: &[usize], results: &mut [String]| -> Result<(), String> {
        if indices.is_empty() {
            return Ok(());
        }
        if indices.len() == 1 {
            let i = indices[0];
            let translated = translate_single(&texts[i], target_lang)?;
            results[i] = translated;
            return Ok(());
        }

        let joined = indices
            .iter()
            .map(|&i| texts[i].trim())
            .collect::<Vec<_>>()
            .join(BATCH_DELIM);

        let translated_blob = call_google_translate(&joined, target_lang)?;
        let parts: Vec<&str> = translated_blob.split("⟪AETHER_77⟫").collect();

        if parts.len() == indices.len() {
            for (&i, part) in indices.iter().zip(parts.iter()) {
                let clean = part.trim().to_string();
                cache_put(target_lang, texts[i].trim(), clean.clone());
                results[i] = clean;
            }
        } else {
            // Safe fallback if translator altered delimiter count
            for &i in indices {
                let single = translate_single(&texts[i], target_lang)
                    .unwrap_or_else(|_| texts[i].clone());
                results[i] = single;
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

/// Downloads an image URL to the user's Downloads folder (used by right-click "Save Image").
pub fn download_image_to_dir(image_url: &str, download_dir: &Path) -> Result<(PathBuf, u64), String> {
    let resp = ureq::get(image_url)
        .set("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36")
        .timeout(Duration::from_secs(20))
        .call()
        .map_err(|e| format!("Image download failed: {e}"))?;

    let content_type = resp.content_type().to_ascii_lowercase();
    let default_ext = if content_type.contains("png") {
        "png"
    } else if content_type.contains("webp") {
        "webp"
    } else if content_type.contains("gif") {
        "gif"
    } else if content_type.contains("svg") {
        "svg"
    } else {
        "jpg"
    };

    let raw_name = url::Url::parse(image_url)
        .ok()
        .and_then(|u| {
            u.path_segments()
                .and_then(|mut segs| segs.next_back().map(String::from))
        })
        .filter(|s| !s.is_empty() && s.contains('.'))
        .unwrap_or_else(|| format!("aether-image-{}.{default_ext}", aether_core::models::now_millis()));

    let safe_name: String = raw_name
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if (c as u32) < 0x20 => '_',
            other => other,
        })
        .collect();

    let _ = std::fs::create_dir_all(download_dir);
    let mut target = download_dir.join(&safe_name);
    let mut counter = 1u32;
    while target.exists() {
        let stem = Path::new(&safe_name)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("image");
        let ext = Path::new(&safe_name)
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or(default_ext);
        target = download_dir.join(format!("{stem} ({counter}).{ext}"));
        counter += 1;
    }

    let mut bytes = Vec::new();
    resp.into_reader()
        .take(30 * 1024 * 1024)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("Failed reading image bytes: {e}"))?;

    std::fs::write(&target, &bytes).map_err(|e| format!("Failed saving image: {e}"))?;
    Ok((target, bytes.len() as u64))
}
