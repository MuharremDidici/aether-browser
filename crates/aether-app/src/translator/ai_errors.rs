//! AI endpoint normalization, URL sanitization, secret redaction, and HTTP error formatting.

use super::net::{
    is_loopback_url_host, validate_loopback_url_resolution, validate_public_http_url,
};
use serde_json::Value;
use std::io::Read;

const MAX_AI_ERROR_BODY_BYTES: u64 = 4096;

pub(super) fn normalize_ollama_base_url(endpoint: &str) -> Result<(String, bool), String> {
    let trimmed = endpoint.trim();
    if trimmed.is_empty() {
        return Ok(("http://127.0.0.1:11434".to_string(), true));
    }
    let mut parsed = url::Url::parse(trimmed).map_err(|_| "Invalid Ollama endpoint".to_string())?;
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("Ollama endpoint must not include credentials".into());
    }
    if parsed.query().is_some() || parsed.fragment().is_some() {
        return Err("Ollama endpoint must not include query parameters or fragments".into());
    }
    let is_loopback = is_loopback_url_host(&parsed);
    if parsed.scheme() == "http" && !is_loopback {
        return Err(
            "Ollama http:// endpoints are restricted to loopback hosts; use https:// for remote hosts"
                .into(),
        );
    }
    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return Err("Ollama endpoint must use http (loopback) or https".into());
    }
    let trimmed_path = parsed.path().trim_end_matches('/');
    let base_path = trimmed_path
        .strip_suffix("/api/chat")
        .or_else(|| trimmed_path.strip_suffix("/api/tags"))
        .unwrap_or(trimmed_path)
        .trim_end_matches('/')
        .to_string();
    parsed.set_path(&base_path);
    let normalized = parsed.as_str().trim_end_matches('/').to_string();
    if is_loopback {
        validate_loopback_url_resolution(&parsed)?;
    } else {
        let _ = validate_public_http_url(&normalized)?;
    }
    Ok((normalized, is_loopback))
}

pub(super) fn normalize_ai_chat_endpoint(
    provider: &str,
    endpoint: &str,
) -> Result<(String, bool), String> {
    let trimmed = endpoint.trim();
    if trimmed.is_empty() {
        return match provider {
            "anthropic" => Ok(("https://api.anthropic.com/v1/messages".to_string(), false)),
            _ => Ok((
                "https://api.openai.com/v1/chat/completions".to_string(),
                false,
            )),
        };
    }
    let err_label = if provider == "anthropic" {
        "Invalid Anthropic endpoint"
    } else {
        "Invalid AI endpoint"
    };
    let mut parsed = url::Url::parse(trimmed).map_err(|_| err_label.to_string())?;
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(format!("{err_label}: credentials are not allowed"));
    }
    if parsed.query().is_some() || parsed.fragment().is_some() {
        return Err(format!(
            "{err_label}: query parameters and fragments are not allowed"
        ));
    }
    let is_local = is_loopback_url_host(&parsed);
    if provider == "anthropic" {
        if parsed.scheme() != "https" {
            return Err("Anthropic endpoint must use https://".into());
        }
        let path = parsed.path().trim_end_matches('/');
        let new_path = if path.ends_with("/v1/messages") {
            path.to_string()
        } else {
            format!("{path}/v1/messages")
        };
        parsed.set_path(&new_path);
    } else {
        if parsed.scheme() != "https" && !(parsed.scheme() == "http" && is_local) {
            return Err("Remote AI endpoints must use https://".into());
        }
        let path = parsed.path().trim_end_matches('/');
        let new_path = if path.ends_with("/chat/completions") {
            path.to_string()
        } else if path.ends_with("/v1") {
            format!("{path}/chat/completions")
        } else {
            format!("{path}/v1/chat/completions")
        };
        parsed.set_path(&new_path);
    }
    let target = parsed.to_string();
    if is_local {
        validate_loopback_url_resolution(&parsed)?;
    } else {
        let _ = validate_public_http_url(&target)?;
    }
    Ok((target, is_local))
}

pub(super) fn read_ureq_status_body(resp: ureq::Response) -> String {
    let mut body = String::new();
    let _ = resp
        .into_reader()
        .take(MAX_AI_ERROR_BODY_BYTES)
        .read_to_string(&mut body);
    body
}

fn sanitize_url_for_error(raw_url: &str) -> String {
    if let Ok(mut parsed) = url::Url::parse(raw_url.trim()) {
        let _ = parsed.set_username("");
        let _ = parsed.set_password(None);
        parsed.set_query(None);
        parsed.set_fragment(None);
        return parsed.to_string();
    }
    let no_query = raw_url.split(['?', '#']).next().unwrap_or("").trim();
    if let Some((scheme, rest)) = no_query.split_once("://") {
        if let Some((_, host_and_path)) = rest.split_once('@') {
            return format!("{scheme}://{host_and_path}");
        }
    }
    no_query.to_string()
}

