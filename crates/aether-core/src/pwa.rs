//! SSRF-safe W3C Web App Manifest parser and deterministic PWA installer model.

use std::net::IpAddr;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use url::Url;

use crate::models::now_millis;
use crate::net::is_ssrf_blocked_ip;

pub(crate) const MAX_MANIFEST_JSON_BYTES: usize = 1024 * 1024;
const MAX_MANIFEST_ICONS: usize = 32;
const MAX_MANIFEST_NAME_LEN: usize = 128;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DisplayMode {
    #[default]
    Standalone,
    MinimalUi,
    Fullscreen,
    Browser,
    WindowControlsOverlay,
}

impl DisplayMode {
    pub fn from_manifest_str(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "standalone" => Some(Self::Standalone),
            "minimal-ui" => Some(Self::MinimalUi),
            "fullscreen" => Some(Self::Fullscreen),
            "browser" => Some(Self::Browser),
            "window-controls-overlay" => Some(Self::WindowControlsOverlay),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManifestIcon {
    pub src: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sizes: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mime_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub purpose: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledWebApp {
    pub app_id: String,
    pub manifest_url: String,
    pub start_url: String,
    pub scope: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub short_name: Option<String>,
    #[serde(default)]
    pub display: DisplayMode,
    #[serde(default)]
    pub window_controls_overlay: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme_color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background_color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon_url: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub icons: Vec<ManifestIcon>,
    pub workspace_id: String,
    pub installed_at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shortcut_path: Option<String>,
}

/// Computes a deterministic, OS-safe PWA identifier (`pwa-<16 hex>`) from a canonical URL.
pub(crate) fn deterministic_app_id(canonical_key: &str) -> String {
    let normalized = Url::parse(canonical_key.trim())
        .map(|u| u.as_str().to_string())
        .unwrap_or_else(|_| canonical_key.trim().to_ascii_lowercase());
    let digest = Sha256::digest(normalized.as_bytes());
    let mut hex = String::with_capacity(16);
    for b in &digest[..8] {
        hex.push_str(&format!("{b:02x}"));
    }
    format!("pwa-{hex}")
}

/// Validates a public HTTP/HTTPS URL against SSRF rules (rejecting private/loopback/metadata IPs,
/// `.local`/`.localhost`/`.internal` hosts, embedded credentials, and control characters).
pub fn validate_public_pwa_url(raw: &str) -> Result<Url, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
        return Err("PWA URL is empty or contains control characters".to_string());
    }
    let parsed = Url::parse(trimmed).map_err(|e| format!("Invalid PWA URL: {e}"))?;
    let scheme = parsed.scheme().to_ascii_lowercase();
    if scheme != "https" && scheme != "http" {
        return Err(format!("Unsupported PWA URL scheme: {scheme}"));
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("PWA URL must not contain embedded credentials".to_string());
    }
    let host = parsed
        .host_str()
        .map(str::trim)
        .filter(|h| !h.is_empty())
        .ok_or_else(|| "PWA URL missing hostname".to_string())?;
    let host_lower = host
        .trim_matches(['[', ']'])
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if host_lower == "localhost"
        || host_lower.ends_with(".localhost")
        || host_lower.ends_with(".local")
        || host_lower.ends_with(".internal")
        || host_lower.ends_with(".arpa")
        || host_lower == "metadata.google.internal"
        || host_lower == "metadata.goog"
        || host_lower == "metadata.azure.com"
        || host_lower == "metadata.aws.internal"
        || host_lower == "instance-data"
    {
        return Err("PWA URL hostname blocked by SSRF guard".to_string());
    }
    if let Ok(ip) = host_lower.parse::<IpAddr>() {
        if is_ssrf_blocked_ip(ip) {
            return Err("PWA URL IP address blocked by SSRF guard".to_string());
        }
    }
    Ok(parsed)
}

fn same_origin(a: &Url, b: &Url) -> bool {
    a.scheme().eq_ignore_ascii_case(b.scheme())
        && a.host_str().map(str::to_ascii_lowercase) == b.host_str().map(str::to_ascii_lowercase)
        && a.port_or_known_default() == b.port_or_known_default()
}

fn sanitize_manifest_text(raw: &str, max_len: usize) -> String {
    raw.chars()
        .filter(|c| !c.is_control())
        .take(max_len)
        .collect::<String>()
        .trim()
        .to_string()
}

fn sanitize_css_color(raw: Option<&str>) -> Option<String> {
    let val = raw?.trim();
    if val.is_empty() || val.len() > 48 || val.chars().any(char::is_control) {
        return None;
    }
    let lower = val.to_ascii_lowercase();
    if lower.contains("url(") || lower.contains(';') || lower.contains('{') || lower.contains('}') {
        return None;
    }
    if val.chars().all(|c| {
        c.is_ascii_alphanumeric() || matches!(c, '#' | '(' | ')' | ',' | '.' | '%' | ' ' | '-')
    }) {
        Some(val.to_string())
    } else {
        None
    }
}

fn resolve_safe_icon_url(manifest_url: &Url, raw_src: &str) -> Option<String> {
    let trimmed = raw_src.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("data:image/png;")
        || lower.starts_with("data:image/jpeg;")
        || lower.starts_with("data:image/webp;")
    {
        return Some(trimmed.to_string());
    }
    if lower.starts_with("data:")
        || lower.starts_with("javascript:")
        || lower.starts_with("vbscript:")
    {
        return None;
    }
    let joined = manifest_url.join(trimmed).ok()?;
    validate_public_pwa_url(joined.as_str())
        .ok()
        .map(|u| u.into())
}

fn parse_icon_max_dim(sizes: Option<&str>) -> u32 {
    let Some(s) = sizes else {
        return 0;
    };
    s.split_whitespace()
        .filter_map(|tok| {
            let (w, h) = tok.split_once('x').or_else(|| tok.split_once('X'))?;
            let wv = w.parse::<u32>().ok()?;
            let hv = h.parse::<u32>().ok()?;
            Some(wv.min(hv))
        })
        .max()
        .unwrap_or(0)
}

#[derive(Debug, Deserialize)]
struct RawWebManifest {
    name: Option<String>,
    short_name: Option<String>,
    start_url: Option<String>,
    scope: Option<String>,
    display: Option<String>,
    #[serde(default)]
    display_override: Vec<String>,
    theme_color: Option<String>,
    background_color: Option<String>,
    #[serde(default)]
    icons: Vec<RawManifestIcon>,
}

#[derive(Debug, Deserialize)]
struct RawManifestIcon {
    src: Option<String>,
    sizes: Option<String>,
    #[serde(rename = "type")]
    mime_type: Option<String>,
    purpose: Option<String>,
}

/// Parses and validates a W3C Web App Manifest JSON document with strict SSRF and same-origin checks.
pub fn parse_web_app_manifest(
    manifest_json: &str,
    manifest_url: &str,
    workspace_id: &str,
) -> Result<InstalledWebApp, String> {
    if manifest_json.len() > MAX_MANIFEST_JSON_BYTES {
        return Err(format!(
            "Web App Manifest exceeds maximum size ({MAX_MANIFEST_JSON_BYTES} bytes)"
        ));
    }
    let base_url = validate_public_pwa_url(manifest_url)?;
    let raw: RawWebManifest = serde_json::from_str(manifest_json)
        .map_err(|e| format!("Invalid Web App Manifest JSON: {e}"))?;

    let start_url = match raw
        .start_url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(su) => {
            if su.chars().any(char::is_control) {
                return Err("Manifest start_url contains control characters".to_string());
            }
            let joined = base_url
                .join(su)
                .map_err(|e| format!("Invalid manifest start_url: {e}"))?;
            validate_public_pwa_url(joined.as_str())?;
            if !same_origin(&base_url, &joined) {
                return Err("Manifest start_url must be same-origin with manifest_url".to_string());
            }
            joined
        }
        None => {
            let mut fallback = base_url.clone();
            fallback.set_query(None);
            fallback.set_fragment(None);
            fallback
        }
    };

