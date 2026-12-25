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
    std::fs::read_to_string(path)
        .ok()
        .and_then(|raw| serde_json::from_str::<Vec<PendingOriginBurn>>(&raw).ok())
        .unwrap_or_default()
}

fn save_pending_origin_burns(data_dir: &Path, items: &[PendingOriginBurn]) {
    let path = pending_burns_path(data_dir);
    if items.is_empty() {
        let _ = std::fs::remove_file(path);
        return;
    }
    if let Ok(json) = serde_json::to_string(items) {
        let _ = aether_core::storage::write_bytes_atomic(&path, json.as_bytes());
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
    let default_profile = eb_root.join("Default");
    let targets = [
        default_profile.join("Cache"),
        default_profile.join("Code Cache"),
        default_profile.join("GPUCache"),
        default_profile.join("DawnCache"),
        default_profile.join("Service Worker"),
        default_profile.join("Local Storage"),
        default_profile.join("Session Storage"),
        default_profile.join("IndexedDB"),
        default_profile.join("Storage"),
        default_profile.join("Network"),
        default_profile.join("Shared Dictionary"),
        default_profile.join("WebStorage"),
        default_profile.join("SharedStorage"),
        default_profile.join("SharedStorage-wal"),
        default_profile.join("SharedStorage-shm"),
        default_profile.join("DIPS"),
        default_profile.join("DIPS-journal"),
        default_profile.join("DIPS-wal"),
        default_profile.join("DIPS-shm"),
        default_profile.join("Trust Tokens"),
        default_profile.join("Trust Tokens-journal"),
        default_profile.join("File System"),
        default_profile.join("Databases"),
        default_profile.join("blob_storage"),
        default_profile.join("Sessions"),
        default_profile.join("Login Data"),
        default_profile.join("Login Data-journal"),
        default_profile.join("Login Data For Account"),
        default_profile.join("Login Data For Account-journal"),
        default_profile.join("Top Sites"),
        default_profile.join("Top Sites-journal"),
        default_profile.join("Preferences"),
        default_profile.join("Secure Preferences"),
        default_profile.join("AutofillStrikeDatabase"),
        default_profile.join("AutofillStrikeDatabase-journal"),
        default_profile.join("TransportSecurity"),
        default_profile.join("Cookies"),
        default_profile.join("Cookies-journal"),
        default_profile.join("History"),
        default_profile.join("History-journal"),
        default_profile.join("Visited Links"),
        default_profile.join("Web Data"),
        default_profile.join("Web Data-journal"),
        eb_root.join("GrShaderCache"),
        eb_root.join("ShaderCache"),
        eb_root.join("GraphiteDawnCache"),
    ];
    for path in &targets {
        remove_entry_if_exists(path);
    }
}
