//! Non-streaming AI Assistant proxy requests, Ollama model discovery, and reply extraction.

use super::ai_errors::{
    format_http_status_error, format_ureq_error, normalize_ai_chat_endpoint,
    normalize_ollama_base_url, read_ureq_status_body,
};
use super::net::{
    active_ai_agent, active_proxy_url, ai_public_tags_agent, ai_tags_agent, apply_no_lan_header,
    build_proxy_ureq_agent,
};
use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::Read;
use std::sync::atomic::{AtomicBool, Ordering};

const MAX_AI_RESPONSE_BYTES: u64 = 1024 * 1024;
pub const MAX_AI_IMAGE_ATTACHMENTS: usize = 4;
pub const MAX_AI_IMAGE_DECODED_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_AI_IMAGE_TOTAL_DECODED_BYTES: usize = 10 * 1024 * 1024;
const MAX_AI_IMAGE_BASE64_BYTES: usize = MAX_AI_IMAGE_DECODED_BYTES.div_ceil(3) * 4;

const PNG_MAGIC: &[u8; 8] = &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
const JPEG_MAGIC: &[u8; 3] = &[0xFF, 0xD8, 0xFF];

/// Validated raster image attachment for multimodal AI chat requests.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiImageAttachment {
    pub mime_type: String,
    pub base64_data: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_tab_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
}

fn is_allowed_ai_image_mime(mime: &str) -> bool {
    matches!(mime, "image/png" | "image/jpeg" | "image/webp")
}

fn verify_image_magic_bytes(mime: &str, bytes: &[u8]) -> bool {
    match mime {
        "image/png" => bytes.starts_with(PNG_MAGIC),
        "image/jpeg" => bytes.starts_with(JPEG_MAGIC),
        "image/webp" => bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP",
        _ => false,
    }
}

