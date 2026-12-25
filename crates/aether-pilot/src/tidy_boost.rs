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
    RE.get_or_init(|| Regex::new(r"(?s)/\*.*?(?:\*/|\z)").expect("valid css comment regex"))
}

/// Decodes CSS backslash escapes (`\hh..` up to 6 hex digits + optional trailing whitespace,
/// or `\<char>`) so obfuscations like `\40import`, `\75rl(`, and `\65xpression(` are exposed.
fn decode_css_escapes(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '\\' && i + 1 < chars.len() {
            let mut j = i + 1;
            let mut hex = String::new();
            while j < chars.len() && hex.len() < 6 && chars[j].is_ascii_hexdigit() {
                hex.push(chars[j]);
                j += 1;
            }
            if !hex.is_empty() {
                if let Ok(cp) = u32::from_str_radix(&hex, 16) {
                    if let Some(decoded) = char::from_u32(cp) {
                        out.push(decoded);
                    }
                }
                if j < chars.len() && chars[j].is_whitespace() {
                    j += 1;
                }
                i = j;
                continue;
            }
            let next = chars[i + 1];
            if next != '\n' && next != '\r' {
                out.push(next);
            }
            i += 2;
            continue;
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

fn is_allowed_inline_data_uri(target_lower: &str) -> bool {
    const ALLOWED_PREFIXES: &[&str] = &[
        "data:image/png",
        "data:image/jpeg",
        "data:image/webp",
        "data:image/gif",
        "data:font/woff2",
    ];
    ALLOWED_PREFIXES.iter().any(|prefix| {
        target_lower
            .strip_prefix(prefix)
            .is_some_and(|rest| rest.starts_with(';') || rest.starts_with(','))
    })
}

fn validate_css_url_target(raw_arg: &str) -> Result<(), CssSanitizeError> {
    let unquoted = raw_arg
        .trim()
        .trim_matches(|c| c == '"' || c == '\'')
        .trim()
        .to_string();
    let target_lower: String = unquoted
        .chars()
        .filter(|c| !c.is_whitespace() && !c.is_control())
        .collect::<String>()
        .to_ascii_lowercase();

    if target_lower.is_empty() || target_lower.starts_with('#') {
        return Ok(());
    }
    if target_lower.starts_with("http://")
        || target_lower.starts_with("https://")
        || target_lower.starts_with("//")
        || target_lower.starts_with("\\\\")
        || target_lower.starts_with("/\\")
        || target_lower.starts_with("\\/")
        || target_lower.starts_with("javascript:")
        || target_lower.starts_with("vbscript:")
        || target_lower.starts_with("data:text/html")
        || target_lower.starts_with("data:image/svg+xml")
    {
        return Err(CssSanitizeError::ForbiddenUrl(unquoted));
    }
    // Allow only explicit safe inline data URIs with a MIME delimiter (`;` or `,`);
    // reject any other scheme-qualified target or prefix spoof (`data:image/png.evil`).
    if target_lower.contains(':') && !is_allowed_inline_data_uri(&target_lower) {
        return Err(CssSanitizeError::ForbiddenUrl(unquoted));
    }
    Ok(())
}

fn scan_css_function_args<'a>(
    css: &'a str,
    fn_names: &[&'static str],
) -> Vec<(&'static str, &'a str)> {
    let mut found = Vec::new();
    let bytes = css.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_alphabetic() || bytes[i] == b'-' {
            let start = i;
            // Avoid matching inside a larger identifier (e.g. `background-image`).
            let prev_ident = start > 0
                && (bytes[start - 1].is_ascii_alphanumeric()
                    || bytes[start - 1] == b'-'
                    || bytes[start - 1] == b'_');
            while i < bytes.len()
                && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'-' || bytes[i] == b'_')
            {
                i += 1;
            }
            if !prev_ident {
                let name = &css[start..i];
                if let Some(&matched) = fn_names.iter().find(|n| name.eq_ignore_ascii_case(n)) {
                    let mut p = i;
                    while p < bytes.len() && bytes[p].is_ascii_whitespace() {
                        p += 1;
                    }
                    if bytes.get(p) == Some(&b'(') {
                        if let Some((inner, _)) = scan_css_balanced_parens(css, p) {
                            found.push((matched, inner));
                        }
                    }
                }
            }
            continue;
        }
        i += 1;
    }
    found
}

