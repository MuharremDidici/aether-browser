//! Multi-provider native tool-calling support (Ollama, OpenAI-compatible, Anthropic)
//! for the Pilot agent loop.

use super::ai_chat::{effective_ai_model, strip_think_tags};
use super::ai_errors::{
    format_http_status_error, format_ureq_error, normalize_ai_chat_endpoint,
    normalize_ollama_base_url, read_ureq_status_body,
};
use super::net::{active_ai_agent, apply_no_lan_header};
use aether_pilot::{PilotToolCall, PilotToolSpec};
use serde_json::{json, Map, Value};
use std::io::Read;
use std::sync::atomic::{AtomicBool, Ordering};

/// Maximum response body size accepted for tool-calling LLM responses (2 MiB).
pub const MAX_AI_TOOL_RESPONSE_BYTES: u64 = 2 * 1024 * 1024;

/// Structured conversation turn passed to a tool-calling LLM endpoint.
#[derive(Debug, Clone, PartialEq)]
pub enum LlmTurnMessage {
    /// System instruction message.
    System(String),
    /// User prompt message.
    User(String),
    /// Prior assistant message containing optional text and/or tool calls.
    Assistant {
        /// Optional visible assistant prose accompanying tool calls.
        text: Option<String>,
        /// Tool calls issued by the assistant in this turn.
        tool_calls: Vec<PilotToolCall>,
    },
    /// Tool execution output correlated to a prior [`PilotToolCall`].
    ToolResult {
        /// Matching [`PilotToolCall::id`].
        call_id: String,
        /// Tool name.
        name: String,
        /// Serialized tool output or error string.
        content: String,
    },
}

/// Parsed outcome of a single tool-calling LLM turn.
#[derive(Debug, Clone, PartialEq)]
pub enum LlmTurnOutcome {
    /// Model finished with a final assistant text reply.
    FinalText(String),
    /// Model requested one or more tool executions before continuing.
    ToolCalls {
        /// Optional visible assistant text emitted alongside the tool calls.
        text: Option<String>,
        /// Parsed tool calls ready for schema validation and risk gating.
        calls: Vec<PilotToolCall>,
    },
}

fn format_openai_or_ollama_tools(tools: &[PilotToolSpec]) -> Vec<Value> {
    tools
        .iter()
        .map(|spec| {
            json!({
                "type": "function",
                "function": {
                    "name": spec.name,
                    "description": spec.description,
                    "parameters": spec.input_schema,
                }
            })
        })
        .collect()
}

fn format_anthropic_tools(tools: &[PilotToolSpec]) -> Vec<Value> {
    tools
        .iter()
        .map(|spec| {
            json!({
                "name": spec.name,
                "description": spec.description,
                "input_schema": spec.input_schema,
            })
        })
        .collect()
}

