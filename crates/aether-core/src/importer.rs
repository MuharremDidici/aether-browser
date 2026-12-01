use crate::models::{now_millis, Bookmark, DetectedBrowser};
use crate::storage::parse_netscape_bookmarks_html;
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use uuid::Uuid;

struct ChromiumSpec {
    id: &'static str,
    name: &'static str,
    use_roaming: bool,
    rel_profile_dir: &'static str,
}

const CHROMIUM_BROWSERS: &[ChromiumSpec] = &[
    ChromiumSpec {
        id: "chrome",
        name: "Google Chrome",
        use_roaming: false,
        rel_profile_dir: "Google/Chrome/User Data/Default",
    },
    ChromiumSpec {
        id: "edge",
        name: "Microsoft Edge",
        use_roaming: false,
        rel_profile_dir: "Microsoft/Edge/User Data/Default",
    },
    ChromiumSpec {
        id: "brave",
        name: "Brave",
        use_roaming: false,
        rel_profile_dir: "BraveSoftware/Brave-Browser/User Data/Default",
    },
    ChromiumSpec {
        id: "opera",
        name: "Opera",
        use_roaming: true,
        rel_profile_dir: "Opera Software/Opera Stable",
    },
    ChromiumSpec {
        id: "opera-gx",
        name: "Opera GX",
        use_roaming: true,
        rel_profile_dir: "Opera Software/Opera GX Stable",
    },
];

fn default_local_app_data() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .or_else(dirs::data_local_dir)
}

fn default_roaming_app_data() -> Option<PathBuf> {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .or_else(dirs::config_dir)
}

/// Detects installed Windows browsers (Chrome, Edge, Brave, Opera, Opera GX, Firefox)
/// without locking any running browser profile.
pub fn detect_browsers() -> Vec<DetectedBrowser> {
    let local = default_local_app_data();
    let roaming = default_roaming_app_data();
    detect_browsers_in_roots(local.as_deref(), roaming.as_deref())
}

pub fn detect_browsers_in_roots(
    local_app_data: Option<&Path>,
    roaming_app_data: Option<&Path>,
) -> Vec<DetectedBrowser> {
    let mut found = Vec::new();

    for spec in CHROMIUM_BROWSERS {
        let base = if spec.use_roaming {
            roaming_app_data
        } else {
            local_app_data
        };
        let Some(root) = base else {
            continue;
        };
        let profile_dir = root.join(spec.rel_profile_dir);
        let bookmarks_file = profile_dir.join("Bookmarks");
        if profile_dir.is_dir() {
            let count = if bookmarks_file.is_file() {
                fs::read_to_string(&bookmarks_file)
                    .ok()
                    .and_then(|raw| parse_chromium_bookmarks_json(&raw).ok())
                    .map(|v| v.len())
                    .unwrap_or(0)
            } else {
                0
            };
            found.push(DetectedBrowser {
                id: spec.id.into(),
                name: spec.name.into(),
                profile_path: profile_dir.to_string_lossy().to_string(),
                has_bookmarks: bookmarks_file.is_file() && count > 0,
                bookmark_count_estimate: count,
            });
        }
    }

    // Firefox (scan roaming profiles for bookmarks.html or uncompressed JSON bookmark backups)
    if let Some(roaming) = roaming_app_data {
        let profiles_dir = roaming.join("Mozilla/Firefox/Profiles");
        if let Some((profile_dir, count)) = find_best_firefox_profile(&profiles_dir) {
            found.push(DetectedBrowser {
                id: "firefox".into(),
                name: "Mozilla Firefox".into(),
                profile_path: profile_dir.to_string_lossy().to_string(),
                has_bookmarks: count > 0,
                bookmark_count_estimate: count,
            });
        }
    }

    found
}

/// Imports bookmarks from a detected browser by ID (`chrome`, `edge`, `brave`, `opera`, `opera-gx`, `firefox`).
pub fn import_bookmarks_from_browser(browser_id: &str) -> Result<Vec<Bookmark>, String> {
    let local = default_local_app_data();
    let roaming = default_roaming_app_data();
    import_bookmarks_from_browser_in_roots(browser_id, local.as_deref(), roaming.as_deref())
}

