//! Shared translation result, error, render-mode, status, and BCP-47 validation types.

use serde::{Deserialize, Serialize};
use std::fmt;

/// Structured, localized error categories shared across Rust backend, selection bridge, and Chrome UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TranslateErrorCode {
    BlockedPrivate,
    BlockedForgetful,
    UnsupportedUrl,
    SameLanguage,
    Network,
    RateLimited,
    Timeout,
    ParseError,
    EmptyPage,
    TooLarge,
    Cancelled,
    PreviewUnavailable,
    Unknown,
}

impl TranslateErrorCode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::BlockedPrivate => "blocked-private",
            Self::BlockedForgetful => "blocked-forgetful",
            Self::UnsupportedUrl => "unsupported-url",
            Self::SameLanguage => "same-language",
            Self::Network => "network",
            Self::RateLimited => "rate-limited",
            Self::Timeout => "timeout",
            Self::ParseError => "parse-error",
            Self::EmptyPage => "empty-page",
            Self::TooLarge => "too-large",
            Self::Cancelled => "cancelled",
            Self::PreviewUnavailable => "preview-unavailable",
            Self::Unknown => "unknown",
        }
    }

    pub const fn is_retryable(self) -> bool {
        matches!(self, Self::Network | Self::RateLimited | Self::Timeout)
    }
}

/// Structured translation error pairing a stable [`TranslateErrorCode`] with a sanitized message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranslateError {
    pub code: TranslateErrorCode,
    pub message: String,
}

impl TranslateError {
    pub fn new(code: TranslateErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

impl fmt::Display for TranslateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for TranslateError {}

/// Rich result returned by single-snippet translation APIs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranslateResult {
    pub translated_text: String,
    pub detected_source_lang: Option<String>,
    pub target_lang: String,
    pub provider: String,
    pub cached: bool,
    pub truncated: bool,
}

/// Per-segment outcome inside a batch translation result (preserves partial successes).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranslateBatchItem {
    pub translated_text: String,
    pub detected_source_lang: Option<String>,
    pub ok: bool,
    pub error: Option<TranslateError>,
}

/// Rich batch translation outcome preserving order, partial results, and source detection.
#[derive(Debug, Clone)]
pub struct TranslateBatchResult {
    pub items: Vec<TranslateBatchItem>,
    #[allow(dead_code)]
    pub detected_source_lang: Option<String>,
    pub provider: String,
    pub translated_count: usize,
    pub failed_count: usize,
    #[allow(dead_code)]
    pub skipped_count: usize,
    pub first_error: Option<TranslateError>,
}

/// Rendering strategy for full-page in-place translation.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TranslateRenderMode {
    #[default]
    Replace,
    Bilingual,
}

impl TranslateRenderMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Replace => "replace",
            Self::Bilingual => "bilingual",
        }
    }

    pub fn parse(raw: &str) -> Self {
        if raw.trim().eq_ignore_ascii_case("bilingual") {
            Self::Bilingual
        } else {
            Self::Replace
        }
    }
}

/// Lifecycle state emitted in `event:translate-state` and IPC results.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TranslatePageStatus {
    #[default]
    Idle,
    Translating,
    Translated,
    Partial,
    Error,
    Cancelled,
}

impl TranslatePageStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Translating => "translating",
            Self::Translated => "translated",
            Self::Partial => "partial",
            Self::Error => "error",
            Self::Cancelled => "cancelled",
        }
    }
}