/// Validates multimodal image attachments, enforcing count, MIME allowlist, optional `data:`
/// prefix agreement, strict base64 decoding, per-image/total byte caps, and magic-byte matching.
/// Returns canonical attachments with clean whitespace-free base64 (no `data:` URL prefix).
pub fn validate_image_attachments(
    attachments: &[AiImageAttachment],
) -> Result<Vec<AiImageAttachment>, String> {
    if attachments.is_empty() {
        return Ok(Vec::new());
    }
    if attachments.len() > MAX_AI_IMAGE_ATTACHMENTS {
        return Err(format!(
            "Too many image attachments (max {MAX_AI_IMAGE_ATTACHMENTS})"
        ));
    }

    let mut validated = Vec::with_capacity(attachments.len());
    let mut total_decoded_bytes = 0usize;

    for (idx, att) in attachments.iter().enumerate() {
        let label = format!("Image attachment {}", idx + 1);
        let declared_mime = att.mime_type.trim().to_ascii_lowercase();
        if !is_allowed_ai_image_mime(&declared_mime) {
            return Err(format!(
                "{label} uses unsupported MIME type '{}'; allowed types are image/png, image/jpeg, image/webp",
                att.mime_type.trim()
            ));
        }

        let trimmed = att.base64_data.trim();
        let trimmed_bytes = trimmed.as_bytes();
        let raw_b64 = if trimmed_bytes
            .get(..5)
            .is_some_and(|p| p.eq_ignore_ascii_case(b"data:"))
        {
            let Some(comma_idx) = trimmed_bytes.iter().position(|&b| b == b',') else {
                return Err(format!(
                    "{label} has an invalid data URL (missing comma separator)"
                ));
            };
            let header_bytes = &trimmed_bytes[5..comma_idx];
            if header_bytes.len() < 7
                || !header_bytes[header_bytes.len() - 7..].eq_ignore_ascii_case(b";base64")
            {
                return Err(format!("{label} data URL must declare ';base64' encoding"));
            }
            let prefix_mime = std::str::from_utf8(&header_bytes[..header_bytes.len() - 7])
                .map_err(|_| format!("{label} data URL MIME header contains invalid UTF-8"))?
                .trim()
                .to_ascii_lowercase();
            if !prefix_mime.is_empty() && prefix_mime != declared_mime {
                return Err(format!(
                    "{label} data URL MIME '{prefix_mime}' does not match declared MIME '{declared_mime}'"
                ));
            }
            std::str::from_utf8(&trimmed_bytes[comma_idx + 1..])
                .map_err(|_| format!("{label} base64 payload contains invalid UTF-8"))?
        } else {
            trimmed
        };

        let clean_b64: String = raw_b64
            .chars()
            .filter(|c| !c.is_ascii_whitespace())
            .collect();
        if clean_b64.is_empty() {
            return Err(format!("{label} is empty"));
        }
        if clean_b64.len() > MAX_AI_IMAGE_BASE64_BYTES {
            return Err(format!(
                "{label} exceeds the {} MiB decoded size limit",
                MAX_AI_IMAGE_DECODED_BYTES / (1024 * 1024)
            ));
        }

        let decoded = base64::engine::general_purpose::STANDARD
            .decode(&clean_b64)
            .map_err(|e| format!("{label} contains invalid base64 data: {e}"))?;

        if decoded.is_empty() {
            return Err(format!("{label} decoded to zero bytes"));
        }
        if decoded.len() > MAX_AI_IMAGE_DECODED_BYTES {
            return Err(format!(
                "{label} exceeds the {} MiB decoded size limit",
                MAX_AI_IMAGE_DECODED_BYTES / (1024 * 1024)
            ));
        }
        total_decoded_bytes = total_decoded_bytes.saturating_add(decoded.len());
        if total_decoded_bytes > MAX_AI_IMAGE_TOTAL_DECODED_BYTES {
            return Err(format!(
                "Combined image attachments exceed the {} MiB total decoded size limit",
                MAX_AI_IMAGE_TOTAL_DECODED_BYTES / (1024 * 1024)
            ));
        }

        if !verify_image_magic_bytes(&declared_mime, &decoded) {
            return Err(format!(
                "{label} content does not match declared MIME type '{declared_mime}'"
            ));
        }

        let source_tab_id = att
            .source_tab_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from);

        validated.push(AiImageAttachment {
            mime_type: declared_mime,
            base64_data: clean_b64,
            source_tab_id,
            width: att.width,
            height: att.height,
        });
    }

    Ok(validated)
}

/// Builds provider-specific JSON chat request payloads for Ollama, OpenAI-compatible, and
/// Anthropic endpoints, preserving the exact legacy format when `attachments` is empty and
/// `json_mode` is `false`.
#[cfg(test)]
pub fn build_provider_chat_request_body(
    provider: &str,
    model: &str,
    messages: &[(String, String)],
    attachments: &[AiImageAttachment],
    stream: bool,
    include_ollama_think: bool,
) -> Result<Value, String> {
    build_provider_chat_request_body_with_options(
        provider,
        model,
        messages,
        attachments,
        stream,
        include_ollama_think,
        false,
    )
}

fn ollama_dynamic_num_ctx(messages: &[(String, String)], json_mode: bool) -> Option<u32> {
    let total_chars: usize = messages.iter().map(|(_, c)| c.len()).sum();
    if !json_mode && total_chars <= 3_000 {
        return None;
    }
    if total_chars > 14_000 {
        Some(24_576)
    } else {
        Some(16_384)
    }
}

