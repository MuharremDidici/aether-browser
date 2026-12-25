mod chromium;
mod common;
mod firefox;
mod passwords;
mod sqlite_history;
mod sqlite_reader;
mod sqlite_temp;
mod universal;

#[cfg(test)]
mod tests;

pub use chromium::parse_chromium_bookmarks_json;
pub use firefox::{decompress_mozlz4, parse_firefox_bookmarks_json};
pub use passwords::{
    parse_1password_json, parse_bitwarden_json, parse_keepass_json, parse_passwords_csv,
    parse_passwords_import,
};
pub use sqlite_history::{parse_chromium_history_sqlite, parse_firefox_history_sqlite};
pub use universal::{
    import_zen_profile_dir, parse_arc_storable_sidebar_json, parse_ardia_export_json,
    parse_compass_export_json, parse_zen_containers_json, parse_zen_workspaces_json,
    UniversalImportBundle, ZenContainerEntry,
};

use crate::models::{Bookmark, DetectedBrowser, HistoryEntry, ImportOptions, ImportedCredential};
use chromium::{
    discover_chromium_profiles, estimate_chromium_bookmarks_count, has_chromium_profile_artifacts,
    import_chromium_bookmarks_from_profile, join_rel_segments, resolve_chromium_profile_dir,
    CHROMIUM_BROWSERS,
};
use common::{
    read_bounded_file_string, MAX_DETECT_EXACT_BYTES, MAX_IMPORT_HISTORY, MAX_IMPORT_TEXT_BYTES,
};
use firefox::{
    find_best_firefox_profile, find_best_firefox_profile_for_detect,
    find_best_firefox_profile_for_history,
};
use sqlite_history::count_sqlite_table_rows;
use std::fs;
use std::path::{Path, PathBuf};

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