    let scope_url = match raw
        .scope
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(sc) => {
            if sc.chars().any(char::is_control) {
                return Err("Manifest scope contains control characters".to_string());
            }
            let joined = base_url
                .join(sc)
                .map_err(|e| format!("Invalid manifest scope: {e}"))?;
            validate_public_pwa_url(joined.as_str())?;
            if !same_origin(&base_url, &joined) {
                return Err("Manifest scope must be same-origin with manifest_url".to_string());
            }
            if !start_url.path().starts_with(joined.path()) {
                return Err("Manifest start_url is outside declared scope".to_string());
            }
            joined
        }
        None => {
            let mut parent = start_url.clone();
            if let Ok(mut segs) = parent.path_segments_mut() {
                segs.pop_if_empty();
                segs.pop();
                segs.push("");
            }
            parent.set_query(None);
            parent.set_fragment(None);
            parent
        }
    };

    let fallback_host = base_url.host_str().unwrap_or("Web App");
    let raw_name = raw
        .name
        .as_deref()
        .or(raw.short_name.as_deref())
        .unwrap_or(fallback_host);
    let mut name = sanitize_manifest_text(raw_name, MAX_MANIFEST_NAME_LEN);
    if name.is_empty() {
        name = fallback_host.to_string();
    }
    let short_name = raw
        .short_name
        .as_deref()
        .map(|s| sanitize_manifest_text(s, 64))
        .filter(|s| !s.is_empty());

    let display = raw
        .display
        .as_deref()
        .and_then(DisplayMode::from_manifest_str)
        .unwrap_or(DisplayMode::Standalone);
    let display_override_wco = raw
        .display_override
        .iter()
        .filter_map(|d| DisplayMode::from_manifest_str(d))
        .any(|m| m == DisplayMode::WindowControlsOverlay);
    let window_controls_overlay =
        display == DisplayMode::WindowControlsOverlay || display_override_wco;

    let mut icons = Vec::new();
    for icon in raw.icons.into_iter().take(MAX_MANIFEST_ICONS) {
        let Some(raw_src) = icon.src else {
            continue;
        };
        let Some(safe_src) = resolve_safe_icon_url(&base_url, &raw_src) else {
            continue;
        };
        icons.push(ManifestIcon {
            src: safe_src,
            sizes: icon
                .sizes
                .as_deref()
                .map(|s| sanitize_manifest_text(s, 64))
                .filter(|s| !s.is_empty()),
            mime_type: icon
                .mime_type
                .as_deref()
                .map(|s| sanitize_manifest_text(s, 64))
                .filter(|s| !s.is_empty()),
            purpose: icon
                .purpose
                .as_deref()
                .map(|s| sanitize_manifest_text(s, 64))
                .filter(|s| !s.is_empty()),
        });
    }

    let best_icon_url = icons
        .iter()
        .max_by_key(|ic| parse_icon_max_dim(ic.sizes.as_deref()))
        .map(|ic| ic.src.clone());

    let trimmed_ws = workspace_id.trim();
    let ws_id = if trimmed_ws.is_empty() {
        "ws-default".to_string()
    } else if trimmed_ws.len() <= 128
        && trimmed_ws
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        && !trimmed_ws.contains("..")
    {
        trimmed_ws.to_string()
    } else {
        return Err("Invalid workspace_id for installed web app".to_string());
    };

    Ok(InstalledWebApp {
        app_id: deterministic_app_id(start_url.as_str()),
        manifest_url: base_url.to_string(),
        start_url: start_url.to_string(),
        scope: scope_url.to_string(),
        name,
        short_name,
        display,
        window_controls_overlay,
        theme_color: sanitize_css_color(raw.theme_color.as_deref()),
        background_color: sanitize_css_color(raw.background_color.as_deref()),
        icon_url: best_icon_url,
        icons,
        workspace_id: ws_id,
        installed_at: now_millis(),
        shortcut_path: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_manifest_deterministic_id_and_wco_support() {
        let json = r##"{
            "name": "Linear",
            "short_name": "Linear",
            "start_url": "/app?team=core",
            "scope": "/",
            "display": "standalone",
            "display_override": ["window-controls-overlay", "standalone"],
            "theme_color": "#0b0d14",
            "background_color": "#0b0d14",
            "icons": [
                { "src": "/icons/64.png", "sizes": "64x64", "type": "image/png" },
                { "src": "/icons/512.png", "sizes": "512x512", "type": "image/png" },
                { "src": "javascript:alert(1)", "sizes": "1024x1024" },
                { "src": "http://169.254.169.254/ssrf.png", "sizes": "256x256" }
            ]
        }"##;
        let app1 =
            parse_web_app_manifest(json, "https://linear.app/manifest.webmanifest", "ws-work")
                .unwrap();
        let app2 =
            parse_web_app_manifest(json, "https://linear.app/manifest.webmanifest", "ws-work")
                .unwrap();

        assert_eq!(app1.app_id, app2.app_id);
        assert!(app1.app_id.starts_with("pwa-"));
        assert_eq!(app1.app_id.len(), 20);
        assert_eq!(app1.start_url, "https://linear.app/app?team=core");
        assert_eq!(app1.scope, "https://linear.app/");
        assert!(app1.window_controls_overlay);
        assert_eq!(app1.icons.len(), 2);
        assert_eq!(
            app1.icon_url.as_deref(),
            Some("https://linear.app/icons/512.png")
        );
        assert_eq!(app1.theme_color.as_deref(), Some("#0b0d14"));
    }

    #[test]
    fn rejects_ssrf_and_cross_origin_manifest_urls() {
        let valid_json = r#"{"name":"Test","start_url":"/app"}"#;
        assert!(
            parse_web_app_manifest(valid_json, "http://127.0.0.1/m.json", "ws-default").is_err()
        );
        assert!(
            parse_web_app_manifest(valid_json, "http://169.254.169.254/m.json", "ws-default")
                .is_err()
        );
        assert!(
            parse_web_app_manifest(valid_json, "https://localhost/m.json", "ws-default").is_err()
        );
        assert!(parse_web_app_manifest(
            valid_json,
            "https://metadata.google.internal/computeMetadata/v1/",
            "ws-default"
        )
        .is_err());
        assert!(parse_web_app_manifest(
            valid_json,
            "https://metadata.azure.com/metadata/instance",
            "ws-default"
        )
        .is_err());
        assert!(parse_web_app_manifest(
            valid_json,
            "https://1.0.0.127.in-addr.arpa/m.json",
            "ws-default"
        )
        .is_err());
        assert!(parse_web_app_manifest(
            valid_json,
            "https://localhost./m.json",
            "ws-default"
        )
        .is_err());
        assert!(parse_web_app_manifest(
            valid_json,
            "https://user:pass@app.example.com/m.json",
            "ws-default"
        )
        .is_err());

        let cross_origin = r#"{"name":"Evil","start_url":"https://evil.example.com/phish"}"#;
        assert!(parse_web_app_manifest(
            cross_origin,
            "https://app.example.com/manifest.json",
            "ws-default"
        )
        .is_err());

        let bad_color =
            r##"{"name":"CSS","theme_color":"red; background: url(https://evil.com)"}"##;
        let app = parse_web_app_manifest(
            bad_color,
            "https://app.example.com/manifest.json",
            "ws-default",
        )
        .unwrap();
        assert_eq!(app.theme_color, None);
    }
}