/// Builds the JSON request body for Ollama, OpenAI-compatible, or Anthropic tool-calling endpoints.
pub fn build_tool_request_body(
    provider: &str,
    model: &str,
    messages: &[LlmTurnMessage],
    tools: &[PilotToolSpec],
) -> Result<Value, String> {
    if messages.is_empty() {
        return Err("No messages provided".into());
    }
    let prov = provider.trim().to_ascii_lowercase();
    let model_name = effective_ai_model(&prov, model);

    match prov.as_str() {
        "ollama" => {
            let mut msg_json = Vec::with_capacity(messages.len());
            for msg in messages {
                match msg {
                    LlmTurnMessage::System(content) => {
                        msg_json.push(json!({ "role": "system", "content": content }));
                    }
                    LlmTurnMessage::User(content) => {
                        msg_json.push(json!({ "role": "user", "content": content }));
                    }
                    LlmTurnMessage::Assistant { text, tool_calls } => {
                        let mut entry = Map::new();
                        entry.insert("role".to_string(), json!("assistant"));
                        entry.insert("content".to_string(), json!(text.as_deref().unwrap_or("")));
                        if !tool_calls.is_empty() {
                            let formatted: Vec<Value> = tool_calls
                                .iter()
                                .map(|tc| {
                                    json!({
                                        "function": {
                                            "name": tc.name,
                                            "arguments": tc.arguments,
                                        }
                                    })
                                })
                                .collect();
                            entry.insert("tool_calls".to_string(), Value::Array(formatted));
                        }
                        msg_json.push(Value::Object(entry));
                    }
                    LlmTurnMessage::ToolResult {
                        call_id: _,
                        name,
                        content,
                    } => {
                        msg_json.push(json!({
                            "role": "tool",
                            "tool_name": name,
                            "content": content,
                        }));
                    }
                }
            }
            let total_chars: usize = messages
                .iter()
                .map(|m| match m {
                    LlmTurnMessage::System(c)
                    | LlmTurnMessage::User(c)
                    | LlmTurnMessage::ToolResult { content: c, .. } => c.len(),
                    LlmTurnMessage::Assistant { text, .. } => text.as_deref().map_or(0, str::len),
                })
                .sum();
            let mut body = json!({
                "model": model_name,
                "messages": msg_json,
                "stream": false,
                "think": false,
            });
            if total_chars > 3_000 {
                let num_ctx: u32 = if total_chars > 14_000 { 24_576 } else { 16_384 };
                body["options"] = json!({ "num_ctx": num_ctx });
            }
            if !tools.is_empty() {
                body["tools"] = Value::Array(format_openai_or_ollama_tools(tools));
            }
            Ok(body)
        }
        "anthropic" => {
            let mut system_parts = Vec::new();
            let mut conv_msgs: Vec<Value> = Vec::new();
            let mut pending_tool_results: Vec<Value> = Vec::new();

            let flush_tool_results = |pending: &mut Vec<Value>, out: &mut Vec<Value>| {
                if !pending.is_empty() {
                    out.push(json!({
                        "role": "user",
                        "content": std::mem::take(pending),
                    }));
                }
            };

            for msg in messages {
                match msg {
                    LlmTurnMessage::System(content) => {
                        system_parts.push(content.as_str());
                    }
                    LlmTurnMessage::User(content) => {
                        flush_tool_results(&mut pending_tool_results, &mut conv_msgs);
                        conv_msgs.push(json!({ "role": "user", "content": content }));
                    }
                    LlmTurnMessage::Assistant { text, tool_calls } => {
                        flush_tool_results(&mut pending_tool_results, &mut conv_msgs);
                        if tool_calls.is_empty() {
                            conv_msgs.push(json!({
                                "role": "assistant",
                                "content": text.as_deref().unwrap_or(""),
                            }));
                        } else {
                            let mut blocks = Vec::new();
                            if let Some(t) = text.as_deref().filter(|s| !s.is_empty()) {
                                blocks.push(json!({ "type": "text", "text": t }));
                            }
                            for tc in tool_calls {
                                blocks.push(json!({
                                    "type": "tool_use",
                                    "id": tc.id,
                                    "name": tc.name,
                                    "input": tc.arguments,
                                }));
                            }
                            conv_msgs.push(json!({
                                "role": "assistant",
                                "content": blocks,
                            }));
                        }
                    }
                    LlmTurnMessage::ToolResult {
                        call_id,
                        name: _,
                        content,
                    } => {
                        pending_tool_results.push(json!({
                            "type": "tool_result",
                            "tool_use_id": call_id,
                            "content": content,
                        }));
                    }
                }
            }
            flush_tool_results(&mut pending_tool_results, &mut conv_msgs);

            if conv_msgs.is_empty() {
                return Err(
                    "At least one user or assistant message is required for Anthropic".into(),
                );
            }

            let mut body = json!({
                "model": model_name,
                "max_tokens": 2048,
                "messages": conv_msgs,
            });
            if !system_parts.is_empty() {
                body["system"] = json!(system_parts.join("\n"));
            }
            if !tools.is_empty() {
                body["tools"] = Value::Array(format_anthropic_tools(tools));
            }
            Ok(body)
        }
        _ => {
            let mut msg_json = Vec::with_capacity(messages.len());
            for msg in messages {
                match msg {
                    LlmTurnMessage::System(content) => {
                        msg_json.push(json!({ "role": "system", "content": content }));
                    }
                    LlmTurnMessage::User(content) => {
                        msg_json.push(json!({ "role": "user", "content": content }));
                    }
                    LlmTurnMessage::Assistant { text, tool_calls } => {
                        let mut entry = Map::new();
                        entry.insert("role".to_string(), json!("assistant"));
                        if let Some(t) = text.as_deref() {
                            entry.insert("content".to_string(), json!(t));
                        } else if tool_calls.is_empty() {
                            entry.insert("content".to_string(), json!(""));
                        } else {
                            entry.insert("content".to_string(), Value::Null);
                        }
                        if !tool_calls.is_empty() {
                            let formatted: Vec<Value> = tool_calls
                                .iter()
                                .map(|tc| {
                                    let args_str = serde_json::to_string(&tc.arguments)
                                        .unwrap_or_else(|_| "{}".to_string());
                                    json!({
                                        "id": tc.id,
                                        "type": "function",
                                        "function": {
                                            "name": tc.name,
                                            "arguments": args_str,
                                        }
                                    })
                                })
                                .collect();
                            entry.insert("tool_calls".to_string(), Value::Array(formatted));
                        }
                        msg_json.push(Value::Object(entry));
                    }
                    LlmTurnMessage::ToolResult {
                        call_id,
                        name: _,
                        content,
                    } => {
                        msg_json.push(json!({
                            "role": "tool",
                            "tool_call_id": call_id,
                            "content": content,
                        }));
                    }
                }
            }
            let mut body = json!({
                "model": model_name,
                "messages": msg_json,
                "stream": false,
            });
            if !tools.is_empty() {
                body["tools"] = Value::Array(format_openai_or_ollama_tools(tools));
            }
            Ok(body)
        }
    }
}

