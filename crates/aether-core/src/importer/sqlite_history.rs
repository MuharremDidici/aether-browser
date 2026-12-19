use super::common::{is_safe_import_http_url, read_bounded_file_bytes, MAX_IMPORT_HISTORY};
use super::sqlite_reader::{SqlValue, SqliteReader};
use super::sqlite_temp::{apply_sqlite_wal, TempDbCopy, MAX_SQLITE_DB_BYTES};
use crate::models::{now_millis, HistoryEntry};
use crate::storage::is_transient_auth_or_redirect_url;
use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::path::Path;
use uuid::Uuid;

pub(super) const WEBKIT_TO_UNIX_EPOCH_MS: i64 = 11_644_473_600_000;

pub(super) fn count_sqlite_table_rows(db_path: &Path, table_name: &str) -> Result<usize, String> {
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
