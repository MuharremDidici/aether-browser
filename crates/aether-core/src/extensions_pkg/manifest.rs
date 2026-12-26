//! Extension `manifest.json` parsing, MV2 opt-in policy, and CWS update2 XML parsing.

use super::crx::PublisherKeyPin;
use super::is_valid_chromium_id;
use crate::storage::decode_html_entities;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use url::Url;

/// Parsed Chrome extension `manifest.json` metadata (MV2 & MV3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtensionManifest {
    pub name: String,
    pub version: String,
    pub manifest_version: u8,
    pub description: String,
    pub permissions: Vec<String>,
    pub host_permissions: Vec<String>,
    #[serde(default)]
    pub icons: BTreeMap<String, String>,
    #[serde(default)]
    pub update_url: Option<String>,
    #[serde(default)]
    pub key: Option<String>,
    #[serde(default)]
    pub default_popup: Option<String>,
    #[serde(default)]
    pub side_panel_path: Option<String>,
}

/// Picks the best icon relative path from a `manifest.json` `"icons"` map (preferring crisp sizes).
pub fn select_best_extension_icon(icons: &BTreeMap<String, String>) -> Option<&str> {
    for preferred in ["128", "64", "48", "96", "32", "256", "16"] {
        if let Some(path) = icons.get(preferred).map(String::as_str) {
            if !path.trim().is_empty() {
                return Some(path);
            }
        }
    }
    icons
        .iter()
        .max_by_key(|(size, _)| size.trim().parse::<u32>().unwrap_or(0))
        .map(|(_, path)| path.as_str())
        .filter(|p| !p.trim().is_empty())
}

/// Parses and validates an extension's `manifest.json` (MV2 or MV3).
pub fn parse_manifest_json(raw: &str) -> Result<ExtensionManifest, String> {
    let val: serde_json::Value =
        serde_json::from_str(raw).map_err(|e| format!("Invalid manifest.json: {e}"))?;
    let obj = val
        .as_object()
        .ok_or_else(|| "manifest.json root must be a JSON object".to_string())?;

    let mv_u64 = obj
        .get("manifest_version")
        .and_then(|v| v.as_u64())
        .ok_or_else(|| "manifest.json missing numeric manifest_version".to_string())?;
    let manifest_version = match mv_u64 {
        2 => 2u8,
        3 => 3u8,
        other => return Err(format!("Unsupported manifest_version: {other}")),
    };

    let name = obj
        .get("name")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "manifest.json missing non-empty name".to_string())?
        .to_string();

    let version = obj
        .get("version")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "manifest.json missing non-empty version".to_string())?
        .to_string();

    let description = obj
        .get("description")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();

    let extract_str_vec = |key: &str| -> Vec<String> {
        obj.get(key)
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|item| item.as_str().map(str::trim))
                    .filter(|s| !s.is_empty())
                    .map(String::from)
                    .collect()
            })
            .unwrap_or_default()
    };

    let icons = obj
        .get("icons")
        .and_then(|v| v.as_object())
        .map(|map| {
            map.iter()
                .filter_map(|(k, v)| {
                    let size = k.trim();
                    let rel = v.as_str()?.trim();
                    if size.is_empty() || rel.is_empty() {
                        None
                    } else {
                        Some((size.to_string(), rel.to_string()))
                    }
                })
                .collect::<BTreeMap<String, String>>()
        })
        .unwrap_or_default();

    let update_url = obj
        .get("update_url")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from);

    let key = obj
        .get("key")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from);

    let default_popup = obj
        .get("action")
        .or_else(|| obj.get("browser_action"))
        .or_else(|| obj.get("page_action"))
        .and_then(|v| v.get("default_popup"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.trim_start_matches('/').to_string());

    let side_panel_path = obj
        .get("side_panel")
        .and_then(|v| v.get("default_path"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.trim_start_matches('/').to_string());

    Ok(ExtensionManifest {
        name,
        version,
        manifest_version,
        description,
        permissions: extract_str_vec("permissions"),
        host_permissions: extract_str_vec("host_permissions"),
        icons,
        update_url,
        key,
        default_popup,
        side_panel_path,
    })
}

/// Explicit opt-in policy governing legacy Manifest V2 extensions (e.g. uBlock Origin).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mv2Policy {
    /// Whether legacy MV2 extensions are opted in (`false` by default).
    pub enabled: bool,
    /// Optional explicit allowlist of MV2 32-char Chromium IDs. Empty = allow any MV2 when `enabled`.
    pub allowlist_ids: BTreeSet<String>,
}