pub fn import_bookmarks_from_browser_in_roots(
    browser_id: &str,
    local_app_data: Option<&Path>,
    roaming_app_data: Option<&Path>,
) -> Result<Vec<Bookmark>, String> {
    if browser_id == "firefox" {
        let roaming = roaming_app_data.ok_or_else(|| "AppData directory not found".to_string())?;
        let profiles_dir = roaming.join("Mozilla/Firefox/Profiles");
        let (profile_dir, _) = find_best_firefox_profile(&profiles_dir)
            .ok_or_else(|| "No Firefox profile found".to_string())?;
        return import_firefox_bookmarks_from_profile(&profile_dir);
    }

    let spec = CHROMIUM_BROWSERS
        .iter()
        .find(|s| s.id == browser_id)
        .ok_or_else(|| format!("Unsupported browser id: {browser_id}"))?;

    let base = if spec.use_roaming {
        roaming_app_data
    } else {
        local_app_data
    }
    .ok_or_else(|| "Application data directory not found".to_string())?;

    let bookmarks_file = base.join(spec.rel_profile_dir).join("Bookmarks");
    let raw = fs::read_to_string(&bookmarks_file).map_err(|e| {
        format!(
            "Could not read {} bookmarks at {}: {e}",
            spec.name,
            bookmarks_file.display()
        )
    })?;
    parse_chromium_bookmarks_json(&raw)
}

/// Recursively parses a Chromium/Edge/Brave/Opera `Bookmarks` JSON file, preserving folder names.
pub fn parse_chromium_bookmarks_json(raw: &str) -> Result<Vec<Bookmark>, String> {
    let root: Value =
        serde_json::from_str(raw).map_err(|e| format!("Invalid Chromium Bookmarks JSON: {e}"))?;
    let Some(roots) = root.get("roots").and_then(|v| v.as_object()) else {
        return Err("Missing 'roots' object in Chromium Bookmarks JSON".into());
    };

    let mut out = Vec::new();
    for (root_key, node) in roots {
        let default_folder = match root_key.as_str() {
            "bookmark_bar" => "Bookmarks Bar",
            "other" => "Other Bookmarks",
            "synced" => "Mobile Bookmarks",
            other => other,
        };
        let folder_name = node
            .get("name")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(default_folder);
        walk_chromium_node(node, folder_name, &mut out);
    }
    Ok(out)
}

fn walk_chromium_node(node: &Value, current_folder: &str, out: &mut Vec<Bookmark>) {
    let kind = node.get("type").and_then(|v| v.as_str()).unwrap_or("");
    if kind == "url" {
        if let Some(url) = node.get("url").and_then(|v| v.as_str()) {
            let trimmed = url.trim();
            if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
                let title = node
                    .get("name")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or(trimmed);
                out.push(Bookmark {
                    id: Uuid::new_v4().to_string(),
                    title: title.to_string(),
                    url: trimmed.to_string(),
                    favicon: None,
                    folder: current_folder.to_string(),
                    created_at: now_millis(),
                });
            }
        }
        return;
    }

    if let Some(children) = node.get("children").and_then(|v| v.as_array()) {
        for child in children {
            let child_kind = child.get("type").and_then(|v| v.as_str()).unwrap_or("");
            if child_kind == "folder" {
                let child_name = child
                    .get("name")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or(current_folder);
                walk_chromium_node(child, child_name, out);
            } else {
                walk_chromium_node(child, current_folder, out);
            }
        }
    }
}

fn find_best_firefox_profile(profiles_dir: &Path) -> Option<(PathBuf, usize)> {
    let entries = fs::read_dir(profiles_dir).ok()?;
    let mut best: Option<(PathBuf, usize)> = None;

    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let count = import_firefox_bookmarks_from_profile(&path)
            .map(|v| v.len())
            .unwrap_or(0);
        best = match best {
            Some((prev_path, prev_count)) if prev_count >= count => Some((prev_path, prev_count)),
            _ => Some((path, count)),
        };
    }
    best
}

fn import_firefox_bookmarks_from_profile(profile_dir: &Path) -> Result<Vec<Bookmark>, String> {
    // 1. Check standard `bookmarks.html` export inside profile
    let html_path = profile_dir.join("bookmarks.html");
    if html_path.is_file() {
        if let Ok(html) = fs::read_to_string(&html_path) {
            let items = parse_netscape_bookmarks_html(&html);
            if !items.is_empty() {
                return Ok(items);
            }
        }
    }

    // 2. Check uncompressed JSON backups in `bookmarkbackups/*.json` (newest first)
    let backups_dir = profile_dir.join("bookmarkbackups");
    if backups_dir.is_dir() {
        let mut json_files: Vec<PathBuf> = fs::read_dir(&backups_dir)
            .ok()
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.eq_ignore_ascii_case("json"))
                    .unwrap_or(false)
            })
            .collect();
        json_files.sort();
        json_files.reverse();

        for path in json_files {
            if let Ok(raw) = fs::read_to_string(&path) {
                if let Ok(items) = parse_firefox_bookmarks_json(&raw) {
                    if !items.is_empty() {
                        return Ok(items);
                    }
                }
            }
        }
    }

    Ok(Vec::new())
}

