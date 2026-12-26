//! Multi-provider translation HTTP client with native batching, retries, and SSRF-safe agents.

use super::cache::{PROVIDER_GROUP_GOOGLE, PROVIDER_GROUP_MYMEMORY};
use super::net::{active_translate_agent_and_proxy_flag, apply_no_lan_header_for_mode};
use super::types::{TranslateError, TranslateErrorCode};
use serde_json::Value;
use std::io::Read;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const CLIENTS5_ENDPOINT: &str = "https://clients5.google.com/translate_a/t";
const MIRROR_ENDPOINT: &str = "https://translate.googleapis.com/translate_a/t";
const GTX_ENDPOINT: &str = "https://translate.googleapis.com/translate_a/single";
const MYMEMORY_ENDPOINT: &str = "https://api.mymemory.translated.net/get";

const TRANSLATE_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36";
const MAX_SINGLE_RESPONSE_BYTES: u64 = 512 * 1024;
const MAX_BATCH_RESPONSE_BYTES: u64 = 1024 * 1024;
const MAX_MYMEMORY_CHARS: usize = 500;
const MAX_RETRIES: usize = 2;

pub(super) const PROVIDER_GOOGLE_FREE: &str = "google-free";
pub(super) const PROVIDER_GOOGLE_MIRROR: &str = "google-mirror";
pub(super) const PROVIDER_GOOGLE_GTX: &str = "google-gtx";
pub(super) const PROVIDER_MYMEMORY: &str = "mymemory";

pub(super) struct ProviderItem {
    pub text: String,
    pub detected_source_lang: Option<String>,
}

pub(super) struct ProviderOutcome {
    pub items: Vec<ProviderItem>,
    pub provider: &'static str,
    pub provider_group: &'static str,
}

fn sanitize_url_for_translate_error(raw_url: &str) -> String {
    if let Ok(mut parsed) = url::Url::parse(raw_url.trim()) {
        let _ = parsed.set_username("");
        let _ = parsed.set_password(None);
        parsed.set_query(None);
        parsed.set_fragment(None);
        return parsed.to_string();
    }
    raw_url.split(['?', '#']).next().unwrap_or("").to_string()
}

/// Maps a `ureq::Error` into a dedicated [`TranslateError`] without leaking query strings or raw HTML.
pub(crate) fn format_translate_ureq_error(url: &str, err: ureq::Error) -> TranslateError {
    let safe_url = sanitize_url_for_translate_error(url);
    match err {
        ureq::Error::Status(code, resp) => {
            let reason = resp.status_text().to_string();
            match code {
                301 | 302 | 303 | 307 | 308 => TranslateError::new(
                    TranslateErrorCode::RateLimited,
                    format!(
                        "Translation provider redirected request ({safe_url}, HTTP {code}); possible rate limit or challenge."
                    ),
                ),
                429 => TranslateError::new(
                    TranslateErrorCode::RateLimited,
                    format!("Translation rate limit reached ({safe_url}, HTTP 429)."),
                ),
                408 | 504 => TranslateError::new(
                    TranslateErrorCode::Timeout,
                    format!("Translation request timed out ({safe_url}, HTTP {code})."),
                ),
                413 | 414 => TranslateError::new(
                    TranslateErrorCode::TooLarge,
                    format!("Translation payload too large ({safe_url}, HTTP {code})."),
                ),
                500..=599 => TranslateError::new(
                    TranslateErrorCode::Network,
                    format!("Translation service unavailable ({safe_url}, HTTP {code} {reason})."),
                ),
                _ => TranslateError::new(
                    TranslateErrorCode::Unknown,
                    format!("Translation request rejected ({safe_url}, HTTP {code} {reason})."),
                ),
            }
        }
        ureq::Error::Transport(t) => {
            let msg = t.to_string();
            let lower = msg.to_ascii_lowercase();
            if lower.contains("timed out") || lower.contains("timeout") {
                TranslateError::new(
                    TranslateErrorCode::Timeout,
                    format!("Translation request timed out ({safe_url})."),
                )
            } else {
                TranslateError::new(
                    TranslateErrorCode::Network,
                    format!("Translation network error ({safe_url}): {msg}"),
                )
            }
        }
    }
}

