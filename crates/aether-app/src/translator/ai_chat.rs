//! Non-streaming AI Assistant proxy requests, Ollama model discovery, and reply extraction.

use super::ai_errors::{
    format_http_status_error, format_ureq_error, normalize_ai_chat_endpoint,
    normalize_ollama_base_url, read_ureq_status_body,
};
use super::net::{
    active_ai_agent, active_proxy_url, ai_public_tags_agent, ai_tags_agent, apply_no_lan_header,
    build_proxy_ureq_agent,
};
use serde_json::{json, Value};
use std::io::Read;
use std::sync::atomic::{AtomicBool, Ordering};

const MAX_AI_RESPONSE_BYTES: u64 = 1024 * 1024;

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

pub(super) fn open_ai_chat_response(
    provider: &str,
    endpoint: &str,
    model: &str,
    api_key: &str,
    messages: &[(String, String)],
    stream: bool,
) -> Result<ureq::Response, String> {
    validate_ai_chat_preflight(provider, endpoint, api_key, messages, false)?;
    let prov = provider.trim().to_ascii_lowercase();
    let trimmed_ep = endpoint.trim().trim_end_matches('/');
    let model_name = effective_ai_model(&prov, model);

    match prov.as_str() {
        "ollama" => {
            let (base, is_loopback) = normalize_ollama_base_url(endpoint)?;
            let target = format!("{base}/api/chat");
            let msg_json: Vec<Value> = messages
                .iter()
                .map(|(r, c)| json!({ "role": r, "content": c }))
                .collect();
            let agent = active_ai_agent(is_loopback);
            let body_with_think = json!({
                "model": model_name,
                "messages": msg_json,
                "stream": stream,
                "think": false,
            });
            match apply_no_lan_header(agent.post(&target), is_loopback)
                .set("Content-Type", "application/json")
                .send_json(body_with_think)
            {
                Ok(resp) => Ok(resp),
                Err(ureq::Error::Status(400, resp)) => {
                    let reason = resp.status_text().to_string();
                    let err_body = read_ureq_status_body(resp);
                    if err_body.to_ascii_lowercase().contains("think") {
                        let fallback_body = json!({
                            "model": model_name,
                            "messages": msg_json,
                            "stream": stream,
                        });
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
            let mut system_parts = Vec::new();
            let mut conv_msgs = Vec::new();
            for (r, c) in messages {
                if r == "system" {
                    system_parts.push(c.as_str());
                } else {
                    conv_msgs.push(json!({ "role": r, "content": c }));
                }
            }
            let mut req = apply_no_lan_header(active_ai_agent(is_local).post(&target), is_local)
                .set("Content-Type", "application/json")
                .set("x-api-key", api_key.trim())
                .set("anthropic-version", "2023-06-01");
            if stream {
                req = req.set("Accept", "text/event-stream");
            }
            let mut body = json!({
                "model": model_name,
                "max_tokens": 1024,
                "messages": conv_msgs,
            });
            if stream {
                body["stream"] = json!(true);
            }
            if !system_parts.is_empty() {
                body["system"] = json!(system_parts.join("\n"));
            }
            req.send_json(body)
                .map_err(|e| format_ureq_error(&target, e))
        }
        _ => {
            let (target, is_local) = normalize_ai_chat_endpoint("openai", trimmed_ep)?;
            let mut req = apply_no_lan_header(active_ai_agent(is_local).post(&target), is_local)
                .set("Content-Type", "application/json");
            if stream {
                req = req.set("Accept", "text/event-stream");
            }
            if !api_key.trim().is_empty() {
                req = req.set("Authorization", &format!("Bearer {}", api_key.trim()));
            }
            let msg_json: Vec<Value> = messages
                .iter()
                .map(|(r, c)| json!({ "role": r, "content": c }))
                .collect();
            let body = json!({
                "model": model_name,
                "messages": msg_json,
                "stream": stream,
            });
            req.send_json(body)
                .map_err(|e| format_ureq_error(&target, e))
        }
    }
}

/// Cancellable variant of [`ai_chat_sync`] checking `cancel_flag` before the HTTP call
/// and between response body read chunks so `ai:cancel` aborts in-flight requests cleanly.
pub fn ai_chat_sync_cancellable(
    provider: &str,
    endpoint: &str,
    model: &str,
    api_key: &str,
    messages: &[(String, String)],
    cancel_flag: Option<&AtomicBool>,
) -> Result<String, String> {
    if cancel_flag.is_some_and(|f| f.load(Ordering::Acquire)) {
        return Err("Request cancelled".into());
    }

    let response = open_ai_chat_response(provider, endpoint, model, api_key, messages, false)?;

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
