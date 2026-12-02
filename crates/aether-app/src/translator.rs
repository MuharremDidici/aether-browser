//! Real native in-place page & selection translator, hardened image downloader,
//! and privacy-first AI Assistant proxy (Ollama / OpenAI / Anthropic BYOK)
//! powered by `ureq` (pure-Rust TLS).

use crate::limiter;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::Read;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, OnceLock};
use std::time::Duration;

const MAX_CACHE_ENTRIES: usize = 4000;
const BATCH_CHAR_LIMIT: usize = 1800;
const BATCH_DELIM: &str = "\n⟪AETHER_77⟫\n";
const MAX_IMAGE_BYTES: u64 = 30 * 1024 * 1024;
const MAX_AI_RESPONSE_BYTES: u64 = 1024 * 1024;

static CACHE_CLOCK: AtomicU64 = AtomicU64::new(1);

type TranslationCacheMap = HashMap<(String, String), (String, u64)>;

// Maps (target_lang, source_text) -> (translated_text, last_used_tick) for LRU half-eviction
static TRANSLATION_CACHE: LazyLock<Mutex<TranslationCacheMap>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn cache_get(lang: &str, text: &str) -> Option<String> {
    let mut map = TRANSLATION_CACHE.lock().ok()?;
    let entry = map.get_mut(&(lang.to_string(), text.to_string()))?;
    entry.1 = CACHE_CLOCK.fetch_add(1, Ordering::Relaxed);
    Some(entry.0.clone())
}

fn cache_put(lang: &str, text: &str, translated: String) {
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

fn translate_agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(6))
            .timeout_read(Duration::from_secs(12))
            .timeout_write(Duration::from_secs(6))
            .timeout(Duration::from_secs(12))
            .build()
    })
}

fn image_download_agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        ureq::AgentBuilder::new()
            .redirects(0)
            .timeout_connect(Duration::from_secs(8))
            .timeout_read(Duration::from_secs(20))
            .timeout(Duration::from_secs(20))
            .build()
    })
}

fn ai_agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(8))
            .timeout_read(Duration::from_secs(25))
            .timeout_write(Duration::from_secs(8))
            .timeout(Duration::from_secs(25))
            .build()
    })
}

