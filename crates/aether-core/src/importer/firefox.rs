use super::common::{
    is_safe_import_http_url, read_bounded_file_bytes, read_bounded_file_string,
    MAX_BOOKMARK_TREE_DEPTH, MAX_DETECT_EXACT_BYTES, MAX_IMPORT_TEXT_BYTES,
};
use crate::models::{now_millis, Bookmark};
use crate::storage::parse_netscape_bookmarks_html;
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use uuid::Uuid;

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

pub(super) fn find_best_firefox_profile_for_detect(
    profiles_dir: &Path,
) -> Option<(PathBuf, usize)> {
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

pub(super) fn find_best_firefox_profile_for_history(profiles_dir: &Path) -> Option<PathBuf> {
    let entries = fs::read_dir(profiles_dir).ok()?;
    let mut best: Option<(PathBuf, u64)> = None;

    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let places = path.join("places.sqlite");
        let Ok(meta) = fs::metadata(&places) else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let len = meta.len();
        best = match best {
            Some((prev_path, prev_len)) if prev_len >= len => Some((prev_path, prev_len)),
            _ => Some((path, len)),
        };
    }
    best.map(|(path, _)| path)
}

pub(super) fn find_best_firefox_profile(profiles_dir: &Path) -> Option<(PathBuf, Vec<Bookmark>)> {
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

pub(super) fn import_firefox_bookmarks_from_profile(
    profile_dir: &Path,
) -> Result<Vec<Bookmark>, String> {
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

pub(super) const MOZLZ4_MAGIC: &[u8; 8] = b"mozLz40\0";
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