pub(super) fn check_cancelled(cancel: Option<&AtomicBool>) -> Result<(), TranslateError> {
    if cancel.is_some_and(|c| c.load(Ordering::Acquire)) {
        Err(TranslateError::new(
            TranslateErrorCode::Cancelled,
            "Translation cancelled.",
        ))
    } else {
        Ok(())
    }
}

fn sleep_cancellable(
    duration: Duration,
    cancel: Option<&AtomicBool>,
) -> Result<(), TranslateError> {
    let step = Duration::from_millis(25);
    let mut elapsed = Duration::ZERO;
    while elapsed < duration {
        check_cancelled(cancel)?;
        let chunk = step.min(duration - elapsed);
        std::thread::sleep(chunk);
        elapsed += chunk;
    }
    check_cancelled(cancel)
}

fn with_retry<T, F>(cancel: Option<&AtomicBool>, mut op: F) -> Result<T, TranslateError>
where
    F: FnMut() -> Result<T, TranslateError>,
{
    let mut attempt = 0usize;
    loop {
        check_cancelled(cancel)?;
        match op() {
            Ok(v) => return Ok(v),
            Err(err) => {
                if attempt >= MAX_RETRIES || !err.code.is_retryable() {
                    return Err(err);
                }
                let base_ms = if attempt == 0 { 250u64 } else { 700u64 };
                let jitter_ms = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| (d.subsec_nanos() % 120) as u64)
                    .unwrap_or(0);
                attempt += 1;
                sleep_cancellable(Duration::from_millis(base_ms + jitter_ms), cancel)?;
            }
        }
    }
}

fn encode_lang(code: &str) -> String {
    url::form_urlencoded::byte_serialize(code.as_bytes()).collect()
}

pub(crate) fn encode_repeated_q_form(items: &[&str]) -> String {
    let mut ser = url::form_urlencoded::Serializer::new(String::new());
    for item in items {
        ser.append_pair("q", item);
    }
    ser.finish()
}

fn read_bounded_body(resp: ureq::Response, max_bytes: u64) -> Result<String, TranslateError> {
    let mut body = String::new();
    resp.into_reader()
        .take(max_bytes)
        .read_to_string(&mut body)
        .map_err(|e| {
            TranslateError::new(
                TranslateErrorCode::Network,
                format!("Failed reading translation response: {e}"),
            )
        })?;
    Ok(body)
}

fn clean_detected_lang(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.eq_ignore_ascii_case("auto")
        || trimmed.eq_ignore_ascii_case("unknown")
        || trimmed.eq_ignore_ascii_case("und")
    {
        None
    } else {
        Some(trimmed.to_string())
    }
}

/// Parses `translate_a/t?client=dict-chrome-ex` JSON responses for BOTH:
/// - `sl=auto`: `[["translated", "en"], ...]`
/// - explicit `sl`: `["translated", ...]`
///   and validates exact element count alignment.
pub(crate) fn parse_clients5_response(
    body: &str,
    expected_len: usize,
) -> Result<Vec<(String, Option<String>)>, TranslateError> {
    if expected_len == 0 {
        return Ok(Vec::new());
    }
    let trimmed = body.trim();
    if trimmed.starts_with('<') {
        return Err(TranslateError::new(
            TranslateErrorCode::RateLimited,
            "Translation provider returned an HTML challenge page.",
        ));
    }
    let val: Value = serde_json::from_str(trimmed).map_err(|e| {
        TranslateError::new(
            TranslateErrorCode::ParseError,
            format!("Invalid translation JSON: {e}"),
        )
    })?;
    let arr = val.as_array().ok_or_else(|| {
        TranslateError::new(
            TranslateErrorCode::ParseError,
            "Expected JSON array from translation provider.",
        )
    })?;
    if arr.len() != expected_len {
        return Err(TranslateError::new(
            TranslateErrorCode::ParseError,
            format!(
                "Translation item count mismatch (expected {expected_len}, got {})",
                arr.len()
            ),
        ));
    }
    let mut out = Vec::with_capacity(arr.len());
    for entry in arr {
        match entry {
            Value::Array(pair) => {
                let text = pair.first().and_then(Value::as_str).ok_or_else(|| {
                    TranslateError::new(
                        TranslateErrorCode::ParseError,
                        "Malformed translation array element.",
                    )
                })?;
                let detected = pair
                    .get(1)
                    .and_then(Value::as_str)
                    .and_then(clean_detected_lang);
                out.push((text.to_string(), detected));
            }
            Value::String(text) => {
                out.push((text.clone(), None));
            }
            _ => {
                return Err(TranslateError::new(
                    TranslateErrorCode::ParseError,
                    "Unexpected translation entry type.",
                ));
            }
        }
    }
    Ok(out)
}

