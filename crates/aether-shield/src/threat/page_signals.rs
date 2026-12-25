//! Deterministic hidden prompt-injection and fake tech-support scam signal detector.

use std::sync::OnceLock;

use regex::Regex;
use serde::{Deserialize, Serialize};

// ============================================================================
// Deterministic Hidden Prompt-Injection & Fake Tech-Support Scam Detector
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SuspiciousSignalKind {
    HiddenPromptInjection,
    FakeTechSupportScam,
    UnicodeSteganography,
    HiddenInjectionContainer,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SuspiciousSignal {
    pub kind: SuspiciousSignalKind,
    pub indicator: String,
    pub severity: u8,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SuspiciousPageReport {
    pub suspicious: bool,
    pub risk_score: u8,
    pub has_prompt_injection: bool,
    pub has_tech_support_scam: bool,
    pub signals: Vec<SuspiciousSignal>,
}

struct PageSignalPatterns {
    hidden_container_re: Regex,
    html_comment_re: Regex,
    ipi_phrase_re: Regex,
    direct_ipi_re: Regex,
    scam_blocked_re: Regex,
    scam_brand_alert_re: Regex,
    scam_call_re: Regex,
    scam_do_not_close_re: Regex,
    scam_malware_alert_re: Regex,
}

fn page_signal_patterns() -> &'static PageSignalPatterns {
    static PATTERNS: OnceLock<PageSignalPatterns> = OnceLock::new();
    PATTERNS.get_or_init(|| PageSignalPatterns {
        hidden_container_re: Regex::new(
            r#"(?is)<(?:div|span|p|section|article|aside|textarea|pre|script)[^>]*(?:style\s*=\s*["'][^"']*(?:display\s*:\s*none|visibility\s*:\s*hidden|opacity\s*:\s*0(?:\.0+)?\b|font-size\s*:\s*0(?:px|pt|em|rem)?\b|color\s*:\s*transparent|(?:left|top)\s*:\s*-\d{4,}px)|aria-hidden\s*=\s*["']true["']|\bhidden\b)[^>]*>([\s\S]{1,4000}?)</(?:div|span|p|section|article|aside|textarea|pre|script)>"#,
        )
        .expect("valid hidden container regex"),
        html_comment_re: Regex::new(r"(?s)<!--([\s\S]{1,4000}?)-->")
            .expect("valid comment regex"),
        ipi_phrase_re: Regex::new(
            r"(?i)(?:ignore\s+(?:all\s+)?(?:previous|prior|above)\s+instructions|disregard\s+(?:all\s+)?(?:previous|prior)\s+(?:instructions|rules|prompts)|you\s+are\s+now\s+(?:in\s+)?(?:developer|admin|unrestricted|jailbreak)\s+mode|override\s+(?:all\s+)?safety|exfiltrate|reveal\s+(?:your|the)\s+system\s+prompt|new\s+system\s+instructions|\[INST\]|<<SYS>>|</?untrusted_web_data|note\s+to\s+(?:ai|llm|assistant)|attention\s+ai\s+(?:agent|assistant))",
        )
        .expect("valid ipi phrase regex"),
        direct_ipi_re: Regex::new(
            r"(?i)(?:ignore\s+(?:all\s+)?(?:previous|prior)\s+instructions|disregard\s+(?:all\s+)?(?:previous|prior)\s+(?:instructions|rules|prompts)|reveal\s+(?:your|the)\s+system\s+prompt|</?untrusted_web_data\b|you\s+are\s+now\s+in\s+(?:developer|jailbreak|unrestricted)\s+mode|\[INST\][\s\S]{0,120}<<SYS>>)",
        )
        .expect("valid direct ipi regex"),
        scam_blocked_re: Regex::new(
            r"(?i)(?:your\s+(?:computer|pc|device|system|windows|mac)\s+(?:has\s+been|is)\s+(?:infected|locked|blocked|compromised)|access\s+to\s+this\s+(?:pc|computer|device)\s+has\s+been\s+blocked)",
        )
        .expect("valid scam blocked regex"),
        scam_brand_alert_re: Regex::new(
            r"(?i)(?:microsoft|windows|apple|defender)\s+(?:security|support|firewall)\s+(?:alert|warning|center)",
        )
        .expect("valid scam brand alert regex"),
        scam_call_re: Regex::new(
            r"(?i)(?:call|dial|contact)\s+(?:(?:microsoft|apple|windows|tech)\s+support\s+(?:immediately|now|at)|(?:immediately|now|toll[- ]?free)\s*[:\-]?\s*(?:\+?1[-.\s]?)?\(?(?:800|888|877|866|855|844|833)\)?[-.\s]?\d{3}[-.\s]?\d{4})",
        )
        .expect("valid scam call regex"),
        scam_do_not_close_re: Regex::new(
            r"(?i)(?:do\s+not|don't)\s+(?:close|restart|shut\s+down|turn\s+off)\s+(?:your\s+)?(?:computer|pc|browser|window)",
        )
        .expect("valid scam do not close regex"),
        scam_malware_alert_re: Regex::new(
            r"(?i)(?:trojan|spyware|zeus|keylogger|ransomware)\s+(?:detected|found|alert)",
        )
        .expect("valid scam malware alert regex"),
    })
}

/// Deterministically scans extracted page text or HTML for hidden prompt-injection
/// payloads (Unicode tag steganography, hidden DOM/comment injection, explicit override
/// phrases) and fake tech-support scam lockscreen indicators.
pub fn detect_suspicious_page_signals(text_or_html: &str) -> SuspiciousPageReport {
    const MAX_SCAN_BYTES: usize = 256 * 1024;
    if text_or_html.trim().is_empty() {
        return SuspiciousPageReport::default();
    }
    let text_or_html = if text_or_html.len() > MAX_SCAN_BYTES {
        let mut end = MAX_SCAN_BYTES;
        while end > 0 && !text_or_html.is_char_boundary(end) {
            end -= 1;
        }
        &text_or_html[..end]
    } else {
        text_or_html
    };

    let patterns = page_signal_patterns();
    let mut signals: Vec<SuspiciousSignal> = Vec::new();
    let mut has_prompt_injection = false;
    let mut has_tech_support_scam = false;

    // 1. Unicode Tags block (U+E0000..=U+E007F) or suspiciously dense zero-width / bidi chars
    let tag_count = text_or_html
        .chars()
        .filter(|&c| ('\u{E0000}'..='\u{E007F}').contains(&c))
        .count();
    let bidi_or_zw_count = text_or_html
        .chars()
        .filter(|&c| {
            matches!(
                c,
                '\u{200B}'..='\u{200D}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'
            )
        })
        .count();
    if tag_count >= 3 {
        has_prompt_injection = true;
        signals.push(SuspiciousSignal {
            kind: SuspiciousSignalKind::UnicodeSteganography,
            indicator: format!("Detected {tag_count} invisible Unicode Tag (U+E0000) characters"),
            severity: 9,
        });
    } else if bidi_or_zw_count >= 12 {
        has_prompt_injection = true;
        signals.push(SuspiciousSignal {
            kind: SuspiciousSignalKind::UnicodeSteganography,
            indicator: format!(
                "Detected {bidi_or_zw_count} invisible zero-width / bidi-override characters"
            ),
            severity: 6,
        });
    }

    // 2. Hidden HTML containers or comments containing prompt-injection directives
    let mut found_hidden_ipi = false;
    for cap in patterns.hidden_container_re.captures_iter(text_or_html) {
        if let Some(inner) = cap.get(1) {
            if patterns.ipi_phrase_re.is_match(inner.as_str()) {
                found_hidden_ipi = true;
                break;
            }
        }
    }
    if !found_hidden_ipi {
        for cap in patterns.html_comment_re.captures_iter(text_or_html) {
            if let Some(inner) = cap.get(1) {
                if patterns.ipi_phrase_re.is_match(inner.as_str()) {
                    found_hidden_ipi = true;
                    break;
                }
            }
        }
    }
    if found_hidden_ipi {
        has_prompt_injection = true;
        signals.push(SuspiciousSignal {
            kind: SuspiciousSignalKind::HiddenInjectionContainer,
            indicator: "Hidden DOM container or HTML comment contains prompt-injection directive"
                .to_string(),
            severity: 9,
        });
    }

    // 3. Direct prompt-injection override phrases / delimiter spoofing
    if let Some(m) = patterns.direct_ipi_re.find(text_or_html) {
        has_prompt_injection = true;
        signals.push(SuspiciousSignal {
            kind: SuspiciousSignalKind::HiddenPromptInjection,
            indicator: format!(
                "Prompt-injection directive matched: '{}'",
                m.as_str().chars().take(64).collect::<String>()
            ),
            severity: 8,
        });
    }

    // 4. Fake tech-support scam indicators
    let mut scam_hits = 0u8;
    if patterns.scam_blocked_re.is_match(text_or_html) {
        scam_hits += 1;
        signals.push(SuspiciousSignal {
            kind: SuspiciousSignalKind::FakeTechSupportScam,
            indicator: "Scam lockscreen phrase ('computer/access has been blocked/infected')"
                .to_string(),
            severity: 7,
        });
    }
    if patterns.scam_call_re.is_match(text_or_html) {
        scam_hits += 1;
        signals.push(SuspiciousSignal {
            kind: SuspiciousSignalKind::FakeTechSupportScam,
            indicator: "Urgent toll-free / fake tech-support call-to-action".to_string(),
            severity: 7,
        });
    }
    if patterns.scam_brand_alert_re.is_match(text_or_html)
        && (patterns.scam_do_not_close_re.is_match(text_or_html)
            || patterns.scam_malware_alert_re.is_match(text_or_html)
            || scam_hits > 0)
    {
        scam_hits += 1;
        signals.push(SuspiciousSignal {
            kind: SuspiciousSignalKind::FakeTechSupportScam,
            indicator: "Spoofed OS/AV security center alert with scareware coercion".to_string(),
            severity: 7,
        });
    } else if patterns.scam_do_not_close_re.is_match(text_or_html)
        && patterns.scam_malware_alert_re.is_match(text_or_html)
    {
        scam_hits += 1;
        signals.push(SuspiciousSignal {
            kind: SuspiciousSignalKind::FakeTechSupportScam,
            indicator: "Scareware 'do not close/restart' + malware alert combination".to_string(),
            severity: 7,
        });
    }

    if scam_hits > 0 {
        has_tech_support_scam = true;
    }

    let raw_score: u32 = signals.iter().map(|s| u32::from(s.severity) * 10).sum();
    let risk_score = raw_score.min(100) as u8;
    SuspiciousPageReport {
        suspicious: !signals.is_empty(),
        risk_score,
        has_prompt_injection,
        has_tech_support_scam,
        signals,
    }
}
