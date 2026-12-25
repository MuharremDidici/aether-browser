//! Binary snapshot wire format, bounded file loading, warm-boot metadata checks, and integrity trailers.
//!
//! Security note: The unkeyed SHA-256 snapshot trailer detects on-disk corruption, truncation,
//! and config/list staleness. It does NOT authenticate snapshots against a local attacker with
//! write access to the cache directory. To eliminate `unsafe` mmap SIGBUS/UB risk on mutable
//! user-writable storage, snapshots are loaded via bounded `std::fs::File` reads.

use std::path::Path;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[cfg(test)]
use crate::updater::CategorizedRuleList;
use crate::updater::FilterListStatus;

#[cfg(test)]
use super::compile::cached_lists_fingerprint;
use super::compile::{custom_blocklist_fingerprint, embedded_filters_fingerprint};

pub(crate) const SNAPSHOT_MAGIC: &[u8; 8] = b"AETHSH05";
pub(super) const SNAPSHOT_META_MAGIC: &[u8; 8] = b"AETHMD01";
pub(super) const SNAPSHOT_TRAILER_LEN: usize = 32;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct SnapshotFileMeta {
    pub(super) filename: String,
    pub(super) exists: bool,
    pub(super) len: u64,
    pub(super) mtime_secs: u64,
    pub(super) mtime_nanos: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct SnapshotWarmMeta {
    pub(super) has_disk_meta: bool,
    pub(super) lists_fp: [u8; 32],
    pub(super) statuses: Vec<FilterListStatus>,
    pub(super) files: Vec<SnapshotFileMeta>,
}

#[cfg(test)]
pub(crate) fn compute_snapshot_trailer(
    payload: &[u8],
    custom_blocklist: &[String],
    disabled_filter_lists: &[String],
) -> [u8; 32] {
    compute_snapshot_trailer_with_lists(payload, custom_blocklist, disabled_filter_lists, &[], &[])
}

/// Hard upper bound on serialized Shield snapshot files read from disk (128 MiB).
pub(super) const MAX_SNAPSHOT_BYTES: u64 = 128 * 1024 * 1024;

pub(super) enum SnapshotBacking {
    Owned(Vec<u8>),
}

impl SnapshotBacking {
    pub(super) fn as_bytes(&self) -> &[u8] {
        match self {
            Self::Owned(bytes) => bytes.as_slice(),
        }
    }
}

/// Reads a Shield snapshot safely using a single open file handle bounded to `MAX_SNAPSHOT_BYTES`
/// (avoiding `unsafe memmap2::Mmap` UB if a concurrent writer or local actor mutates the file).
pub(super) fn map_or_read_snapshot(path: &Path) -> Result<SnapshotBacking, String> {
    use std::io::Read;
    let file = std::fs::File::open(path).map_err(|e| format!("Snapshot read failed: {e}"))?;
    let mut bytes = Vec::new();
    file.take(MAX_SNAPSHOT_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("Snapshot read failed: {e}"))?;
    if (bytes.len() as u64) > MAX_SNAPSHOT_BYTES {
        return Err(format!(
            "Snapshot exceeds maximum allowed size ({MAX_SNAPSHOT_BYTES} bytes)"
        ));
    }
    Ok(SnapshotBacking::Owned(bytes))
}

pub(super) struct ParsedSnapshot<'a> {
    pub(super) payload: &'a [u8],
    pub(super) trailer: &'a [u8],
    pub(super) rule_count: usize,
    pub(super) toggle_mask: u8,
    pub(super) slices: Vec<&'a [u8]>,
    pub(super) tracker_rule_hashes: Vec<u64>,
    pub(super) annoyance_rule_hashes: Vec<u64>,
    pub(super) warm_meta: SnapshotWarmMeta,
}