/// Parses `translate_a/single?client=gtx&dt=t&dt=ld` response and extracts `json[2]` detected language.
pub(crate) fn parse_gtx_single_response(
    body: &str,
) -> Result<(String, Option<String>), TranslateError> {
    let trimmed = body.trim();
    if trimmed.starts_with('<') {
        return Err(TranslateError::new(
            TranslateErrorCode::RateLimited,
            "Translation provider returned an HTML challenge page.",
        ));
    }
    let json: Value = serde_json::from_str(trimmed).map_err(|e| {
        TranslateError::new(
            TranslateErrorCode::ParseError,
            format!("Invalid translation JSON: {e}"),
        )
    })?;
    let mut out = String::new();
    if let Some(sentences) = json.get(0).and_then(Value::as_array) {
        for seg in sentences {
            if let Some(piece) = seg.get(0).and_then(Value::as_str) {
                out.push_str(piece);
            }
        }
    }
    if out.is_empty() {
        return Err(TranslateError::new(
            TranslateErrorCode::ParseError,
            "Translation provider returned empty text.",
        ));
    }
    let detected = json
        .get(2)
        .and_then(Value::as_str)
        .and_then(clean_detected_lang);
    Ok((out, detected))
}

/// Parses MyMemory JSON response, enforcing `responseStatus == 200` and `!quotaFinished`.
pub(crate) fn parse_mymemory_response(
    body: &str,
) -> Result<(String, Option<String>), TranslateError> {
    let trimmed = body.trim();
    if trimmed.starts_with('<') {
        return Err(TranslateError::new(
            TranslateErrorCode::RateLimited,
            "Fallback translation provider returned an HTML challenge page.",
        ));
    }
    let json: Value = serde_json::from_str(trimmed).map_err(|e| {
        TranslateError::new(
            TranslateErrorCode::ParseError,
            format!("Invalid MyMemory JSON: {e}"),
        )
    })?;
    if json
        .get("quotaFinished")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        return Err(TranslateError::new(
            TranslateErrorCode::RateLimited,
            "MyMemory fallback daily quota exhausted.",
        ));
    }
    let status_num = json.get("responseStatus").and_then(|v| {
        v.as_u64()
            .or_else(|| v.as_str().and_then(|s| s.trim().parse::<u64>().ok()))
    });
    if status_num != Some(200) {
        let code = if status_num == Some(429) {
            TranslateErrorCode::RateLimited
        } else {
            TranslateErrorCode::Network
        };
        return Err(TranslateError::new(
            code,
            format!(
                "MyMemory translation failed (status={}).",
                status_num.unwrap_or(0)
            ),
        ));
    }
    let data = json.get("responseData").ok_or_else(|| {
        TranslateError::new(
            TranslateErrorCode::ParseError,
            "MyMemory response missing responseData.",
        )
    })?;
    let translated = data
        .get("translatedText")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    if translated.is_empty() {
        return Err(TranslateError::new(
            TranslateErrorCode::ParseError,
            "MyMemory returned empty translation.",
        ));
    }
    let detected = data
        .get("detectedLanguage")
        .and_then(Value::as_str)
        .and_then(clean_detected_lang);
    Ok((translated, detected))
}

fn call_dict_chrome_batch(
    base_url: &str,
    items: &[&str],
    source_lang: &str,
    target_lang: &str,
    format_html: bool,
) -> Result<Vec<(String, Option<String>)>, TranslateError> {
    let encoded_sl = encode_lang(source_lang);
    let encoded_tl = encode_lang(target_lang);
    let mut endpoint = format!("{base_url}?client=dict-chrome-ex&sl={encoded_sl}&tl={encoded_tl}");
    if format_html {
        endpoint.push_str("&format=html");
    }
    let form_body = encode_repeated_q_form(items);
    let (agent, proxied) = active_translate_agent_and_proxy_flag();
    let resp = apply_no_lan_header_for_mode(agent.post(&endpoint), false, proxied)
        .set("User-Agent", TRANSLATE_UA)
        .set(
            "Content-Type",
            "application/x-www-form-urlencoded; charset=utf-8",
        )
        .send_string(&form_body)
        .map_err(|e| format_translate_ureq_error(&endpoint, e))?;

    let max_bytes = if items.len() > 1 {
        MAX_BATCH_RESPONSE_BYTES
    } else {
        MAX_SINGLE_RESPONSE_BYTES
    };
    let body = read_bounded_body(resp, max_bytes)?;
    parse_clients5_response(&body, items.len())
}

