use regex::Regex;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::sync::OnceLock;
use url::Url;

/// Full internal tab metadata (must NEVER be sent directly to Tab Tidier).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RawTabMetadata {
    /// Tab identifier.
    pub tab_id: String,
    /// Full URL (may include sensitive paths, query tokens, or fragments).
    pub full_url: String,
    /// Tab title.
    pub title: String,
    /// Sensitive page snippet that must never leave the device for tidying.
    pub dom_snippet: Option<String>,
    /// Whether authentication cookies are present.
    pub has_auth_cookies: bool,
}

/// Privacy-preserving Tab Tidier payload containing strictly `{ tabId, origin, title }`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TidyTabPayload {
    /// Tab identifier serialized as `"tabId"`.
    #[serde(rename = "tabId")]
    pub tab_id: String,
    /// Origin only (`scheme://host[:port]`, no path, query, fragment, or userinfo).
    pub origin: String,
    /// Tab title.
    pub title: String,
}

/// Default color palette assigned to auto-generated Tab Tidier groups.
pub const TIDY_GROUP_COLORS: &[&str] = &["indigo", "emerald", "amber", "rose", "cyan"];

/// Returns the human-readable group display name for a safe origin string.
pub fn tidy_group_display_name(origin: &str) -> String {
    if origin.is_empty() || origin == "opaque://invalid" {
        return "General".to_string();
    }
    if let Ok(parsed) = Url::parse(origin) {
        if let Some(host) = parsed.host_str() {
            let trimmed = host.strip_prefix("www.").unwrap_or(host);
            if !trimmed.is_empty() {
                return trimmed.to_string();
            }
        }
    }
    origin.to_string()
}

/// Deterministically picks a Tab Tidier group color token for `name`.
pub fn tidy_group_color(name: &str) -> &'static str {
    let hash = name.bytes().fold(0u64, |acc, b| {
        acc.wrapping_mul(31).wrapping_add(u64::from(b))
    });
    TIDY_GROUP_COLORS[(hash as usize) % TIDY_GROUP_COLORS.len()]
}

/// Group suggestion / assignment returned by Tab Tidier.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TidyGroupSummary {
    /// Display name for the tab group (e.g. `"github.com"` or `"General"`).
    pub name: String,
    /// Deterministic color token from [`TIDY_GROUP_COLORS`].
    pub color: String,
    /// Tab IDs belonging to this group.
    pub tab_ids: Vec<String>,
}

/// Groups privacy-preserving [`TidyTabPayload`] entries deterministically by safe origin host.
pub fn group_tidy_payloads(payloads: &[TidyTabPayload]) -> Vec<TidyGroupSummary> {
    let mut grouped: std::collections::BTreeMap<String, Vec<String>> =
        std::collections::BTreeMap::new();
    for item in payloads {
        let name = tidy_group_display_name(&item.origin);
        grouped.entry(name).or_default().push(item.tab_id.clone());
    }
    grouped
        .into_iter()
        .map(|(name, tab_ids)| TidyGroupSummary {
            color: tidy_group_color(&name).to_string(),
            name,
            tab_ids,
        })
        .collect()
}

/// Builds privacy-preserving `{ tabId, origin, title }` payloads, stripping URL paths/queries/secrets.
pub fn build_tidy_payloads(tabs: &[RawTabMetadata]) -> Vec<TidyTabPayload> {
    tabs.iter()
        .map(|tab| TidyTabPayload {
            tab_id: tab.tab_id.clone(),
            origin: extract_safe_origin(&tab.full_url),
            title: tab.title.clone(),
        })
        .collect()
}

fn extract_safe_origin(raw_url: &str) -> String {
    let Ok(parsed) = Url::parse(raw_url) else {
        return "opaque://invalid".to_string();
    };
    let origin = parsed.origin();
    if origin.is_tuple() {
        origin.ascii_serialization()
    } else if parsed.scheme() == "aether" {
        match parsed.host_str() {
            Some(host) => format!("aether://{host}"),
            None => "aether://internal".to_string(),
        }
    } else {
        format!("{}://opaque", parsed.scheme())
    }
}

