//! Streaming AI parsers (Ollama NDJSON, OpenAI SSE, Anthropic SSE) with `<think>` filtering.

use super::ai_chat::{open_ai_chat_response_with_images, AiImageAttachment};
use serde_json::Value;
use std::io::{BufRead, BufReader};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub(super) const MAX_AI_STREAM_LINE_BYTES: usize = 64 * 1024;
pub(super) const MAX_AI_STREAM_BYTES: usize = 2 * 1024 * 1024;
const MAX_THINK_FALLBACK_BYTES: usize = 64 * 1024;
const AI_STREAM_COALESCE_WINDOW: Duration = Duration::from_millis(16);
const AI_STREAM_COALESCE_BYTES: usize = 32;

/// Stateful streaming sanitizer that suppresses `<think>...</think>` blocks across
/// arbitrary chunk boundaries while capturing reasoning text for reasoning-only fallback.
#[derive(Default)]
pub(crate) struct StreamingThinkFilter {
    in_think: bool,
    tag_tail: String,
    visible: String,
    thinking: String,
    trim_next_ws: bool,
}

impl StreamingThinkFilter {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    fn push_thinking(&mut self, text: &str) {
        if text.is_empty() || self.thinking.len() >= MAX_THINK_FALLBACK_BYTES {
            return;
        }
        let remaining = MAX_THINK_FALLBACK_BYTES - self.thinking.len();
        if text.len() <= remaining {
            self.thinking.push_str(text);
        } else {
            let mut cut = remaining;
            while cut > 0 && !text.is_char_boundary(cut) {
                cut -= 1;
            }
            self.thinking.push_str(&text[..cut]);
        }
    }

    fn emit_visible(&mut self, out: &mut String, text: &str) {
        if text.is_empty() {
            return;
        }
        if self.trim_next_ws {
            let should_trim = self.visible.trim().is_empty()
                || self
                    .visible
                    .chars()
                    .last()
                    .is_some_and(|c| c.is_whitespace());
            if should_trim {
                let trimmed = text.trim_start();
                if trimmed.is_empty() {
                    return;
                }
                self.trim_next_ws = false;
                self.visible.push_str(trimmed);
                out.push_str(trimmed);
                return;
            }
            self.trim_next_ws = false;
        }
        self.visible.push_str(text);
        out.push_str(text);
    }

    pub(crate) fn push_reasoning(&mut self, text: &str) {
        self.push_thinking(text);
    }

    pub(crate) fn push(&mut self, chunk: &str) -> String {
        if chunk.is_empty() {
            return String::new();
        }
        self.tag_tail.push_str(chunk);
        let mut out = String::new();

        while !self.tag_tail.is_empty() {
            let target_tag = if self.in_think { "</think>" } else { "<think>" };
            let Some(lt_idx) = self.tag_tail.find('<') else {
                let rest = std::mem::take(&mut self.tag_tail);
                if self.in_think {
                    self.push_thinking(&rest);
                } else {
                    self.emit_visible(&mut out, &rest);
                }
                break;
            };

            if lt_idx > 0 {
                let prefix = self.tag_tail[..lt_idx].to_string();
                self.tag_tail.drain(..lt_idx);
                if self.in_think {
                    self.push_thinking(&prefix);
                } else {
                    self.emit_visible(&mut out, &prefix);
                }
            }

            if self.tag_tail.len() < target_tag.len() {
                if target_tag
                    .as_bytes()
                    .get(..self.tag_tail.len())
                    .is_some_and(|prefix| prefix.eq_ignore_ascii_case(self.tag_tail.as_bytes()))
                {
                    break;
                }
                let ch = self.tag_tail.remove(0);
                if self.in_think {
                    let mut buf = [0u8; 4];
                    self.push_thinking(ch.encode_utf8(&mut buf));
                } else {
                    let mut buf = [0u8; 4];
                    self.emit_visible(&mut out, ch.encode_utf8(&mut buf));
                }
            } else if self
                .tag_tail
                .as_bytes()
                .get(..target_tag.len())
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case(target_tag.as_bytes()))
            {
                self.tag_tail.drain(..target_tag.len());
                if self.in_think {
                    self.in_think = false;
                    self.trim_next_ws = true;
                } else {
                    self.in_think = true;
                }
            } else {
                let ch = self.tag_tail.remove(0);
                if self.in_think {
                    let mut buf = [0u8; 4];
                    self.push_thinking(ch.encode_utf8(&mut buf));
                } else {
                    let mut buf = [0u8; 4];
                    self.emit_visible(&mut out, ch.encode_utf8(&mut buf));
                }
            }
        }