/// Removes `<think>...</think>` blocks completely, returning an empty string when no
/// visible text remains outside reasoning blocks.
fn strip_think_tags_strict(input: &str) -> String {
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
            break;
        }
    }
    out.trim().to_string()
}

fn parse_tool_arguments_value(raw: Option<&Value>, tool_name: &str) -> Result<Value, String> {
    match raw {
        None | Some(Value::Null) => Ok(json!({})),
        Some(Value::String(s)) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                Ok(json!({}))
            } else {
                serde_json::from_str::<Value>(trimmed).map_err(|e| {
                    format!("Invalid JSON arguments string for tool '{tool_name}': {e}")
                })
            }
        }
        Some(other) => Ok(other.clone()),
    }
}

fn parse_function_tool_calls(
    raw_calls: &[Value],
    synthetic_prefix: &str,
) -> Result<Vec<PilotToolCall>, String> {
    let mut calls = Vec::with_capacity(raw_calls.len());
    for (idx, item) in raw_calls.iter().enumerate() {
        let func = item.get("function").unwrap_or(item);
        let name = func
            .get("name")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "Tool call missing function name".to_string())?;
        let id = item
            .get("id")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| format!("{synthetic_prefix}-{}", idx + 1));
        let arguments = parse_tool_arguments_value(
            func.get("arguments").or_else(|| func.get("parameters")),
            name,
        )?;
        calls.push(PilotToolCall {
            id,
            name: name.to_string(),
            arguments,
        });
    }
    Ok(calls)
}

fn is_valid_tool_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