/// Rejection reasons returned by [`sanitize_boost_css`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum CssSanitizeError {
    /// Forbidden CSS at-rule such as `@import`.
    ForbiddenAtRule(String),
    /// Forbidden external or executable `url(...)` target.
    ForbiddenUrl(String),
    /// Forbidden legacy scriptable CSS `expression(...)`.
    ForbiddenExpression,
    /// Forbidden HTML tag / `<script>` / `</style>` breakout sequence.
    ForbiddenHtmlBreakout,
    /// Forbidden legacy binding property (`-moz-binding` or `behavior`).
    ForbiddenLegacyBinding(String),
    /// Unbalanced `{` / `}` braces in stylesheet.
    UnbalancedBraces,
}

impl fmt::Display for CssSanitizeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ForbiddenAtRule(rule) => write!(f, "forbidden CSS at-rule: {rule}"),
            Self::ForbiddenUrl(target) => write!(f, "forbidden CSS url(): {target}"),
            Self::ForbiddenExpression => write!(f, "forbidden CSS expression() call"),
            Self::ForbiddenHtmlBreakout => write!(f, "forbidden HTML/script breakout in CSS"),
            Self::ForbiddenLegacyBinding(prop) => write!(f, "forbidden CSS property: {prop}"),
            Self::UnbalancedBraces => write!(f, "unbalanced CSS braces"),
        }
    }
}

impl std::error::Error for CssSanitizeError {}

fn css_comment_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?s)/\*.*?\*/").expect("valid css comment regex"))
}

fn css_url_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r#"(?is)\burl\s*\(\s*([^)]*)\s*\)"#).expect("valid css url regex"))
}

/// Strict CSS AST/token sanitizer for Site Boosts v2.
///
/// Strips comments, checks balanced braces, and rejects `@import`, external `url(http...)` /
/// `url(//...)` / `javascript:`, `expression()`, `-moz-binding`, `behavior:`, and `<script>` /
/// HTML tag breakouts.
pub fn sanitize_boost_css(raw_css: &str) -> Result<String, CssSanitizeError> {
    // Reject HTML/script tag breakouts before comment stripping (allow `>` for CSS child combinators).
    let lower_raw = raw_css.to_ascii_lowercase();
    if lower_raw.contains("<script") || lower_raw.contains("</style") || lower_raw.contains('<') {
        return Err(CssSanitizeError::ForbiddenHtmlBreakout);
    }

    let stripped_comments = css_comment_regex().replace_all(raw_css, " ").into_owned();
    let collapsed_comments = css_comment_regex().replace_all(raw_css, "").into_owned();

    // Reject CSS escape & comment-concatenation obfuscation across critical keywords.
    let deescaped: String = collapsed_comments
        .to_ascii_lowercase()
        .chars()
        .filter(|&c| c != '\\')
        .collect();

    if deescaped.contains("@import") {
        return Err(CssSanitizeError::ForbiddenAtRule("@import".to_string()));
    }
    if deescaped.contains("@charset") {
        return Err(CssSanitizeError::ForbiddenAtRule("@charset".to_string()));
    }
    if deescaped.contains("expression(") || contains_spaced_expression(&deescaped) {
        return Err(CssSanitizeError::ForbiddenExpression);
    }
    if deescaped.contains("-moz-binding") {
        return Err(CssSanitizeError::ForbiddenLegacyBinding(
            "-moz-binding".to_string(),
        ));
    }
    if deescaped.contains("behavior:") || deescaped.contains("behavior :") {
        return Err(CssSanitizeError::ForbiddenLegacyBinding(
            "behavior".to_string(),
        ));
    }

    for caps in css_url_regex().captures_iter(&stripped_comments) {
        let raw_arg = caps.get(1).map(|m| m.as_str()).unwrap_or("");
        let unquoted = raw_arg
            .trim()
            .trim_matches(|c| c == '"' || c == '\'')
            .trim();
        let target_lower: String = unquoted
            .chars()
            .filter(|c| !c.is_whitespace() && *c != '\\')
            .collect::<String>()
            .to_ascii_lowercase();

        if target_lower.is_empty() || target_lower.starts_with('#') {
            continue;
        }
        if target_lower.starts_with("http://")
            || target_lower.starts_with("https://")
            || target_lower.starts_with("//")
            || target_lower.starts_with("javascript:")
            || target_lower.starts_with("vbscript:")
            || target_lower.starts_with("data:text/html")
            || target_lower.starts_with("data:image/svg+xml")
        {
            return Err(CssSanitizeError::ForbiddenUrl(unquoted.to_string()));
        }
        // Reject any other scheme-qualified external URL in Boost CSS.
        if target_lower.contains(':')
            && !target_lower.starts_with("data:image/png")
            && !target_lower.starts_with("data:image/webp")
            && !target_lower.starts_with("data:font/woff2")
        {
            return Err(CssSanitizeError::ForbiddenUrl(unquoted.to_string()));
        }
    }

    validate_balanced_braces(&stripped_comments)?;
    Ok(stripped_comments.trim().to_string())
}

