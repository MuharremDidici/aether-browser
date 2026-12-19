use super::common::{
    is_safe_import_http_url, read_bounded_file_string, MAX_BOOKMARK_TREE_DEPTH,
    MAX_DETECT_EXACT_BYTES, MAX_IMPORT_TEXT_BYTES,
};
use crate::models::{now_millis, Bookmark};
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use uuid::Uuid;

pub(super) struct ChromiumSpec {
    pub(super) id: &'static str,
    pub(super) name: &'static str,
    pub(super) use_roaming: bool,
    pub(super) rel_user_data_dir: &'static str,
}

pub(super) const CHROMIUM_BROWSERS: &[ChromiumSpec] = &[
    ChromiumSpec {
        id: "chrome",
        name: "Google Chrome",
        use_roaming: false,
        rel_user_data_dir: "Google/Chrome/User Data",
    },
    ChromiumSpec {
        id: "edge",
        name: "Microsoft Edge",
        use_roaming: false,
        rel_user_data_dir: "Microsoft/Edge/User Data",
    },
    ChromiumSpec {
        id: "brave",
        name: "Brave",
        use_roaming: false,
        rel_user_data_dir: "BraveSoftware/Brave-Browser/User Data",
    },
    ChromiumSpec {
        id: "vivaldi",
        name: "Vivaldi",
        use_roaming: false,
        rel_user_data_dir: "Vivaldi/User Data",
    },
    ChromiumSpec {
        id: "opera",
        name: "Opera",
        use_roaming: true,
        rel_user_data_dir: "Opera Software/Opera Stable",
    },
    ChromiumSpec {
        id: "opera-gx",
        name: "Opera GX",
        use_roaming: true,
        rel_user_data_dir: "Opera Software/Opera GX Stable",
    },
];

fn is_safe_profile_dir_name(name: &str) -> bool {
    let trimmed = name.trim();
    !trimmed.is_empty()
        && trimmed != "."
        && trimmed != ".."
        && !trimmed.contains(['/', '\\', '\0'])
        && !matches!(trimmed, "Guest Profile" | "System Profile")
}

pub(super) fn join_rel_segments(root: &Path, rel: &str) -> PathBuf {
    rel.split('/')
        .filter(|s| !s.is_empty())
        .fold(root.to_path_buf(), |p, s| p.join(s))
}

const CHROMIUM_BOOKMARK_PAIRS: &[(&str, &str)] = &[
    ("Bookmarks", "Bookmarks.bak"),
    ("AccountBookmarks", "AccountBookmarks.bak"),
];

fn has_chromium_bookmark_file(dir: &Path) -> bool {
    CHROMIUM_BOOKMARK_PAIRS
        .iter()
        .any(|(primary, backup)| dir.join(primary).is_file() || dir.join(backup).is_file())
}

pub(super) fn has_chromium_profile_artifacts(dir: &Path) -> bool {
    has_chromium_bookmark_file(dir)
        || dir.join("History").is_file()
        || dir.join("Login Data").is_file()
}

fn dedup_bookmarks_by_url(bookmarks: Vec<Bookmark>) -> Vec<Bookmark> {
    let mut seen = HashSet::with_capacity(bookmarks.len());
    let mut out = Vec::with_capacity(bookmarks.len());
    for bm in bookmarks {
        if seen.insert(bm.url.clone()) {
            out.push(bm);
        }
    }
    out
}

fn read_chromium_bookmark_pair(
    dir: &Path,
    primary: &str,
    backup: &str,
    max_bytes: u64,
) -> Option<Result<Vec<Bookmark>, String>> {
    let primary_path = dir.join(primary);
    let backup_path = dir.join(backup);
    if primary_path.is_file() {
        let res = read_bounded_file_string(&primary_path, max_bytes)
            .and_then(|raw| parse_chromium_bookmarks_json(&raw));
        if res.is_ok() || !backup_path.is_file() {
            return Some(res);
        }
        return Some(
            read_bounded_file_string(&backup_path, max_bytes)
                .and_then(|raw| parse_chromium_bookmarks_json(&raw)),
        );
    }
    if backup_path.is_file() {
        return Some(
            read_bounded_file_string(&backup_path, max_bytes)
                .and_then(|raw| parse_chromium_bookmarks_json(&raw)),
        );
    }
    None
}