/// Sends text via POST form body (avoids 414 URI Too Long and URL/proxy query logging).
fn call_google_translate(text: &str, target_lang: &str) -> Result<String, String> {
    let encoded_tl: String = url::form_urlencoded::byte_serialize(target_lang.as_bytes()).collect();
    let endpoint = format!(
        "https://translate.googleapis.com/translate_a/single?client=gtx&sl=auto&tl={encoded_tl}&dt=t"
    );

    let response = translate_agent()
        .post(&endpoint)
        .set(
            "User-Agent",
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36",
        )
        .send_form(&[("q", text)])
        .map_err(|e| format!("Translation request failed: {e}"))?;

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

/// Translates a single text snippet. Skips the shared in-memory cache when `is_private` is true.
pub fn translate_single_scoped(
    text: &str,
    target_lang: &str,
    is_private: bool,
) -> Result<String, String> {
    let trimmed = text.trim();
    if trimmed.is_empty() || target_lang.trim().is_empty() {
        return Ok(text.to_string());
    }
    if !is_private {
        if let Some(cached) = cache_get(target_lang, trimmed) {
            return Ok(cached);
        }
    }
    let translated = call_google_translate(trimmed, target_lang)?;
    if !is_private {
        cache_put(target_lang, trimmed, translated.clone());
    }
    Ok(translated)
}

/// Translates a batch of DOM text strings in order, batching up to ~1800 chars per POST request.
/// Skips the shared cache completely when `is_private` is true.
pub fn translate_batch_scoped(
    texts: Vec<String>,
    target_lang: &str,
    is_private: bool,
) -> Result<Vec<String>, String> {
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
        if !is_private {
            if let Some(cached) = cache_get(target_lang, trimmed) {
                results[idx] = cached;
                continue;
            }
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
        let parts: Vec<&str> = translated_blob.split("⟪AETHER_77⟫").collect();

        if parts.len() == indices.len() {
            for (&i, part) in indices.iter().zip(parts.iter()) {
                let clean = part.trim().to_string();
                if !is_private {
                    cache_put(target_lang, texts[i].trim(), clean.clone());
                }
                results[i] = clean;
            }
        } else {
            for &i in indices {
                let single = translate_single_scoped(&texts[i], target_lang, is_private)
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

fn is_forbidden_ssrf_v4(ip: Ipv4Addr) -> bool {
    let oct = ip.octets();
    ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_unspecified()
        || ip.is_broadcast()
        || ip.is_multicast()
        // Carrier-grade NAT 100.64.0.0/10
        || (oct[0] == 100 && (oct[1] & 0xC0) == 64)
}

fn is_forbidden_ssrf_v6(ip: Ipv6Addr) -> bool {
    if let Some(v4) = ip.to_ipv4_mapped() {
        return is_forbidden_ssrf_v4(v4);
    }
    let seg0 = ip.segments()[0];
    ip.is_loopback()
        || ip.is_unspecified()
        || ip.is_multicast()
        // Unique local fc00::/7
        || (seg0 & 0xFE00) == 0xFC00
        // Link-local fe80::/10
        || (seg0 & 0xFFC0) == 0xFE80
}

pub fn is_forbidden_ssrf_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_forbidden_ssrf_v4(v4),
        IpAddr::V6(v6) => is_forbidden_ssrf_v6(v6),
    }
}

fn validate_public_http_url(raw_url: &str) -> Result<url::Url, String> {
    let parsed = url::Url::parse(raw_url).map_err(|_| "Invalid URL".to_string())?;
    let scheme = parsed.scheme();
    if scheme != "http" && scheme != "https" {
        return Err(format!("Blocked non-HTTP(S) URL scheme: {scheme}"));
    }
    let host = parsed
        .host_str()
        .ok_or_else(|| "URL missing host".to_string())?;
    let host_lower = host.to_ascii_lowercase();
    if host_lower == "localhost"
        || host_lower.ends_with(".localhost")
        || host_lower.ends_with(".local")
    {
        return Err("Blocked private/local host".into());
    }

    let port = parsed.port_or_known_default().unwrap_or(443);
    let addrs = (host, port)
        .to_socket_addrs()
        .map_err(|e| format!("DNS resolution failed: {e}"))?;
    let mut resolved_any = false;
    for sock in addrs {
        resolved_any = true;
        if is_forbidden_ssrf_ip(sock.ip()) {
            return Err("Blocked private/loopback/link-local destination IP".into());
        }
    }
    if !resolved_any {
        return Err("Host resolved to no IP addresses".into());
    }
    Ok(parsed)
}

const SAFE_RASTER_EXTS: &[&str] = &["png", "jpg", "jpeg", "webp", "gif", "avif", "bmp", "ico"];

fn safe_raster_ext_for_content_type(content_type: &str) -> Option<&'static str> {
    let ct = content_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    match ct.as_str() {
        "image/png" => Some("png"),
        "image/jpeg" | "image/jpg" => Some("jpg"),
        "image/webp" => Some("webp"),
        "image/gif" => Some("gif"),
        "image/avif" => Some("avif"),
        "image/bmp" => Some("bmp"),
        "image/x-icon" | "image/vnd.microsoft.icon" => Some("ico"),
        _ => None, // Explicitly rejects image/svg+xml and all non-image types
    }
}

fn force_safe_image_filename(raw_name: &str, default_ext: &str) -> String {
    let safe_base = limiter::sanitize_filename(raw_name);
    let existing_ext = Path::new(&safe_base)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase());
    if let Some(ext) = existing_ext {
        if SAFE_RASTER_EXTS.contains(&ext.as_str()) {
            return safe_base;
        }
    }
    let stem = Path::new(&safe_base)
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("aether-image");
    format!("{stem}.{default_ext}")
}

/// Downloads an image URL to the user's Downloads folder with hop-by-hop SSRF protection
/// (`redirects(0)` + pre-hop validation), strict raster `image/*` validation (blocks SVG/executables),
/// hardened filename sanitization, and Windows MOTW.
pub fn download_image_to_dir(
    image_url: &str,
    download_dir: &Path,
) -> Result<(PathBuf, u64), String> {
    const MAX_REDIRECTS: usize = 5;
    let agent = image_download_agent();

    let mut current_url = validate_public_http_url(image_url)?;
    let mut final_resp = None;

    for _hop in 0..=MAX_REDIRECTS {
        let resp = match agent
            .get(current_url.as_str())
            .set(
                "User-Agent",
                "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36",
            )
            .call()
        {
            Ok(r) => r,
            Err(ureq::Error::Status(code, _)) => {
                return Err(format!("Image download failed with HTTP {code}"));
            }
            Err(e) => return Err(format!("Image download failed: {e}")),
        };

        let status = resp.status();
        if matches!(status, 301 | 302 | 303 | 307 | 308) {
            let loc = resp
                .header("Location")
                .ok_or_else(|| "Redirect missing Location header".to_string())?;
            let next_url = current_url
                .join(loc)
                .map_err(|_| "Invalid redirect Location URL".to_string())?;
            // Validate destination IP/host BEFORE making the redirected HTTP request
            current_url = validate_public_http_url(next_url.as_str())?;
            continue;
        }

        final_resp = Some(resp);
        break;
    }

    let resp = final_resp.ok_or_else(|| "Too many image redirects".to_string())?;

    let content_type = resp.content_type().to_ascii_lowercase();
    let Some(default_ext) = safe_raster_ext_for_content_type(&content_type) else {
        return Err(format!(
            "Refused unsafe or non-raster image Content-Type: {}",
            if content_type.is_empty() {
                "unknown"
            } else {
                &content_type
            }
        ));
    };

    let raw_name = current_url
        .path_segments()
        .and_then(|mut segs| segs.next_back().map(String::from))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            format!(
                "aether-image-{}.{default_ext}",
                aether_core::models::now_millis()
            )
        });

    let safe_name = force_safe_image_filename(&raw_name, default_ext);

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
        .take(MAX_IMAGE_BYTES)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("Failed reading image bytes: {e}"))?;

    std::fs::write(&target, &bytes).map_err(|e| format!("Failed saving image: {e}"))?;
    limiter::write_motw(&target, current_url.as_str());
    Ok((target, bytes.len() as u64))
}

