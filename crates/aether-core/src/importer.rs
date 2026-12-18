use crate::models::{
    now_millis, Bookmark, DetectedBrowser, HistoryEntry, ImportOptions, ImportedCredential,
    TabFolder, Workspace,
};
use crate::storage::{is_transient_auth_or_redirect_url, parse_netscape_bookmarks_html};
use serde_json::Value;
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use uuid::Uuid;

const MAX_IMPORT_HISTORY: usize = 5000;
const MAX_DETECT_EXACT_BYTES: u64 = 512 * 1024;
const MAX_BOOKMARK_TREE_DEPTH: usize = 32;
const MAX_IMPORT_TEXT_BYTES: u64 = 32 * 1024 * 1024;
const MAX_CSV_BYTES: usize = 10 * 1024 * 1024;
const MAX_SQLITE_DB_BYTES: u64 = 256 * 1024 * 1024;
const MAX_SQLITE_PAGES_VISITED: usize = 200_000;
const MAX_SQLITE_PAYLOAD_BYTES: usize = 1024 * 1024;
const WEBKIT_TO_UNIX_EPOCH_MS: i64 = 11_644_473_600_000;

fn is_safe_import_http_url(url: &str) -> bool {
    !url.chars().any(char::is_control)
        && (url
            .get(..7)
            .map(|p| p.eq_ignore_ascii_case("http://"))
            .unwrap_or(false)
            || url
                .get(..8)
                .map(|p| p.eq_ignore_ascii_case("https://"))
                .unwrap_or(false))
}

fn read_bounded_file_bytes(path: &Path, max_bytes: u64) -> Result<Vec<u8>, String> {
    let meta = fs::metadata(path).map_err(|e| format!("Could not stat {}: {e}", path.display()))?;
    if meta.len() > max_bytes {
        return Err(format!(
            "File {} exceeds maximum allowed import size ({max_bytes} bytes)",
            path.display()
        ));
    }
    fs::read(path).map_err(|e| format!("Could not read {}: {e}", path.display()))
}

fn read_bounded_file_string(path: &Path, max_bytes: u64) -> Result<String, String> {
    let bytes = read_bounded_file_bytes(path, max_bytes)?;
    String::from_utf8(bytes).map_err(|e| format!("File {} is not valid UTF-8: {e}", path.display()))
}

fn zeroize_string_in_place(s: &mut String) {
    use zeroize::Zeroize;
    s.zeroize();
}

fn is_safe_password_origin(origin: &str) -> bool {
    let trimmed = origin.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
        return false;
    }
    if let Some((before_colon, after_colon)) = trimmed.split_once(':') {
        let scheme = before_colon.trim().to_ascii_lowercase();
        if matches!(
            scheme.as_str(),
            "javascript" | "vbscript" | "data" | "file" | "about" | "blob" | "mailto" | "tel"
        ) {
            return false;
        }
        if after_colon.starts_with("//") {
            return matches!(scheme.as_str(), "http" | "https" | "android");
        }
        return !after_colon.is_empty()
            && after_colon
                .split('/')
                .next()
                .unwrap_or("")
                .chars()
                .all(|c| c.is_ascii_digit());
    }
    true
}

struct ChromiumSpec {
    id: &'static str,
    name: &'static str,
    use_roaming: bool,
    rel_user_data_dir: &'static str,
}

const CHROMIUM_BROWSERS: &[ChromiumSpec] = &[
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

fn join_rel_segments(root: &Path, rel: &str) -> PathBuf {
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

fn has_chromium_profile_artifacts(dir: &Path) -> bool {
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

fn estimate_chromium_bookmarks_count(profile_dir: &Path) -> usize {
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

fn import_chromium_bookmarks_from_profile(profile_dir: &Path) -> Result<Vec<Bookmark>, String> {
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

fn discover_chromium_profiles(user_data_dir: &Path) -> Vec<(String, String, PathBuf)> {
    if !user_data_dir.is_dir() {
        return Vec::new();
    }
    let mut by_key: std::collections::BTreeMap<String, (String, PathBuf)> =
        std::collections::BTreeMap::new();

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

#[derive(Debug, Clone, Default)]
pub struct ImportedBrowserData {
    pub bookmarks: Vec<Bookmark>,
    pub history: Vec<HistoryEntry>,
    pub credentials: Vec<ImportedCredential>,
    pub errors: Vec<String>,
    pub passwords_require_csv: bool,
}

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
        let user_data_dir = join_rel_segments(root, spec.rel_user_data_dir);
        let profiles = discover_chromium_profiles(&user_data_dir);
        let multi = profiles.len() > 1;

        for (profile_key, profile_label, profile_dir) in profiles {
            let bookmark_count = estimate_chromium_bookmarks_count(&profile_dir);

            let history_file = profile_dir.join("History");
            let has_history = history_file.is_file();
            let history_count_estimate = if let Ok(meta) = fs::metadata(&history_file) {
                if has_history {
                    if meta.len() > MAX_DETECT_EXACT_BYTES {
                        (meta.len() / 250).clamp(1, MAX_IMPORT_HISTORY as u64) as usize
                    } else {
                        count_sqlite_table_rows(&history_file, "urls").unwrap_or(0)
                    }
                } else {
                    0
                }
            } else {
                0
            };

            let has_passwords = profile_dir.join("Login Data").is_file();

            let browser_id = if profile_key.is_empty() || profile_key == "Default" {
                spec.id.to_string()
            } else {
                format!("{}:{profile_key}", spec.id)
            };
            let display_name = if multi {
                format!("{} ({profile_label})", spec.name)
            } else {
                spec.name.to_string()
            };

            found.push(DetectedBrowser {
                id: browser_id,
                name: display_name,
                profile_path: profile_dir.to_string_lossy().to_string(),
                has_bookmarks: bookmark_count > 0,
                bookmark_count_estimate: bookmark_count,
                has_history,
                history_count_estimate,
                has_passwords,
            });
        }
    }

    if let Some(roaming) = roaming_app_data {
        let profiles_dir = join_rel_segments(roaming, "Mozilla/Firefox/Profiles");
        if let Some((profile_dir, bookmark_count)) =
            find_best_firefox_profile_for_detect(&profiles_dir)
        {
            let places_file = profile_dir.join("places.sqlite");
            let has_history = places_file.is_file();
            let history_count_estimate = if let Ok(meta) = fs::metadata(&places_file) {
                if has_history {
                    if meta.len() > MAX_DETECT_EXACT_BYTES {
                        (meta.len() / 280).clamp(1, MAX_IMPORT_HISTORY as u64) as usize
                    } else {
                        count_sqlite_table_rows(&places_file, "moz_places").unwrap_or(0)
                    }
                } else {
                    0
                }
            } else {
                0
            };
            let has_passwords = profile_dir.join("logins.json").is_file();

            found.push(DetectedBrowser {
                id: "firefox".into(),
                name: "Mozilla Firefox".into(),
                profile_path: profile_dir.to_string_lossy().to_string(),
                has_bookmarks: bookmark_count > 0,
                bookmark_count_estimate: bookmark_count,
                has_history,
                history_count_estimate,
                has_passwords,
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
        let profiles_dir = join_rel_segments(roaming, "Mozilla/Firefox/Profiles");
        let (_profile_dir, bookmarks) = find_best_firefox_profile(&profiles_dir)
            .ok_or_else(|| "No Firefox profile found".to_string())?;
        return Ok(bookmarks);
    }

    let profile_dir = resolve_chromium_profile_dir(browser_id, local_app_data, roaming_app_data)?;
    import_chromium_bookmarks_from_profile(&profile_dir)
}

/// Imports recent history entries from a detected browser without locking its active SQLite file.
pub fn import_history_from_browser(browser_id: &str) -> Result<Vec<HistoryEntry>, String> {
    let local = default_local_app_data();
    let roaming = default_roaming_app_data();
    import_history_from_browser_in_roots(browser_id, local.as_deref(), roaming.as_deref())
}

pub fn import_history_from_browser_in_roots(
    browser_id: &str,
    local_app_data: Option<&Path>,
    roaming_app_data: Option<&Path>,
) -> Result<Vec<HistoryEntry>, String> {
    if browser_id == "firefox" {
        let roaming = roaming_app_data.ok_or_else(|| "AppData directory not found".to_string())?;
        let profiles_dir = join_rel_segments(roaming, "Mozilla/Firefox/Profiles");
        let (profile_dir, _) = find_best_firefox_profile(&profiles_dir)
            .ok_or_else(|| "No Firefox profile found".to_string())?;
        let places = profile_dir.join("places.sqlite");
        return parse_firefox_history_sqlite(&places);
    }

    let profile_dir = resolve_chromium_profile_dir(browser_id, local_app_data, roaming_app_data)?;
    let history_db = profile_dir.join("History");
    if !history_db.is_file() && has_chromium_profile_artifacts(&profile_dir) {
        return Ok(Vec::new());
    }
    parse_chromium_history_sqlite(&history_db)
}

/// Runs a unified import honoring `ImportOptions` (`bookmarks`, `history`, `passwords`, `passwordsCsv`).
pub fn import_from_browser(browser_id: &str, options: &ImportOptions) -> ImportedBrowserData {
    let local = default_local_app_data();
    let roaming = default_roaming_app_data();
    import_from_browser_in_roots(browser_id, options, local.as_deref(), roaming.as_deref())
}

pub fn import_from_browser_in_roots(
    browser_id: &str,
    options: &ImportOptions,
    local_app_data: Option<&Path>,
    roaming_app_data: Option<&Path>,
) -> ImportedBrowserData {
    let mut out = ImportedBrowserData::default();

    if browser_id == "firefox" && (options.bookmarks || options.history) {
        match roaming_app_data
            .ok_or_else(|| "AppData directory not found".to_string())
            .and_then(|roaming| {
                let profiles_dir = join_rel_segments(roaming, "Mozilla/Firefox/Profiles");
                find_best_firefox_profile(&profiles_dir)
                    .ok_or_else(|| "No Firefox profile found".to_string())
            }) {
            Ok((profile_dir, bookmarks)) => {
                if options.bookmarks {
                    out.bookmarks = bookmarks;
                }
                if options.history {
                    let places = profile_dir.join("places.sqlite");
                    match parse_firefox_history_sqlite(&places) {
                        Ok(hist) => out.history = hist,
                        Err(err) => out.errors.push(err),
                    }
                }
            }
            Err(err) => out.errors.push(err),
        }
    } else {
        if options.bookmarks && !browser_id.trim().is_empty() {
            match import_bookmarks_from_browser_in_roots(
                browser_id,
                local_app_data,
                roaming_app_data,
            ) {
                Ok(bms) => out.bookmarks = bms,
                Err(err) => out.errors.push(err),
            }
        }

        if options.history && !browser_id.trim().is_empty() {
            match import_history_from_browser_in_roots(browser_id, local_app_data, roaming_app_data)
            {
                Ok(hist) => out.history = hist,
                Err(err) => out.errors.push(err),
            }
        }
    }

    if options.passwords {
        match options
            .passwords_csv
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(csv) => match parse_passwords_csv(csv) {
                Ok(creds) => out.credentials = creds,
                Err(err) => out.errors.push(err),
            },
            None => {
                out.passwords_require_csv = true;
                out.errors.push(
                    "Browser password databases are OS-encrypted; export passwords as CSV and provide passwordsCsv to import.".into(),
                );
            }
        }
    } else if let Some(csv) = options.passwords_csv.as_deref() {
        if !csv.trim().is_empty() {
            match parse_passwords_csv(csv) {
                Ok(creds) => out.credentials = creds,
                Err(err) => out.errors.push(err),
            }
        }
    }

    out
}

fn resolve_chromium_profile_dir(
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

fn estimate_firefox_bookmarks_count_fast(profile_dir: &Path) -> usize {
    let html_path = profile_dir.join("bookmarks.html");
    if let Ok(meta) = fs::metadata(&html_path) {
        if meta.is_file() {
            if meta.len() > MAX_DETECT_EXACT_BYTES {
                return (meta.len() / 180).clamp(1, 50_000) as usize;
            }
            if let Ok(html) = read_bounded_file_string(&html_path, MAX_DETECT_EXACT_BYTES) {
                let items = parse_netscape_bookmarks_html(&html);
                if !items.is_empty() {
                    return items.len();
                }
            }
        }
    }

    let backups_dir = profile_dir.join("bookmarkbackups");
    if backups_dir.is_dir() {
        let mut backup_files: Vec<PathBuf> = fs::read_dir(&backups_dir)
            .ok()
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.eq_ignore_ascii_case("jsonlz4") || e.eq_ignore_ascii_case("json"))
                    .unwrap_or(false)
            })
            .collect();
        backup_files.sort();
        backup_files.reverse();

        for path in backup_files {
            let Ok(meta) = fs::metadata(&path) else {
                continue;
            };
            if meta.len() > MAX_DETECT_EXACT_BYTES {
                return (meta.len() / 140).clamp(1, 50_000) as usize;
            }
            let is_lz4 = path
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.eq_ignore_ascii_case("jsonlz4"))
                .unwrap_or(false);
            let raw_opt = if is_lz4 {
                read_bounded_file_bytes(&path, MAX_DETECT_EXACT_BYTES)
                    .ok()
                    .and_then(|bytes| decompress_mozlz4(&bytes).ok())
                    .and_then(|plain| String::from_utf8(plain).ok())
            } else {
                read_bounded_file_string(&path, MAX_DETECT_EXACT_BYTES).ok()
            };
            if let Some(raw) = raw_opt {
                if let Ok(items) = parse_firefox_bookmarks_json(&raw) {
                    if !items.is_empty() {
                        return items.len();
                    }
                }
            }
        }
    }

    0
}

fn find_best_firefox_profile_for_detect(profiles_dir: &Path) -> Option<(PathBuf, usize)> {
    let entries = fs::read_dir(profiles_dir).ok()?;
    let mut best: Option<(PathBuf, usize, bool)> = None;

    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let count = estimate_firefox_bookmarks_count_fast(&path);
        let has_places = path.join("places.sqlite").is_file();
        if count == 0 && !has_places {
            continue;
        }
        best = match best {
            Some((prev_path, prev_count, prev_places))
                if prev_count > count || (prev_count == count && prev_places) =>
            {
                Some((prev_path, prev_count, prev_places))
            }
            _ => Some((path, count, has_places)),
        };
    }
    best.map(|(path, count, _)| (path, count))
}

fn find_best_firefox_profile(profiles_dir: &Path) -> Option<(PathBuf, Vec<Bookmark>)> {
    let entries = fs::read_dir(profiles_dir).ok()?;
    let mut best: Option<(PathBuf, Vec<Bookmark>, bool)> = None;

    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let bookmarks = import_firefox_bookmarks_from_profile(&path).unwrap_or_default();
        let count = bookmarks.len();
        let has_places = path.join("places.sqlite").is_file();
        if count == 0 && !has_places {
            continue;
        }
        best = match best {
            Some((prev_path, prev_bms, prev_places))
                if prev_bms.len() > count || (prev_bms.len() == count && prev_places) =>
            {
                Some((prev_path, prev_bms, prev_places))
            }
            _ => Some((path, bookmarks, has_places)),
        };
    }
    best.map(|(path, bookmarks, _)| (path, bookmarks))
}

fn import_firefox_bookmarks_from_profile(profile_dir: &Path) -> Result<Vec<Bookmark>, String> {
    let html_path = profile_dir.join("bookmarks.html");
    if html_path.is_file() {
        if let Ok(html) = read_bounded_file_string(&html_path, MAX_IMPORT_TEXT_BYTES) {
            let items = parse_netscape_bookmarks_html(&html);
            if !items.is_empty() {
                return Ok(items);
            }
        }
    }

    let backups_dir = profile_dir.join("bookmarkbackups");
    if backups_dir.is_dir() {
        let mut backup_files: Vec<PathBuf> = fs::read_dir(&backups_dir)
            .ok()
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.eq_ignore_ascii_case("jsonlz4") || e.eq_ignore_ascii_case("json"))
                    .unwrap_or(false)
            })
            .collect();
        backup_files.sort();
        backup_files.reverse();

        for path in backup_files {
            let is_lz4 = path
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.eq_ignore_ascii_case("jsonlz4"))
                .unwrap_or(false);
            let raw_opt = if is_lz4 {
                read_bounded_file_bytes(&path, MAX_IMPORT_TEXT_BYTES)
                    .ok()
                    .and_then(|bytes| decompress_mozlz4(&bytes).ok())
                    .and_then(|plain| String::from_utf8(plain).ok())
            } else {
                read_bounded_file_string(&path, MAX_IMPORT_TEXT_BYTES).ok()
            };
            if let Some(raw) = raw_opt {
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

const MOZLZ4_MAGIC: &[u8; 8] = b"mozLz40\0";
const MAX_MOZLZ4_UNCOMPRESSED_BYTES: usize = 64 * 1024 * 1024;
const MAX_MOZLZ4_INITIAL_ALLOC: usize = 1024 * 1024;

/// Pure-Rust Mozilla `mozLz40\0` block decompressor for Firefox `bookmarkbackups/*.jsonlz4`.
pub fn decompress_mozlz4(data: &[u8]) -> Result<Vec<u8>, String> {
    if data.len() < 12 || &data[..8] != MOZLZ4_MAGIC {
        return Err("Invalid mozLz40 header magic".into());
    }
    let expected_len = u32::from_le_bytes([data[8], data[9], data[10], data[11]]) as usize;
    if expected_len > MAX_MOZLZ4_UNCOMPRESSED_BYTES {
        return Err("mozLz40 uncompressed size exceeds 64 MiB limit".into());
    }
    let src = &data[12..];
    let initial_cap = expected_len
        .min(src.len().saturating_mul(4))
        .min(MAX_MOZLZ4_INITIAL_ALLOC);
    let mut out = Vec::with_capacity(initial_cap);
    let mut pos = 0usize;

    while pos < src.len() {
        let token = src[pos];
        pos += 1;

        let mut lit_len = (token >> 4) as usize;
        if lit_len == 15 {
            loop {
                let &extra = src.get(pos).ok_or("Truncated mozLz40 literal length")?;
                pos += 1;
                lit_len = lit_len
                    .checked_add(extra as usize)
                    .ok_or("mozLz40 literal length overflow")?;
                if extra != 255 {
                    break;
                }
            }
        }
        let lit_end = pos
            .checked_add(lit_len)
            .ok_or("mozLz40 literal end overflow")?;
        let literals = src.get(pos..lit_end).ok_or("Truncated mozLz40 literals")?;
        if out.len().saturating_add(lit_len) > expected_len {
            return Err("mozLz40 literal output exceeds header size".into());
        }
        out.extend_from_slice(literals);
        pos = lit_end;

        if pos >= src.len() {
            break;
        }

        let off_bytes = src
            .get(pos..pos + 2)
            .ok_or("Truncated mozLz40 match offset")?;
        pos += 2;
        let offset = u16::from_le_bytes([off_bytes[0], off_bytes[1]]) as usize;
        if offset == 0 || offset > out.len() {
            return Err("Invalid mozLz40 match offset".into());
        }

        let mut match_len = (token & 0x0f) as usize + 4;
        if (token & 0x0f) == 15 {
            loop {
                let &extra = src.get(pos).ok_or("Truncated mozLz40 match length")?;
                pos += 1;
                match_len = match_len
                    .checked_add(extra as usize)
                    .ok_or("mozLz40 match length overflow")?;
                if extra != 255 {
                    break;
                }
            }
        }
        if out.len().saturating_add(match_len) > expected_len {
            return Err("mozLz40 match output exceeds header size".into());
        }
        let start_idx = out.len() - offset;
        for copy_idx in (start_idx..).take(match_len) {
            let b = out[copy_idx];
            out.push(b);
        }
    }

    if out.len() != expected_len {
        return Err(format!(
            "mozLz40 decompressed length mismatch: got {}, expected {expected_len}",
            out.len()
        ));
    }
    Ok(out)
}

/// Recursively parses a Firefox JSON bookmark backup tree.
pub fn parse_firefox_bookmarks_json(raw: &str) -> Result<Vec<Bookmark>, String> {
    let root: Value =
        serde_json::from_str(raw).map_err(|e| format!("Invalid Firefox JSON backup: {e}"))?;
    let mut out = Vec::new();
    walk_firefox_node(&root, "Firefox Bookmarks", 0, &mut out);
    Ok(out)
}

fn walk_firefox_node(node: &Value, current_folder: &str, depth: usize, out: &mut Vec<Bookmark>) {
    if depth > MAX_BOOKMARK_TREE_DEPTH {
        return;
    }
    if let Some(uri) = node.get("uri").and_then(|v| v.as_str()) {
        let trimmed = uri.trim();
        if is_safe_import_http_url(trimmed) {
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
            walk_firefox_node(child, next_folder, depth + 1, out);
        }
    }
}

// ============================================================================
// Pure-Rust, zero-dependency, bounds-checked SQLite3 read-only table scanner
// ============================================================================

struct TempDbCopy {
    dir: PathBuf,
    path: PathBuf,
    wal_path: Option<PathBuf>,
    shm_path: Option<PathBuf>,
}

fn sidecar_path(base: &Path, suffix: &str) -> PathBuf {
    let mut os = base.as_os_str().to_os_string();
    os.push(suffix);
    PathBuf::from(os)
}

fn copy_file_shared(source: &Path, dest: &Path) -> std::io::Result<u64> {
    #[cfg(windows)]
    let mut src = {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE avoids ERROR_SHARING_VIOLATION
        // when Chromium or Firefox holds the SQLite database open.
        const FILE_SHARE_ALL: u32 = 0x0000_0001 | 0x0000_0002 | 0x0000_0004;
        fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_ALL)
            .open(source)?
    };
    #[cfg(not(windows))]
    let mut src = fs::File::open(source)?;

    let mut dst_opts = fs::OpenOptions::new();
    dst_opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        dst_opts.mode(0o600);
    }
    let mut dst = dst_opts.open(dest)?;
    match std::io::copy(&mut src, &mut dst) {
        Ok(n) => Ok(n),
        Err(err) => {
            drop(dst);
            let _ = fs::remove_file(dest);
            Err(err)
        }
    }
}