fn call_gtx_single(
    text: &str,
    source_lang: &str,
    target_lang: &str,
) -> Result<(String, Option<String>), TranslateError> {
    let encoded_sl = encode_lang(source_lang);
    let encoded_tl = encode_lang(target_lang);
    let endpoint = format!("{GTX_ENDPOINT}?client=gtx&sl={encoded_sl}&tl={encoded_tl}&dt=t&dt=ld");
    let form_body = encode_repeated_q_form(&[text]);
    let (agent, proxied) = active_translate_agent_and_proxy_flag();
    let resp = apply_no_lan_header_for_mode(agent.post(&endpoint), false, proxied)
        .set("User-Agent", TRANSLATE_UA)
        .set(
            "Content-Type",
            "application/x-www-form-urlencoded; charset=utf-8",
        )
        .send_string(&form_body)
        .map_err(|e| format_translate_ureq_error(&endpoint, e))?;
    let body = read_bounded_body(resp, MAX_SINGLE_RESPONSE_BYTES)?;
    parse_gtx_single_response(&body)
}

fn call_mymemory_single(
    text: &str,
    source_lang: &str,
    target_lang: &str,
) -> Result<(String, Option<String>), TranslateError> {
    if text.chars().count() > MAX_MYMEMORY_CHARS {
        return Err(TranslateError::new(
            TranslateErrorCode::TooLarge,
            "Text exceeds MyMemory fallback length limit.",
        ));
    }
    let sl = if source_lang == "auto" {
        "Autodetect"
    } else {
        source_lang
    };
    let pair = format!("{sl}|{target_lang}");
    let mut url = url::Url::parse(MYMEMORY_ENDPOINT)
        .map_err(|_| TranslateError::new(TranslateErrorCode::Unknown, "Invalid MyMemory URL."))?;
    url.query_pairs_mut()
        .append_pair("q", text)
        .append_pair("langpair", &pair);
    let endpoint = url.to_string();
    let (agent, proxied) = active_translate_agent_and_proxy_flag();
    let resp = apply_no_lan_header_for_mode(agent.get(&endpoint), false, proxied)
        .set("User-Agent", TRANSLATE_UA)
        .call()
        .map_err(|e| format_translate_ureq_error(&endpoint, e))?;
    let body = read_bounded_body(resp, MAX_SINGLE_RESPONSE_BYTES)?;
    parse_mymemory_response(&body)
}

fn map_items(raw: Vec<(String, Option<String>)>, fallback_sl: &str) -> Vec<ProviderItem> {
    raw.into_iter()
        .map(|(text, det)| ProviderItem {
            text,
            detected_source_lang: det
                .or_else(|| (fallback_sl != "auto").then(|| fallback_sl.to_string())),
        })
        .collect()
}