fn looks_like_html_body(trimmed: &str) -> bool {
    let lower = trimmed.to_ascii_lowercase();
    (trimmed.starts_with('<') && trimmed.contains('>'))
        || lower.contains("<!doctype")
        || lower.contains("<html")
        || lower.contains("<head")
        || lower.contains("<body")
        || lower.contains("<script")
        || lower.contains("<title")
}

fn redact_sensitive_error_text(raw: &str) -> String {
    let mut out = raw.to_string();

    // Redact explicit Authorization / Proxy-Authorization / x-api-key headers case-insensitively.
    for prefix in ["authorization:", "proxy-authorization:", "x-api-key:"] {
        let mut search_from = 0usize;
        while let Some(rel) = find_ascii_case_insensitive(&out[search_from..], prefix) {
            let start = search_from + rel + prefix.len();
            let rest = &out[start..];
            let trimmed_ws = rest.len() - rest.trim_start().len();
            let val_start = start + trimmed_ws;
            let val_end = out[val_start..]
                .find(['\r', '\n', '"', '\'', ','])
                .map(|i| val_start + i)
                .unwrap_or(out.len());
            out.replace_range(val_start..val_end, "[REDACTED]");
            search_from = val_start + "[REDACTED]".len();
        }
    }

    // Redact `Bearer\s+\S+` tokens case-insensitively (spaces, tabs, newlines).
    {
        const BEARER: &str = "bearer";
        let mut search_from = 0usize;
        while let Some(rel) = find_ascii_case_insensitive(&out[search_from..], BEARER) {
            let abs = search_from + rel;
            let prev_ok = abs == 0
                || out[..abs]
                    .chars()
                    .last()
                    .is_some_and(|c| !c.is_ascii_alphanumeric() && c != '_');
            let after_kw = abs + BEARER.len();
            let rest = &out[after_kw..];
            let ws_len = rest.len() - rest.trim_start().len();
            if !prev_ok || ws_len == 0 {
                search_from = after_kw;
                continue;
            }
            let val_start = after_kw + ws_len;
            if val_start >= out.len() {
                break;
            }
            let tail = &out[val_start..];
            if tail.starts_with("[REDACTED]") {
                search_from = val_start + "[REDACTED]".len();
                continue;
            }
            let mut tok_len = tail
                .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ',' | ')' | ']'))
                .unwrap_or(tail.len());
            if tok_len == 0 {
                tok_len = tail.find(char::is_whitespace).unwrap_or(tail.len());
            }
            if tok_len == 0 {
                search_from = val_start;
                continue;
            }
            out.replace_range(val_start..val_start + tok_len, "[REDACTED]");
            search_from = val_start + "[REDACTED]".len();
        }
    }

    // Redact query-style secret parameters such as ?key=..., api_key=..., token=..., secret=...
    for param in [
        "api_key=",
        "apikey=",
        "key=",
        "token=",
        "secret=",
        "password=",
    ] {
        let mut search_from = 0usize;
        while let Some(rel) = out[search_from..].to_ascii_lowercase().find(param) {
            let abs = search_from + rel;
            let prev_ok = abs == 0
                || out[..abs]
                    .chars()
                    .last()
                    .is_some_and(|c| !c.is_ascii_alphanumeric() && c != '_');
            if !prev_ok {
                search_from = abs + param.len();
                continue;
            }
            let val_start = abs + param.len();
            let val_end = out[val_start..]
                .find(|c: char| c.is_whitespace() || matches!(c, '&' | '"' | '\'' | ')' | ']'))
                .map(|i| val_start + i)
                .unwrap_or(out.len());
            out.replace_range(val_start..val_end, "[REDACTED]");
            search_from = val_start + "[REDACTED]".len();
        }
    }

    // Redact provider API keys (sk-..., AIza..., gsk_..., xai-...).
    for (prefix, min_len) in [("sk-", 12usize), ("AIza", 10), ("gsk_", 10), ("xai-", 10)] {
        let mut search_from = 0usize;
        while let Some(rel) = out[search_from..].find(prefix) {
            let start = search_from + rel;
            let tail = &out[start + prefix.len()..];
            let token_len = tail
                .find(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '_')
                .unwrap_or(tail.len());
            if token_len >= min_len {
                out.replace_range(start..start + prefix.len() + token_len, "[REDACTED_KEY]");
                search_from = start + "[REDACTED_KEY]".len();
            } else {
                search_from = start + prefix.len();
            }
        }
    }

    out
}