fn find_arc_sidebar_path(local_app_data: Option<&Path>) -> Option<PathBuf> {
    let local = local_app_data?;
    for rel in [
        "Arc/User Data/StorableSidebar.json",
        "Packages/TheBrowserCompany.Arc_ttt1ap7aakyb4/LocalCache/Local/Arc/StorableSidebar.json",
        "Arc/StorableSidebar.json",
    ] {
        let candidate = join_rel_segments(local, rel);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn find_best_zen_profile(roaming_app_data: Option<&Path>) -> Option<(PathBuf, usize)> {
    let roaming = roaming_app_data?;
    let profiles_dir = join_rel_segments(roaming, "zen/Profiles");
    find_best_firefox_profile_for_detect(&profiles_dir)
}

fn count_places_history_estimate(places_file: &Path) -> usize {
    if let Ok(meta) = fs::metadata(places_file) {
        if meta.is_file() {
            if meta.len() > MAX_DETECT_EXACT_BYTES {
                return (meta.len() / 280).clamp(1, MAX_IMPORT_HISTORY as u64) as usize;
            }
            return count_sqlite_table_rows(places_file, "moz_places").unwrap_or(0);
        }
    }
    0
}

fn detect_firefox_style_browser(
    id: &str,
    name: &str,
    profiles_dir: &Path,
    found: &mut Vec<DetectedBrowser>,
) {
    if let Some((profile_dir, bookmark_count)) = find_best_firefox_profile_for_detect(profiles_dir)
    {
        let places_file = profile_dir.join("places.sqlite");
        let has_history = places_file.is_file();
        let history_count_estimate = if has_history {
            count_places_history_estimate(&places_file)
        } else {
            0
        };
        let has_passwords = profile_dir.join("logins.json").is_file();

        found.push(DetectedBrowser {
            id: id.into(),
            name: name.into(),
            profile_path: profile_dir.to_string_lossy().to_string(),
            has_bookmarks: bookmark_count > 0,
            bookmark_count_estimate: bookmark_count,
            has_history,
            history_count_estimate,
            has_passwords,
        });
    }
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
        let ff_profiles = join_rel_segments(roaming, "Mozilla/Firefox/Profiles");
        detect_firefox_style_browser("firefox", "Mozilla Firefox", &ff_profiles, &mut found);

        let zen_profiles = join_rel_segments(roaming, "zen/Profiles");
        detect_firefox_style_browser("zen", "Zen Browser", &zen_profiles, &mut found);
    }

    if let Some(sidebar_path) = find_arc_sidebar_path(local_app_data) {
        let bookmark_count_estimate =
            read_bounded_file_string(&sidebar_path, MAX_DETECT_EXACT_BYTES)
                .ok()
                .and_then(|raw| parse_arc_storable_sidebar_json(&raw).ok())
                .map(|b| b.bookmarks.len())
                .unwrap_or(0);
        let profile_dir = sidebar_path.parent().unwrap_or(sidebar_path.as_path());
        let history_file = profile_dir.join("History");
        let has_history = history_file.is_file();
        let history_count_estimate = if has_history {
            fs::metadata(&history_file)
                .ok()
                .map(|m| {
                    if m.len() > MAX_DETECT_EXACT_BYTES {
                        (m.len() / 250).clamp(1, MAX_IMPORT_HISTORY as u64) as usize
                    } else {
                        count_sqlite_table_rows(&history_file, "urls").unwrap_or(0)
                    }
                })
                .unwrap_or(0)
        } else {
            0
        };
        found.push(DetectedBrowser {
            id: "arc".into(),
            name: "Arc Browser".into(),
            profile_path: profile_dir.to_string_lossy().to_string(),
            has_bookmarks: bookmark_count_estimate > 0,
            bookmark_count_estimate,
            has_history,
            history_count_estimate,
            has_passwords: profile_dir.join("Login Data").is_file(),
        });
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
    if browser_id == "zen" {
        let (profile_dir, _) = find_best_zen_profile(roaming_app_data)
            .ok_or_else(|| "No Zen Browser profile found".to_string())?;
        return import_zen_profile_dir(&profile_dir).map(|b| b.bookmarks);
    }
    if browser_id == "arc" {
        let sidebar_path = find_arc_sidebar_path(local_app_data)
            .ok_or_else(|| "No Arc StorableSidebar.json found".to_string())?;
        let raw = read_bounded_file_string(&sidebar_path, MAX_IMPORT_TEXT_BYTES)?;
        return parse_arc_storable_sidebar_json(&raw).map(|b| b.bookmarks);
    }
    if matches!(browser_id, "ardia" | "compass") {
        return Err(format!(
            "{browser_id} uses exported JSON files; use the JSON import parser directly."
        ));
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
        let profile_dir = find_best_firefox_profile_for_history(&profiles_dir)
            .ok_or_else(|| "No Firefox profile found".to_string())?;
        return parse_firefox_history_sqlite(&profile_dir.join("places.sqlite"));
    }
    if browser_id == "zen" {
        let roaming = roaming_app_data.ok_or_else(|| "AppData directory not found".to_string())?;
        let profiles_dir = join_rel_segments(roaming, "zen/Profiles");
        let profile_dir = find_best_firefox_profile_for_history(&profiles_dir)
            .ok_or_else(|| "No Zen Browser profile found".to_string())?;
        return parse_firefox_history_sqlite(&profile_dir.join("places.sqlite"));
    }
    if browser_id == "arc" {
        let sidebar_path = find_arc_sidebar_path(local_app_data)
            .ok_or_else(|| "No Arc profile found".to_string())?;
        let profile_dir = sidebar_path.parent().unwrap_or(sidebar_path.as_path());
        let history_db = profile_dir.join("History");
        if !history_db.is_file() {
            return Ok(Vec::new());
        }
        return parse_chromium_history_sqlite(&history_db);
    }
    if matches!(browser_id, "ardia" | "compass") {
        return Err(format!(
            "{browser_id} does not expose a local SQLite history database."
        ));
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

    if (browser_id == "firefox" || browser_id == "zen") && (options.bookmarks || options.history) {
        let rel_profiles = if browser_id == "zen" {
            "zen/Profiles"
        } else {
            "Mozilla/Firefox/Profiles"
        };
        let missing_msg = if browser_id == "zen" {
            "No Zen Browser profile found"
        } else {
            "No Firefox profile found"
        };
        if options.bookmarks {
            match roaming_app_data
                .ok_or_else(|| "AppData directory not found".to_string())
                .and_then(|roaming| {
                    let profiles_dir = join_rel_segments(roaming, rel_profiles);
                    find_best_firefox_profile(&profiles_dir).ok_or_else(|| missing_msg.to_string())
                }) {
                Ok((profile_dir, bookmarks)) => {
                    out.bookmarks = if browser_id == "zen" {
                        import_zen_profile_dir(&profile_dir)
                            .map(|b| b.bookmarks)
                            .unwrap_or(bookmarks)
                    } else {
                        bookmarks
                    };
                    if options.history {
                        match parse_firefox_history_sqlite(&profile_dir.join("places.sqlite")) {
                            Ok(hist) => out.history = hist,
                            Err(err) => out.errors.push(err),
                        }
                    }
                }
                Err(err) => out.errors.push(err),
            }
        } else if options.history {
            // Skip `bookmarkbackups/*.jsonlz4` decompression entirely when bookmarks are not requested.
            match roaming_app_data
                .ok_or_else(|| "AppData directory not found".to_string())
                .and_then(|roaming| {
                    let profiles_dir = join_rel_segments(roaming, rel_profiles);
                    find_best_firefox_profile_for_history(&profiles_dir)
                        .ok_or_else(|| missing_msg.to_string())
                }) {
                Ok(profile_dir) => {
                    match parse_firefox_history_sqlite(&profile_dir.join("places.sqlite")) {
                        Ok(hist) => out.history = hist,
                        Err(err) => out.errors.push(err),
                    }
                }
                Err(err) => out.errors.push(err),
            }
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
            Some(raw_pw) => match parse_passwords_import(raw_pw) {
                Ok(creds) => out.credentials = creds,
                Err(err) => out.errors.push(err),
            },
            None => {
                out.passwords_require_csv = true;
                out.errors.push(
                    "Browser password databases are OS-encrypted; export passwords as CSV or JSON (Bitwarden/1Password/KeePass) and provide passwordsCsv to import.".into(),
                );
            }
        }
    } else if let Some(raw_pw) = options.passwords_csv.as_deref() {
        if !raw_pw.trim().is_empty() {
            match parse_passwords_import(raw_pw) {
                Ok(creds) => out.credentials = creds,
                Err(err) => out.errors.push(err),
            }
        }
    }

    out
}