pub(super) fn translate_single_with_fallback(
    text: &str,
    source_lang: &str,
    target_lang: &str,
    format_html: bool,
    cancel: Option<&AtomicBool>,
) -> Result<ProviderOutcome, TranslateError> {
    check_cancelled(cancel)?;
    let primary_err = match with_retry(cancel, || {
        call_dict_chrome_batch(
            CLIENTS5_ENDPOINT,
            &[text],
            source_lang,
            target_lang,
            format_html,
        )
    }) {
        Ok(raw) => {
            return Ok(ProviderOutcome {
                items: map_items(raw, source_lang),
                provider: PROVIDER_GOOGLE_FREE,
                provider_group: PROVIDER_GROUP_GOOGLE,
            });
        }
        Err(e) if e.code == TranslateErrorCode::Cancelled => return Err(e),
        Err(e) => e,
    };

    check_cancelled(cancel)?;
    let mirror_err = match call_dict_chrome_batch(
        MIRROR_ENDPOINT,
        &[text],
        source_lang,
        target_lang,
        format_html,
    ) {
        Ok(raw) => {
            return Ok(ProviderOutcome {
                items: map_items(raw, source_lang),
                provider: PROVIDER_GOOGLE_MIRROR,
                provider_group: PROVIDER_GROUP_GOOGLE,
            });
        }
        Err(e) => e,
    };

    if !format_html {
        check_cancelled(cancel)?;
        if let Ok((translated, det)) = call_gtx_single(text, source_lang, target_lang) {
            return Ok(ProviderOutcome {
                items: vec![ProviderItem {
                    text: translated,
                    detected_source_lang: det
                        .or_else(|| (source_lang != "auto").then(|| source_lang.to_string())),
                }],
                provider: PROVIDER_GOOGLE_GTX,
                provider_group: PROVIDER_GROUP_GOOGLE,
            });
        }
        check_cancelled(cancel)?;
        if text.chars().count() <= MAX_MYMEMORY_CHARS {
            if let Ok((translated, det)) = call_mymemory_single(text, source_lang, target_lang) {
                return Ok(ProviderOutcome {
                    items: vec![ProviderItem {
                        text: translated,
                        detected_source_lang: det
                            .or_else(|| (source_lang != "auto").then(|| source_lang.to_string())),
                    }],
                    provider: PROVIDER_MYMEMORY,
                    provider_group: PROVIDER_GROUP_MYMEMORY,
                });
            }
        }
    }

    Err(if primary_err.code == TranslateErrorCode::RateLimited {
        primary_err
    } else {
        mirror_err
    })
}

pub(super) fn translate_chunk_with_fallback(
    items: &[&str],
    source_lang: &str,
    target_lang: &str,
    format_html: bool,
    cancel: Option<&AtomicBool>,
) -> Result<ProviderOutcome, TranslateError> {
    if items.is_empty() {
        return Ok(ProviderOutcome {
            items: Vec::new(),
            provider: PROVIDER_GOOGLE_FREE,
            provider_group: PROVIDER_GROUP_GOOGLE,
        });
    }
    if items.len() == 1 {
        return translate_single_with_fallback(
            items[0],
            source_lang,
            target_lang,
            format_html,
            cancel,
        );
    }

    check_cancelled(cancel)?;
    let primary_err = match with_retry(cancel, || {
        call_dict_chrome_batch(
            CLIENTS5_ENDPOINT,
            items,
            source_lang,
            target_lang,
            format_html,
        )
    }) {
        Ok(raw) => {
            return Ok(ProviderOutcome {
                items: map_items(raw, source_lang),
                provider: PROVIDER_GOOGLE_FREE,
                provider_group: PROVIDER_GROUP_GOOGLE,
            });
        }
        Err(e) if e.code == TranslateErrorCode::Cancelled => return Err(e),
        Err(e) => e,
    };

    check_cancelled(cancel)?;
    let mirror_err = match call_dict_chrome_batch(
        MIRROR_ENDPOINT,
        items,
        source_lang,
        target_lang,
        format_html,
    ) {
        Ok(raw) => {
            return Ok(ProviderOutcome {
                items: map_items(raw, source_lang),
                provider: PROVIDER_GOOGLE_MIRROR,
                provider_group: PROVIDER_GROUP_GOOGLE,
            });
        }
        Err(e) => e,
    };

    // Split in half only on structural/size mismatches (avoid amplifying HTTP 429 rate limits).
    if matches!(
        mirror_err.code,
        TranslateErrorCode::ParseError | TranslateErrorCode::TooLarge
    ) && items.len() >= 2
    {
        let mid = items.len() / 2;
        let left = translate_chunk_with_fallback(
            &items[..mid],
            source_lang,
            target_lang,
            format_html,
            cancel,
        )?;
        let right = translate_chunk_with_fallback(
            &items[mid..],
            source_lang,
            target_lang,
            format_html,
            cancel,
        )?;
        let mut merged = left.items;
        merged.extend(right.items);
        return Ok(ProviderOutcome {
            items: merged,
            provider: left.provider,
            provider_group: left.provider_group,
        });
    }

    Err(if primary_err.code == TranslateErrorCode::RateLimited {
        primary_err
    } else {
        mirror_err
    })
}