fn scan_css_balanced_parens(input: &str, open_idx: usize) -> Option<(&str, usize)> {
    let bytes = input.as_bytes();
    let mut depth = 0i32;
    let mut quote: Option<u8> = None;
    let mut escaped = false;
    let mut i = open_idx;
    while i < bytes.len() {
        let b = bytes[i];
        if escaped {
            escaped = false;
            i += 1;
            continue;
        }
        if b == b'\\' {
            escaped = true;
            i += 1;
            continue;
        }
        if let Some(q) = quote {
            if b == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        match b {
            b'"' | b'\'' => quote = Some(b),
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return Some((&input[open_idx + 1..i], i + 1));
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

fn extract_quoted_strings(input: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let bytes = input.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'"' || bytes[i] == b'\'' {
            let q = bytes[i];
            let start = i + 1;
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\\' {
                    i += 2;
                    continue;
                }
                if bytes[i] == q {
                    break;
                }
                i += 1;
            }
            out.push(&input[start..i.min(bytes.len())]);
            if i < bytes.len() {
                i += 1;
            }
            continue;
        }
        i += 1;
    }
    out
}

/// Strict CSS AST/token sanitizer for Site Boosts v2.
///
/// Strips comments, decodes CSS hex escapes, checks balanced braces, and rejects `@import`,
/// `@charset`, external `url()`/`image-set()`/`-webkit-image-set()`/`image()`/`src()` targets,
/// `expression()`, `-moz-binding`, `behavior:`, and `<script>` / HTML tag breakouts.
pub fn sanitize_boost_css(raw_css: &str) -> Result<String, CssSanitizeError> {
    // Reject HTML/script tag breakouts before comment stripping (allow `>` for CSS child combinators).
    let lower_raw = raw_css.to_ascii_lowercase();
    if lower_raw.contains("<script") || lower_raw.contains("</style") || lower_raw.contains('<') {
        return Err(CssSanitizeError::ForbiddenHtmlBreakout);
    }

    let stripped_comments = css_comment_regex().replace_all(raw_css, " ").into_owned();
    let collapsed_comments = css_comment_regex().replace_all(raw_css, "").into_owned();

    // Decode CSS hex/char escapes & comment-concatenation obfuscation across critical keywords.
    let deescaped = decode_css_escapes(&collapsed_comments).to_ascii_lowercase();
    if deescaped.contains("<script") || deescaped.contains("</style") || deescaped.contains('<') {
        return Err(CssSanitizeError::ForbiddenHtmlBreakout);
    }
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

    // Inspect BOTH raw (preserves literal `\\`, `/\`, `\/` before escape decoding) and
    // single-decoded CSS (exposes hex-escaped `\75rl`, `\2f\2f`, `\5c\5c`) without double-decoding.
    let decoded_for_urls = decode_css_escapes(&stripped_comments);
    for source in [stripped_comments.as_str(), decoded_for_urls.as_str()] {
        for (fn_name, arg) in scan_css_function_args(
            source,
            &["url", "image-set", "-webkit-image-set", "image", "src"],
        ) {
            if fn_name.eq_ignore_ascii_case("url") || fn_name.eq_ignore_ascii_case("src") {
                validate_css_url_target(arg)?;
            } else {
                // image-set()/image() may embed raw quoted strings or nested url(...) calls.
                for q in extract_quoted_strings(arg) {
                    validate_css_url_target(q)?;
                }
                for (_, nested) in scan_css_function_args(arg, &["url", "src"]) {
                    validate_css_url_target(nested)?;
                }
                for part in arg.split(',') {
                    let first_tok = part.split_whitespace().next().unwrap_or("");
                    if !first_tok.is_empty()
                        && !first_tok.starts_with('"')
                        && !first_tok.starts_with('\'')
                        && !first_tok.to_ascii_lowercase().starts_with("url(")
                        && !first_tok.to_ascii_lowercase().starts_with("src(")
                    {
                        validate_css_url_target(first_tok)?;
                    }
                }
            }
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
    fn sanitize_boost_css_decodes_hex_escapes_and_blocks_image_set_image_src() {
        assert_eq!(
            sanitize_boost_css(r"\40import url(https://evil.example/a.css);"),
            Err(CssSanitizeError::ForbiddenAtRule("@import".to_string()))
        );
        assert_eq!(
            sanitize_boost_css(r"div { width: \65xpression(alert(1)); }"),
            Err(CssSanitizeError::ForbiddenExpression)
        );
        assert!(matches!(
            sanitize_boost_css(r"div { background: \75rl(https://evil.example/x.png); }"),
            Err(CssSanitizeError::ForbiddenUrl(_))
        ));
        assert!(matches!(
            sanitize_boost_css(
                r#"div { background-image: image-set("https://evil.example/a.png" 1x); }"#
            ),
            Err(CssSanitizeError::ForbiddenUrl(_))
        ));
        assert!(matches!(
            sanitize_boost_css(
                r#"div { background-image: -webkit-image-set(url("//evil.example/b.png") 2x); }"#
            ),
            Err(CssSanitizeError::ForbiddenUrl(_))
        ));
        assert!(matches!(
            sanitize_boost_css(r#"div { background-image: image("https://evil.example/c.png"); }"#),
            Err(CssSanitizeError::ForbiddenUrl(_))
        ));
        assert!(matches!(
            sanitize_boost_css(r#"div { background-image: src("https://evil.example/d.png"); }"#),
            Err(CssSanitizeError::ForbiddenUrl(_))
        ));
        assert!(sanitize_boost_css(
            r#"div { background-image: src("data:image/webp;base64,AA=="); }"#
        )
        .is_ok());
    }

    #[test]
    fn sanitize_boost_css_closes_sec32_mime_slash_image_set_and_unclosed_comment_gaps() {
        for bad in [
            r#"div { background: url(data:image/png+xml;base64,AA==); }"#,
            r#"div { background: url(data:image/pngfoo;base64,AA==); }"#,
            r#"div { background: url(\\evil.example/a.png); }"#,
            r#"div { background: url(/\evil.example/a.png); }"#,
            r#"div { background: url(\/evil.example/a.png); }"#,
            r#"div { background-image: image-set(//evil.example/a.png 1x); }"#,
        ] {
            assert!(
                matches!(
                    sanitize_boost_css(bad),
                    Err(CssSanitizeError::ForbiddenUrl(_))
                ),
                "expected ForbiddenUrl for `{bad}`, got {:?}",
                sanitize_boost_css(bad)
            );
        }
        // Unclosed block comment is stripped cleanly instead of leaking tail payload.
        let cleaned =
            sanitize_boost_css("body { color: #fff; } /* @import url(https://evil.example/x.css);")
                .expect("unclosed comment should be stripped");
        assert_eq!(cleaned, "body { color: #fff; }");
        assert!(sanitize_boost_css("div { background: url(data:image/png,AA==); }").is_ok());
        assert!(sanitize_boost_css("div { background: url(data:image/png;base64,AA==); }").is_ok());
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