/// Extracts fallback `<tool_call>{...}</tool_call>` blocks emitted in plain text
/// by local models (such as `qwen3.5:9b`) ONLY when the caller opts into structured-tool
/// fallback mode. Validates tool name syntax, optional declared-tool allowlist membership,
/// and enforces object-shaped `arguments`.
fn parse_xml_tool_call_fallback(
    visible_text: &str,
    allowed_tool_names: Option<&[&str]>,
) -> Result<(Option<String>, Vec<PilotToolCall>), String> {
    let lower = visible_text.to_ascii_lowercase();
    let mut pos = 0usize;
    let mut remaining = String::new();
    let mut calls = Vec::new();

    while pos < visible_text.len() {
        let Some(rel_start) = lower[pos..].find("<tool_call>") else {
            remaining.push_str(&visible_text[pos..]);
            break;
        };
        let start = pos + rel_start;
        let after_open = start + "<tool_call>".len();
        let Some(rel_end) = lower[after_open..].find("</tool_call>") else {
            remaining.push_str(&visible_text[pos..]);
            break;
        };
        let end = after_open + rel_end;
        let inner = visible_text[after_open..end].trim();
        let next_pos = end + "</tool_call>".len();

        if !inner.starts_with('{') {
            remaining.push_str(&visible_text[pos..next_pos]);
            pos = next_pos;
            continue;
        }

        let parsed: Value = serde_json::from_str(inner)
            .map_err(|e| format!("Invalid JSON inside <tool_call> block: {e}"))?;
        let target = parsed.get("function").unwrap_or(&parsed);
        let name = target
            .get("name")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| is_valid_tool_name(s))
            .ok_or_else(|| "Fallback <tool_call> block missing valid tool name".to_string())?;
        // Ignore echoed `<tool_call>` blocks naming undeclared tools so page text cannot
        // synthesize arbitrary tool invocations.
        if let Some(allowed) = allowed_tool_names {
            if !allowed.contains(&name) {
                remaining.push_str(&visible_text[pos..next_pos]);
                pos = next_pos;
                continue;
            }
        }
        let id = parsed
            .get("id")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty() && s.len() <= 128)
            .map(str::to_string)
            .unwrap_or_else(|| format!("ollama-xml-call-{}", calls.len() + 1));
        let arguments = parse_tool_arguments_value(
            target.get("arguments").or_else(|| target.get("parameters")),
            name,
        )?;
        if !arguments.is_object() {
            return Err(format!(
                "Fallback <tool_call> arguments for '{name}' must be a JSON object"
            ));
        }

        remaining.push_str(&visible_text[pos..start]);
        calls.push(PilotToolCall {
            id,
            name: name.to_string(),
            arguments,
        });
        pos = next_pos;
    }

    let cleaned = remaining.trim();
    let text_opt = (!cleaned.is_empty()).then(|| cleaned.to_string());
    Ok((text_opt, calls))
}

fn extract_text_blocks(blocks: &[Value]) -> Option<String> {
    let mut parts = Vec::new();
    for blk in blocks {
        let blk_type = blk.get("type").and_then(|v| v.as_str()).unwrap_or("");
        if !blk_type.is_empty() && blk_type != "text" {
            continue;
        }
        if let Some(text) = blk.get("text").and_then(|v| v.as_str()) {
            let cleaned = strip_think_tags_strict(text);
            if !cleaned.is_empty() {
                parts.push(cleaned);
            }
        }
    }
    (!parts.is_empty()).then(|| parts.join("\n"))
}

/// Parses a JSON response body from Ollama, OpenAI-compatible, or Anthropic into [`LlmTurnOutcome`].
/// Fail-closed by default: plain-text `<tool_call>` XML echoes are never executed unless the caller
/// explicitly opts in via [`parse_tool_response_with_options`].
#[cfg(test)]
pub fn parse_tool_response(provider: &str, parsed: &Value) -> Result<LlmTurnOutcome, String> {
    parse_tool_response_with_options(provider, parsed, false, None)
}