/// Validates and normalizes a BCP-47-subset language code (`auto` allowed when `allow_auto` is true).
/// Rejects query delimiters, fragments, whitespace, and malformed tokens to prevent URL/query injection.
pub fn normalize_lang_code(raw: &str, allow_auto: bool) -> Result<String, TranslateError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        if allow_auto {
            return Ok("auto".to_string());
        }
        return Err(TranslateError::new(
            TranslateErrorCode::Unknown,
            "Target language code must not be empty",
        ));
    }
    if trimmed.eq_ignore_ascii_case("auto") {
        if allow_auto {
            return Ok("auto".to_string());
        }
        return Err(TranslateError::new(
            TranslateErrorCode::Unknown,
            "Target language cannot be 'auto'",
        ));
    }
    if trimmed.len() > 20 {
        return Err(TranslateError::new(
            TranslateErrorCode::Unknown,
            "Invalid language code length",
        ));
    }
    let parts: Vec<&str> = trimmed.split('-').collect();
    if parts.is_empty() || parts.len() > 3 {
        return Err(TranslateError::new(
            TranslateErrorCode::Unknown,
            "Invalid language code format",
        ));
    }
    let base = parts[0];
    if !(2..=3).contains(&base.len()) || !base.bytes().all(|b| b.is_ascii_alphabetic()) {
        return Err(TranslateError::new(
            TranslateErrorCode::Unknown,
            "Invalid language base subtag",
        ));
    }
    let mut normalized = base.to_ascii_lowercase();
    for sub in &parts[1..] {
        if !(2..=8).contains(&sub.len()) || !sub.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return Err(TranslateError::new(
                TranslateErrorCode::Unknown,
                "Invalid language subtag",
            ));
        }
        normalized.push('-');
        if sub.len() == 2 && sub.bytes().all(|b| b.is_ascii_alphabetic()) {
            normalized.push_str(&sub.to_ascii_uppercase());
        } else if sub.len() == 4 && sub.bytes().all(|b| b.is_ascii_alphabetic()) {
            let mut chars = sub.chars();
            if let Some(first) = chars.next() {
                normalized.push(first.to_ascii_uppercase());
                for ch in chars {
                    normalized.push(ch.to_ascii_lowercase());
                }
            }
        } else {
            normalized.push_str(&sub.to_ascii_lowercase());
        }
    }
    Ok(normalized)
}

/// Returns `true` when two BCP-47 language codes represent the same effective language
/// (e.g., `en-US` == `en`, `iw` == `he`, while keeping `zh-CN` distinct from `zh-TW`).
pub fn langs_match(a: &str, b: &str) -> bool {
    let na = normalize_lang_code(a, false).unwrap_or_else(|_| a.trim().to_ascii_lowercase());
    let nb = normalize_lang_code(b, false).unwrap_or_else(|_| b.trim().to_ascii_lowercase());
    if na == nb {
        return true;
    }
    fn canon(s: &str) -> &str {
        match s {
            "iw" => "he",
            "in" => "id",
            "fil" => "tl",
            other => other,
        }
    }
    let (a_base, a_rest) = na.split_once('-').unwrap_or((na.as_str(), ""));
    let (b_base, b_rest) = nb.split_once('-').unwrap_or((nb.as_str(), ""));
    let a_canon = canon(a_base);
    let b_canon = canon(b_base);
    if a_canon != b_canon {
        return false;
    }
    if a_canon == "zh" && !a_rest.is_empty() && !b_rest.is_empty() {
        return a_rest.eq_ignore_ascii_case(b_rest);
    }
    true
}

/// Returns `true` when a DOM segment contains translatable linguistic content.
/// Allows single-character CJK ideographs/kana/hangul while skipping pure digits,
/// punctuation, symbols, bare URLs, and email addresses.
pub fn is_translatable_segment(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    if (lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("www."))
        && !trimmed.chars().any(char::is_whitespace)
    {
        return false;
    }
    if trimmed.contains('@')
        && !trimmed.chars().any(char::is_whitespace)
        && trimmed.split('@').count() == 2
        && trimmed.contains('.')
    {
        return false;
    }
    let mut alpha_count = 0usize;
    let mut has_cjk = false;
    for ch in trimmed.chars() {
        if is_cjk_char(ch) {
            has_cjk = true;
            alpha_count += 1;
        } else if ch.is_alphabetic() {
            alpha_count += 1;
        }
    }
    if has_cjk {
        true
    } else {
        alpha_count >= 2
    }
}

fn is_cjk_char(ch: char) -> bool {
    let cp = ch as u32;
    matches!(
        cp,
        0x3040..=0x30FF // Hiragana & Katakana
            | 0x3400..=0x4DBF // CJK Unified Ext A
            | 0x4E00..=0x9FFF // CJK Unified Ideographs
            | 0xAC00..=0xD7AF // Hangul Syllables
            | 0xF900..=0xFAFF // CJK Compatibility
    )
}