impl TempDbCopy {
    fn copy_from(source: &Path) -> Result<Self, String> {
        Self::copy_from_bounded(source, MAX_SQLITE_DB_BYTES)
    }

    fn copy_from_bounded(source: &Path, max_bytes: u64) -> Result<Self, String> {
        let meta = fs::metadata(source)
            .map_err(|e| format!("Could not stat SQLite database {}: {e}", source.display()))?;
        if meta.len() > max_bytes {
            return Err(format!(
                "SQLite database {} exceeds maximum allowed import size ({max_bytes} bytes)",
                source.display()
            ));
        }

        let temp_dir =
            std::env::temp_dir().join(format!("aether-sqlite-import-{}", Uuid::new_v4()));
        fs::create_dir_all(&temp_dir).map_err(|e| {
            format!(
                "Could not create temp directory for SQLite database {}: {e}",
                source.display()
            )
        })?;
        let file_name = source
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("db.sqlite");
        let temp_path = temp_dir.join(file_name);
        if let Err(e) = copy_file_shared(source, &temp_path) {
            let _ = fs::remove_dir_all(&temp_dir);
            return Err(format!(
                "Could not copy SQLite database {}: {e}",
                source.display()
            ));
        }

        let src_wal = sidecar_path(source, "-wal");
        let wal_path = if src_wal.is_file() {
            let wal_ok = fs::metadata(&src_wal)
                .map(|m| m.len() <= max_bytes)
                .unwrap_or(false);
            if wal_ok {
                let dst_wal = sidecar_path(&temp_path, "-wal");
                match copy_file_shared(&src_wal, &dst_wal) {
                    Ok(_) => Some(dst_wal),
                    Err(_) => {
                        let _ = fs::remove_file(&dst_wal);
                        None
                    }
                }
            } else {
                None
            }
        } else {
            None
        };

        let src_shm = sidecar_path(source, "-shm");
        let shm_path = if src_shm.is_file() {
            let shm_ok = fs::metadata(&src_shm)
                .map(|m| m.len() <= max_bytes)
                .unwrap_or(false);
            if shm_ok {
                let dst_shm = sidecar_path(&temp_path, "-shm");
                match copy_file_shared(&src_shm, &dst_shm) {
                    Ok(_) => Some(dst_shm),
                    Err(_) => {
                        let _ = fs::remove_file(&dst_shm);
                        None
                    }
                }
            } else {
                None
            }
        } else {
            None
        };

        Ok(Self {
            dir: temp_dir,
            path: temp_path,
            wal_path,
            shm_path,
        })
    }
}

impl Drop for TempDbCopy {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
        if let Some(ref wal) = self.wal_path {
            let _ = fs::remove_file(wal);
        }
        if let Some(ref shm) = self.shm_path {
            let _ = fs::remove_file(shm);
        }
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn wal_checksum(data: &[u8], big_endian_words: bool, init: (u32, u32)) -> (u32, u32) {
    let (mut s0, mut s1) = init;
    let (chunks, _) = data.as_chunks::<8>();
    for chunk in chunks {
        let w0 = if big_endian_words {
            u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]])
        } else {
            u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]])
        };
        let w1 = if big_endian_words {
            u32::from_be_bytes([chunk[4], chunk[5], chunk[6], chunk[7]])
        } else {
            u32::from_le_bytes([chunk[4], chunk[5], chunk[6], chunk[7]])
        };
        s0 = s0.wrapping_add(w0).wrapping_add(s1);
        s1 = s1.wrapping_add(w1).wrapping_add(s0);
    }
    (s0, s1)
}

fn apply_sqlite_wal(db: &mut Vec<u8>, wal: &[u8]) {
    if wal.len() < 32 {
        return;
    }
    let magic = u32::from_be_bytes([wal[0], wal[1], wal[2], wal[3]]);
    let big_endian_words = match magic {
        0x377f_0682 => false,
        0x377f_0683 => true,
        _ => return,
    };
    let page_size = u32::from_be_bytes([wal[8], wal[9], wal[10], wal[11]]) as usize;
    if !(512..=65_536).contains(&page_size) || !page_size.is_power_of_two() {
        return;
    }
    let salt1 = &wal[16..20];
    let salt2 = &wal[20..24];
    let hdr_s0 = u32::from_be_bytes([wal[24], wal[25], wal[26], wal[27]]);
    let hdr_s1 = u32::from_be_bytes([wal[28], wal[29], wal[30], wal[31]]);
    let mut running = wal_checksum(&wal[..24], big_endian_words, (0, 0));
    if running != (hdr_s0, hdr_s1) {
        return;
    }

    let frame_size = 24 + page_size;
    let mut pos = 32usize;
    let mut pending: Vec<(u32, &[u8])> = Vec::new();
    while pos + frame_size <= wal.len() {
        let hdr = &wal[pos..pos + 24];
        let page_data = &wal[pos + 24..pos + frame_size];
        if &hdr[8..12] != salt1 || &hdr[12..16] != salt2 {
            break;
        }
        let s0 = u32::from_be_bytes([hdr[16], hdr[17], hdr[18], hdr[19]]);
        let s1 = u32::from_be_bytes([hdr[20], hdr[21], hdr[22], hdr[23]]);
        let c1 = wal_checksum(&hdr[..8], big_endian_words, running);
        let c2 = wal_checksum(page_data, big_endian_words, c1);
        if c2 != (s0, s1) {
            break;
        }
        running = c2;

        let page_num = u32::from_be_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]);
        let commit_pages = u32::from_be_bytes([hdr[4], hdr[5], hdr[6], hdr[7]]);
        if page_num == 0 {
            break;
        }
        pending.push((page_num, page_data));
        if commit_pages > 0 {
            let min_len = (commit_pages as usize).saturating_mul(page_size);
            if min_len <= 256 * 1024 * 1024 && db.len() < min_len {
                db.resize(min_len, 0);
            }
            for (pg, bytes) in pending.drain(..) {
                let start = (pg as usize - 1).saturating_mul(page_size);
                let end = start.saturating_add(page_size);
                if end > db.len() && end <= 256 * 1024 * 1024 {
                    db.resize(end, 0);
                }
                if end <= db.len() {
                    db[start..end].copy_from_slice(bytes);
                }
            }
        }
        pos += frame_size;
    }
}

#[derive(Debug, Clone)]
enum SqlValue {
    Null,
    Int(i64),
    Float(f64),
    Text(String),
    Blob,
}

impl SqlValue {
    fn as_str(&self) -> Option<&str> {
        match self {
            Self::Text(s) => Some(s.as_str()),
            _ => None,
        }
    }

    fn as_i64(&self) -> Option<i64> {
        match self {
            Self::Int(n) => Some(*n),
            Self::Float(f) if f.is_finite() => Some(*f as i64),
            _ => None,
        }
    }
}

struct SqliteReader<'a> {
    data: &'a [u8],
    page_size: usize,
    usable_size: usize,
}

impl<'a> SqliteReader<'a> {
    fn new(data: &'a [u8]) -> Result<Self, String> {
        const MAGIC: &[u8; 16] = b"SQLite format 3\0";
        let header = data
            .get(..100)
            .ok_or_else(|| "SQLite file smaller than 100-byte header".to_string())?;
        if &header[..16] != MAGIC {
            return Err("Invalid SQLite3 magic header".into());
        }
        let raw_ps = u16::from_be_bytes([header[16], header[17]]);
        let page_size = if raw_ps == 1 { 65_536 } else { raw_ps as usize };
        if !(512..=65_536).contains(&page_size) || !page_size.is_power_of_two() {
            return Err(format!("Unsupported SQLite page size: {page_size}"));
        }
        let reserved = header[20] as usize;
        let usable_size = page_size.saturating_sub(reserved);
        if usable_size < 480 {
            return Err("Invalid SQLite usable page size".into());
        }
        Ok(Self {
            data,
            page_size,
            usable_size,
        })
    }