impl Mv2Policy {
    /// Creates an opt-in MV2 policy allowing all MV2 extensions.
    pub fn opt_in_all() -> Self {
        Self {
            enabled: true,
            allowlist_ids: BTreeSet::new(),
        }
    }

    /// Validates whether `manifest_version` for `chromium_id` is permitted.
    pub fn validate(&self, manifest_version: u8, chromium_id: &str) -> Result<(), String> {
        match manifest_version {
            3 => Ok(()),
            2 => {
                if !self.enabled {
                    return Err(
                        "Legacy Manifest V2 support requires explicit MV2 opt-in".to_string()
                    );
                }
                if !self.allowlist_ids.is_empty() && !self.allowlist_ids.contains(chromium_id) {
                    return Err(format!(
                        "MV2 extension '{chromium_id}' is not in the configured MV2 allowlist"
                    ));
                }
                Ok(())
            }
            other => Err(format!("Unsupported manifest_version: {other}")),
        }
    }
}

/// Tracked extension metadata used by the 6-hour `update_url` planner.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrackedExtension {
    pub chromium_id: String,
    pub version: String,
    pub update_url: Option<String>,
    pub last_checked_unix_secs: Option<u64>,
    pub publisher_pin: Option<PublisherKeyPin>,
}

/// Scheduled update check emitted by [`plan_extension_updates`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtensionUpdateCheck {
    pub chromium_id: String,
    pub current_version: String,
    pub check_url: String,
    pub publisher_pin: Option<PublisherKeyPin>,
}

/// Validates and builds an extension update-check URL from `update_url`, `chromium_id`, and `version`.
pub fn build_update_check_url(
    update_url: &str,
    chromium_id: &str,
    current_version: &str,
) -> Result<String, String> {
    let id = chromium_id.trim().to_ascii_lowercase();
    if !is_valid_chromium_id(&id) {
        return Err(format!("Invalid extension ID: {chromium_id}"));
    }
    let mut parsed = Url::parse(update_url.trim())
        .map_err(|e| format!("Invalid update_url '{update_url}': {e}"))?;
    #[cfg(test)]
    let is_loopback_http = parsed.scheme() == "http"
        && matches!(
            parsed
                .host_str()
                .map(|h| h
                    .trim_matches(['[', ']'])
                    .trim_end_matches('.')
                    .to_ascii_lowercase())
                .as_deref(),
            Some("127.0.0.1" | "localhost" | "::1")
        );
    #[cfg(not(test))]
    let is_loopback_http = false;
    if parsed.scheme() != "https" && !is_loopback_http {
        return Err(format!(
            "update_url must use https://, got '{}'",
            parsed.scheme()
        ));
    }
    let encoded_version = percent_encode_unreserved(current_version.trim());
    parsed
        .query_pairs_mut()
        .append_pair("response", "updatecheck")
        .append_pair("acceptformat", "crx3")
        .append_pair("x", &format!("id={id}&v={encoded_version}&uc"));
    Ok(parsed.into())
}

fn percent_encode_unreserved(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for b in raw.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_') {
            out.push(b as char);
        } else {
            use std::fmt::Write;
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

/// Plans due extension `update_url` checks given `now_unix_secs` and `interval_secs` (default 6h).
pub fn plan_extension_updates(
    extensions: &[TrackedExtension],
    now_unix_secs: u64,
    interval_secs: u64,
) -> Vec<ExtensionUpdateCheck> {
    let effective_interval = interval_secs.max(60);
    let mut out = Vec::new();
    for ext in extensions {
        let Some(raw_url) = ext.update_url.as_deref() else {
            continue;
        };
        let is_due = match ext.last_checked_unix_secs {
            None => true,
            Some(prev) => now_unix_secs.saturating_sub(prev) >= effective_interval,
        };
        if !is_due {
            continue;
        }
        if let Ok(check_url) = build_update_check_url(raw_url, &ext.chromium_id, &ext.version) {
            out.push(ExtensionUpdateCheck {
                chromium_id: ext.chromium_id.clone(),
                current_version: ext.version.clone(),
                check_url,
                publisher_pin: ext.publisher_pin.clone(),
            });
        }
    }
    out
}

/// Parsed `<updatecheck>` entry from a Chrome update2 XML manifest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CwsUpdateManifestEntry {
    pub app_id: String,
    pub version: String,
    pub codebase: String,
}