/// Extends [`build_provider_chat_request_body`] with structured JSON-output hints for
/// providers that support them (`format: "json"` on Ollama, `response_format` on OpenAI-compatible,
/// and raised `max_tokens: 2048` on Anthropic).
pub fn build_provider_chat_request_body_with_options(
    provider: &str,
    model: &str,
    messages: &[(String, String)],
    attachments: &[AiImageAttachment],
    stream: bool,
    include_ollama_think: bool,
    json_mode: bool,
) -> Result<Value, String> {
    let prov = provider.trim().to_ascii_lowercase();
    let model_name = effective_ai_model(&prov, model);
    let last_user_idx = if attachments.is_empty() {
        None
    } else {
        let Some(idx) = messages.iter().rposition(|(r, _)| r == "user") else {
            return Err("At least one user message is required when attaching images".into());
        };
        Some(idx)
    };

    match prov.as_str() {
        "ollama" => {
            let msg_json: Vec<Value> = messages
                .iter()
                .enumerate()
                .map(|(i, (r, c))| {
                    if last_user_idx == Some(i) {
                        let imgs: Vec<&str> =
                            attachments.iter().map(|a| a.base64_data.as_str()).collect();
                        json!({ "role": r, "content": c, "images": imgs })
                    } else {
                        json!({ "role": r, "content": c })
                    }
                })
                .collect();
            let mut body = json!({
                "model": model_name,
                "messages": msg_json,
                "stream": stream,
            });
            if include_ollama_think {
                body["think"] = json!(false);
            }
            if json_mode {
                let num_ctx = ollama_dynamic_num_ctx(messages, true).unwrap_or(16_384);
                body["format"] = json!("json");
                body["options"] = json!({
                    "num_ctx": num_ctx,
                    "num_predict": 2048,
                    "temperature": 0.2,
                });
            } else if let Some(num_ctx) = ollama_dynamic_num_ctx(messages, false) {
                body["options"] = json!({ "num_ctx": num_ctx });
            }
            Ok(body)
        }
        "anthropic" => {
            let mut system_parts = Vec::new();
            let mut conv_msgs = Vec::new();
            for (i, (r, c)) in messages.iter().enumerate() {
                if r == "system" {
                    system_parts.push(c.as_str());
                } else if last_user_idx == Some(i) {
                    let mut blocks = Vec::with_capacity(attachments.len() + 1);
                    for att in attachments {
                        blocks.push(json!({
                            "type": "image",
                            "source": {
                                "type": "base64",
                                "media_type": att.mime_type,
                                "data": att.base64_data,
                            }
                        }));
                    }
                    blocks.push(json!({ "type": "text", "text": c }));
                    conv_msgs.push(json!({ "role": r, "content": blocks }));
                } else {
                    conv_msgs.push(json!({ "role": r, "content": c }));
                }
            }
            let max_tokens = if json_mode { 2048 } else { 1024 };
            let mut body = json!({
                "model": model_name,
                "max_tokens": max_tokens,
                "messages": conv_msgs,
            });
            if stream {
                body["stream"] = json!(true);
            }
            if !system_parts.is_empty() {
                body["system"] = json!(system_parts.join("\n"));
            }
            Ok(body)
        }
        _ => {
            let msg_json: Vec<Value> = messages
                .iter()
                .enumerate()
                .map(|(i, (r, c))| {
                    if last_user_idx == Some(i) {
                        let mut blocks = Vec::with_capacity(attachments.len() + 1);
                        blocks.push(json!({ "type": "text", "text": c }));
                        for att in attachments {
                            blocks.push(json!({
                                "type": "image_url",
                                "image_url": {
                                    "url": format!("data:{};base64,{}", att.mime_type, att.base64_data),
                                }
                            }));
                        }
                        json!({ "role": r, "content": blocks })
                    } else {
                        json!({ "role": r, "content": c })
                    }
                })
                .collect();
            let mut body = json!({
                "model": model_name,
                "messages": msg_json,
                "stream": stream,
            });
            if json_mode {
                body["response_format"] = json!({ "type": "json_object" });
            }
            Ok(body)
        }
    }
}

/// Strips `<think>...</think>` reasoning blocks emitted by reasoning models.
/// If stripping leaves nothing non-whitespace, returns the trimmed original input.
pub(super) fn strip_think_tags(input: &str) -> String {
    let lower = input.to_ascii_lowercase();
    let mut out = String::with_capacity(input.len());
    let mut pos = 0usize;
    while pos < input.len() {
        let Some(rel_start) = lower[pos..].find("<think>") else {
            out.push_str(&input[pos..]);
            break;
        };
        let start = pos + rel_start;
        out.push_str(&input[pos..start]);
        let after_open = start + "<think>".len();
        if let Some(rel_end) = lower[after_open..].find("</think>") {
            pos = after_open + rel_end + "</think>".len();
        } else {
            // Unclosed <think> tag: omit the trailing thinking block unless nothing preceded it
            break;
        }
    }
    let cleaned = out.trim();
    if !cleaned.is_empty() {
        cleaned.to_string()
    } else {
        input.trim().to_string()
    }
}