/// Parses a JSON response body with explicit opt-in control over Ollama's plain-text
/// `<tool_call>{...}</tool_call>` fallback and an optional declared tool-name allowlist.
pub fn parse_tool_response_with_options(
    provider: &str,
    parsed: &Value,
    allow_xml_fallback: bool,
    allowed_tool_names: Option<&[&str]>,
) -> Result<LlmTurnOutcome, String> {
    let prov = provider.trim().to_ascii_lowercase();
    match prov.as_str() {
        "ollama" => {
            let msg = parsed
                .get("message")
                .ok_or_else(|| "Ollama response did not contain message object".to_string())?;
            let raw_content = msg.get("content").and_then(|v| v.as_str()).unwrap_or("");
            let visible = strip_think_tags_strict(raw_content);

            if let Some(raw_calls) = msg
                .get("tool_calls")
                .and_then(|v| v.as_array())
                .filter(|arr| !arr.is_empty())
            {
                let calls = parse_function_tool_calls(raw_calls, "ollama-call")?;
                let text = (!visible.is_empty()).then_some(visible);
                return Ok(LlmTurnOutcome::ToolCalls { text, calls });
            }

            if allow_xml_fallback && !visible.is_empty() {
                let (remaining, xml_calls) =
                    parse_xml_tool_call_fallback(&visible, allowed_tool_names)?;
                if !xml_calls.is_empty() {
                    return Ok(LlmTurnOutcome::ToolCalls {
                        text: remaining,
                        calls: xml_calls,
                    });
                }
            }

            let cleaned = strip_think_tags(raw_content);
            if !cleaned.trim().is_empty() {
                return Ok(LlmTurnOutcome::FinalText(cleaned));
            }
            if let Some(thinking) = msg
                .get("thinking")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                return Ok(LlmTurnOutcome::FinalText(thinking.to_string()));
            }
            Err("AI returned an empty response".into())
        }
        "anthropic" => {
            let blocks = parsed
                .get("content")
                .and_then(|v| v.as_array())
                .ok_or_else(|| "Anthropic response did not contain content array".to_string())?;
            let mut text_parts = Vec::new();
            let mut calls = Vec::new();

            for blk in blocks {
                let blk_type = blk.get("type").and_then(|v| v.as_str()).unwrap_or("");
                match blk_type {
                    "text" => {
                        if let Some(t) = blk.get("text").and_then(|v| v.as_str()) {
                            let cleaned = strip_think_tags_strict(t);
                            if !cleaned.is_empty() {
                                text_parts.push(cleaned);
                            }
                        }
                    }
                    "tool_use" => {
                        let name = blk
                            .get("name")
                            .and_then(|v| v.as_str())
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .ok_or_else(|| "Anthropic tool_use block missing name".to_string())?;
                        let id = blk
                            .get("id")
                            .and_then(|v| v.as_str())
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string)
                            .unwrap_or_else(|| format!("anthropic-call-{}", calls.len() + 1));
                        let arguments = parse_tool_arguments_value(blk.get("input"), name)?;
                        calls.push(PilotToolCall {
                            id,
                            name: name.to_string(),
                            arguments,
                        });
                    }
                    _ => {}
                }
            }

            let text = (!text_parts.is_empty()).then(|| text_parts.join("\n"));
            if !calls.is_empty() {
                return Ok(LlmTurnOutcome::ToolCalls { text, calls });
            }
            if let Some(final_text) = text {
                return Ok(LlmTurnOutcome::FinalText(final_text));
            }
            Err("AI returned an empty response".into())
        }
        _ => {
            let msg = parsed
                .get("choices")
                .and_then(|c| c.get(0))
                .and_then(|c| c.get("message"))
                .ok_or_else(|| "OpenAI response did not contain choices[0].message".to_string())?;

            let visible_text = if let Some(s) = msg.get("content").and_then(|v| v.as_str()) {
                let cleaned = strip_think_tags_strict(s);
                (!cleaned.is_empty()).then_some(cleaned)
            } else if let Some(blocks) = msg.get("content").and_then(|v| v.as_array()) {
                extract_text_blocks(blocks)
            } else {
                None
            };

            if let Some(raw_calls) = msg
                .get("tool_calls")
                .and_then(|v| v.as_array())
                .filter(|arr| !arr.is_empty())
            {
                let calls = parse_function_tool_calls(raw_calls, "openai-call")?;
                return Ok(LlmTurnOutcome::ToolCalls {
                    text: visible_text,
                    calls,
                });
            }

            if let Some(text) = visible_text {
                return Ok(LlmTurnOutcome::FinalText(text));
            }
            if let Some(raw_str) = msg.get("content").and_then(|v| v.as_str()) {
                let fallback = strip_think_tags(raw_str);
                if !fallback.trim().is_empty() {
                    return Ok(LlmTurnOutcome::FinalText(fallback));
                }
            }
            if let Some(reasoning) = msg
                .get("reasoning_content")
                .or_else(|| msg.get("reasoning"))
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                return Ok(LlmTurnOutcome::FinalText(reasoning.to_string()));
            }
            Err("AI returned an empty response".into())
        }
    }
}

