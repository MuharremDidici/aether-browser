//! Extension `manifest.json` parsing, MV2 opt-in policy, and 6-hour `update_url` planner.

use super::{is_valid_chromium_id, CwsError, PublisherKeyPin};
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

/// Parses and validates an extension's `manifest.json` (MV2 or MV3).
pub fn parse_manifest_json(raw: &str) -> Result<ExtensionManifest, CwsError> {
    let val: serde_json::Value =
        serde_json::from_str(raw).map_err(|e| CwsError::InvalidManifest(e.to_string()))?;
    let obj = val
        .as_object()
        .ok_or_else(|| CwsError::InvalidManifest("root must be a JSON object".into()))?;

    let mv_u64 = obj
        .get("manifest_version")
        .and_then(|v| v.as_u64())
        .ok_or_else(|| CwsError::InvalidManifest("missing numeric manifest_version".into()))?;
    let manifest_version = match mv_u64 {
        2 => 2u8,
        3 => 3u8,
        other => {
            return Err(CwsError::InvalidManifest(format!(
                "unsupported manifest_version: {other}"
            )))
        }
    };

    let name = obj
        .get("name")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| CwsError::InvalidManifest("missing non-empty name".into()))?
        .to_string();

    let version = obj
        .get("version")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| CwsError::InvalidManifest("missing non-empty version".into()))?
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
    pub fn validate(&self, manifest_version: u8, chromium_id: &str) -> Result<(), CwsError> {
        match manifest_version {
            3 => Ok(()),
            2 => {
                if !self.enabled {
                    return Err(CwsError::Mv2Disabled(
                        "legacy Manifest V2 support requires explicit MV2 opt-in".to_string(),
                    ));
                }
                if !self.allowlist_ids.is_empty() && !self.allowlist_ids.contains(chromium_id) {
                    return Err(CwsError::Mv2Disabled(format!(
                        "MV2 extension '{chromium_id}' is not in the configured MV2 allowlist"
                    )));
                }
                Ok(())
            }
            other => Err(CwsError::InvalidManifest(format!(
                "unsupported manifest_version: {other}"
            ))),
        }
    }
}

/// Tracked extension metadata used by the 6-hour `update_url` planner.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrackedExtension {
    /// 32-char Chromium ID.
    pub chromium_id: String,
    /// Current installed version.
    pub version: String,
    /// Extension `manifest.json` `update_url`.
    pub update_url: Option<String>,
    /// Unix timestamp (seconds) of the last completed update check (`None` = never checked).
    pub last_checked_unix_secs: Option<u64>,
    /// Optional pinned publisher key enforced when downloading the CRX update.
    pub publisher_pin: Option<PublisherKeyPin>,
}

/// Scheduled update check emitted by [`plan_extension_updates`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtensionUpdateCheck {
    /// Target 32-char Chromium ID.
    pub chromium_id: String,
    /// Current installed version.
    pub current_version: String,
    /// Fully qualified update check URL (preserving `update_url` with `x=id=<id>&v=<ver>&uc`).
    pub check_url: String,
    /// Optional pinned publisher key to verify the downloaded CRX against.
    pub publisher_pin: Option<PublisherKeyPin>,
}

/// Validates and builds an extension update-check URL from `update_url`, `chromium_id`, and `version`.
pub fn build_update_check_url(
    update_url: &str,
    chromium_id: &str,
    current_version: &str,
) -> Result<String, CwsError> {
    let id = chromium_id.trim().to_ascii_lowercase();
    if !is_valid_chromium_id(&id) {
        return Err(CwsError::InvalidExtensionId(chromium_id.to_string()));
    }
    let mut parsed = Url::parse(update_url.trim())
        .map_err(|e| CwsError::InvalidUrl(format!("invalid update_url '{update_url}': {e}")))?;
    let is_loopback_http = parsed.scheme() == "http"
        && matches!(
            parsed.host_str().map(|h| h.to_ascii_lowercase()).as_deref(),
            Some("127.0.0.1" | "localhost" | "::1")
        );
    if parsed.scheme() != "https" && !is_loopback_http {
        return Err(CwsError::InvalidUrl(format!(
            "update_url must use https:// (or loopback http:// for tests), got '{}'",
            parsed.scheme()
        )));
    }
    parsed
        .query_pairs_mut()
        .append_pair("response", "updatecheck")
        .append_pair("acceptformat", "crx3")
        .append_pair("x", &format!("id={id}&v={current_version}&uc"));
    Ok(parsed.into())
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

fn unescape_xml_attr(raw: &str) -> String {
    raw.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

fn extract_xml_attr(tag: &str, attr: &str) -> Option<String> {
    let bytes = tag.as_bytes();
    for quote in ['"', '\''] {
        let needle = format!("{attr}={quote}");
        let mut search_from = 0usize;
        while let Some(rel) = tag[search_from..].find(&needle) {
            let abs = search_from + rel;
            let boundary_ok = abs == 0 || bytes[abs - 1].is_ascii_whitespace();
            if boundary_ok {
                let rest = &tag[abs + needle.len()..];
                if let Some(end) = rest.find(quote) {
                    return Some(unescape_xml_attr(&rest[..end]));
                }
                return None;
            }
            search_from = abs + 1;
        }
    }
    None
}

/// Parses `<gupdate><app appid="..."><updatecheck codebase="..." version="..."/></app></gupdate>` XML.
pub fn parse_cws_update_manifest_xml(xml: &str) -> Vec<CwsUpdateManifestEntry> {
    let mut entries = Vec::new();
    let mut current_app_id: Option<String> = None;
    let mut pos = 0usize;
    while let Some(lt) = xml[pos..].find('<') {
        let start = pos + lt + 1;
        let Some(gt_rel) = xml[start..].find('>') else {
            break;
        };
        let tag = xml[start..start + gt_rel].trim();
        pos = start + gt_rel + 1;

        if tag.starts_with("app ") {
            current_app_id = extract_xml_attr(tag, "appid").map(|s| s.to_ascii_lowercase());
        } else if tag.starts_with("/app") {
            current_app_id = None;
        } else if tag.starts_with("updatecheck ") {
            if let (Some(app_id), Some(codebase), Some(version)) = (
                current_app_id.clone(),
                extract_xml_attr(tag, "codebase"),
                extract_xml_attr(tag, "version"),
            ) {
                entries.push(CwsUpdateManifestEntry {
                    app_id,
                    version,
                    codebase,
                });
            }
        }
    }
    entries
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xml_update_manifest_enforces_attr_boundaries_and_unescapes_entities() {
        let xml = r#"
        <gupdate>
          <app appid="cjpalhdlnbpafiamejdnhcphjbkeiagm">
            <updatecheck data-version="9.9.9" codebase="https://example.com/a.crx?foo=1&amp;bar=2" version="1.2.3"/>
          </app>
        </gupdate>"#;
        let entries = parse_cws_update_manifest_xml(xml);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].version, "1.2.3");
        assert_eq!(entries[0].codebase, "https://example.com/a.crx?foo=1&bar=2");
    }
}