pub(super) fn extract_ai_reply_text(parsed: &Value) -> Result<String, String> {
    if let Some(msg) = parsed.get("message") {
        if let Some(text) = msg.get("content").and_then(|v| v.as_str()) {
            let cleaned = strip_think_tags(text);
            if !cleaned.trim().is_empty() {
                return Ok(cleaned);
            }
        }
        if let Some(thinking) = msg.get("thinking").and_then(|v| v.as_str()) {
            let trimmed = thinking.trim();
            if !trimmed.is_empty() {
                return Ok(trimmed.to_string());
            }
        }
        return Err("AI returned an empty response".into());
    }

    if let Some(msg) = parsed
        .get("choices")
        .and_then(|c| c.get(0))
        .and_then(|c| c.get("message"))
    {
        if let Some(text) = msg.get("content").and_then(|v| v.as_str()) {
            let cleaned = strip_think_tags(text);
            if !cleaned.trim().is_empty() {
                return Ok(cleaned);
            }
        }
        if let Some(blocks) = msg.get("content").and_then(|v| v.as_array()) {
            if let Some(joined) = extract_text_from_blocks(blocks) {
                return Ok(joined);
            }
        }
        if let Some(reasoning) = msg
            .get("reasoning_content")
            .or_else(|| msg.get("reasoning"))
            .and_then(|v| v.as_str())
        {
            let trimmed = reasoning.trim();
            if !trimmed.is_empty() {
                return Ok(trimmed.to_string());
            }
        }
        return Err("AI returned an empty response".into());
    }

    if let Some(blocks) = parsed.get("content").and_then(|v| v.as_array()) {
        return extract_text_from_blocks(blocks)
            .ok_or_else(|| "AI returned an empty response".to_string());
    }

    fn extract_text_from_blocks(blocks: &[Value]) -> Option<String> {
        let mut parts: Vec<String> = Vec::new();
        for blk in blocks {
            let blk_type = blk.get("type").and_then(|v| v.as_str()).unwrap_or("");
            if !blk_type.is_empty() && blk_type != "text" {
                continue;
            }
            if let Some(text) = blk.get("text").and_then(|v| v.as_str()) {
                let cleaned = strip_think_tags(text);
                if !cleaned.trim().is_empty() {
                    parts.push(cleaned);
                }
            }
        }
        if !parts.is_empty() {
            return Some(parts.join("\n"));
        }
        for blk in blocks {
            if let Some(text) = blk.get("text").and_then(|v| v.as_str()) {
                let cleaned = strip_think_tags(text);
                if !cleaned.trim().is_empty() {
                    parts.push(cleaned);
                }
            }
        }
        if parts.is_empty() {
            None
        } else {
            Some(parts.join("\n"))
        }
    }

    Err("AI response did not contain assistant text".into())
}

pub(super) fn parse_ollama_tags_response(raw: &str) -> Result<Vec<String>, String> {
    let parsed: Value =
        serde_json::from_str(raw).map_err(|e| format!("Invalid Ollama tags JSON response: {e}"))?;
    let mut models = Vec::new();
    if let Some(arr) = parsed.get("models").and_then(|v| v.as_array()) {
        for item in arr {
            if let Some(name) = item.get("name").and_then(|v| v.as_str()) {
                let trimmed = name.trim();
                if !trimmed.is_empty() && !models.iter().any(|existing| existing == trimmed) {
                    models.push(trimmed.to_string());
                }
            }
        }
    }
    Ok(models)
}

