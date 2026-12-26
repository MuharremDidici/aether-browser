//! Pending origin-burn persistence and unmounted workspace partition wipe queuing/cleanup.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

const PENDING_FORGETFUL_BURNS_FILE: &str = "pending-forgetful-burns.json";

/// Queued origin-level CDP storage burn persisted across tab close / shutdown races
/// and flushed when that partition's WebView2 context next mounts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingOriginBurn {
    pub partition: String,
    pub origin: String,
}

fn pending_burns_path(data_dir: &Path) -> PathBuf {
    data_dir.join(PENDING_FORGETFUL_BURNS_FILE)
}

pub fn load_pending_origin_burns(data_dir: &Path) -> Vec<PendingOriginBurn> {
    let path = pending_burns_path(data_dir);
    let Ok(raw) = std::fs::read_to_string(&path) else {
        return Vec::new();
    };
    match serde_json::from_str::<Vec<PendingOriginBurn>>(&raw) {
        Ok(items) => items,
        Err(err) => {
            // Quarantine corrupt file instead of silently overwriting pending burn records.
            let quarantine = path.with_extension("json.corrupt");
            let _ = std::fs::rename(&path, &quarantine);
            eprintln!(
                "[aether-forgetful] quarantined corrupt {}: {err}",
                path.display()
            );
            Vec::new()
        }
    }
}

fn save_pending_origin_burns(data_dir: &Path, items: &[PendingOriginBurn]) {
    let path = pending_burns_path(data_dir);
    if items.is_empty() {
        if let Err(err) = std::fs::remove_file(&path) {
            if err.kind() != std::io::ErrorKind::NotFound {
                eprintln!(
                    "[aether-forgetful] warning: failed removing pending burns file '{}': {err}",
                    path.display()
                );
            }
        }
        return;
    }
    match serde_json::to_string(items) {
        Ok(json) => {
            if let Err(err) = aether_core::storage::write_bytes_atomic(&path, json.as_bytes()) {
                eprintln!(
                    "[aether-forgetful] warning: failed writing pending burns file '{}': {err}",
                    path.display()
                );
            }
        }
        Err(err) => {
            eprintln!(
                "[aether-forgetful] warning: failed serializing pending burns for '{}': {err}",
                path.display()
            );
        }
    }
}

pub fn enqueue_pending_origin_burns(data_dir: &Path, new_items: &[PendingOriginBurn]) {
    if new_items.is_empty() {
        return;
    }
    let mut existing = load_pending_origin_burns(data_dir);
    let mut changed = false;
    for item in new_items {
        if !item.partition.trim().is_empty()
            && !item.origin.trim().is_empty()
            && !existing.contains(item)
        {
            existing.push(item.clone());
            changed = true;
        }
    }
    if changed {
        save_pending_origin_burns(data_dir, &existing);
    }
}

pub fn complete_pending_origin_burn(data_dir: &Path, partition: &str, origin: &str) {
    let mut existing = load_pending_origin_burns(data_dir);
    let before = existing.len();
    existing.retain(|item| !(item.partition == partition && item.origin == origin));
    if existing.len() != before {
        save_pending_origin_burns(data_dir, &existing);
    }
}

pub fn pending_origin_burns_for_partition(
    data_dir: &Path,
    partition: &str,
) -> Vec<PendingOriginBurn> {
    load_pending_origin_burns(data_dir)
        .into_iter()
        .filter(|item| item.partition == partition)
        .collect()
}

/// Queued browsing-data wipe for a workspace partition whose WebView2 profile is not
/// currently mounted (e.g. all tabs in that workspace are hibernated or closed).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PendingPartitionWipe {
    pub cookies: bool,
    pub cache: bool,
    pub local_storage: bool,
    pub range_ms: Option<u64>,
    pub full_burn: bool,
}

impl PendingPartitionWipe {
    pub fn full() -> Self {
        Self {
            cookies: true,
            cache: true,
            local_storage: true,
            range_ms: None,
            full_burn: true,
        }
    }

    pub fn granular(
        cookies: bool,
        cache: bool,
        local_storage: bool,
        range_ms: Option<u64>,
    ) -> Self {
        let normalized_range = range_ms.filter(|&ms| ms > 0);
        Self {
            cookies,
            cache,
            local_storage,
            range_ms: normalized_range,
            full_burn: false,
        }
    }

    pub fn is_empty(&self) -> bool {
        !self.full_burn && !self.cookies && !self.cache && !self.local_storage
    }

    /// Merges an incoming wipe into `self`, widening scope and time range monotonically.
    pub fn merge(&mut self, incoming: &Self) {
        if incoming.is_empty() {
            return;
        }
        if self.full_burn || incoming.full_burn {
            *self = Self::full();
            return;
        }
        self.cookies |= incoming.cookies;
        self.cache |= incoming.cache;
        self.local_storage |= incoming.local_storage;
        self.range_ms = match (self.range_ms, incoming.range_ms) {
            (None, _) | (_, None) => None,
            (Some(a), Some(b)) => Some(a.max(b)),
        };
    }
}