fn read_u64_vec(
    payload: &[u8],
    cursor: &mut usize,
    payload_len: usize,
) -> Result<Vec<u64>, String> {
    if *cursor + 4 > payload_len {
        return Err("Truncated snapshot rule hash count".to_string());
    }
    let count = u32::from_le_bytes(
        payload[*cursor..*cursor + 4]
            .try_into()
            .map_err(|_| "Invalid snapshot rule hash count".to_string())?,
    ) as usize;
    *cursor += 4;
    let byte_len = count
        .checked_mul(8)
        .ok_or_else(|| "Snapshot rule hash table overflow".to_string())?;
    let end = cursor
        .checked_add(byte_len)
        .filter(|&e| e <= payload_len)
        .ok_or_else(|| "Truncated snapshot rule hash table".to_string())?;
    let mut out = Vec::with_capacity(count);
    for &chunk in payload[*cursor..end].as_chunks::<8>().0 {
        out.push(u64::from_le_bytes(chunk));
    }
    *cursor = end;
    Ok(out)
}

pub(super) fn parse_snapshot_bytes(data: &[u8]) -> Result<ParsedSnapshot<'_>, String> {
    if data.len() < SNAPSHOT_MAGIC.len() + 9 + SNAPSHOT_TRAILER_LEN {
        return Err("Invalid or truncated Aether Shield snapshot".to_string());
    }
    let payload_len = data.len() - SNAPSHOT_TRAILER_LEN;
    let (payload, trailer) = data.split_at(payload_len);
    if &payload[..SNAPSHOT_MAGIC.len()] != SNAPSHOT_MAGIC {
        return Err("Invalid Aether Shield snapshot header".to_string());
    }

    let mut cursor = SNAPSHOT_MAGIC.len();
    let rule_count = u64::from_le_bytes(
        payload[cursor..cursor + 8]
            .try_into()
            .map_err(|_| "Truncated snapshot rule count".to_string())?,
    ) as usize;
    cursor += 8;
    let toggle_mask = payload[cursor];
    cursor += 1;

    let mut slices: Vec<&[u8]> = Vec::with_capacity(2);
    for _ in 0..2 {
        if cursor + 4 > payload_len {
            return Err("Truncated snapshot engine length".to_string());
        }
        let len = u32::from_le_bytes(
            payload[cursor..cursor + 4]
                .try_into()
                .map_err(|_| "Invalid snapshot length".to_string())?,
        ) as usize;
        cursor += 4;
        let next_cursor = cursor
            .checked_add(len)
            .filter(|&end| end <= payload_len)
            .ok_or_else(|| "Truncated snapshot engine payload".to_string())?;
        slices.push(&payload[cursor..next_cursor]);
        cursor = next_cursor;
    }

    let tracker_rule_hashes = read_u64_vec(payload, &mut cursor, payload_len)?;
    let annoyance_rule_hashes = read_u64_vec(payload, &mut cursor, payload_len)?;

    if cursor + SNAPSHOT_META_MAGIC.len() + 4 > payload_len {
        return Err("Truncated snapshot warm-boot metadata header".to_string());
    }
    if &payload[cursor..cursor + SNAPSHOT_META_MAGIC.len()] != SNAPSHOT_META_MAGIC {
        return Err("Invalid snapshot warm-boot metadata header".to_string());
    }
    cursor += SNAPSHOT_META_MAGIC.len();
    let meta_len = u32::from_le_bytes(
        payload[cursor..cursor + 4]
            .try_into()
            .map_err(|_| "Invalid snapshot metadata length".to_string())?,
    ) as usize;
    cursor += 4;
    let meta_end = cursor
        .checked_add(meta_len)
        .filter(|&end| end <= payload_len)
        .ok_or_else(|| "Truncated snapshot metadata payload".to_string())?;
    let warm_meta: SnapshotWarmMeta = serde_json::from_slice(&payload[cursor..meta_end])
        .map_err(|e| format!("Corrupt snapshot metadata: {e}"))?;
    cursor = meta_end;

    if cursor != payload_len {
        return Err("Unexpected trailing bytes in snapshot payload".to_string());
    }

    Ok(ParsedSnapshot {
        payload,
        trailer,
        rule_count,
        toggle_mask,
        slices,
        tracker_rule_hashes,
        annoyance_rule_hashes,
        warm_meta,
    })
}