/// Discovers installed models from a local/remote Ollama instance (`/api/tags`).
pub fn list_ollama_models_sync(endpoint: &str) -> Result<Vec<String>, String> {
    let (base, is_loopback) = normalize_ollama_base_url(endpoint)?;
    let target = format!("{base}/api/tags");
    let agent = if is_loopback {
        ai_tags_agent().clone()
    } else if let Some(p) = active_proxy_url() {
        build_proxy_ureq_agent(Some(&p), 5, 0)
    } else {
        ai_public_tags_agent().clone()
    };

    let response = apply_no_lan_header(agent.get(&target), is_loopback)
        .call()
        .map_err(|e| format_ureq_error(&target, e))?;

    let mut raw = String::new();
    response
        .into_reader()
        .take(MAX_AI_RESPONSE_BYTES)
        .read_to_string(&mut raw)
        .map_err(|e| format!("Failed reading Ollama models response: {e}"))?;

    parse_ollama_tags_response(&raw)
}

/// Privacy-first AI Assistant proxy supporting local Ollama and BYOK OpenAI-compatible / Anthropic endpoints.
/// Enforces strict 115s local / 60s remote timeout and 1 MB response cap.
#[cfg_attr(not(test), allow(dead_code))]
pub fn ai_chat_sync(
    provider: &str,
    endpoint: &str,
    model: &str,
    api_key: &str,
    messages: &[(String, String)],
) -> Result<String, String> {
    ai_chat_sync_cancellable(provider, endpoint, model, api_key, messages, None)
}

/// Resolves the default model name for a provider when `model` is empty.
pub fn effective_ai_model(provider: &str, model: &str) -> String {
    let trimmed = model.trim();
    if !trimmed.is_empty() {
        return trimmed.to_string();
    }
    match provider.trim().to_ascii_lowercase().as_str() {
        "ollama" => "llama3.2".to_string(),
        "anthropic" => "claude-sonnet-4-20250514".to_string(),
        _ => "gpt-4o-mini".to_string(),
    }
}

/// Validates AI provider, endpoint, API key, and message list before starting a request.
pub fn validate_ai_chat_preflight(
    provider: &str,
    endpoint: &str,
    api_key: &str,
    messages: &[(String, String)],
    allow_empty_messages: bool,
) -> Result<(), String> {
    if !allow_empty_messages && messages.is_empty() {
        return Err("No messages provided".into());
    }
    let prov = provider.trim().to_ascii_lowercase();
    let trimmed_ep = endpoint.trim().trim_end_matches('/');
    match prov.as_str() {
        "ollama" => {
            let _ = normalize_ollama_base_url(endpoint)?;
        }
        "anthropic" => {
            let _ = normalize_ai_chat_endpoint("anthropic", trimmed_ep)?;
            if api_key.trim().is_empty() {
                return Err("Anthropic API key is required".into());
            }
            if !allow_empty_messages && !messages.iter().any(|(r, _)| r != "system") {
                return Err(
                    "At least one user or assistant message is required for Anthropic".into(),
                );
            }
        }
        _ => {
            let (target, is_local) = normalize_ai_chat_endpoint("openai", trimmed_ep)?;
            if !is_local && api_key.trim().is_empty() && target.contains("api.openai.com") {
                return Err("OpenAI API key is required".into());
            }
        }
    }
    Ok(())
}