/// Queues or merges a wipe request for an unmounted workspace partition.
pub fn queue_partition_wipe(
    pending: &mut HashMap<String, PendingPartitionWipe>,
    partition: &str,
    wipe: PendingPartitionWipe,
) {
    if partition.trim().is_empty() || wipe.is_empty() {
        return;
    }
    if let Some(existing) = pending.get_mut(partition) {
        existing.merge(&wipe);
    } else {
        pending.insert(partition.to_string(), wipe);
    }
}

/// Consumes and removes any queued wipe for `partition` when a tab mounts in it.
pub fn consume_partition_wipe(
    pending: &mut HashMap<String, PendingPartitionWipe>,
    partition: &str,
) -> Option<PendingPartitionWipe> {
    pending.remove(partition).filter(|w| !w.is_empty())
}

/// Encodes a partition key into a collision-free, Windows-safe directory name.
/// Escapes `_`, `:`, `/`, and non-`[A-Za-z0-9-]` bytes using `~` prefixes so distinct
/// partitions (e.g. `persist:a/b` vs `persist_a_b` vs `persist:a_b`) never collide and
/// outputs never clash with the reserved `persist_chrome` directory name.
pub fn sanitize_partition_dir(partition: &str) -> String {
    if partition.is_empty() {
        return "persist_personal".into();
    }
    let mut out = String::with_capacity(partition.len() + 8);
    for b in partition.bytes() {
        match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' => out.push(b as char),
            b'_' => out.push_str("~u"),
            b':' => out.push_str("~c"),
            b'/' => out.push_str("~s"),
            b'~' => out.push_str("~~"),
            other => {
                use std::fmt::Write as _;
                let _ = write!(&mut out, "~x{other:02x}");
            }
        }
    }
    out
}

/// Resolves the on-disk WebView2 UserDataFolder for a workspace partition.
pub fn partition_profile_dir(data_dir: &Path, partition: &str) -> PathBuf {
    if partition == "persist:personal" || partition == "persist:ws-default" {
        data_dir.join("WebView2Profile")
    } else if partition == "persist:chrome" {
        data_dir.join("Profiles").join("persist_chrome")
    } else {
        data_dir
            .join("Profiles")
            .join(sanitize_partition_dir(partition))
    }
}

fn remove_entry_if_exists(path: &Path) {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return;
    };
    if meta.file_type().is_symlink() {
        let _ = std::fs::remove_file(path);
    } else if meta.is_dir() {
        let _ = std::fs::remove_dir_all(path);
    } else {
        let _ = std::fs::remove_file(path);
    }
}

/// Best-effort removal of non-locked WebView2 cache, session, credential, and site storage
/// entries inside an unmounted partition directory during a full wipe or panic burn.
pub fn safely_remove_unmounted_partition_files(profile_dir: &Path) {
    if !profile_dir.exists() {
        return;
    }

    let eb_root = profile_dir.join("EBWebView");
    let mut profile_dirs = vec![eb_root.join("Default")];
    if let Ok(entries) = std::fs::read_dir(&eb_root) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            if name.to_string_lossy().starts_with("WV2Profile_ws-") && entry.path().is_dir() {
                profile_dirs.push(entry.path());
            }
        }
    }
    let mut targets = Vec::new();
    for pdir in &profile_dirs {
        targets.extend([
            pdir.join("Cache"),
            pdir.join("Code Cache"),
            pdir.join("GPUCache"),
            pdir.join("DawnCache"),
            pdir.join("Service Worker"),
            pdir.join("Local Storage"),
            pdir.join("Session Storage"),
            pdir.join("IndexedDB"),
            pdir.join("Storage"),
            pdir.join("Network"),
            pdir.join("Shared Dictionary"),
            pdir.join("WebStorage"),
            pdir.join("SharedStorage"),
            pdir.join("SharedStorage-wal"),
            pdir.join("SharedStorage-shm"),
            pdir.join("DIPS"),
            pdir.join("DIPS-journal"),
            pdir.join("DIPS-wal"),
            pdir.join("DIPS-shm"),
            pdir.join("Trust Tokens"),
            pdir.join("Trust Tokens-journal"),
            pdir.join("File System"),
            pdir.join("Databases"),
            pdir.join("blob_storage"),
            pdir.join("Sessions"),
            pdir.join("Login Data"),
            pdir.join("Login Data-journal"),
            pdir.join("Login Data For Account"),
            pdir.join("Login Data For Account-journal"),
            pdir.join("Top Sites"),
            pdir.join("Top Sites-journal"),
            pdir.join("Preferences"),
            pdir.join("Secure Preferences"),
            pdir.join("AutofillStrikeDatabase"),
            pdir.join("AutofillStrikeDatabase-journal"),
            pdir.join("TransportSecurity"),
            pdir.join("Cookies"),
            pdir.join("Cookies-journal"),
            pdir.join("History"),
            pdir.join("History-journal"),
            pdir.join("Visited Links"),
            pdir.join("Web Data"),
            pdir.join("Web Data-journal"),
        ]);
    }
    targets.extend([
        eb_root.join("GrShaderCache"),
        eb_root.join("ShaderCache"),
        eb_root.join("GraphiteDawnCache"),
    ]);
    for path in &targets {
        remove_entry_if_exists(path);
    }
}