pub(super) fn estimate_chromium_bookmarks_count(profile_dir: &Path) -> usize {
    let mut exact_bookmarks = Vec::new();
    let mut large_file_estimate = 0usize;

    for (primary, backup) in CHROMIUM_BOOKMARK_PAIRS {
        let primary_path = profile_dir.join(primary);
        let backup_path = profile_dir.join(backup);
        let candidate = if primary_path.is_file() {
            Some(primary_path)
        } else if backup_path.is_file() {
            Some(backup_path)
        } else {
            None
        };
        let Some(path) = candidate else {
            continue;
        };
        let Ok(meta) = fs::metadata(&path) else {
            continue;
        };
        if meta.len() > MAX_DETECT_EXACT_BYTES {
            large_file_estimate =
                large_file_estimate.saturating_add((meta.len() / 220).clamp(1, 50_000) as usize);
            continue;
        }
        if let Some(Ok(bms)) =
            read_chromium_bookmark_pair(profile_dir, primary, backup, MAX_DETECT_EXACT_BYTES)
        {
            exact_bookmarks.extend(bms);
        }
    }

    dedup_bookmarks_by_url(exact_bookmarks)
        .len()
        .saturating_add(large_file_estimate)
}

pub(super) fn import_chromium_bookmarks_from_profile(
    profile_dir: &Path,
) -> Result<Vec<Bookmark>, String> {
    let mut merged = Vec::new();
    let mut found_any_file = false;
    let mut success_count = 0usize;
    let mut last_err: Option<String> = None;

    for (primary, backup) in CHROMIUM_BOOKMARK_PAIRS {
        match read_chromium_bookmark_pair(profile_dir, primary, backup, MAX_IMPORT_TEXT_BYTES) {
            Some(Ok(bms)) => {
                found_any_file = true;
                success_count += 1;
                merged.extend(bms);
            }
            Some(Err(err)) => {
                found_any_file = true;
                last_err = Some(err);
            }
            None => {}
        }
    }

    if !found_any_file {
        if profile_dir.is_dir()
            && (profile_dir.join("History").is_file() || profile_dir.join("Login Data").is_file())
        {
            return Ok(Vec::new());
        }
        return Err(format!(
            "No Chromium bookmarks file found in {}",
            profile_dir.display()
        ));
    }

    if success_count == 0 {
        if let Some(err) = last_err {
            return Err(err);
        }
    }

    Ok(dedup_bookmarks_by_url(merged))
}