pub(super) fn open_ai_chat_response_with_images(
    provider: &str,
    endpoint: &str,
    model: &str,
    api_key: &str,
    messages: &[(String, String)],
    attachments: &[AiImageAttachment],
    stream: bool,
) -> Result<ureq::Response, String> {
    open_ai_chat_response_with_options(
        provider,
        endpoint,
        model,
        api_key,
        messages,
        attachments,
        stream,
        false,
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn open_ai_chat_response_with_options(
    provider: &str,
    endpoint: &str,
    model: &str,
    api_key: &str,
    messages: &[(String, String)],
    attachments: &[AiImageAttachment],
    stream: bool,
    json_mode: bool,
) -> Result<ureq::Response, String> {
    validate_ai_chat_preflight(provider, endpoint, api_key, messages, false)?;
    let validated_attachments = validate_image_attachments(attachments)?;
    let prov = provider.trim().to_ascii_lowercase();
    let trimmed_ep = endpoint.trim().trim_end_matches('/');
    let model_name = effective_ai_model(&prov, model);

    match prov.as_str() {
        "ollama" => {
            let (base, is_loopback) = normalize_ollama_base_url(endpoint)?;
            let target = format!("{base}/api/chat");
            let agent = active_ai_agent(is_loopback);
            let body_with_think = build_provider_chat_request_body_with_options(
                &prov,
                &model_name,
                messages,
                &validated_attachments,
                stream,
                true,
                json_mode,
            )?;
            match apply_no_lan_header(agent.post(&target), is_loopback)
                .set("Content-Type", "application/json")
                .send_json(body_with_think)
            {
                Ok(resp) => Ok(resp),
                Err(ureq::Error::Status(400, resp)) => {
                    let reason = resp.status_text().to_string();
                    let err_body = read_ureq_status_body(resp);
                    if err_body.to_ascii_lowercase().contains("think") {
                        let fallback_body = build_provider_chat_request_body_with_options(
                            &prov,
                            &model_name,
                            messages,
                            &validated_attachments,
                            stream,
                            false,
                            json_mode,
                        )?;
                        apply_no_lan_header(agent.post(&target), is_loopback)
                            .set("Content-Type", "application/json")
                            .send_json(fallback_body)
                            .map_err(|e| format_ureq_error(&target, e))
                    } else {
                        Err(format_http_status_error(
                            &target,
                            400,
                            Some(&reason),
                            &err_body,
                        ))
                    }
                }
                Err(e) => Err(format_ureq_error(&target, e)),
            }
        }
        "anthropic" => {
            let (target, is_local) = normalize_ai_chat_endpoint("anthropic", trimmed_ep)?;
            let mut req = apply_no_lan_header(active_ai_agent(is_local).post(&target), is_local)
                .set("Content-Type", "application/json")
                .set("x-api-key", api_key.trim())
                .set("anthropic-version", "2023-06-01");
            if stream {
                req = req.set("Accept", "text/event-stream");
            }
            let body = build_provider_chat_request_body_with_options(
                &prov,
                &model_name,
                messages,
                &validated_attachments,
                stream,
                false,
                json_mode,
            )?;
            req.send_json(body)
                .map_err(|e| format_ureq_error(&target, e))
        }
        _ => {
            let (target, is_local) = normalize_ai_chat_endpoint("openai", trimmed_ep)?;
            let make_req = || {
                let mut req =
                    apply_no_lan_header(active_ai_agent(is_local).post(&target), is_local)
                        .set("Content-Type", "application/json");
                if stream {
                    req = req.set("Accept", "text/event-stream");
                }
                if !api_key.trim().is_empty() {
                    req = req.set("Authorization", &format!("Bearer {}", api_key.trim()));
                }
                req
            };
            let body = build_provider_chat_request_body_with_options(
                &prov,
                &model_name,
                messages,
                &validated_attachments,
                stream,
                false,
                json_mode,
            )?;
            match make_req().send_json(body) {
                Ok(resp) => Ok(resp),
                Err(ureq::Error::Status(400, resp)) if json_mode => {
                    let reason = resp.status_text().to_string();
                    let err_body = read_ureq_status_body(resp);
                    let err_lower = err_body.to_ascii_lowercase();
                    if err_lower.contains("response_format") || err_lower.contains("json_object") {
                        let fallback_body = build_provider_chat_request_body_with_options(
                            &prov,
                            &model_name,
                            messages,
                            &validated_attachments,
                            stream,
                            false,
                            false,
                        )?;
                        make_req()
                            .send_json(fallback_body)
                            .map_err(|e| format_ureq_error(&target, e))
                    } else {
                        Err(format_http_status_error(
                            &target,
                            400,
                            Some(&reason),
                            &err_body,
                        ))
                    }
                }
                Err(e) => Err(format_ureq_error(&target, e)),
            }
        }
    }
}

/// Cancellable variant of [`ai_chat_sync`] checking `cancel_flag` before the HTTP call
/// and between response body read chunks so `ai:cancel` aborts in-flight requests cleanly.
#[cfg_attr(not(test), allow(dead_code))]
pub fn ai_chat_sync_cancellable(
    provider: &str,
    endpoint: &str,
    model: &str,
    api_key: &str,
    messages: &[(String, String)],
    cancel_flag: Option<&AtomicBool>,
) -> Result<String, String> {
    ai_chat_sync_cancellable_inner(
        provider,
        endpoint,
        model,
        api_key,
        messages,
        &[],
        cancel_flag,
        false,
    )
}

/// Structured JSON-mode variant of [`ai_chat_sync_cancellable`] used by `Aether Work`.
/// Requests JSON output natively from supported providers (with automatic compatibility fallback).
pub fn ai_chat_json_sync_cancellable(
    provider: &str,
    endpoint: &str,
    model: &str,
    api_key: &str,
    messages: &[(String, String)],
    cancel_flag: Option<&AtomicBool>,
) -> Result<String, String> {
    ai_chat_sync_cancellable_inner(
        provider,
        endpoint,
        model,
        api_key,
        messages,
        &[],
        cancel_flag,
        true,
    )
}

/// Multimodal variant of [`ai_chat_sync_cancellable`] attaching validated raster images to the
/// last user message.
pub fn ai_chat_sync_cancellable_with_images(
    provider: &str,
    endpoint: &str,
    model: &str,
    api_key: &str,
    messages: &[(String, String)],
    attachments: &[AiImageAttachment],
    cancel_flag: Option<&AtomicBool>,
) -> Result<String, String> {
    ai_chat_sync_cancellable_inner(
        provider,
        endpoint,
        model,
        api_key,
        messages,
        attachments,
        cancel_flag,
        false,
    )
}

#[allow(clippy::too_many_arguments)]
fn ai_chat_sync_cancellable_inner(
    provider: &str,
    endpoint: &str,
    model: &str,
    api_key: &str,
    messages: &[(String, String)],
    attachments: &[AiImageAttachment],
    cancel_flag: Option<&AtomicBool>,
    json_mode: bool,
) -> Result<String, String> {
    if cancel_flag.is_some_and(|f| f.load(Ordering::Acquire)) {
        return Err("Request cancelled".into());
    }

    let response = open_ai_chat_response_with_options(
        provider,
        endpoint,
        model,
        api_key,
        messages,
        attachments,
        false,
        json_mode,
    )?;

    let mut reader = response.into_reader().take(MAX_AI_RESPONSE_BYTES);
    let mut raw_bytes = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        if cancel_flag.is_some_and(|f| f.load(Ordering::Acquire)) {
            return Err("Request cancelled".into());
        }
        let n = reader
            .read(&mut chunk)
            .map_err(|e| format!("Failed reading AI response: {e}"))?;
        if n == 0 {
            break;
        }
        raw_bytes.extend_from_slice(&chunk[..n]);
    }
    let raw =
        String::from_utf8(raw_bytes).map_err(|e| format!("Failed reading AI response: {e}"))?;

    let parsed: Value =
        serde_json::from_str(&raw).map_err(|e| format!("Invalid AI response JSON: {e}"))?;

    extract_ai_reply_text(&parsed)
}

#[cfg(test)]
mod utf8_tests {
    use super::{validate_image_attachments, AiImageAttachment};

    #[test]
    fn validate_ai_image_attachments_handles_multibyte_utf8_without_panicking() {
        for bad in [
            "İğüşöç;base64,AAAA",
            "data:İğüşöç,AAAA",
            "data:日本語;base64,AAAA",
            "data:🚀;base64,AAAA",
            "data:image/png;base64,İğ",
        ] {
            let att = AiImageAttachment {
                mime_type: "image/png".to_string(),
                base64_data: bad.to_string(),
                width: Some(1),
                height: Some(1),
                source_tab_id: None,
            };
            let _ = validate_image_attachments(&[att]);
        }
    }
}