pub(super) fn ct_eq_32(a: &[u8], b: &[u8; 32]) -> bool {
    a.len() == 32
        && a.iter()
            .zip(b.iter())
            .fold(0u8, |acc, (x, y)| acc | (x ^ y))
            == 0
}

fn is_safe_snapshot_filename(filename: &str) -> bool {
    if filename.is_empty()
        || filename.contains(['/', '\\', ':', '\0'])
        || filename.chars().any(char::is_control)
    {
        return false;
    }
    let mut comps = Path::new(filename).components();
    matches!(
        (comps.next(), comps.next()),
        (Some(std::path::Component::Normal(_)), None)
    )
}

pub(super) fn collect_snapshot_file_meta(dir: &Path, filename: &str) -> SnapshotFileMeta {
    if !is_safe_snapshot_filename(filename) {
        return SnapshotFileMeta {
            filename: String::new(),
            exists: false,
            len: 0,
            mtime_secs: 0,
            mtime_nanos: 0,
        };
    }
    let path = dir.join(filename);
    match std::fs::symlink_metadata(&path) {
        Ok(meta) if !meta.file_type().is_symlink() => {
            let (mtime_secs, mtime_nanos) = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| (d.as_secs(), d.subsec_nanos()))
                .unwrap_or((0, 0));
            SnapshotFileMeta {
                filename: filename.to_string(),
                exists: true,
                len: meta.len(),
                mtime_secs,
                mtime_nanos,
            }
        }
        _ => SnapshotFileMeta {
            filename: filename.to_string(),
            exists: false,
            len: 0,
            mtime_secs: 0,
            mtime_nanos: 0,
        },
    }
}

pub(super) fn warm_meta_matches_disk(
    warm_meta: &SnapshotWarmMeta,
    dir: &Path,
    disabled_ids: &[String],
) -> bool {
    if !warm_meta.has_disk_meta || warm_meta.files.is_empty() {
        return false;
    }
    for status in &warm_meta.statuses {
        if disabled_ids.iter().any(|d| d == &status.id) && status.enabled {
            return false;
        }
    }
    warm_meta.files.iter().all(|expected| {
        if !is_safe_snapshot_filename(&expected.filename) {
            return false;
        }
        let current = collect_snapshot_file_meta(dir, &expected.filename);
        current.exists == expected.exists
            && current.len == expected.len
            && current.mtime_secs == expected.mtime_secs
            && current.mtime_nanos == expected.mtime_nanos
    })
}

#[cfg(test)]
pub(crate) fn compute_snapshot_trailer_with_lists(
    payload: &[u8],
    custom_blocklist: &[String],
    disabled_filter_lists: &[String],
    cached_lists: &[CategorizedRuleList],
    filter_statuses: &[FilterListStatus],
) -> [u8; 32] {
    let lists_fp = cached_lists_fingerprint(cached_lists, filter_statuses);
    compute_snapshot_trailer_with_fp(payload, custom_blocklist, disabled_filter_lists, lists_fp)
}

pub(super) fn compute_snapshot_trailer_with_fp(
    payload: &[u8],
    custom_blocklist: &[String],
    disabled_filter_lists: &[String],
    lists_fp: [u8; 32],
) -> [u8; 32] {
    let config_fp = custom_blocklist_fingerprint(custom_blocklist, disabled_filter_lists);
    let embedded_fp = embedded_filters_fingerprint();
    let mut hasher = Sha256::new();
    hasher.update(payload);
    hasher.update(config_fp);
    hasher.update(embedded_fp);
    hasher.update(lists_fp);
    hasher.finalize().into()
}