fn tag_matches_name(tag: &str, name: &str) -> bool {
    if tag == name {
        return true;
    }
    tag.strip_prefix(name)
        .is_some_and(|rest| rest.as_bytes().first().is_some_and(u8::is_ascii_whitespace))
}

/// Extracts an XML attribute value strictly enforcing a whitespace boundary before `attr`
/// and decoding XML entities (`&amp;`, `&lt;`, `&gt;`, `&quot;`, `&apos;`, numeric refs).
fn extract_xml_attr(tag: &str, attr: &str) -> Option<String> {
    let bytes = tag.as_bytes();
    let mut offset = 0usize;
    while let Some(rel) = tag[offset..].find(attr) {
        let pos = offset + rel;
        let preceded_by_ws = pos > 0 && bytes[pos - 1].is_ascii_whitespace();
        let after_name = pos + attr.len();
        if preceded_by_ws {
            let mut idx = after_name;
            while idx < bytes.len() && bytes[idx].is_ascii_whitespace() {
                idx += 1;
            }
            if bytes.get(idx) == Some(&b'=') {
                idx += 1;
                while idx < bytes.len() && bytes[idx].is_ascii_whitespace() {
                    idx += 1;
                }
                if let Some(&quote @ (b'"' | b'\'')) = bytes.get(idx) {
                    let val_start = idx + 1;
                    if let Some(end_rel) = tag[val_start..].find(quote as char) {
                        return Some(decode_html_entities(&tag[val_start..val_start + end_rel]));
                    }
                    return None;
                }
            }
        }
        offset = after_name;
    }
    None
}

/// Parses `<gupdate><app appid="..."><updatecheck codebase="..." version="..."/></app></gupdate>` XML.
pub fn parse_cws_update_manifest_xml(xml: &str) -> Vec<CwsUpdateManifestEntry> {
    const MAX_UPDATE_XML_BYTES: usize = 1024 * 1024;
    const MAX_UPDATE_XML_ENTRIES: usize = 64;
    if xml.len() > MAX_UPDATE_XML_BYTES {
        return Vec::new();
    }
    let mut entries = Vec::new();
    let mut current_app_id: Option<String> = None;
    let mut pos = 0usize;
    while entries.len() < MAX_UPDATE_XML_ENTRIES {
        let Some(lt) = xml[pos..].find('<') else {
            break;
        };
        let start = pos + lt + 1;
        let Some(gt_rel) = xml[start..].find('>') else {
            break;
        };
        let tag = xml[start..start + gt_rel].trim();
        pos = start + gt_rel + 1;

        if tag_matches_name(tag, "app") {
            current_app_id = extract_xml_attr(tag, "appid").map(|s| s.to_ascii_lowercase());
        } else if tag == "/app" || tag.starts_with("/app ") {
            current_app_id = None;
        } else if tag_matches_name(tag, "updatecheck") {
            if let (Some(app_id), Some(codebase), Some(version)) = (
                current_app_id.clone(),
                extract_xml_attr(tag, "codebase"),
                extract_xml_attr(tag, "version"),
            ) {
                let valid_codebase = Url::parse(codebase.trim()).is_ok_and(|u| {
                    u.scheme().eq_ignore_ascii_case("https")
                        && u.username().is_empty()
                        && u.password().is_none()
                        && u.host_str().is_some_and(|h| !h.is_empty())
                });
                if valid_codebase && !version.is_empty() {
                    entries.push(CwsUpdateManifestEntry {
                        app_id,
                        version,
                        codebase,
                    });
                }
            }
        }
    }
    entries
}