/// Recursively parses a Firefox JSON bookmark backup tree.
pub fn parse_firefox_bookmarks_json(raw: &str) -> Result<Vec<Bookmark>, String> {
    let root: Value =
        serde_json::from_str(raw).map_err(|e| format!("Invalid Firefox JSON backup: {e}"))?;
    let mut out = Vec::new();
    walk_firefox_node(&root, "Firefox Bookmarks", &mut out);
    Ok(out)
}

fn walk_firefox_node(node: &Value, current_folder: &str, out: &mut Vec<Bookmark>) {
    if let Some(uri) = node.get("uri").and_then(|v| v.as_str()) {
        let trimmed = uri.trim();
        if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
            let title = node
                .get("title")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(trimmed);
            out.push(Bookmark {
                id: Uuid::new_v4().to_string(),
                title: title.to_string(),
                url: trimmed.to_string(),
                favicon: None,
                folder: current_folder.to_string(),
                created_at: now_millis(),
            });
        }
        return;
    }

    let next_folder = node
        .get("title")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(current_folder);

    if let Some(children) = node.get("children").and_then(|v| v.as_array()) {
        for child in children {
            walk_firefox_node(child, next_folder, out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_and_imports_chromium_and_firefox_bookmarks() {
        let root = std::env::temp_dir().join(format!("aether-import-{}", Uuid::new_v4()));
        let local = root.join("Local");
        let roaming = root.join("Roaming");

        // Create fake Chrome & Brave profiles
        let chrome_dir = local.join("Google/Chrome/User Data/Default");
        fs::create_dir_all(&chrome_dir).unwrap();
        let chromium_json = r#"{
            "roots": {
                "bookmark_bar": {
                    "name": "Bookmarks Bar",
                    "type": "folder",
                    "children": [
                        { "type": "url", "name": "Rust", "url": "https://www.rust-lang.org" },
                        {
                            "type": "folder",
                            "name": "Engineering",
                            "children": [
                                { "type": "url", "name": "Docs.rs", "url": "https://docs.rs" },
                                { "type": "url", "name": "Ignored", "url": "javascript:alert(1)" }
                            ]
                        }
                    ]
                }
            }
        }"#;
        fs::write(chrome_dir.join("Bookmarks"), chromium_json).unwrap();

        // Create fake Firefox profile with JSON backup
        let ff_backups = roaming.join("Mozilla/Firefox/Profiles/abc.default-release/bookmarkbackups");
        fs::create_dir_all(&ff_backups).unwrap();
        let ff_json = r#"{
            "title": "",
            "children": [
                {
                    "title": "Toolbar",
                    "children": [
                        { "title": "MDN", "uri": "https://developer.mozilla.org" }
                    ]
                }
            ]
        }"#;
        fs::write(ff_backups.join("bookmarks-2026-01-01.json"), ff_json).unwrap();

        let detected = detect_browsers_in_roots(Some(&local), Some(&roaming));
        assert_eq!(detected.len(), 2);
        assert!(detected
            .iter()
            .any(|b| b.id == "chrome" && b.has_bookmarks && b.bookmark_count_estimate == 2));
        assert!(detected
            .iter()
            .any(|b| b.id == "firefox" && b.has_bookmarks && b.bookmark_count_estimate == 1));

        let chrome_bms =
            import_bookmarks_from_browser_in_roots("chrome", Some(&local), Some(&roaming)).unwrap();
        assert_eq!(chrome_bms.len(), 2);
        assert_eq!(chrome_bms[0].folder, "Bookmarks Bar");
        assert_eq!(chrome_bms[1].folder, "Engineering");
        assert_eq!(chrome_bms[1].url, "https://docs.rs");

        let ff_bms =
            import_bookmarks_from_browser_in_roots("firefox", Some(&local), Some(&roaming))
                .unwrap();
        assert_eq!(ff_bms.len(), 1);
        assert_eq!(ff_bms[0].title, "MDN");
        assert_eq!(ff_bms[0].folder, "Toolbar");

        let _ = fs::remove_dir_all(&root);
    }
}