pub(super) fn discover_chromium_profiles(user_data_dir: &Path) -> Vec<(String, String, PathBuf)> {
    if !user_data_dir.is_dir() {
        return Vec::new();
    }
    let mut by_key: BTreeMap<String, (String, PathBuf)> = BTreeMap::new();

    // 1. Inspect Chromium `Local State` (`profile.info_cache`) for named profiles
    let local_state_path = user_data_dir.join("Local State");
    if local_state_path.is_file() {
        if let Ok(raw) = read_bounded_file_string(&local_state_path, 2 * 1024 * 1024) {
            if let Ok(json) = serde_json::from_str::<Value>(&raw) {
                if let Some(cache) = json
                    .get("profile")
                    .and_then(|p| p.get("info_cache"))
                    .and_then(|c| c.as_object())
                {
                    for (key, meta) in cache {
                        if !is_safe_profile_dir_name(key) {
                            continue;
                        }
                        let candidate = user_data_dir.join(key);
                        if !candidate.is_dir() {
                            continue;
                        }
                        if key != "Default" && !has_chromium_profile_artifacts(&candidate) {
                            continue;
                        }
                        let label = meta
                            .get("name")
                            .and_then(|v| v.as_str())
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .unwrap_or(key.as_str())
                            .to_string();
                        by_key.insert(key.clone(), (label, candidate));
                    }
                }
            }
        }
    }

    // 2. Scan `Default` and `Profile <N>` directories directly on disk
    let default_dir = user_data_dir.join("Default");
    if default_dir.is_dir() && !by_key.contains_key("Default") {
        by_key.insert("Default".to_string(), ("Default".to_string(), default_dir));
    }
    if let Ok(entries) = fs::read_dir(user_data_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let Some(name) = entry.file_name().to_str().map(str::to_string) else {
                continue;
            };
            if name.starts_with("Profile ")
                && is_safe_profile_dir_name(&name)
                && has_chromium_profile_artifacts(&path)
            {
                by_key.entry(name.clone()).or_insert_with(|| (name, path));
            }
        }
    }

    // 3. Support Opera-style direct user-data layout where files live at `user_data_dir` itself
    if by_key.is_empty() && has_chromium_profile_artifacts(user_data_dir) {
        by_key.insert(
            String::new(),
            ("Default".to_string(), user_data_dir.to_path_buf()),
        );
    }

    let mut out: Vec<(String, String, PathBuf)> = by_key
        .into_iter()
        .map(|(k, (label, path))| (k, label, path))
        .collect();
    fn profile_sort_rank(k: &str) -> (u8, u32, &str) {
        if k.is_empty() || k == "Default" {
            (0, 0, k)
        } else if let Some(num) = k
            .strip_prefix("Profile ")
            .and_then(|s| s.parse::<u32>().ok())
        {
            (1, num, k)
        } else {
            (2, u32::MAX, k)
        }
    }
    out.sort_by(|(ka, _, _), (kb, _, _)| profile_sort_rank(ka).cmp(&profile_sort_rank(kb)));
    out
}

pub(super) fn resolve_chromium_profile_dir(
    browser_id: &str,
    local_app_data: Option<&Path>,
    roaming_app_data: Option<&Path>,
) -> Result<PathBuf, String> {
    let (base_id, profile_opt) = match browser_id.split_once(':') {
        Some((id, prof)) => (id, Some(prof)),
        None => (browser_id, None),
    };
    let spec = CHROMIUM_BROWSERS
        .iter()
        .find(|s| s.id == base_id)
        .ok_or_else(|| format!("Unsupported browser id: {browser_id}"))?;

    let base = if spec.use_roaming {
        roaming_app_data
    } else {
        local_app_data
    }
    .ok_or_else(|| "Application data directory not found".to_string())?;

    let user_data_dir = join_rel_segments(base, spec.rel_user_data_dir);
    if let Some(profile_key) = profile_opt {
        if !is_safe_profile_dir_name(profile_key) {
            return Err(format!("Invalid browser profile name: {profile_key}"));
        }
        return Ok(user_data_dir.join(profile_key));
    }

    if let Some((_, _, first_dir)) = discover_chromium_profiles(&user_data_dir)
        .into_iter()
        .next()
    {
        return Ok(first_dir);
    }

    if spec.use_roaming {
        Ok(user_data_dir)
    } else {
        Ok(user_data_dir.join("Default"))
    }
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
        walk_chromium_node(node, folder_name, 0, &mut out);
    }
    Ok(out)
}

fn walk_chromium_node(node: &Value, current_folder: &str, depth: usize, out: &mut Vec<Bookmark>) {
    if depth > MAX_BOOKMARK_TREE_DEPTH {
        return;
    }
    let kind = node.get("type").and_then(|v| v.as_str()).unwrap_or("");
    if kind == "url" {
        if let Some(url) = node.get("url").and_then(|v| v.as_str()) {
            let trimmed = url.trim();
            if is_safe_import_http_url(trimmed) {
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
                walk_chromium_node(child, child_name, depth + 1, out);
            } else {
                walk_chromium_node(child, current_folder, depth + 1, out);
            }
        }
    }
}