        out
    }

    /// Flushes any buffered partial tag tail and resolves final text (or reasoning-only fallback).
    pub(crate) fn finish(mut self) -> Result<(String, String), String> {
        let mut trailing = String::new();
        if !self.tag_tail.is_empty() {
            let tail = std::mem::take(&mut self.tag_tail);
            if self.in_think {
                self.push_thinking(&tail);
            } else {
                self.emit_visible(&mut trailing, &tail);
            }
        }
        let cleaned = self.visible.trim();
        if !cleaned.is_empty() {
            return Ok((trailing, cleaned.to_string()));
        }
        let fallback = self.thinking.trim();
        if !fallback.is_empty() {
            return Ok((fallback.to_string(), fallback.to_string()));
        }
        Err("AI returned an empty response".into())
    }
}

struct StreamBatcher<F: FnMut(&str, &str)> {
    pending_delta: String,
    full_text: String,
    last_flush: Instant,
    emitted_any: bool,
    on_chunk: F,
}

impl<F: FnMut(&str, &str)> StreamBatcher<F> {
    fn new(on_chunk: F) -> Self {
        Self {
            pending_delta: String::new(),
            full_text: String::new(),
            last_flush: Instant::now(),
            emitted_any: false,
            on_chunk,
        }
    }

    fn push(&mut self, delta: &str) {
        if delta.is_empty() {
            return;
        }
        self.pending_delta.push_str(delta);
        self.full_text.push_str(delta);
        if !self.emitted_any
            || self.pending_delta.len() >= AI_STREAM_COALESCE_BYTES
            || self.last_flush.elapsed() >= AI_STREAM_COALESCE_WINDOW
        {
            self.flush();
        }
    }

    fn flush(&mut self) {
        if self.pending_delta.is_empty() {
            return;
        }
        (self.on_chunk)(&self.pending_delta, &self.full_text);
        self.pending_delta.clear();
        self.last_flush = Instant::now();
        self.emitted_any = true;
    }
}

pub(super) fn read_bounded_line<R: BufRead>(
    reader: &mut R,
    max_line_bytes: usize,
    total_bytes: &mut usize,
    max_total_bytes: usize,
) -> Result<Option<String>, String> {
    let mut buf = Vec::new();
    loop {
        let available = reader
            .fill_buf()
            .map_err(|e| format!("Failed reading AI stream: {e}"))?;
        if available.is_empty() {
            if buf.is_empty() {
                return Ok(None);
            }
            break;
        }
        if let Some(nl_pos) = available.iter().position(|&b| b == b'\n') {
            let take_len = nl_pos + 1;
            if buf.len() + take_len > max_line_bytes {
                return Err(format!(
                    "AI stream line exceeded {} KiB limit",
                    max_line_bytes / 1024
                ));
            }
            if *total_bytes + take_len > max_total_bytes {
                return Err(format!(
                    "AI stream response exceeded {} MiB limit",
                    max_total_bytes / (1024 * 1024)
                ));
            }
            buf.extend_from_slice(&available[..take_len]);
            *total_bytes += take_len;
            reader.consume(take_len);
            break;
        } else {
            let take_len = available.len();
            if buf.len() + take_len > max_line_bytes {
                return Err(format!(
                    "AI stream line exceeded {} KiB limit",
                    max_line_bytes / 1024
                ));
            }
            if *total_bytes + take_len > max_total_bytes {
                return Err(format!(
                    "AI stream response exceeded {} MiB limit",
                    max_total_bytes / (1024 * 1024)
                ));
            }
            buf.extend_from_slice(available);
            *total_bytes += take_len;
            reader.consume(take_len);
        }
    }
    let line = String::from_utf8(buf).map_err(|e| format!("Invalid UTF-8 in AI stream: {e}"))?;
    Ok(Some(line))
}

fn extract_stream_error_message(parsed: &Value) -> Option<String> {
    if let Some(err) = parsed.get("error") {
        if let Some(msg) = err.as_str().map(str::trim).filter(|s| !s.is_empty()) {
            return Some(msg.to_string());
        }
        if let Some(msg) = err
            .get("message")
            .and_then(|m| m.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return Some(msg.to_string());
        }
        return Some("AI provider returned a stream error".to_string());
    }
    None
}