/// Privacy-first AI Assistant proxy supporting local Ollama and BYOK OpenAI-compatible / Anthropic endpoints.
/// Enforces strict 25s timeout and 1 MB response cap.
pub fn ai_chat_sync(
    provider: &str,
    endpoint: &str,
    model: &str,
    api_key: &str,
    messages: &[(String, String)],
) -> Result<String, String> {
    if messages.is_empty() {
        return Err("No messages provided".into());
    }

    let prov = provider.trim().to_ascii_lowercase();
    let trimmed_ep = endpoint.trim().trim_end_matches('/');

    let (url, req, body) = match prov.as_str() {
        "ollama" => {
            let base = if trimmed_ep.is_empty() {
                "http://127.0.0.1:11434"
            } else {
                trimmed_ep
            };
            let parsed = url::Url::parse(base).map_err(|_| "Invalid Ollama endpoint".to_string())?;
            if parsed.scheme() != "http" && parsed.scheme() != "https" {
                return Err("Ollama endpoint must use http or https".into());
            }
            let target = if base.ends_with("/api/chat") {
                base.to_string()
            } else {
                format!("{base}/api/chat")
            };
            let msg_json: Vec<Value> = messages
                .iter()
                .map(|(r, c)| json!({ "role": r, "content": c }))
                .collect();
            let req = ai_agent()
                .post(&target)
                .set("Content-Type", "application/json");
            let body = json!({
                "model": if model.trim().is_empty() { "llama3.2" } else { model.trim() },
                "messages": msg_json,
                "stream": false,
            });
            (target, req, body)
        }
        "anthropic" => {
            let target = if trimmed_ep.is_empty() {
                "https://api.anthropic.com/v1/messages".to_string()
            } else if trimmed_ep.ends_with("/v1/messages") {
                trimmed_ep.to_string()
            } else {
                format!("{trimmed_ep}/v1/messages")
            };
            if !target.starts_with("https://") {
                return Err("Anthropic endpoint must use https://".into());
            }
            if api_key.trim().is_empty() {
                return Err("Anthropic API key is required".into());
            }
            let mut system_parts = Vec::new();
            let mut conv_msgs = Vec::new();
            for (r, c) in messages {
                if r == "system" {
                    system_parts.push(c.as_str());
                } else {
                    conv_msgs.push(json!({ "role": r, "content": c }));
                }
            }
            let req = ai_agent()
                .post(&target)
                .set("Content-Type", "application/json")
                .set("x-api-key", api_key.trim())
                .set("anthropic-version", "2023-06-01");
            let mut body = json!({
                "model": if model.trim().is_empty() { "claude-3-5-sonnet-latest" } else { model.trim() },
                "max_tokens": 1024,
                "messages": conv_msgs,
            });
            if !system_parts.is_empty() {
                body["system"] = json!(system_parts.join("\n"));
            }
            (target, req, body)
        }
        _ => {
            // OpenAI or custom OpenAI-compatible endpoint
            let target = if trimmed_ep.is_empty() {
                "https://api.openai.com/v1/chat/completions".to_string()
            } else if trimmed_ep.ends_with("/chat/completions") {
                trimmed_ep.to_string()
            } else {
                format!("{trimmed_ep}/v1/chat/completions")
            };
            let parsed = url::Url::parse(&target).map_err(|_| "Invalid AI endpoint".to_string())?;
            let is_local = matches!(
                parsed.host_str().map(|h| h.to_ascii_lowercase()).as_deref(),
                Some("localhost" | "127.0.0.1" | "::1" | "[::1]")
            );
            if parsed.scheme() != "https" && !(parsed.scheme() == "http" && is_local) {
                return Err("Remote AI endpoints must use https://".into());
            }
            let mut req = ai_agent()
                .post(&target)
                .set("Content-Type", "application/json");
            if !api_key.trim().is_empty() {
                req = req.set("Authorization", &format!("Bearer {}", api_key.trim()));
            }
            let msg_json: Vec<Value> = messages
                .iter()
                .map(|(r, c)| json!({ "role": r, "content": c }))
                .collect();
            let body = json!({
                "model": if model.trim().is_empty() { "gpt-4o-mini" } else { model.trim() },
                "messages": msg_json,
                "stream": false,
            });
            (target, req, body)
        }
    };

    let response = req
        .send_json(body)
        .map_err(|e| format!("AI request to {url} failed: {e}"))?;

    let mut raw = String::new();
    response
        .into_reader()
        .take(MAX_AI_RESPONSE_BYTES)
        .read_to_string(&mut raw)
        .map_err(|e| format!("Failed reading AI response: {e}"))?;

    let parsed: Value =
        serde_json::from_str(&raw).map_err(|e| format!("Invalid AI response JSON: {e}"))?;

    // Extract assistant reply across Ollama, OpenAI, and Anthropic response formats
    if let Some(text) = parsed
        .get("message")
        .and_then(|m| m.get("content"))
        .and_then(|v| v.as_str())
    {
        return Ok(text.to_string());
    }
    if let Some(text) = parsed
        .get("choices")
        .and_then(|c| c.get(0))
        .and_then(|c| c.get("message"))
        .and_then(|m| m.get("content"))
        .and_then(|v| v.as_str())
    {
        return Ok(text.to_string());
    }
    if let Some(text) = parsed
        .get("content")
        .and_then(|arr| arr.get(0))
        .and_then(|blk| blk.get("text"))
        .and_then(|v| v.as_str())
    {
        return Ok(text.to_string());
    }

    Err("AI response did not contain assistant text".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_svg_and_forces_safe_raster_extension() {
        assert_eq!(safe_raster_ext_for_content_type("image/png; charset=utf-8"), Some("png"));
        assert_eq!(safe_raster_ext_for_content_type("image/jpeg"), Some("jpg"));
        assert_eq!(safe_raster_ext_for_content_type("image/svg+xml"), None);
        assert_eq!(safe_raster_ext_for_content_type("text/html"), None);

        assert_eq!(force_safe_image_filename("dropper.exe", "png"), "dropper.png");
        assert_eq!(force_safe_image_filename("payload.svg", "webp"), "payload.webp");
        assert_eq!(force_safe_image_filename("photo.jpg", "png"), "photo.jpg");
    }

    #[test]
    fn blocks_ssrf_loopback_and_private_ips() {
        assert!(validate_public_http_url("http://127.0.0.1:11434/api").is_err());
        assert!(validate_public_http_url("http://localhost:8080/a.png").is_err());
        assert!(validate_public_http_url("http://169.254.169.254/latest/meta-data/").is_err());
        assert!(validate_public_http_url("file:///C:/Windows/win.ini").is_err());
    }

    #[test]
    fn reuses_persistent_ureq_agents_across_calls() {
        assert!(std::ptr::eq(translate_agent(), translate_agent()));
        assert!(std::ptr::eq(image_download_agent(), image_download_agent()));
        assert!(std::ptr::eq(ai_agent(), ai_agent()));
    }
}