    fn page(&self, page_num: u32) -> Option<&'a [u8]> {
        if page_num == 0 {
            return None;
        }
        let start = (page_num as usize)
            .checked_sub(1)?
            .checked_mul(self.page_size)?;
        let end = start.checked_add(self.page_size)?;
        self.data.get(start..end)
    }

    fn collect_table_leaf_pages(&self, root_page: u32) -> Vec<u32> {
        let mut leaves = Vec::new();
        let mut stack = vec![root_page];
        let mut visited = HashSet::new();

        while let Some(page_num) = stack.pop() {
            if visited.len() >= MAX_SQLITE_PAGES_VISITED || !visited.insert(page_num) {
                continue;
            }
            let Some(page) = self.page(page_num) else {
                continue;
            };
            let hdr_offset = if page_num == 1 { 100 } else { 0 };
            let Some(&page_type) = page.get(hdr_offset) else {
                continue;
            };
            let cell_count = match (page.get(hdr_offset + 3), page.get(hdr_offset + 4)) {
                (Some(&hi), Some(&lo)) => u16::from_be_bytes([hi, lo]) as usize,
                _ => continue,
            };

            match page_type {
                0x0d => {
                    leaves.push(page_num);
                }
                0x05 => {
                    let right_child = page
                        .get(hdr_offset + 8..hdr_offset + 12)
                        .and_then(|b| <[u8; 4]>::try_from(b).ok())
                        .map(u32::from_be_bytes);
                    if let Some(rc) = right_child {
                        if rc != 0 {
                            stack.push(rc);
                        }
                    }
                    let ptr_base = hdr_offset + 12;
                    for i in (0..cell_count).rev() {
                        let ptr_off = ptr_base.saturating_add(i.saturating_mul(2));
                        let Some(ptr_bytes) = page.get(ptr_off..ptr_off + 2) else {
                            break;
                        };
                        let cell_off = u16::from_be_bytes([ptr_bytes[0], ptr_bytes[1]]) as usize;
                        if let Some(child_bytes) = page.get(cell_off..cell_off + 4) {
                            let left_child = u32::from_be_bytes([
                                child_bytes[0],
                                child_bytes[1],
                                child_bytes[2],
                                child_bytes[3],
                            ]);
                            if left_child != 0 {
                                stack.push(left_child);
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        leaves
    }

    fn count_rows(&self, root_page: u32) -> usize {
        let mut total = 0usize;
        for leaf_num in self.collect_table_leaf_pages(root_page) {
            let Some(page) = self.page(leaf_num) else {
                continue;
            };
            let hdr_offset = if leaf_num == 1 { 100 } else { 0 };
            if let (Some(&hi), Some(&lo)) = (page.get(hdr_offset + 3), page.get(hdr_offset + 4)) {
                total = total.saturating_add(u16::from_be_bytes([hi, lo]) as usize);
            }
        }
        total
    }

    fn scan_table_records<F>(&self, root_page: u32, mut on_row: F)
    where
        F: FnMut(Vec<SqlValue>) -> bool,
    {
        for leaf_num in self.collect_table_leaf_pages(root_page) {
            let Some(page) = self.page(leaf_num) else {
                continue;
            };
            let hdr_offset = if leaf_num == 1 { 100 } else { 0 };
            let cell_count = match (page.get(hdr_offset + 3), page.get(hdr_offset + 4)) {
                (Some(&hi), Some(&lo)) => u16::from_be_bytes([hi, lo]) as usize,
                _ => continue,
            };
            let ptr_base = hdr_offset + 8;

            for i in 0..cell_count {
                let ptr_off = ptr_base.saturating_add(i.saturating_mul(2));
                let Some(ptr_bytes) = page.get(ptr_off..ptr_off + 2) else {
                    break;
                };
                let cell_off = u16::from_be_bytes([ptr_bytes[0], ptr_bytes[1]]) as usize;
                let Some(payload) = self.read_leaf_cell_payload(page, cell_off) else {
                    continue;
                };
                if let Some(cols) = decode_sqlite_record(&payload) {
                    if !on_row(cols) {
                        return;
                    }
                }
            }
        }
    }

    fn read_leaf_cell_payload(&self, page: &[u8], cell_off: usize) -> Option<Vec<u8>> {
        let (payload_len_u64, adv1) = read_sqlite_varint(page, cell_off)?;
        let (_rowid, adv2) = read_sqlite_varint(page, cell_off.checked_add(adv1)?)?;
        let payload_start = cell_off.checked_add(adv1)?.checked_add(adv2)?;

        let payload_len = usize::try_from(payload_len_u64).ok()?;
        if payload_len > MAX_SQLITE_PAYLOAD_BYTES {
            return None;
        }

        let u = self.usable_size;
        let x = u.checked_sub(35)?;
        if payload_len <= x {
            let slice = page.get(payload_start..payload_start.checked_add(payload_len)?)?;
            return Some(slice.to_vec());
        }

        let m = (u.checked_sub(12)? * 32 / 255).checked_sub(23)?;
        let denom = u.checked_sub(4)?.max(1);
        let k = m + (payload_len.checked_sub(m)? % denom);
        let local_len = if k <= x { k } else { m };

        let local_end = payload_start.checked_add(local_len)?;
        let local_slice = page.get(payload_start..local_end)?;
        let mut out = Vec::with_capacity(payload_len);
        out.extend_from_slice(local_slice);

        let ovf_ptr_bytes = page.get(local_end..local_end.checked_add(4)?)?;
        let mut next_page = u32::from_be_bytes([
            ovf_ptr_bytes[0],
            ovf_ptr_bytes[1],
            ovf_ptr_bytes[2],
            ovf_ptr_bytes[3],
        ]);

        let mut hops = 0usize;
        let max_hops = (payload_len / denom) + 4;
        while out.len() < payload_len && next_page != 0 && hops < max_hops {
            hops += 1;
            let ovf_page = self.page(next_page)?;
            let next_bytes = ovf_page.get(..4)?;
            next_page =
                u32::from_be_bytes([next_bytes[0], next_bytes[1], next_bytes[2], next_bytes[3]]);
            let remaining = payload_len - out.len();
            let chunk_len = remaining.min(denom);
            let chunk = ovf_page.get(4..4 + chunk_len)?;
            out.extend_from_slice(chunk);
        }

        if out.len() == payload_len {
            Some(out)
        } else {
            None
        }
    }

    fn find_table_schema(&self, table_name: &str) -> Option<(u32, Vec<String>)> {
        let mut found: Option<(u32, Vec<String>)> = None;
        self.scan_table_records(1, |cols| {
            let kind = cols.first().and_then(SqlValue::as_str).unwrap_or("");
            let name = cols.get(1).and_then(SqlValue::as_str).unwrap_or("");
            if kind.eq_ignore_ascii_case("table") && name.eq_ignore_ascii_case(table_name) {
                if let (Some(root_i64), Some(sql)) = (
                    cols.get(3).and_then(SqlValue::as_i64),
                    cols.get(4).and_then(SqlValue::as_str),
                ) {
                    if let Ok(root_u32) = u32::try_from(root_i64) {
                        if root_u32 > 0 {
                            found = Some((root_u32, parse_create_table_columns(sql)));
                            return false;
                        }
                    }
                }
            }
            true
        });
        found
    }
}

fn read_sqlite_varint(buf: &[u8], start: usize) -> Option<(u64, usize)> {
    let mut val: u64 = 0;
    for idx in 0..9 {
        let &byte = buf.get(start.checked_add(idx)?)?;
        if idx == 8 {
            val = (val << 8) | u64::from(byte);
            return Some((val, 9));
        }
        val = (val << 7) | u64::from(byte & 0x7f);
        if (byte & 0x80) == 0 {
            return Some((val, idx + 1));
        }
    }
    None
}

fn decode_sqlite_record(payload: &[u8]) -> Option<Vec<SqlValue>> {
    let (hdr_len_u64, first_adv) = read_sqlite_varint(payload, 0)?;
    let hdr_len = usize::try_from(hdr_len_u64).ok()?;
    if hdr_len < first_adv || hdr_len > payload.len() {
        return None;
    }

    let mut serial_types = Vec::new();
    let mut hdr_pos = first_adv;
    while hdr_pos < hdr_len {
        let (st, adv) = read_sqlite_varint(payload, hdr_pos)?;
        serial_types.push(st);
        hdr_pos = hdr_pos.checked_add(adv)?;
    }
    if hdr_pos != hdr_len {
        return None;
    }

    let mut body_pos = hdr_len;
    let mut values = Vec::with_capacity(serial_types.len());

    for st in serial_types {
        match st {
            0 | 10 | 11 => values.push(SqlValue::Null),
            1 => {
                let &b = payload.get(body_pos)?;
                body_pos += 1;
                values.push(SqlValue::Int(i64::from(b as i8)));
            }
            2 => {
                let b = payload.get(body_pos..body_pos + 2)?;
                body_pos += 2;
                values.push(SqlValue::Int(i64::from(i16::from_be_bytes([b[0], b[1]]))));
            }
            3 => {
                let b = payload.get(body_pos..body_pos + 3)?;
                body_pos += 3;
                let sign = if (b[0] & 0x80) != 0 { 0xff } else { 0x00 };
                values.push(SqlValue::Int(i64::from(i32::from_be_bytes([
                    sign, b[0], b[1], b[2],
                ]))));
            }
            4 => {
                let b = payload.get(body_pos..body_pos + 4)?;
                body_pos += 4;
                values.push(SqlValue::Int(i64::from(i32::from_be_bytes([
                    b[0], b[1], b[2], b[3],
                ]))));
            }
            5 => {
                let b = payload.get(body_pos..body_pos + 6)?;
                body_pos += 6;
                let sign = if (b[0] & 0x80) != 0 { 0xff } else { 0x00 };
                values.push(SqlValue::Int(i64::from_be_bytes([
                    sign, sign, b[0], b[1], b[2], b[3], b[4], b[5],
                ])));
            }
            6 => {
                let b = payload.get(body_pos..body_pos + 8)?;
                body_pos += 8;
                values.push(SqlValue::Int(i64::from_be_bytes([
                    b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
                ])));
            }
            7 => {
                let b = payload.get(body_pos..body_pos + 8)?;
                body_pos += 8;
                values.push(SqlValue::Float(f64::from_be_bytes([
                    b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
                ])));
            }
            8 => values.push(SqlValue::Int(0)),
            9 => values.push(SqlValue::Int(1)),
            n if n >= 12 => {
                let len = usize::try_from((n - 12) / 2).ok()?;
                let end = body_pos.checked_add(len)?;
                let slice = payload.get(body_pos..end)?;
                body_pos = end;
                if n % 2 == 1 {
                    values.push(SqlValue::Text(String::from_utf8_lossy(slice).into_owned()));
                } else {
                    values.push(SqlValue::Blob);
                }
            }
            _ => return None,
        }
    }

    Some(values)
}

fn strip_sql_comments(sql: &str) -> String {
    let mut out = String::with_capacity(sql.len());
    let bytes = sql.as_bytes();
    let mut i = 0usize;
    let mut in_single = false;
    let mut in_double = false;
    let mut in_backtick = false;
    let mut in_bracket = false;

    while i < bytes.len() {
        let b = bytes[i];
        if !in_single && !in_double && !in_backtick && !in_bracket {
            if b == b'-' && bytes.get(i + 1) == Some(&b'-') {
                i += 2;
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
                out.push(' ');
                continue;
            }
            if b == b'/' && bytes.get(i + 1) == Some(&b'*') {
                i += 2;
                while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                    i += 1;
                }
                i = (i + 2).min(bytes.len());
                out.push(' ');
                continue;
            }
        }

        let ch = sql[i..].chars().next().unwrap_or('\0');
        match ch {
            '\'' if !in_double && !in_backtick && !in_bracket => in_single = !in_single,
            '"' if !in_single && !in_backtick && !in_bracket => in_double = !in_double,
            '`' if !in_single && !in_double && !in_bracket => in_backtick = !in_backtick,
            '[' if !in_single && !in_double && !in_backtick => in_bracket = true,
            ']' if in_bracket => in_bracket = false,
            _ => {}
        }
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn starts_with_sql_constraint(upper: &str) -> bool {
    let has_word_boundary = |rest: &str| {
        !rest
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
    };
    for kw in ["UNIQUE", "CHECK", "CONSTRAINT"] {
        if let Some(rest) = upper.strip_prefix(kw) {
            if has_word_boundary(rest) {
                return true;
            }
        }
    }
    for first_kw in ["PRIMARY", "FOREIGN"] {
        if let Some(after_first) = upper.strip_prefix(first_kw) {
            let trimmed = after_first.trim_start();
            if trimmed.len() < after_first.len() {
                if let Some(after_key) = trimmed.strip_prefix("KEY") {
                    if has_word_boundary(after_key) {
                        return true;
                    }
                }
            }
        }
    }
    false
}

fn parse_create_table_columns(sql: &str) -> Vec<String> {
    let cleaned_sql = strip_sql_comments(sql);
    let Some(open_idx) = cleaned_sql.find('(') else {
        return Vec::new();
    };
    let Some(close_idx) = cleaned_sql.rfind(')') else {
        return Vec::new();
    };
    if close_idx <= open_idx {
        return Vec::new();
    }

    let body = &cleaned_sql[open_idx + 1..close_idx];
    let mut defs = Vec::new();
    let mut depth = 0usize;
    let mut in_single = false;
    let mut in_double = false;
    let mut in_backtick = false;
    let mut start = 0usize;

    for (idx, ch) in body.char_indices() {
        match ch {
            '\'' if !in_double && !in_backtick => in_single = !in_single,
            '"' if !in_single && !in_backtick => in_double = !in_double,
            '`' if !in_single && !in_double => in_backtick = !in_backtick,
            '(' if !in_single && !in_double && !in_backtick => depth += 1,
            ')' if !in_single && !in_double && !in_backtick => depth = depth.saturating_sub(1),
            ',' if depth == 0 && !in_single && !in_double && !in_backtick => {
                defs.push(body[start..idx].trim());
                start = idx + 1;
            }
            _ => {}
        }
    }
    if start <= body.len() {
        defs.push(body[start..].trim());
    }

    let mut cols = Vec::new();
    for def in defs {
        if def.is_empty() {
            continue;
        }
        let upper = def.to_ascii_uppercase();
        if starts_with_sql_constraint(&upper) {
            continue;
        }
        let token = if let Some(rest) = def.strip_prefix('"') {
            rest.split('"').next().unwrap_or("")
        } else if let Some(rest) = def.strip_prefix('`') {
            rest.split('`').next().unwrap_or("")
        } else if let Some(rest) = def.strip_prefix('[') {
            rest.split(']').next().unwrap_or("")
        } else {
            def.split_whitespace().next().unwrap_or("")
        };
        if !token.is_empty() {
            cols.push(token.to_ascii_lowercase());
        }
    }
    cols
}

fn count_sqlite_table_rows(db_path: &Path, table_name: &str) -> Result<usize, String> {
    let temp = TempDbCopy::copy_from(db_path)?;
    let mut bytes = read_bounded_file_bytes(&temp.path, MAX_SQLITE_DB_BYTES)?;
    if let Some(ref wal_path) = temp.wal_path {
        if let Ok(wal_bytes) = read_bounded_file_bytes(wal_path, MAX_SQLITE_DB_BYTES) {
            apply_sqlite_wal(&mut bytes, &wal_bytes);
        }
    }
    let reader = SqliteReader::new(&bytes)?;
    let Some((root_page, _)) = reader.find_table_schema(table_name) else {
        return Ok(0);
    };
    Ok(reader.count_rows(root_page))
}

fn webkit_us_to_unix_ms(webkit_us: i64) -> u64 {
    if webkit_us <= 0 {
        return 0;
    }
    let ms = (webkit_us / 1_000) - WEBKIT_TO_UNIX_EPOCH_MS;
    if ms > 0 {
        ms as u64
    } else {
        0
    }
}

fn prtime_us_to_unix_ms(prtime_us: i64) -> u64 {
    if prtime_us <= 0 {
        return 0;
    }
    (prtime_us / 1_000) as u64
}

fn read_sqlite_history(
    db_path: &Path,
    table_name: &str,
    time_column: &str,
    is_webkit_time: bool,
) -> Result<Vec<HistoryEntry>, String> {
    let temp = TempDbCopy::copy_from(db_path)?;
    let mut bytes = read_bounded_file_bytes(&temp.path, MAX_SQLITE_DB_BYTES)?;
    if let Some(ref wal_path) = temp.wal_path {
        if let Ok(wal_bytes) = read_bounded_file_bytes(wal_path, MAX_SQLITE_DB_BYTES) {
            apply_sqlite_wal(&mut bytes, &wal_bytes);
        }
    }
    let reader = SqliteReader::new(&bytes)?;
    let (root_page, cols) = reader
        .find_table_schema(table_name)
        .ok_or_else(|| format!("Table '{table_name}' not found in {}", db_path.display()))?;

    let url_idx = cols
        .iter()
        .position(|c| c == "url")
        .ok_or_else(|| format!("Column 'url' missing in '{table_name}'"))?;
    let title_idx = cols.iter().position(|c| c == "title");
    let visit_idx = cols.iter().position(|c| c == "visit_count");
    let time_idx = cols.iter().position(|c| c == time_column);

    #[derive(Eq, PartialEq)]
    struct BoundedHistoryRow {
        last_visited_at: u64,
        seq: usize,
        visit_count: u32,
        url: String,
        title: String,
    }

    impl Ord for BoundedHistoryRow {
        fn cmp(&self, other: &Self) -> std::cmp::Ordering {
            self.last_visited_at
                .cmp(&other.last_visited_at)
                .then_with(|| other.seq.cmp(&self.seq))
        }
    }

    impl PartialOrd for BoundedHistoryRow {
        fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
            Some(self.cmp(other))
        }
    }

    let mut top_k: BinaryHeap<Reverse<BoundedHistoryRow>> =
        BinaryHeap::with_capacity(MAX_IMPORT_HISTORY + 1);
    let mut seq = 0usize;
    let fallback_now = now_millis();

    reader.scan_table_records(root_page, |row| {
        let raw_url = row
            .get(url_idx)
            .and_then(SqlValue::as_str)
            .unwrap_or("")
            .trim();
        if !is_safe_import_http_url(raw_url) || is_transient_auth_or_redirect_url(raw_url) {
            return true;
        }
        let raw_visit_count = visit_idx
            .and_then(|idx| row.get(idx))
            .and_then(SqlValue::as_i64);
        if let Some(vc) = raw_visit_count {
            if vc <= 0 {
                return true;
            }
        }
        let raw_time = time_idx
            .and_then(|idx| row.get(idx))
            .and_then(SqlValue::as_i64)
            .unwrap_or(0);
        let last_visited_at = if is_webkit_time {
            let converted = webkit_us_to_unix_ms(raw_time);
            if converted > 0 {
                converted
            } else {
                fallback_now
            }
        } else {
            let converted = prtime_us_to_unix_ms(raw_time);
            if converted > 0 {
                converted
            } else {
                fallback_now
            }
        };

        if top_k.len() >= MAX_IMPORT_HISTORY {
            if let Some(Reverse(oldest)) = top_k.peek() {
                if last_visited_at <= oldest.last_visited_at {
                    return true;
                }
            }
        }

        let title = title_idx
            .and_then(|idx| row.get(idx))
            .and_then(SqlValue::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(raw_url);
        let visit_count = raw_visit_count
            .map(|n| n.clamp(1, u32::MAX as i64) as u32)
            .unwrap_or(1);

        let cur_seq = seq;
        seq += 1;
        top_k.push(Reverse(BoundedHistoryRow {
            last_visited_at,
            seq: cur_seq,
            visit_count,
            url: raw_url.to_string(),
            title: title.to_string(),
        }));
        if top_k.len() > MAX_IMPORT_HISTORY {
            top_k.pop();
        }
        true
    });

    let mut kept: Vec<BoundedHistoryRow> = top_k.into_iter().map(|Reverse(r)| r).collect();
    kept.sort_unstable_by(|a, b| {
        b.last_visited_at
            .cmp(&a.last_visited_at)
            .then_with(|| a.seq.cmp(&b.seq))
    });
    let entries = kept
        .into_iter()
        .map(|r| HistoryEntry {
            id: Uuid::new_v4().to_string(),
            url: r.url,
            title: r.title,
            favicon: None,
            visit_count: r.visit_count,
            last_visited_at: r.last_visited_at,
            workspace_id: Some("ws-default".to_string()),
        })
        .collect();
    Ok(entries)
}

/// Extracts recent history entries from a Chromium/Edge/Brave/Opera `History` SQLite3 database.
pub fn parse_chromium_history_sqlite(db_path: &Path) -> Result<Vec<HistoryEntry>, String> {
    read_sqlite_history(db_path, "urls", "last_visit_time", true)
}

/// Extracts recent history entries from a Firefox `places.sqlite` SQLite3 database.
pub fn parse_firefox_history_sqlite(db_path: &Path) -> Result<Vec<HistoryEntry>, String> {
    read_sqlite_history(db_path, "moz_places", "last_visit_date", false)
}

// ============================================================================
// RFC 4180 Password CSV Parser (Chrome / Edge / Brave / Firefox / Bitwarden)
// ============================================================================

struct ZeroizingCsvRecords(Vec<Vec<String>>);

impl Drop for ZeroizingCsvRecords {
    fn drop(&mut self) {
        for row in &mut self.0 {
            for cell in row {
                zeroize_string_in_place(cell);
            }
        }
    }
}

fn parse_rfc4180_csv_records(input: &str) -> Result<ZeroizingCsvRecords, String> {
    let trimmed = input.strip_prefix('\u{FEFF}').unwrap_or(input);
    let mut records: Vec<Vec<String>> = Vec::new();
    let mut current_row: Vec<String> = Vec::new();
    let mut field = String::with_capacity(64);
    let mut in_quotes = false;
    let mut chars = trimmed.chars().peekable();

    while let Some(ch) = chars.next() {
        if in_quotes {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                field.push(ch);
            }
        } else {
            match ch {
                '"' if field.is_empty() => {
                    in_quotes = true;
                }
                ',' => {
                    current_row.push(std::mem::take(&mut field));
                }
                '\r' => {
                    if chars.peek() == Some(&'\n') {
                        chars.next();
                    }
                    current_row.push(std::mem::take(&mut field));
                    if !(current_row.len() == 1 && current_row[0].is_empty()) {
                        records.push(std::mem::take(&mut current_row));
                    } else {
                        for cell in &mut current_row {
                            zeroize_string_in_place(cell);
                        }
                        current_row.clear();
                    }
                }
                '\n' => {
                    current_row.push(std::mem::take(&mut field));
                    if !(current_row.len() == 1 && current_row[0].is_empty()) {
                        records.push(std::mem::take(&mut current_row));
                    } else {
                        for cell in &mut current_row {
                            zeroize_string_in_place(cell);
                        }
                        current_row.clear();
                    }
                }
                other => field.push(other),
            }
        }
    }

    if in_quotes {
        zeroize_string_in_place(&mut field);
        for cell in &mut current_row {
            zeroize_string_in_place(cell);
        }
        drop(ZeroizingCsvRecords(records));
        return Err("Unterminated quoted field in CSV".into());
    }

    if !field.is_empty() || !current_row.is_empty() {
        current_row.push(field);
        if !(current_row.len() == 1 && current_row[0].is_empty()) {
            records.push(current_row);
        } else {
            for cell in &mut current_row {
                zeroize_string_in_place(cell);
            }
        }
    } else {
        zeroize_string_in_place(&mut field);
    }

    Ok(ZeroizingCsvRecords(records))
}

fn fallback_title_from_origin(origin: &str) -> String {
    if let Ok(parsed) = url::Url::parse(origin) {
        if let Some(host) = parsed.host_str() {
            return host.to_string();
        }
    }
    origin.to_string()
}

/// Parses Chrome, Edge, Brave, Firefox, or Bitwarden password CSV exports into credentials.
pub fn parse_passwords_csv(csv: &str) -> Result<Vec<ImportedCredential>, String> {
    if csv.len() > MAX_CSV_BYTES {
        return Err(format!(
            "Password CSV exceeds maximum allowed size ({MAX_CSV_BYTES} bytes)"
        ));
    }
    let records_guard = parse_rfc4180_csv_records(csv)?;
    let records = &records_guard.0;
    let Some(header_row) = records.first() else {
        return Err("Password CSV is empty".into());
    };

    let headers: Vec<String> = header_row
        .iter()
        .map(|h| h.trim().to_ascii_lowercase())
        .collect();

    let find_col = |candidates: &[&str]| -> Option<usize> {
        headers
            .iter()
            .position(|h| candidates.iter().any(|c| h == c))
    };

    let title_col = find_col(&["name", "title", "account"]);
    let url_col = find_col(&["url", "login_uri", "origin", "website", "web site"]);
    let user_col = find_col(&["username", "login_username", "user", "login name"]);
    let pass_col = find_col(&["password", "login_password", "pass"]);
    let note_col = find_col(&["note", "notes", "comment", "comments"]);
    let totp_col = find_col(&[
        "login_totp",
        "totp",
        "totp_secret",
        "otpauth",
        "one-time password",
        "otp",
    ]);

    let Some(pass_idx) = pass_col else {
        return Err("CSV header is missing a 'password' column".into());
    };
    if url_col.is_none() && title_col.is_none() {
        return Err("CSV header is missing a 'url' or 'name' column".into());
    }

    let mut out = Vec::new();
    for row in records.iter().skip(1) {
        let password = row.get(pass_idx).map(String::as_str).unwrap_or("");
        if password.is_empty() {
            continue;
        }
        let origin = url_col
            .and_then(|i| row.get(i))
            .map(|s| s.trim())
            .unwrap_or("");
        let raw_title = title_col
            .and_then(|i| row.get(i))
            .map(|s| s.trim())
            .unwrap_or("");
        if (origin.is_empty() && raw_title.is_empty()) || origin.chars().any(char::is_control) {
            continue;
        }
        let username = user_col
            .and_then(|i| row.get(i))
            .map(|s| s.trim())
            .unwrap_or("");
        let notes = note_col
            .and_then(|i| row.get(i))
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let totp_secret = totp_col
            .and_then(|i| row.get(i))
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .map(str::to_string);

        let effective_origin = if origin.is_empty() { raw_title } else { origin };
        if !is_safe_password_origin(effective_origin) {
            continue;
        }
        let title = if raw_title.is_empty() {
            fallback_title_from_origin(effective_origin)
        } else {
            raw_title.to_string()
        };

        out.push(ImportedCredential {
            title,
            origin: effective_origin.to_string(),
            username: username.to_string(),
            password: password.to_string(),
            notes,
            totp_secret,
        });
    }

    Ok(out)
}

// ============================================================================
// Universal Importers: Zen, Arc, Ardia, Compass, Bitwarden/1Password/KeePass
// ============================================================================

#[derive(Debug, Clone, Default)]
pub struct UniversalImportBundle {
    pub bookmarks: Vec<Bookmark>,
    pub workspaces: Vec<Workspace>,
    pub tab_folders: Vec<TabFolder>,
    pub credentials: Vec<ImportedCredential>,
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZenContainerEntry {
    pub user_context_id: u32,
    pub name: String,
    pub icon: String,
    pub color: String,
    pub public: bool,
}

fn make_imported_workspace(id: String, name: String, icon: String, color: String) -> Workspace {
    let safe_id = id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect::<String>();
    let ws_id = if safe_id.is_empty() {
        format!("ws-imp-{}", Uuid::new_v4())
    } else {
        safe_id
    };
    Workspace {
        id: ws_id.clone(),
        name: if name.trim().is_empty() {
            "Imported Space".to_string()
        } else {
            name.trim().to_string()
        },
        icon: if icon.trim().is_empty() {
            "globe".to_string()
        } else {
            icon.trim().to_string()
        },
        color: if color.trim().is_empty() {
            "indigo".to_string()
        } else {
            color.trim().to_string()
        },
        partition: format!("persist:{ws_id}"),
        is_private: false,
        strict_isolation: false,
        theme_override: None,
        accent_override: None,
        route_mode: "direct".into(),
        locked_by_biometric: false,
        biometric_auto_lock_minutes: 0,
        biometric_lock_on_blur: false,
        external_agent_policy: "read-only".into(),
        routing_rules: Vec::new(),
    }
}

/// Parses Firefox / Zen Browser `containers.json` (`identities` array).
pub fn parse_zen_containers_json(raw: &str) -> Result<Vec<ZenContainerEntry>, String> {
    let root: Value =
        serde_json::from_str(raw).map_err(|e| format!("Invalid Zen containers.json: {e}"))?;
    let identities = root
        .get("identities")
        .and_then(Value::as_array)
        .ok_or_else(|| "Missing 'identities' array in containers.json".to_string())?;
    let mut out = Vec::new();
    for entry in identities {
        let public = entry.get("public").and_then(Value::as_bool).unwrap_or(true);
        if !public {
            continue;
        }
        let user_context_id = entry
            .get("userContextId")
            .and_then(Value::as_u64)
            .and_then(|v| u32::try_from(v).ok())
            .unwrap_or(0);
        let name = entry
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Container")
            .to_string();
        let icon = entry
            .get("icon")
            .and_then(Value::as_str)
            .unwrap_or("globe")
            .to_string();
        let color = entry
            .get("color")
            .and_then(Value::as_str)
            .unwrap_or("indigo")
            .to_string();
        out.push(ZenContainerEntry {
            user_context_id,
            name,
            icon,
            color,
            public,
        });
    }
    Ok(out)
}

/// Parses Zen Browser `zen-workspaces.json` (array or `{ "workspaces": [...] }`) into Aether [`Workspace`]s.
pub fn parse_zen_workspaces_json(
    raw: &str,
    containers: &[ZenContainerEntry],
) -> Result<Vec<Workspace>, String> {
    let root: Value =
        serde_json::from_str(raw).map_err(|e| format!("Invalid zen-workspaces.json: {e}"))?;
    let items = if let Some(arr) = root.as_array() {
        arr
    } else if let Some(arr) = root.get("workspaces").and_then(Value::as_array) {
        arr
    } else {
        return Err("Expected workspaces array in zen-workspaces.json".to_string());
    };

    let mut out = Vec::new();
    for item in items {
        let raw_id = item
            .get("uuid")
            .or_else(|| item.get("id"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        let name = item
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Zen Space");
        let container_id = item
            .get("containerTabId")
            .and_then(Value::as_u64)
            .and_then(|v| u32::try_from(v).ok());
        let matched_container =
            container_id.and_then(|cid| containers.iter().find(|c| c.user_context_id == cid));

        let icon = item
            .get("icon")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .or_else(|| matched_container.map(|c| c.icon.as_str()))
            .unwrap_or("globe");
        let color = item
            .get("color")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .or_else(|| matched_container.map(|c| c.color.as_str()))
            .unwrap_or("indigo");
        let ws_id = if raw_id.is_empty() {
            format!("zen-{}", out.len() + 1)
        } else {
            format!("zen-{raw_id}")
        };
        out.push(make_imported_workspace(
            ws_id,
            name.to_string(),
            icon.to_string(),
            color.to_string(),
        ));
    }
    Ok(out)
}

/// Imports workspaces, containers, and bookmarks from a Zen Browser profile directory.
pub fn import_zen_profile_dir(profile_dir: &Path) -> Result<UniversalImportBundle, String> {
    let mut bundle = UniversalImportBundle::default();
    let containers_path = profile_dir.join("containers.json");
    let containers = if containers_path.is_file() {
        let raw = read_bounded_file_string(&containers_path, MAX_IMPORT_TEXT_BYTES)?;
        parse_zen_containers_json(&raw)?
    } else {
        Vec::new()
    };

    let ws_path = profile_dir.join("zen-workspaces.json");
    if ws_path.is_file() {
        let raw = read_bounded_file_string(&ws_path, MAX_IMPORT_TEXT_BYTES)?;
        bundle.workspaces = parse_zen_workspaces_json(&raw, &containers)?;
    } else {
        for c in &containers {
            bundle.workspaces.push(make_imported_workspace(
                format!("zen-ctx-{}", c.user_context_id),
                c.name.clone(),
                c.icon.clone(),
                c.color.clone(),
            ));
        }
    }

    if let Ok(bms) = import_firefox_bookmarks_from_profile(profile_dir) {
        bundle.bookmarks = bms;
    }
    Ok(bundle)
}

/// Parses an Arc Browser `StorableSidebar.json` into Spaces (`Workspace`), nested `TabFolder`s,
/// and pinned/saved tabs (`Bookmark`).
pub fn parse_arc_storable_sidebar_json(raw: &str) -> Result<UniversalImportBundle, String> {
    let root: Value =
        serde_json::from_str(raw).map_err(|e| format!("Invalid Arc StorableSidebar.json: {e}"))?;
    let mut bundle = UniversalImportBundle::default();
    let containers = root
        .get("sidebar")
        .and_then(|s| s.get("containers"))
        .and_then(Value::as_array)
        .ok_or_else(|| "Missing 'sidebar.containers' array in StorableSidebar.json".to_string())?;

    for container in containers {
        if let Some(spaces) = container.get("spaces").and_then(Value::as_array) {
            for sp in spaces {
                if let Some(obj) = sp.as_object() {
                    let id = obj.get("id").and_then(Value::as_str).unwrap_or("").trim();
                    let title = obj
                        .get("title")
                        .and_then(Value::as_str)
                        .unwrap_or("Arc Space")
                        .trim();
                    let icon = obj
                        .get("customInfo")
                        .and_then(|c| c.get("iconType"))
                        .and_then(|i| i.get("icon"))
                        .and_then(Value::as_str)
                        .unwrap_or("sparkles");
                    let ws_id = if id.is_empty() {
                        format!("arc-{}", bundle.workspaces.len() + 1)
                    } else {
                        format!("arc-{id}")
                    };
                    bundle.workspaces.push(make_imported_workspace(
                        ws_id,
                        title.to_string(),
                        icon.to_string(),
                        "indigo".into(),
                    ));
                }
            }
        }

        let mut by_id: std::collections::HashMap<String, &Value> = std::collections::HashMap::new();
        if let Some(items) = container.get("items").and_then(Value::as_array) {
            for item in items {
                if let Some(id) = item.get("id").and_then(Value::as_str) {
                    by_id.insert(id.to_string(), item);
                }
            }
            for item in items {
                let is_root_list = item.get("parentID").is_some_and(Value::is_null)
                    || item.get("parentID").is_none();
                if is_root_list {
                    walk_arc_item(item, "Arc Imported", None, 0, &by_id, &mut bundle);
                }
            }
        }
    }

    Ok(bundle)
}

fn walk_arc_item(
    item: &Value,
    current_folder: &str,
    parent_folder_id: Option<&str>,
    depth: usize,
    by_id: &std::collections::HashMap<String, &Value>,
    bundle: &mut UniversalImportBundle,
) {
    if depth > MAX_BOOKMARK_TREE_DEPTH {
        return;
    }
    if let Some(tab) = item.get("data").and_then(|d| d.get("tab")) {
        if let Some(url) = tab.get("savedURL").and_then(Value::as_str) {
            let trimmed = url.trim();
            if is_safe_import_http_url(trimmed) {
                let title = tab
                    .get("savedTitle")
                    .or_else(|| item.get("title"))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or(trimmed);
                bundle.bookmarks.push(Bookmark {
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

    let folder_title = item
        .get("title")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(current_folder);

    let this_folder_id = if item.get("childrenIds").is_some()
        && item
            .get("title")
            .and_then(Value::as_str)
            .is_some_and(|s| !s.trim().is_empty())
    {
        let fid = item
            .get("id")
            .and_then(Value::as_str)
            .map(|s| format!("arc-f-{s}"))
            .unwrap_or_else(|| format!("arc-f-{}", Uuid::new_v4()));
        bundle.tab_folders.push(TabFolder {
            id: fid.clone(),
            name: folder_title.to_string(),
            workspace_id: "ws-default".into(),
            parent_folder_id: parent_folder_id.map(str::to_string),
            color: None,
            collapsed: false,
            order: bundle.tab_folders.len() as u32,
            live_config: None,
        });
        Some(fid)
    } else {
        parent_folder_id.map(str::to_string)
    };

    if let Some(child_ids) = item.get("childrenIds").and_then(Value::as_array) {
        for cid_val in child_ids {
            if let Some(cid) = cid_val.as_str() {
                if let Some(child) = by_id.get(cid) {
                    walk_arc_item(
                        child,
                        folder_title,
                        this_folder_id.as_deref(),
                        depth + 1,
                        by_id,
                        bundle,
                    );
                }
            }
        }
    }
}

fn parse_spaces_and_bookmarks_json(
    raw: &str,
    prefix: &str,
    default_folder: &str,
) -> Result<UniversalImportBundle, String> {
    let root: Value =
        serde_json::from_str(raw).map_err(|e| format!("Invalid {prefix} export JSON: {e}"))?;
    let mut bundle = UniversalImportBundle::default();

    if root.get("roots").is_some() {
        bundle.bookmarks = parse_chromium_bookmarks_json(raw)?;
    }

    if let Some(spaces) = root
        .get("spaces")
        .or_else(|| root.get("workspaces"))
        .and_then(Value::as_array)
    {
        for (idx, sp) in spaces.iter().enumerate() {
            let id = sp
                .get("id")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| format!("{prefix}-{s}"))
                .unwrap_or_else(|| format!("{prefix}-{}", idx + 1));
            let name = sp
                .get("name")
                .or_else(|| sp.get("title"))
                .and_then(Value::as_str)
                .unwrap_or("Imported Space");
            let icon = sp.get("icon").and_then(Value::as_str).unwrap_or("globe");
            let color = sp.get("color").and_then(Value::as_str).unwrap_or("indigo");
            bundle.workspaces.push(make_imported_workspace(
                id,
                name.to_string(),
                icon.to_string(),
                color.to_string(),
            ));
        }
    }

    for list_key in ["bookmarks", "pinnedTabs", "tabs"] {
        if let Some(items) = root.get(list_key).and_then(Value::as_array) {
            for item in items {
                if let Some(url) = item.get("url").and_then(Value::as_str) {
                    let trimmed = url.trim();
                    if is_safe_import_http_url(trimmed) {
                        let title = item
                            .get("title")
                            .or_else(|| item.get("name"))
                            .and_then(Value::as_str)
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .unwrap_or(trimmed);
                        let folder = item
                            .get("folder")
                            .and_then(Value::as_str)
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .unwrap_or(default_folder);
                        bundle.bookmarks.push(Bookmark {
                            id: Uuid::new_v4().to_string(),
                            title: title.to_string(),
                            url: trimmed.to_string(),
                            favicon: None,
                            folder: folder.to_string(),
                            created_at: now_millis(),
                        });
                    }
                }
            }
        }
    }

    Ok(bundle)
}

/// Parses an Ardia browser export JSON (Chromium `roots` and/or Ardia `spaces`/`bookmarks`/`tabs`).
pub fn parse_ardia_export_json(raw: &str) -> Result<UniversalImportBundle, String> {
    parse_spaces_and_bookmarks_json(raw, "ardia", "Ardia")
}

/// Parses a Compass browser export JSON (spaces, pinned tabs, and bookmarks).
pub fn parse_compass_export_json(raw: &str) -> Result<UniversalImportBundle, String> {
    parse_spaces_and_bookmarks_json(raw, "compass", "Compass")
}

/// Parses an unencrypted Bitwarden JSON export (`{ "items": [...] }`).
pub fn parse_bitwarden_json(raw: &str) -> Result<Vec<ImportedCredential>, String> {
    if raw.len() > MAX_CSV_BYTES * 3 {
        return Err("Bitwarden JSON export exceeds maximum allowed size".to_string());
    }
    let root: Value =
        serde_json::from_str(raw).map_err(|e| format!("Invalid Bitwarden JSON: {e}"))?;
    if root.get("encrypted").and_then(Value::as_bool) == Some(true) {
        return Err(
            "Encrypted Bitwarden JSON cannot be imported directly; export unencrypted JSON or CSV"
                .to_string(),
        );
    }
    let items = root
        .get("items")
        .and_then(Value::as_array)
        .ok_or_else(|| "Missing 'items' array in Bitwarden JSON".to_string())?;

    let mut out = Vec::new();
    for item in items {
        let Some(login) = item.get("login").and_then(Value::as_object) else {
            continue;
        };
        let password = login.get("password").and_then(Value::as_str).unwrap_or("");
        if password.is_empty() {
            continue;
        }
        let username = login
            .get("username")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("");
        let totp_secret = login
            .get("totp")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let origin = login
            .get("uris")
            .and_then(Value::as_array)
            .and_then(|uris| {
                uris.iter()
                    .filter_map(|u| u.get("uri").and_then(Value::as_str))
                    .map(str::trim)
                    .find(|u| !u.is_empty())
            })
            .unwrap_or("");
        let raw_title = item
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("");
        let effective_origin = if origin.is_empty() { raw_title } else { origin };
        if !is_safe_password_origin(effective_origin) {
            continue;
        }
        let title = if raw_title.is_empty() {
            fallback_title_from_origin(effective_origin)
        } else {
            raw_title.to_string()
        };
        let notes = item
            .get("notes")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        out.push(ImportedCredential {
            title,
            origin: effective_origin.to_string(),
            username: username.to_string(),
            password: password.to_string(),
            notes,
            totp_secret,
        });
    }
    Ok(out)
}

/// Parses a 1Password 1PUX (`export.data` JSON) or flat 1Password JSON items export.
pub fn parse_1password_json(raw: &str) -> Result<Vec<ImportedCredential>, String> {
    if raw.len() > MAX_CSV_BYTES * 3 {
        return Err("1Password JSON export exceeds maximum allowed size".to_string());
    }
    let root: Value =
        serde_json::from_str(raw).map_err(|e| format!("Invalid 1Password JSON: {e}"))?;
    let mut item_nodes: Vec<&Value> = Vec::new();
    if let Some(accounts) = root.get("accounts").and_then(Value::as_array) {
        for acc in accounts {
            if let Some(vaults) = acc.get("vaults").and_then(Value::as_array) {
                for vault in vaults {
                    if let Some(items) = vault.get("items").and_then(Value::as_array) {
                        item_nodes.extend(items.iter());
                    }
                }
            }
        }
    } else if let Some(items) = root.get("items").and_then(Value::as_array) {
        item_nodes.extend(items.iter());
    } else {
        return Err("Unrecognized 1Password JSON structure".to_string());
    }

    let mut out = Vec::new();
    for item in item_nodes {
        let overview = item.get("overview");
        let details = item.get("details");
        let raw_title = overview
            .and_then(|o| o.get("title"))
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("");
        let origin = overview
            .and_then(|o| o.get("url"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                overview
                    .and_then(|o| o.get("urls"))
                    .and_then(Value::as_array)
                    .and_then(|arr| {
                        arr.iter()
                            .filter_map(|u| u.get("url").and_then(Value::as_str))
                            .map(str::trim)
                            .find(|s| !s.is_empty())
                    })
            })
            .unwrap_or("");

        let mut username = String::new();
        let mut password = String::new();
        if let Some(fields) = details
            .and_then(|d| d.get("loginFields"))
            .and_then(Value::as_array)
        {
            for f in fields {
                let desig = f
                    .get("designation")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_ascii_lowercase();
                let val = f.get("value").and_then(Value::as_str).unwrap_or("");
                if desig == "username" && username.is_empty() {
                    username = val.trim().to_string();
                } else if desig == "password" && password.is_empty() {
                    password = val.to_string();
                }
            }
        }
        if password.is_empty() {
            continue;
        }
        let totp_secret = details
            .and_then(|d| d.get("sections"))
            .and_then(Value::as_array)
            .and_then(|secs| {
                secs.iter().find_map(|sec| {
                    sec.get("fields")
                        .and_then(Value::as_array)
                        .and_then(|fields| {
                            fields.iter().find_map(|f| {
                                f.get("value")
                                    .and_then(|v| v.get("totp"))
                                    .and_then(Value::as_str)
                                    .map(str::trim)
                                    .filter(|s| !s.is_empty())
                                    .map(str::to_string)
                            })
                        })
                })
            });
        let notes = details
            .and_then(|d| d.get("notesPlain"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);

        let effective_origin = if origin.is_empty() { raw_title } else { origin };
        if !is_safe_password_origin(effective_origin) {
            continue;
        }
        let title = if raw_title.is_empty() {
            fallback_title_from_origin(effective_origin)
        } else {
            raw_title.to_string()
        };
        out.push(ImportedCredential {
            title,
            origin: effective_origin.to_string(),
            username,
            password,
            notes,
            totp_secret,
        });
    }
    Ok(out)
}

/// Parses a KeePass JSON export (`entries` array or `{ "root": { "groups": [...] } }`).
pub fn parse_keepass_json(raw: &str) -> Result<Vec<ImportedCredential>, String> {
    if raw.len() > MAX_CSV_BYTES * 3 {
        return Err("KeePass JSON export exceeds maximum allowed size".to_string());
    }
    let root: Value =
        serde_json::from_str(raw).map_err(|e| format!("Invalid KeePass JSON: {e}"))?;
    let mut out = Vec::new();
    if let Some(entries) = root.get("entries").and_then(Value::as_array) {
        collect_keepass_entries(entries, &mut out);
    } else if let Some(root_group) = root.get("root") {
        walk_keepass_group(root_group, 0, &mut out);
    } else {
        return Err("Unrecognized KeePass JSON structure".to_string());
    }
    Ok(out)
}

fn walk_keepass_group(node: &Value, depth: usize, out: &mut Vec<ImportedCredential>) {
    if depth > MAX_BOOKMARK_TREE_DEPTH {
        return;
    }
    if let Some(entries) = node.get("entries").and_then(Value::as_array) {
        collect_keepass_entries(entries, out);
    }
    if let Some(groups) = node.get("groups").and_then(Value::as_array) {
        for g in groups {
            walk_keepass_group(g, depth + 1, out);
        }
    }
}

fn collect_keepass_entries(entries: &[Value], out: &mut Vec<ImportedCredential>) {
    for e in entries {
        let password = e
            .get("password")
            .or_else(|| e.get("Password"))
            .and_then(Value::as_str)
            .unwrap_or("");
        if password.is_empty() {
            continue;
        }
        let raw_title = e
            .get("title")
            .or_else(|| e.get("Title"))
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("");
        let origin = e
            .get("url")
            .or_else(|| e.get("URL"))
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("");
        let effective_origin = if origin.is_empty() { raw_title } else { origin };
        if !is_safe_password_origin(effective_origin) {
            continue;
        }
        let username = e
            .get("username")
            .or_else(|| e.get("UserName"))
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("");
        let notes = e
            .get("notes")
            .or_else(|| e.get("Notes"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let totp_secret = e
            .get("totp")
            .or_else(|| e.get("otp"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let title = if raw_title.is_empty() {
            fallback_title_from_origin(effective_origin)
        } else {
            raw_title.to_string()
        };
        out.push(ImportedCredential {
            title,
            origin: effective_origin.to_string(),
            username: username.to_string(),
            password: password.to_string(),
            notes,
            totp_secret,
        });
    }
}

/// Auto-detecting password importer supporting Bitwarden JSON, 1Password 1PUX/JSON,
/// KeePass JSON, and Chrome/Firefox/Bitwarden/1Password/KeePass CSV exports.
pub fn parse_passwords_import(raw: &str) -> Result<Vec<ImportedCredential>, String> {
    let trimmed = raw.trim();
    if trimmed.starts_with('{') {
        if let Ok(val) = serde_json::from_str::<Value>(trimmed) {
            if val.get("accounts").is_some()
                || val
                    .get("items")
                    .and_then(Value::as_array)
                    .is_some_and(|arr| arr.first().is_some_and(|i| i.get("overview").is_some()))
            {
                return parse_1password_json(trimmed);
            }
            if val.get("entries").is_some() || val.get("root").is_some() {
                return parse_keepass_json(trimmed);
            }
            return parse_bitwarden_json(trimmed);
        }
    }
    parse_passwords_csv(raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encode_sqlite_varint(mut v: u64) -> Vec<u8> {
        if v == 0 {
            return vec![0];
        }
        let mut bytes = Vec::new();
        while v > 0 {
            bytes.push((v & 0x7f) as u8);
            v >>= 7;
        }
        bytes.reverse();
        for i in 0..bytes.len() - 1 {
            bytes[i] |= 0x80;
        }
        bytes
    }

    fn encode_sqlite_record(cols: &[SqlValue]) -> Vec<u8> {
        let mut header_types = Vec::new();
        let mut body = Vec::new();
        for col in cols {
            match col {
                SqlValue::Null => header_types.extend(encode_sqlite_varint(0)),
                SqlValue::Int(0) => header_types.extend(encode_sqlite_varint(8)),
                SqlValue::Int(1) => header_types.extend(encode_sqlite_varint(9)),
                SqlValue::Int(n) => {
                    header_types.extend(encode_sqlite_varint(6));
                    body.extend_from_slice(&n.to_be_bytes());
                }
                SqlValue::Float(f) => {
                    header_types.extend(encode_sqlite_varint(7));
                    body.extend_from_slice(&f.to_be_bytes());
                }
                SqlValue::Text(s) => {
                    let st = (s.len() as u64) * 2 + 13;
                    header_types.extend(encode_sqlite_varint(st));
                    body.extend_from_slice(s.as_bytes());
                }
                SqlValue::Blob => {
                    header_types.extend(encode_sqlite_varint(12));
                }
            }
        }
        // Header length varint (assume < 127 bytes for test fixture)
        let mut hdr_len = 1 + header_types.len();
        if hdr_len >= 128 {
            hdr_len += 1;
        }
        let mut out = encode_sqlite_varint(hdr_len as u64);
        out.extend(header_types);
        out.extend(body);
        out
    }

    fn write_leaf_table_page(page: &mut [u8], is_page_one: bool, rows: &[(u64, Vec<u8>)]) {
        let hdr_off = if is_page_one { 100 } else { 0 };
        page[hdr_off] = 0x0d; // leaf table B-tree
        page[hdr_off + 3..hdr_off + 5].copy_from_slice(&(rows.len() as u16).to_be_bytes());

        let mut content_cursor = page.len();
        let ptr_base = hdr_off + 8;

        for (i, (rowid, payload)) in rows.iter().enumerate() {
            let mut cell = Vec::new();
            cell.extend(encode_sqlite_varint(payload.len() as u64));
            cell.extend(encode_sqlite_varint(*rowid));
            cell.extend_from_slice(payload);

            content_cursor -= cell.len();
            page[content_cursor..content_cursor + cell.len()].copy_from_slice(&cell);
            let ptr_off = ptr_base + i * 2;
            page[ptr_off..ptr_off + 2].copy_from_slice(&(content_cursor as u16).to_be_bytes());
        }
        page[hdr_off + 5..hdr_off + 7].copy_from_slice(&(content_cursor as u16).to_be_bytes());
    }

    fn build_minimal_sqlite_fixture(
        table_name: &str,
        create_sql: &str,
        table_rows: Vec<(u64, Vec<SqlValue>)>,
    ) -> Vec<u8> {
        let page_size = 4096usize;
        let mut db = vec![0u8; page_size * 2];

        // Page 1 header
        db[..16].copy_from_slice(b"SQLite format 3\0");
        db[16..18].copy_from_slice(&(page_size as u16).to_be_bytes());
        db[18] = 1;
        db[19] = 1;
        db[56..60].copy_from_slice(&1u32.to_be_bytes()); // UTF-8

        let schema_payload = encode_sqlite_record(&[
            SqlValue::Text("table".into()),
            SqlValue::Text(table_name.into()),
            SqlValue::Text(table_name.into()),
            SqlValue::Int(2),
            SqlValue::Text(create_sql.into()),
        ]);
        write_leaf_table_page(&mut db[..page_size], true, &[(1, schema_payload)]);

        let encoded_rows: Vec<(u64, Vec<u8>)> = table_rows
            .into_iter()
            .map(|(id, cols)| (id, encode_sqlite_record(&cols)))
            .collect();
        write_leaf_table_page(&mut db[page_size..page_size * 2], false, &encoded_rows);

        db
    }

    #[test]
    fn detects_and_imports_chromium_and_firefox_bookmarks_and_history() {
        let root = std::env::temp_dir().join(format!("aether-import-{}", Uuid::new_v4()));
        let local = root.join("Local");
        let roaming = root.join("Roaming");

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

        // Build minimal Chromium History SQLite DB (`urls` table)
        let webkit_ts = (1_700_000_000_000i64 + WEBKIT_TO_UNIX_EPOCH_MS) * 1_000;
        let chrome_history_bytes = build_minimal_sqlite_fixture(
            "urls",
            "CREATE TABLE urls(id INTEGER PRIMARY KEY, url LONGVARCHAR, title LONGVARCHAR, visit_count INTEGER DEFAULT 0, last_visit_time INTEGER NOT NULL)",
            vec![
                (
                    1,
                    vec![
                        SqlValue::Int(1),
                        SqlValue::Text("https://www.rust-lang.org/learn".into()),
                        SqlValue::Text("Learn Rust".into()),
                        SqlValue::Int(7),
                        SqlValue::Int(webkit_ts),
                    ],
                ),
                (
                    2,
                    vec![
                        SqlValue::Int(2),
                        SqlValue::Text("chrome://settings".into()),
                        SqlValue::Text("Settings".into()),
                        SqlValue::Int(3),
                        SqlValue::Int(webkit_ts + 5000),
                    ],
                ),
            ],
        );
        fs::write(chrome_dir.join("History"), chrome_history_bytes).unwrap();
        fs::write(chrome_dir.join("Login Data"), b"placeholder").unwrap();

        // Firefox profile with JSON backup + places.sqlite
        let ff_profile = roaming.join("Mozilla/Firefox/Profiles/abc.default-release");
        let ff_backups = ff_profile.join("bookmarkbackups");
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

        let pr_ts = 1_710_000_000_000_000i64;
        let ff_places_bytes = build_minimal_sqlite_fixture(
            "moz_places",
            "CREATE TABLE moz_places(id INTEGER PRIMARY KEY, url LONGVARCHAR, title LONGVARCHAR, visit_count INTEGER DEFAULT 0, last_visit_date INTEGER)",
            vec![(
                1,
                vec![
                    SqlValue::Int(1),
                    SqlValue::Text("https://developer.mozilla.org/en-US/".into()),
                    SqlValue::Text("MDN Web Docs".into()),
                    SqlValue::Int(4),
                    SqlValue::Int(pr_ts),
                ],
            )],
        );
        fs::write(ff_profile.join("places.sqlite"), ff_places_bytes).unwrap();

        let detected = detect_browsers_in_roots(Some(&local), Some(&roaming));
        assert_eq!(detected.len(), 2);
        let chrome = detected.iter().find(|b| b.id == "chrome").unwrap();
        assert!(chrome.has_bookmarks);
        assert_eq!(chrome.bookmark_count_estimate, 2);
        assert!(chrome.has_history);
        assert_eq!(chrome.history_count_estimate, 2);
        assert!(chrome.has_passwords);

        let ff = detected.iter().find(|b| b.id == "firefox").unwrap();
        assert!(ff.has_bookmarks);
        assert_eq!(ff.bookmark_count_estimate, 1);
        assert!(ff.has_history);
        assert_eq!(ff.history_count_estimate, 1);
        assert!(!ff.has_passwords);

        let chrome_bms =
            import_bookmarks_from_browser_in_roots("chrome", Some(&local), Some(&roaming)).unwrap();
        assert_eq!(chrome_bms.len(), 2);
        assert_eq!(chrome_bms[0].folder, "Bookmarks Bar");
        assert_eq!(chrome_bms[1].folder, "Engineering");

        let chrome_hist =
            import_history_from_browser_in_roots("chrome", Some(&local), Some(&roaming)).unwrap();
        assert_eq!(chrome_hist.len(), 1);
        assert_eq!(chrome_hist[0].url, "https://www.rust-lang.org/learn");
        assert_eq!(chrome_hist[0].title, "Learn Rust");
        assert_eq!(chrome_hist[0].visit_count, 7);
        assert_eq!(chrome_hist[0].last_visited_at, 1_700_000_000_000);

        let ff_hist =
            import_history_from_browser_in_roots("firefox", Some(&local), Some(&roaming)).unwrap();
        assert_eq!(ff_hist.len(), 1);
        assert_eq!(ff_hist[0].url, "https://developer.mozilla.org/en-US/");
        assert_eq!(ff_hist[0].title, "MDN Web Docs");
        assert_eq!(ff_hist[0].visit_count, 4);
        assert_eq!(ff_hist[0].last_visited_at, 1_710_000_000_000);

        let opts = ImportOptions {
            bookmarks: true,
            history: true,
            passwords: true,
            passwords_csv: Some(
                "name,url,username,password,note\nGitHub,https://github.com,alice,s3cr3t,work"
                    .into(),
            ),
        };
        let bundle = import_from_browser_in_roots("chrome", &opts, Some(&local), Some(&roaming));
        assert_eq!(bundle.bookmarks.len(), 2);
        assert_eq!(bundle.history.len(), 1);
        assert_eq!(bundle.credentials.len(), 1);
        assert!(bundle.errors.is_empty());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn parse_passwords_csv_supports_chrome_firefox_bitwarden_and_rfc4180_quoting() {
        // Chrome / Edge / Brave with quoted commas, escaped quotes, embedded newlines, and UTF-8 BOM
        let chrome_csv = "\u{FEFF}name,url,username,password,note\r\n\
            \"GitHub, Inc.\",https://github.com/login,alice,\"p@ss\"\"word\",line1\r\n\
            \"Docs\",https://docs.example.com,bob,hunter2,\"multi\nline, note\"\r\n\
            EmptyPass,https://skip.example,carol,,ignored\r\n";

        let parsed = parse_passwords_csv(chrome_csv).unwrap();
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].title, "GitHub, Inc.");
        assert_eq!(parsed[0].origin, "https://github.com/login");
        assert_eq!(parsed[0].username, "alice");
        assert_eq!(parsed[0].password, "p@ss\"word");
        assert_eq!(parsed[0].notes.as_deref(), Some("line1"));
        assert_eq!(parsed[1].notes.as_deref(), Some("multi\nline, note"));

        // Firefox export (no name column -> fallback from origin host)
        let firefox_csv = "url,username,password,httpRealm,formActionOrigin,guid\n\
            https://news.ycombinator.com,pg,yc123,,,{1}\n";
        let ff = parse_passwords_csv(firefox_csv).unwrap();
        assert_eq!(ff.len(), 1);
        assert_eq!(ff[0].title, "news.ycombinator.com");
        assert_eq!(ff[0].origin, "https://news.ycombinator.com");
        assert_eq!(ff[0].username, "pg");
        assert_eq!(ff[0].password, "yc123");

        // Bitwarden export (including login_totp)
        let bitwarden_csv = "folder,favorite,type,name,notes,fields,reprompt,login_uri,login_username,login_password,login_totp\n\
            Work,0,login,Jira,team login,,0,https://jira.example.com,dev@ex.com,bw-pass!,otpauth://totp/Jira:dev?secret=JBSWY3DPEHPK3PXP\n\
            ,0,note,Secure Note,only a note,,0,,,,\n";
        let bw = parse_passwords_csv(bitwarden_csv).unwrap();
        assert_eq!(bw.len(), 1);
        assert_eq!(bw[0].title, "Jira");
        assert_eq!(bw[0].origin, "https://jira.example.com");
        assert_eq!(bw[0].username, "dev@ex.com");
        assert_eq!(bw[0].password, "bw-pass!");
        assert_eq!(bw[0].notes.as_deref(), Some("team login"));
        assert_eq!(
            bw[0].totp_secret.as_deref(),
            Some("otpauth://totp/Jira:dev?secret=JBSWY3DPEHPK3PXP")
        );

        // Invalid CSV cases return clean Err instead of panicking
        assert!(parse_passwords_csv("").is_err());
        assert!(parse_passwords_csv("url,username\nhttps://a.com,u\n").is_err());
        assert!(parse_passwords_csv(
            "name,url,username,password\n\"unterminated,https://a.com,u,p"
        )
        .is_err());
    }

    fn encode_mozlz4_uncompressed_block(plain: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(12 + 16 + plain.len());
        out.extend_from_slice(MOZLZ4_MAGIC);
        out.extend_from_slice(&(plain.len() as u32).to_le_bytes());
        // Single literals-only LZ4 block sequence
        if plain.len() < 15 {
            out.push((plain.len() as u8) << 4);
        } else {
            out.push(15u8 << 4);
            let mut rem = plain.len() - 15;
            while rem >= 255 {
                out.push(255);
                rem -= 255;
            }
            out.push(rem as u8);
        }
        out.extend_from_slice(plain);
        out
    }

    #[test]
    fn decompresses_mozlz4_with_matches_and_imports_firefox_jsonlz4_backups() {
        // 1. Test LZ4 match + RLE overlapping match decompression
        // Plain: "ABCD" + repeat 10x ('A','B','C','D') -> "ABCDABCDABCDAB" (14 bytes)
        let expected = b"ABCDABCDABCDAB";
        let mut compressed = Vec::new();
        compressed.extend_from_slice(MOZLZ4_MAGIC);
        compressed.extend_from_slice(&(expected.len() as u32).to_le_bytes());
        // token: 4 literals, match_len = 6 + 4 = 10
        compressed.push((4u8 << 4) | 6u8);
        compressed.extend_from_slice(b"ABCD");
        compressed.extend_from_slice(&4u16.to_le_bytes()); // offset 4 (overlapping RLE copy)
        let decoded = decompress_mozlz4(&compressed).unwrap();
        assert_eq!(decoded, expected);

        // 2. Reject invalid header
        assert!(decompress_mozlz4(b"notmozlz4").is_err());

        // 3. End-to-end Firefox bookmarkbackups/*.jsonlz4 import
        let root = std::env::temp_dir().join(format!("aether-ff-lz4-{}", Uuid::new_v4()));
        let roaming = root.join("Roaming");
        let ff_backups = roaming.join("Mozilla/Firefox/Profiles/test.default/bookmarkbackups");
        fs::create_dir_all(&ff_backups).unwrap();
        let ff_json = r#"{"title":"","children":[{"title":"Menu","children":[{"title":"Mozilla","uri":"https://www.mozilla.org"}]}]}"#;
        let lz4_bytes = encode_mozlz4_uncompressed_block(ff_json.as_bytes());
        fs::write(
            ff_backups.join("bookmarks-2026-12-06_1_abc.jsonlz4"),
            lz4_bytes,
        )
        .unwrap();

        let bms = import_bookmarks_from_browser_in_roots("firefox", None, Some(&roaming)).unwrap();
        assert_eq!(bms.len(), 1);
        assert_eq!(bms[0].title, "Mozilla");
        assert_eq!(bms[0].url, "https://www.mozilla.org");
        assert_eq!(bms[0].folder, "Menu");

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn copies_locked_chromium_history_and_reports_passwords_require_csv() {
        let root = std::env::temp_dir().join(format!("aether-open-db-{}", Uuid::new_v4()));
        let local = root.join("Local");
        let chrome_dir = local.join("Google/Chrome/User Data/Default");
        fs::create_dir_all(&chrome_dir).unwrap();

        let webkit_ts = (1_700_000_000_000i64 + WEBKIT_TO_UNIX_EPOCH_MS) * 1_000;
        let db_bytes = build_minimal_sqlite_fixture(
            "urls",
            "CREATE TABLE urls(id INTEGER PRIMARY KEY, url LONGVARCHAR, title LONGVARCHAR, visit_count INTEGER DEFAULT 0, last_visit_time INTEGER NOT NULL)",
            vec![(
                1,
                vec![
                    SqlValue::Int(1),
                    SqlValue::Text("https://example.org/open-db".into()),
                    SqlValue::Text("Open DB".into()),
                    SqlValue::Int(2),
                    SqlValue::Int(webkit_ts),
                ],
            )],
        );
        let history_path = chrome_dir.join("History");
        fs::write(&history_path, &db_bytes).unwrap();
        fs::write(sidecar_path(&history_path, "-wal"), b"empty-or-partial").unwrap();
        fs::write(sidecar_path(&history_path, "-shm"), b"shm-placeholder").unwrap();

        // Simulate Chrome holding History open with read/write share mode
        #[cfg(windows)]
        let _open_handle = {
            use std::os::windows::fs::OpenOptionsExt;
            fs::OpenOptions::new()
                .read(true)
                .write(true)
                .share_mode(0x0000_0001 | 0x0000_0002)
                .open(&history_path)
                .unwrap()
        };
        #[cfg(not(windows))]
        let _open_handle = fs::OpenOptions::new()
            .read(true)
            .open(&history_path)
            .unwrap();

        let hist = import_history_from_browser_in_roots("chrome", Some(&local), None).unwrap();
        assert_eq!(hist.len(), 1);
        assert_eq!(hist[0].url, "https://example.org/open-db");

        // Requesting passwords without passwordsCsv reports clear metadata & error
        let opts = ImportOptions {
            bookmarks: false,
            history: false,
            passwords: true,
            passwords_csv: None,
        };
        let bundle = import_from_browser_in_roots("chrome", &opts, Some(&local), None);
        assert!(bundle.passwords_require_csv);
        assert!(bundle.credentials.is_empty());
        assert!(!bundle.errors.is_empty());

        drop(_open_handle);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn deeply_nested_bookmarks_and_unsafe_urls_are_handled_safely() {
        let mut nested =
            r#"{"type":"url","name":"Deep","url":"https://deep.example/"}"#.to_string();
        for _ in 0..50 {
            nested = format!(r#"{{"type":"folder","name":"F","children":[{nested}]}}"#);
        }
        let doc = format!(
            r#"{{"roots":{{"bookmark_bar":{{"type":"folder","name":"Bar","children":[{nested},{{"type":"url","name":"BadJs","url":"javascript:alert(1)"}},{{"type":"url","name":"BadCtrl","url":"https://evil.example/\nfoo"}},{{"type":"url","name":"Good","url":"https://good.example/"}}]}}}}}}"#
        );
        let bms = parse_chromium_bookmarks_json(&doc).unwrap();
        assert_eq!(bms.len(), 1);
        assert_eq!(bms[0].url, "https://good.example/");

        // Extreme nesting (> serde_json 128 limit) returns Err cleanly instead of panicking
        let mut extreme =
            r#"{"type":"url","name":"Deep","url":"https://deep.example/"}"#.to_string();
        for _ in 0..160 {
            extreme = format!(r#"{{"type":"folder","name":"F","children":[{extreme}]}}"#);
        }
        let extreme_doc = format!(
            r#"{{"roots":{{"bookmark_bar":{{"type":"folder","name":"Bar","children":[{extreme}]}}}}}}"#
        );
        assert!(parse_chromium_bookmarks_json(&extreme_doc).is_err());
    }

    #[test]
    fn sqlite_column_parser_strips_comments_and_temp_copy_enforces_size_limit() {
        let sql = "CREATE TABLE urls(\n\
            -- id column, with (parens) and commas,\n\
            id INTEGER PRIMARY KEY,\n\
            /* block comment, with comma (and) parens */ url LONGVARCHAR DEFAULT 'a--b/*c*/',\n\
            title /* inline */ LONGVARCHAR,\n\
            visit_count INTEGER DEFAULT 0\n\
        )";
        let cols = parse_create_table_columns(sql);
        assert_eq!(cols, vec!["id", "url", "title", "visit_count"]);

        let tmp = std::env::temp_dir().join(format!("aether-db-cap-{}", Uuid::new_v4()));
        fs::create_dir_all(&tmp).unwrap();
        let big_db = tmp.join("History");
        fs::write(&big_db, vec![0u8; 256]).unwrap();
        let err = TempDbCopy::copy_from_bounded(&big_db, 100)
            .err()
            .expect("oversized DB must fail before copying");
        assert!(err.contains("exceeds maximum"));
        let _ = fs::remove_dir_all(&tmp);

        let oversized_csv = "a".repeat(MAX_CSV_BYTES + 1);
        let csv_err = parse_passwords_csv(&oversized_csv).unwrap_err();
        assert!(csv_err.contains("exceeds maximum"));

        let dangerous_csv = "name,url,username,password\n\
            BadJS,javascript:alert(1),u,p1\n\
            BadJSSlash,javascript://example.com/%0aalert(1),u,p2\n\
            BadJSNum,javascript:123,u,p2b\n\
            BadVb,vbscript:123,u,p2c\n\
            BadData,data:text/html,u,p3\n\
            BadDataNum,data:123/abc,u,p3b\n\
            BadFile,file:///etc/passwd,u,p4\n\
            BadAbout,about:123,u,p4b\n\
            BadBlob,blob:123,u,p4c\n\
            BadMailto,mailto:123,u,p4d\n\
            BadTel,tel:123456,u,p4e\n\
            Good,https://good.example,u,p5\n\
            GoodPort,localhost:3000/login,u,p6\n";
        let safe_parsed = parse_passwords_csv(dangerous_csv).unwrap();
        assert_eq!(safe_parsed.len(), 2);
        assert_eq!(safe_parsed[0].origin, "https://good.example");
        assert_eq!(safe_parsed[1].origin, "localhost:3000/login");

        // Word-boundary constraint check: columns named unique_id, check_flag, constraint_ver
        // must NOT be skipped, while table constraints UNIQUE/CHECK/CONSTRAINT/PRIMARY KEY/FOREIGN KEY ARE skipped.
        let boundary_sql = "CREATE TABLE logins(\n\
            id INTEGER PRIMARY KEY,\n\
            unique_id TEXT,\n\
            check_flag INTEGER,\n\
            constraint_ver INTEGER,\n\
            primary_key_name TEXT,\n\
            UNIQUE(unique_id),\n\
            CHECK(check_flag >= 0),\n\
            CONSTRAINT pk_id PRIMARY KEY (id),\n\
            FOREIGN KEY(id) REFERENCES other(id)\n\
        )";
        assert_eq!(
            parse_create_table_columns(boundary_sql),
            vec![
                "id",
                "unique_id",
                "check_flag",
                "constraint_ver",
                "primary_key_name"
            ]
        );

        // Crafted mozLz4 header claiming 64 MiB uncompressed with empty body errors cleanly without OOM
        let mut crafted_lz4 = Vec::new();
        crafted_lz4.extend_from_slice(MOZLZ4_MAGIC);
        crafted_lz4.extend_from_slice(&(64 * 1024 * 1024u32).to_le_bytes());
        assert!(decompress_mozlz4(&crafted_lz4).is_err());

        // copy_file_shared removes partial destination file if source is missing/fails
        let partial_dir =
            std::env::temp_dir().join(format!("aether-partial-copy-{}", Uuid::new_v4()));
        fs::create_dir_all(&partial_dir).unwrap();
        let dst = partial_dir.join("dest.db");
        assert!(copy_file_shared(&partial_dir.join("nonexistent.db"), &dst).is_err());
        assert!(!dst.exists());
        let _ = fs::remove_dir_all(&partial_dir);
    }

    #[test]
    fn detects_and_imports_multi_profile_chromium_and_vivaldi() {
        let root = std::env::temp_dir().join(format!("aether-multi-prof-{}", Uuid::new_v4()));
        let local = root.join("Local");
        let chrome_ud = local.join("Google/Chrome/User Data");
        let chrome_default = chrome_ud.join("Default");
        let chrome_p1 = chrome_ud.join("Profile 1");
        let chrome_p2 = chrome_ud.join("Profile 2");
        fs::create_dir_all(&chrome_default).unwrap();
        fs::create_dir_all(&chrome_p1).unwrap();
        fs::create_dir_all(&chrome_p2).unwrap();

        fs::write(
            chrome_ud.join("Local State"),
            r#"{"profile":{"info_cache":{"Default":{"name":"Personal"},"Profile 1":{"name":"Work"},"Guest Profile":{"name":"Guest"}}}}"#,
        )
        .unwrap();

        let bm_default = r#"{"roots":{"bookmark_bar":{"name":"Bar","type":"folder","children":[{"type":"url","name":"Home","url":"https://home.example"}]}}}"#;
        let bm_work = r#"{"roots":{"bookmark_bar":{"name":"Bar","type":"folder","children":[{"type":"url","name":"Work","url":"https://work.example"}]}}}"#;
        let bm_p2 = r#"{"roots":{"bookmark_bar":{"name":"Bar","type":"folder","children":[{"type":"url","name":"Side","url":"https://side.example"}]}}}"#;
        fs::write(chrome_default.join("Bookmarks"), bm_default).unwrap();
        fs::write(chrome_p1.join("Bookmarks"), bm_work).unwrap();
        fs::write(chrome_p2.join("Bookmarks"), bm_p2).unwrap();

        // Vivaldi with Profile 1 only (no Default directory)
        let viv_p1 = local.join("Vivaldi/User Data/Profile 1");
        fs::create_dir_all(&viv_p1).unwrap();
        fs::write(viv_p1.join("Bookmarks"), bm_work).unwrap();

        let detected = detect_browsers_in_roots(Some(&local), None);
        let chrome_entries: Vec<&DetectedBrowser> = detected
            .iter()
            .filter(|b| b.id == "chrome" || b.id.starts_with("chrome:"))
            .collect();
        assert_eq!(chrome_entries.len(), 3);
        assert_eq!(chrome_entries[0].id, "chrome");
        assert!(chrome_entries[0].name.contains("Personal"));
        assert_eq!(chrome_entries[1].id, "chrome:Profile 1");
        assert!(chrome_entries[1].name.contains("Work"));
        assert_eq!(chrome_entries[2].id, "chrome:Profile 2");

        // Import from specific Chrome Profile 1 and fallback Vivaldi Profile 1
        let work_bms =
            import_bookmarks_from_browser_in_roots("chrome:Profile 1", Some(&local), None).unwrap();
        assert_eq!(work_bms.len(), 1);
        assert_eq!(work_bms[0].url, "https://work.example");

        let viv = detected
            .iter()
            .find(|b| b.id == "vivaldi:Profile 1")
            .unwrap();
        assert_eq!(viv.bookmark_count_estimate, 1);
        let viv_bms =
            import_bookmarks_from_browser_in_roots("vivaldi", Some(&local), None).unwrap();
        assert_eq!(viv_bms[0].url, "https://work.example");

        // Path traversal in profile suffix is rejected
        assert!(
            import_bookmarks_from_browser_in_roots("chrome:../Profile 1", Some(&local), None)
                .is_err()
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn universal_importers_zen_arc_ardia_compass_and_password_managers() {
        let zen_containers = r#"{
            "identities": [
                { "userContextId": 1, "name": "Work", "icon": "briefcase", "color": "blue", "public": true },
                { "userContextId": 2, "name": "Internal", "icon": "circle", "color": "red", "public": false }
            ]
        }"#;
        let containers = parse_zen_containers_json(zen_containers).unwrap();
        assert_eq!(containers.len(), 1);
        assert_eq!(containers[0].name, "Work");

        let zen_ws = r#"{
            "workspaces": [
                { "uuid": "w1", "name": "Engineering", "containerTabId": 1 }
            ]
        }"#;
        let workspaces = parse_zen_workspaces_json(zen_ws, &containers).unwrap();
        assert_eq!(workspaces.len(), 1);
        assert_eq!(workspaces[0].id, "zen-w1");
        assert_eq!(workspaces[0].icon, "briefcase");

        let arc_json = r#"{
            "sidebar": {
                "containers": [{
                    "spaces": [{ "id": "sp1", "title": "Research", "customInfo": { "iconType": { "icon": "book" } } }],
                    "items": [
                        { "id": "folder1", "title": "Papers", "parentID": null, "childrenIds": ["tab1", "tab2"] },
                        { "id": "tab1", "parentID": "folder1", "data": { "tab": { "savedTitle": "arXiv", "savedURL": "https://arxiv.org" } } },
                        { "id": "tab2", "parentID": "folder1", "data": { "tab": { "savedTitle": "Bad", "savedURL": "javascript:alert(1)" } } }
                    ]
                }]
            }
        }"#;
        let arc = parse_arc_storable_sidebar_json(arc_json).unwrap();
        assert_eq!(arc.workspaces.len(), 1);
        assert_eq!(arc.workspaces[0].name, "Research");
        assert_eq!(arc.tab_folders.len(), 1);
        assert_eq!(arc.bookmarks.len(), 1);
        assert_eq!(arc.bookmarks[0].url, "https://arxiv.org");
        assert_eq!(arc.bookmarks[0].folder, "Papers");

        let ardia_json = r#"{
            "spaces": [{ "id": "dev", "name": "Dev" }],
            "bookmarks": [{ "title": "Aether", "url": "https://aether.example", "folder": "Pinned" }]
        }"#;
        let ardia = parse_ardia_export_json(ardia_json).unwrap();
        assert_eq!(ardia.workspaces.len(), 1);
        assert_eq!(ardia.bookmarks.len(), 1);

        let compass_json = r#"{
            "spaces": [{ "id": "c1", "name": "Reading" }],
            "pinnedTabs": [{ "title": "LWN", "url": "https://lwn.net" }]
        }"#;
        let compass = parse_compass_export_json(compass_json).unwrap();
        assert_eq!(compass.workspaces.len(), 1);
        assert_eq!(compass.bookmarks.len(), 1);

        let bw_json = r#"{
            "encrypted": false,
            "items": [{
                "name": "GitHub",
                "notes": "work",
                "login": {
                    "username": "alice",
                    "password": "bw-json-password",
                    "totp": "JBSWY3DPEHPK3PXP",
                    "uris": [{ "uri": "https://github.com" }]
                }
            }]
        }"#;
        let bw_creds = parse_passwords_import(bw_json).unwrap();
        assert_eq!(bw_creds.len(), 1);
        assert_eq!(bw_creds[0].totp_secret.as_deref(), Some("JBSWY3DPEHPK3PXP"));

        let onepass_json = r#"{
            "accounts": [{
                "vaults": [{
                    "items": [{
                        "overview": { "title": "Linear", "url": "https://linear.app" },
                        "details": {
                            "loginFields": [
                                { "designation": "username", "value": "bob@ex.com" },
                                { "designation": "password", "value": "1p-secret" }
                            ],
                            "notesPlain": "team"
                        }
                    }]
                }]
            }]
        }"#;
        let op_creds = parse_passwords_import(onepass_json).unwrap();
        assert_eq!(op_creds.len(), 1);
        assert_eq!(op_creds[0].origin, "https://linear.app");
        assert_eq!(op_creds[0].password, "1p-secret");

        let keepass_csv = "\"Account\",\"Login Name\",\"Password\",\"Web Site\",\"Comments\"\n\
            \"Router\",\"admin\",\"kp-pass\",\"https://router.example\",\"home\"";
        let kp_csv_creds = parse_passwords_import(keepass_csv).unwrap();
        assert_eq!(kp_csv_creds.len(), 1);
        assert_eq!(kp_csv_creds[0].username, "admin");

        let keepass_json = r#"{"root":{"groups":[{"entries":[{"title":"SSH","username":"root","password":"kp-json-pass","url":"https://ssh.example"}]}]}}"#;
        let kp_json_creds = parse_passwords_import(keepass_json).unwrap();
        assert_eq!(kp_json_creds.len(), 1);
        assert_eq!(kp_json_creds[0].password, "kp-json-pass");
    }

    #[test]
    fn imports_account_bookmarks_only_and_bak_fallbacks() {
        let root = std::env::temp_dir().join(format!("aether-account-bm-{}", Uuid::new_v4()));
        let local = root.join("Local");
        let chrome_dir = join_rel_segments(&local, "Google/Chrome/User Data/Default");
        fs::create_dir_all(&chrome_dir).unwrap();

        let account_json = r#"{
            "roots": {
                "bookmark_bar": {
                    "name": "Bookmarks Bar",
                    "type": "folder",
                    "children": [
                        { "type": "url", "name": "Google", "url": "https://www.google.com" },
                        {
                            "type": "folder",
                            "name": "Cloud",
                            "children": [
                                { "type": "url", "name": "Drive", "url": "https://drive.google.com" }
                            ]
                        }
                    ]
                }
            }
        }"#;
        fs::write(chrome_dir.join("AccountBookmarks"), account_json).unwrap();

        let detected = detect_browsers_in_roots(Some(&local), None);
        assert_eq!(detected.len(), 1);
        assert!(detected[0].has_bookmarks);
        assert_eq!(detected[0].bookmark_count_estimate, 2);

        let bms = import_bookmarks_from_browser_in_roots("chrome", Some(&local), None).unwrap();
        assert_eq!(bms.len(), 2);
        assert_eq!(bms[0].url, "https://www.google.com");
        assert_eq!(bms[0].folder, "Bookmarks Bar");
        assert_eq!(bms[1].url, "https://drive.google.com");
        assert_eq!(bms[1].folder, "Cloud");

        // .bak fallback when primary AccountBookmarks is absent
        fs::remove_file(chrome_dir.join("AccountBookmarks")).unwrap();
        fs::write(chrome_dir.join("AccountBookmarks.bak"), account_json).unwrap();
        let detected_bak = detect_browsers_in_roots(Some(&local), None);
        assert_eq!(detected_bak[0].bookmark_count_estimate, 2);
        let bms_bak = import_bookmarks_from_browser_in_roots("chrome", Some(&local), None).unwrap();
        assert_eq!(bms_bak.len(), 2);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn merges_and_deduplicates_bookmarks_and_account_bookmarks_preserving_folders() {
        let root = std::env::temp_dir().join(format!("aether-merge-bm-{}", Uuid::new_v4()));
        let local = root.join("Local");
        let chrome_dir = join_rel_segments(&local, "Google/Chrome/User Data/Default");
        fs::create_dir_all(&chrome_dir).unwrap();

        let local_json = r#"{
            "roots": {
                "bookmark_bar": {
                    "name": "Bookmarks Bar",
                    "type": "folder",
                    "children": [
                        { "type": "url", "name": "Shared", "url": "https://shared.example" },
                        { "type": "url", "name": "Local Only", "url": "https://local.example" }
                    ]
                }
            }
        }"#;
        let account_json = r#"{
            "roots": {
                "bookmark_bar": {
                    "name": "Bookmarks Bar",
                    "type": "folder",
                    "children": [
                        { "type": "url", "name": "Shared Duplicate", "url": "https://shared.example" },
                        {
                            "type": "folder",
                            "name": "Synced Folder",
                            "children": [
                                { "type": "url", "name": "Account Only", "url": "https://account.example" }
                            ]
                        }
                    ]
                }
            }
        }"#;
        fs::write(chrome_dir.join("Bookmarks"), local_json).unwrap();
        fs::write(chrome_dir.join("AccountBookmarks"), account_json).unwrap();

        let detected = detect_browsers_in_roots(Some(&local), None);
        assert_eq!(detected.len(), 1);
        assert!(detected[0].has_bookmarks);
        assert_eq!(detected[0].bookmark_count_estimate, 3);

        let bms = import_bookmarks_from_browser_in_roots("chrome", Some(&local), None).unwrap();
        assert_eq!(bms.len(), 3);
        assert_eq!(bms[0].url, "https://shared.example");
        assert_eq!(bms[0].folder, "Bookmarks Bar");
        assert_eq!(bms[1].url, "https://local.example");
        assert_eq!(bms[1].folder, "Bookmarks Bar");
        assert_eq!(bms[2].url, "https://account.example");
        assert_eq!(bms[2].folder, "Synced Folder");

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn profile_with_history_only_and_no_bookmark_files_succeeds_cleanly() {
        let root = std::env::temp_dir().join(format!("aether-hist-only-{}", Uuid::new_v4()));
        let local = root.join("Local");
        let chrome_dir = join_rel_segments(&local, "Google/Chrome/User Data/Default");
        fs::create_dir_all(&chrome_dir).unwrap();

        let webkit_ts = (1_700_000_000_000i64 + WEBKIT_TO_UNIX_EPOCH_MS) * 1_000;
        let history_bytes = build_minimal_sqlite_fixture(
            "urls",
            "CREATE TABLE urls(id INTEGER PRIMARY KEY, url LONGVARCHAR, title LONGVARCHAR, visit_count INTEGER DEFAULT 0, last_visit_time INTEGER NOT NULL)",
            vec![(
                1,
                vec![
                    SqlValue::Int(1),
                    SqlValue::Text("https://example.org/history-only".into()),
                    SqlValue::Text("History Only".into()),
                    SqlValue::Int(3),
                    SqlValue::Int(webkit_ts),
                ],
            )],
        );
        fs::write(chrome_dir.join("History"), history_bytes).unwrap();

        let bms = import_bookmarks_from_browser_in_roots("chrome", Some(&local), None).unwrap();
        assert!(bms.is_empty());

        let opts = ImportOptions {
            bookmarks: true,
            history: true,
            passwords: false,
            passwords_csv: None,
        };
        let bundle = import_from_browser_in_roots("chrome", &opts, Some(&local), None);
        assert!(
            bundle.errors.is_empty(),
            "unexpected errors: {:?}",
            bundle.errors
        );
        assert!(bundle.bookmarks.is_empty());
        assert_eq!(bundle.history.len(), 1);
        assert_eq!(bundle.history[0].url, "https://example.org/history-only");

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn path_separators_are_native_and_sqlite_temp_dir_is_cleaned_up() {
        let root = std::env::temp_dir().join(format!("aether-sep-norm-{}", Uuid::new_v4()));
        let local = root.join("Local");
        let roaming = root.join("Roaming");
        let chrome_dir = join_rel_segments(&local, "Google/Chrome/User Data/Default");
        let ff_profile = join_rel_segments(&roaming, "Mozilla/Firefox/Profiles/test.default");
        fs::create_dir_all(&chrome_dir).unwrap();
        fs::create_dir_all(&ff_profile).unwrap();

        let history_bytes = build_minimal_sqlite_fixture(
            "urls",
            "CREATE TABLE urls(id INTEGER PRIMARY KEY, url LONGVARCHAR, title LONGVARCHAR, visit_count INTEGER DEFAULT 0, last_visit_time INTEGER NOT NULL)",
            vec![],
        );
        let history_path = chrome_dir.join("History");
        fs::write(&history_path, &history_bytes).unwrap();
        fs::write(sidecar_path(&history_path, "-wal"), b"wal-bytes").unwrap();
        fs::write(sidecar_path(&history_path, "-shm"), b"shm-bytes").unwrap();
        fs::write(ff_profile.join("places.sqlite"), &history_bytes).unwrap();

        let detected = detect_browsers_in_roots(Some(&local), Some(&roaming));
        assert_eq!(detected.len(), 2);

        #[cfg(windows)]
        for browser in &detected {
            assert!(
                !browser.profile_path.contains('/'),
                "Windows profile_path must not contain '/': {}",
                browser.profile_path
            );
            assert!(
                browser.profile_path.contains('\\'),
                "Windows profile_path must contain '\\': {}",
                browser.profile_path
            );
        }

        // TempDbCopy uses a dedicated temp directory and removes it on Drop
        let temp_copy = TempDbCopy::copy_from(&history_path).unwrap();
        let temp_dir = temp_copy.dir.clone();
        assert!(temp_dir.is_dir());
        assert!(temp_copy.path.is_file());
        assert!(temp_copy.wal_path.as_ref().is_some_and(|p| p.is_file()));
        assert!(temp_copy.shm_path.as_ref().is_some_and(|p| p.is_file()));
        drop(temp_copy);
        assert!(!temp_dir.exists());

        let _ = fs::remove_dir_all(&root);
    }
}