pub(super) fn parse_ollama_ndjson_stream<R: BufRead, F: FnMut(&str, &str)>(
    mut reader: R,
    cancel_flag: Option<&AtomicBool>,
    on_chunk: F,
) -> Result<String, String> {
    let mut filter = StreamingThinkFilter::new();
    let mut batcher = StreamBatcher::new(on_chunk);
    let mut total_bytes = 0usize;

    loop {
        if cancel_flag.is_some_and(|f| f.load(Ordering::Acquire)) {
            return Err("Request cancelled".into());
        }
        let Some(line) = read_bounded_line(
            &mut reader,
            MAX_AI_STREAM_LINE_BYTES,
            &mut total_bytes,
            MAX_AI_STREAM_BYTES,
        )?
        else {
            break;
        };
        if cancel_flag.is_some_and(|f| f.load(Ordering::Acquire)) {
            return Err("Request cancelled".into());
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let parsed: Value = serde_json::from_str(trimmed)
            .map_err(|e| format!("Invalid Ollama stream JSON: {e}"))?;
        if let Some(err) = extract_stream_error_message(&parsed) {
            return Err(err);
        }
        if let Some(thinking) = parsed
            .get("message")
            .and_then(|m| m.get("thinking"))
            .or_else(|| parsed.get("thinking"))
            .and_then(|t| t.as_str())
        {
            filter.push_reasoning(thinking);
        }
        if let Some(text) = parsed
            .get("message")
            .and_then(|m| m.get("content"))
            .or_else(|| parsed.get("response"))
            .and_then(|c| c.as_str())
        {
            let visible = filter.push(text);
            batcher.push(&visible);
        }
        if parsed.get("done").and_then(|d| d.as_bool()) == Some(true) {
            break;
        }
    }

    let (trailing, final_text) = filter.finish()?;
    batcher.push(&trailing);
    batcher.flush();
    Ok(final_text)
}

pub(super) fn parse_openai_sse_stream<R: BufRead, F: FnMut(&str, &str)>(
    mut reader: R,
    cancel_flag: Option<&AtomicBool>,
    on_chunk: F,
) -> Result<String, String> {
    let mut filter = StreamingThinkFilter::new();
    let mut batcher = StreamBatcher::new(on_chunk);
    let mut total_bytes = 0usize;

    loop {
        if cancel_flag.is_some_and(|f| f.load(Ordering::Acquire)) {
            return Err("Request cancelled".into());
        }
        let Some(line) = read_bounded_line(
            &mut reader,
            MAX_AI_STREAM_LINE_BYTES,
            &mut total_bytes,
            MAX_AI_STREAM_BYTES,
        )?
        else {
            break;
        };
        if cancel_flag.is_some_and(|f| f.load(Ordering::Acquire)) {
            return Err("Request cancelled".into());
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() || trimmed.starts_with(':') {
            continue;
        }
        let Some(rest) = trimmed.strip_prefix("data:") else {
            continue;
        };
        let payload = rest.trim();
        if payload.is_empty() {
            continue;
        }
        if payload == "[DONE]" {
            break;
        }
        let parsed: Value = serde_json::from_str(payload)
            .map_err(|e| format!("Invalid OpenAI stream JSON: {e}"))?;
        if let Some(err) = extract_stream_error_message(&parsed) {
            return Err(err);
        }
        if let Some(choice) = parsed.get("choices").and_then(|c| c.get(0)) {
            if let Some(delta) = choice.get("delta") {
                if let Some(reasoning) = delta
                    .get("reasoning_content")
                    .or_else(|| delta.get("reasoning"))
                    .and_then(|v| v.as_str())
                {
                    filter.push_reasoning(reasoning);
                }
                if let Some(text) = delta.get("content").and_then(|v| v.as_str()) {
                    let visible = filter.push(text);
                    batcher.push(&visible);
                } else if let Some(blocks) = delta.get("content").and_then(|v| v.as_array()) {
                    for blk in blocks {
                        let blk_type = blk.get("type").and_then(|v| v.as_str()).unwrap_or("");
                        if !blk_type.is_empty() && blk_type != "text" {
                            continue;
                        }
                        if let Some(text) = blk.get("text").and_then(|v| v.as_str()) {
                            let visible = filter.push(text);
                            batcher.push(&visible);
                        }
                    }
                }
            } else if let Some(msg) = choice.get("message") {
                if let Some(text) = msg.get("content").and_then(|v| v.as_str()) {
                    let visible = filter.push(text);
                    batcher.push(&visible);
                }
            }
        }
    }

    let (trailing, final_text) = filter.finish()?;
    batcher.push(&trailing);
    batcher.flush();
    Ok(final_text)
}

pub(super) fn parse_anthropic_sse_stream<R: BufRead, F: FnMut(&str, &str)>(
    mut reader: R,
    cancel_flag: Option<&AtomicBool>,
    on_chunk: F,
) -> Result<String, String> {
    let mut filter = StreamingThinkFilter::new();
    let mut batcher = StreamBatcher::new(on_chunk);
    let mut total_bytes = 0usize;
    let mut current_event = String::new();

    loop {
        if cancel_flag.is_some_and(|f| f.load(Ordering::Acquire)) {
            return Err("Request cancelled".into());
        }
        let Some(line) = read_bounded_line(
            &mut reader,
            MAX_AI_STREAM_LINE_BYTES,
            &mut total_bytes,
            MAX_AI_STREAM_BYTES,
        )?
        else {
            break;
        };
        if cancel_flag.is_some_and(|f| f.load(Ordering::Acquire)) {
            return Err("Request cancelled".into());
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            current_event.clear();
            continue;
        }
        if trimmed.starts_with(':') {
            continue;
        }
        if let Some(ev) = trimmed.strip_prefix("event:") {
            current_event = ev.trim().to_string();
            continue;
        }
        let Some(rest) = trimmed.strip_prefix("data:") else {
            continue;
        };
        let payload = rest.trim();
        if payload.is_empty() {
            continue;
        }
        let parsed: Value = serde_json::from_str(payload)
            .map_err(|e| format!("Invalid Anthropic stream JSON: {e}"))?;
        let ev_type = parsed
            .get("type")
            .and_then(|t| t.as_str())
            .unwrap_or(current_event.as_str());
        if ev_type == "error" || parsed.get("error").is_some() {
            let err_msg = extract_stream_error_message(&parsed)
                .unwrap_or_else(|| "Anthropic stream error".to_string());
            return Err(err_msg);
        }
        if ev_type == "content_block_delta" {
            if let Some(delta) = parsed.get("delta") {
                let delta_type = delta.get("type").and_then(|t| t.as_str()).unwrap_or("");
                if delta_type == "text_delta" {
                    if let Some(text) = delta.get("text").and_then(|t| t.as_str()) {
                        let visible = filter.push(text);
                        batcher.push(&visible);
                    }
                } else if delta_type == "thinking_delta" {
                    if let Some(thinking) = delta.get("thinking").and_then(|t| t.as_str()) {
                        filter.push_reasoning(thinking);
                    }
                }
            }
        } else if ev_type == "message_stop" {
            break;
        }
    }

    let (trailing, final_text) = filter.finish()?;
    batcher.push(&trailing);
    batcher.flush();
    Ok(final_text)
}

/// Streaming variant of [`super::ai_chat_sync_cancellable`] parsing Ollama NDJSON and
/// OpenAI/Anthropic SSE line-by-line, filtering `<think>...</think>` blocks safely across
/// chunk boundaries, coalescing high-frequency tokens, and honoring `cancel_flag`.
#[cfg_attr(not(test), allow(dead_code))]
pub fn ai_chat_stream_cancellable<F>(
    provider: &str,
    endpoint: &str,
    model: &str,
    api_key: &str,
    messages: &[(String, String)],
    cancel_flag: Option<&AtomicBool>,
    on_chunk: F,
) -> Result<String, String>
where
    F: FnMut(&str, &str),
{
    ai_chat_stream_cancellable_with_images(
        provider,
        endpoint,
        model,
        api_key,
        messages,
        &[],
        cancel_flag,
        on_chunk,
    )
}

/// Multimodal variant of [`ai_chat_stream_cancellable`] attaching validated raster images to
/// the last user message.
#[allow(clippy::too_many_arguments)]
pub fn ai_chat_stream_cancellable_with_images<F>(
    provider: &str,
    endpoint: &str,
    model: &str,
    api_key: &str,
    messages: &[(String, String)],
    attachments: &[AiImageAttachment],
    cancel_flag: Option<&AtomicBool>,
    on_chunk: F,
) -> Result<String, String>
where
    F: FnMut(&str, &str),
{
    if cancel_flag.is_some_and(|f| f.load(Ordering::Acquire)) {
        return Err("Request cancelled".into());
    }
    let response = open_ai_chat_response_with_images(
        provider,
        endpoint,
        model,
        api_key,
        messages,
        attachments,
        true,
    )?;
    let reader = BufReader::new(response.into_reader());
    match provider.trim().to_ascii_lowercase().as_str() {
        "ollama" => parse_ollama_ndjson_stream(reader, cancel_flag, on_chunk),
        "anthropic" => parse_anthropic_sse_stream(reader, cancel_flag, on_chunk),
        _ => parse_openai_sse_stream(reader, cancel_flag, on_chunk),
    }
}

#[cfg(test)]
mod tests {
    use super::StreamingThinkFilter;

    #[test]
    fn think_filter_handles_turkish_cjk_and_emoji_without_panicking() {
        let mut filter = StreamingThinkFilter::new();
        let mut visible = String::new();
        for chunk in [
            "<",
            "İ",
            "ğüşöç",
            "<t",
            "日本語",
            "<th",
            "🚀",
            "<think>gizliüşö",
            "</think>",
            "Merhaba 🚀 日本語",
        ] {
            visible.push_str(&filter.push(chunk));
        }
        let (trailing, cleaned) = filter.finish().expect("finish should succeed");
        visible.push_str(&trailing);
        assert!(cleaned.contains("Merhaba 🚀 日本語"));
        assert!(cleaned.contains("İğüşöç"));
        assert!(!cleaned.contains("gizliüşö"));
        assert!(visible.contains("Merhaba"));
    }
}