fn open_ai_tool_response(
    provider: &str,
    endpoint: &str,
    model: &str,
    api_key: &str,
    messages: &[LlmTurnMessage],
    tools: &[PilotToolSpec],
) -> Result<ureq::Response, String> {
    let body = build_tool_request_body(provider, model, messages, tools)?;
    let prov = provider.trim().to_ascii_lowercase();
    let trimmed_ep = endpoint.trim().trim_end_matches('/');

    match prov.as_str() {
        "ollama" => {
            let (base, is_loopback) = normalize_ollama_base_url(endpoint)?;
            let target = format!("{base}/api/chat");
            let agent = active_ai_agent(is_loopback);
            match apply_no_lan_header(agent.post(&target), is_loopback)
                .set("Content-Type", "application/json")
                .send_json(body.clone())
            {
                Ok(resp) => Ok(resp),
                Err(ureq::Error::Status(400, resp)) => {
                    let reason = resp.status_text().to_string();
                    let err_body = read_ureq_status_body(resp);
                    if err_body.to_ascii_lowercase().contains("think") {
                        let mut fallback_body = body;
                        if let Some(obj) = fallback_body.as_object_mut() {
                            obj.remove("think");
                        }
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
            if api_key.trim().is_empty() {
                return Err("Anthropic API key is required".into());
            }
            apply_no_lan_header(active_ai_agent(is_local).post(&target), is_local)
                .set("Content-Type", "application/json")
                .set("x-api-key", api_key.trim())
                .set("anthropic-version", "2023-06-01")
                .send_json(body)
                .map_err(|e| format_ureq_error(&target, e))
        }
        _ => {
            let (target, is_local) = normalize_ai_chat_endpoint("openai", trimmed_ep)?;
            if !is_local && api_key.trim().is_empty() && target.contains("api.openai.com") {
                return Err("OpenAI API key is required".into());
            }
            let mut req = apply_no_lan_header(active_ai_agent(is_local).post(&target), is_local)
                .set("Content-Type", "application/json");
            if !api_key.trim().is_empty() {
                req = req.set("Authorization", &format!("Bearer {}", api_key.trim()));
            }
            req.send_json(body)
                .map_err(|e| format_ureq_error(&target, e))
        }
    }
}

/// Executes a cancellable non-streaming LLM turn with native tool calling across
/// Ollama, OpenAI-compatible (LM Studio / llama.cpp), and Anthropic endpoints.
pub fn ai_chat_with_tools_cancellable(
    provider: &str,
    endpoint: &str,
    model: &str,
    api_key: &str,
    messages: &[LlmTurnMessage],
    tools: &[PilotToolSpec],
    cancel_flag: Option<&AtomicBool>,
) -> Result<LlmTurnOutcome, String> {
    if cancel_flag.is_some_and(|f| f.load(Ordering::Acquire)) {
        return Err("Request cancelled".into());
    }

    let response = open_ai_tool_response(provider, endpoint, model, api_key, messages, tools)?;

    let mut reader = response.into_reader().take(MAX_AI_TOOL_RESPONSE_BYTES);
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

    let declared_names: Vec<&str> = tools.iter().map(|t| t.name).collect();
    let allow_xml_fallback = !tools.is_empty() && provider.trim().eq_ignore_ascii_case("ollama");
    parse_tool_response_with_options(provider, &parsed, allow_xml_fallback, Some(&declared_names))
}