pub(super) fn extract_error_detail_from_body(body: &str) -> Option<String> {
    let trimmed = body.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(v) = serde_json::from_str::<Value>(trimmed) {
        let candidate = v
            .get("error")
            .and_then(|e| e.as_str())
            .or_else(|| {
                v.get("error")
                    .and_then(|e| e.get("message"))
                    .and_then(|m| m.as_str())
            })
            .or_else(|| v.get("message").and_then(|m| m.as_str()))
            .map(str::trim)
            .filter(|s| !s.is_empty());
        if let Some(msg) = candidate {
            if looks_like_html_body(msg) {
                return None;
            }
            let clean: String = redact_sensitive_error_text(msg).chars().take(240).collect();
            return (!clean.is_empty()).then_some(clean);
        }
    }
    if looks_like_html_body(trimmed) {
        return None;
    }
    let clean: String = redact_sensitive_error_text(trimmed)
        .chars()
        .take(240)
        .collect();
    if clean.is_empty() {
        None
    } else {
        Some(clean)
    }
}

pub(super) fn format_http_status_error(
    url: &str,
    code: u16,
    reason: Option<&str>,
    body: &str,
) -> String {
    let safe_url = sanitize_url_for_error(url);
    let status_part = match reason.map(str::trim).filter(|r| !r.is_empty()) {
        Some(r) => format!("HTTP {code} {r}"),
        None => format!("HTTP {code}"),
    };
    match extract_error_detail_from_body(body) {
        Some(detail) => format!("AI request to {safe_url} failed ({status_part}): {detail}"),
        None => format!("AI request to {safe_url} failed ({status_part})"),
    }
}

pub(super) fn format_ureq_error(url: &str, err: ureq::Error) -> String {
    let safe_url = sanitize_url_for_error(url);
    match err {
        ureq::Error::Status(code, resp) => {
            let reason = resp.status_text().to_string();
            let body = read_ureq_status_body(resp);
            format_http_status_error(&safe_url, code, Some(&reason), &body)
        }
        ureq::Error::Transport(t) => {
            let sanitized = redact_sensitive_error_text(&t.to_string());
            format!("AI request to {safe_url} failed: {sanitized}")
        }
    }
}

fn find_ascii_case_insensitive(haystack: &str, needle_lower: &str) -> Option<usize> {
    let nb = needle_lower.as_bytes();
    if nb.is_empty() || haystack.len() < nb.len() {
        return None;
    }
    let hb = haystack.as_bytes();
    for i in 0..=(hb.len() - nb.len()) {
        if hb[i..i + nb.len()].eq_ignore_ascii_case(nb)
            && haystack.is_char_boundary(i)
            && haystack.is_char_boundary(i + nb.len())
        {
            return Some(i);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::redact_sensitive_error_text;

    #[test]
    fn redact_sensitive_error_text_matches_headers_case_insensitively() {
        let input = "X-API-KEY: secret-123\nAUTHORIZATION: Basic abc\nBEARER tok-xyz\nPROXY-AUTHORIZATION: Basic p";
        let redacted = redact_sensitive_error_text(input);
        assert!(!redacted.contains("secret-123"));
        assert!(!redacted.contains("Basic abc"));
        assert!(!redacted.contains("tok-xyz"));
        assert!(!redacted.contains("Basic p"));
        assert_eq!(redacted.matches("[REDACTED]").count(), 4);
    }

    #[test]
    fn redact_sensitive_error_text_redacts_provider_keys_and_bearer_variants() {
        let gemini = "AIzaSyD1234567890_abc-def";
        let groq = "gsk_1234567890abcdef";
        let xai = "xai-1234567890abcdef";
        let openai = "sk-proj-1234567890abcdef";
        let input = format!(
            "bad key {gemini}, groq={groq}, xai={xai}, oa={openai}, \
             \"bEaReR\tjwt.part1.part2\", bearer\nmultiline-tok trailing, \
             bearer   spaced-tok"
        );
        let redacted = redact_sensitive_error_text(&input);
        for secret in [
            gemini,
            groq,
            xai,
            openai,
            "jwt.part1.part2",
            "multiline-tok",
            "spaced-tok",
        ] {
            assert!(
                !redacted.contains(secret),
                "secret '{secret}' leaked in: {redacted}"
            );
        }
        assert!(redacted.contains("trailing"));
        assert_eq!(redacted.matches("[REDACTED_KEY]").count(), 4);
        assert_eq!(redacted.matches("[REDACTED]").count(), 3);

        // Short non-key prefixes below minimum length remain intact.
        let short = "AIza123456789 gsk_123456789 xai-123456789 sk-12345678901";
        assert_eq!(redact_sensitive_error_text(short), short);

        // Already-redacted bearer value and identifier suffixes are left intact.
        assert_eq!(
            redact_sensitive_error_text("Bearer [REDACTED]"),
            "Bearer [REDACTED]"
        );
        assert_eq!(
            redact_sensitive_error_text("forebearer secret"),
            "forebearer secret"
        );
        // Quoted bearer secret does not leak past opening quote.
        let quoted = redact_sensitive_error_text("Bearer \"quoted-tok\" next");
        assert!(!quoted.contains("quoted-tok"));
        assert!(quoted.contains("next"));
    }
}
