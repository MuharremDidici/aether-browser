use super::ExtensionManifest;

/// Picks the best icon relative path from a `manifest.json` `"icons"` map (preferring crisp sizes).
pub fn select_best_extension_icon(
    icons: &std::collections::BTreeMap<String, String>,
) -> Option<&str> {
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
                .collect::<std::collections::BTreeMap<String, String>>()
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
    })
}