fn contains_spaced_expression(lower: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"\bexpression\s*\(").expect("valid expression regex"));
    re.is_match(lower)
}

fn validate_balanced_braces(css: &str) -> Result<(), CssSanitizeError> {
    let mut depth = 0i32;
    let mut quote: Option<char> = None;
    let mut prev_escape = false;

    for ch in css.chars() {
        if prev_escape {
            prev_escape = false;
            continue;
        }
        if ch == '\\' {
            prev_escape = true;
            continue;
        }
        if let Some(q) = quote {
            if ch == q {
                quote = None;
            }
            continue;
        }
        match ch {
            '"' | '\'' => quote = Some(ch),
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth < 0 {
                    return Err(CssSanitizeError::UnbalancedBraces);
                }
            }
            _ => {}
        }
    }

    if depth != 0 || quote.is_some() {
        return Err(CssSanitizeError::UnbalancedBraces);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_boost_css_allows_child_combinator_and_blocks_html_breakout() {
        let css = "body > main > ul > li { color: #eee; }";
        let sanitized = sanitize_boost_css(css).expect("child combinator must be allowed");
        assert_eq!(sanitized, css);

        assert_eq!(
            sanitize_boost_css("body { color: red; }</style><script>alert(1)</script>"),
            Err(CssSanitizeError::ForbiddenHtmlBreakout)
        );
        assert_eq!(
            sanitize_boost_css("body { content: '<'; }"),
            Err(CssSanitizeError::ForbiddenHtmlBreakout)
        );
    }

    #[test]
    fn group_tidy_payloads_groups_deterministically_by_origin() {
        let payloads = build_tidy_payloads(&[
            RawTabMetadata {
                tab_id: "t1".into(),
                full_url: "https://www.github.com/a/b".into(),
                title: "A".into(),
                dom_snippet: None,
                has_auth_cookies: false,
            },
            RawTabMetadata {
                tab_id: "t2".into(),
                full_url: "https://github.com/c/d".into(),
                title: "B".into(),
                dom_snippet: None,
                has_auth_cookies: false,
            },
            RawTabMetadata {
                tab_id: "t3".into(),
                full_url: "not-a-url".into(),
                title: "Bad".into(),
                dom_snippet: None,
                has_auth_cookies: false,
            },
        ]);
        let groups = group_tidy_payloads(&payloads);
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].name, "General");
        assert_eq!(groups[0].tab_ids, vec!["t3"]);
        assert_eq!(groups[1].name, "github.com");
        assert_eq!(groups[1].tab_ids, vec!["t1", "t2"]);
        assert_eq!(groups[1].color, tidy_group_color("github.com"));
    }
}
