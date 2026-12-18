//! IPC handlers for the Zero-Knowledge E2EE Sync Engine (`sync:*` channels).

use super::{arg_str, BrowserEngine, IpcMessage, IpcReply};
use crate::events::UserEvent;
use aether_core::byoc_sync::{
    sync_byoc_roundtrip, ByocFolderProvider, ByocFsTransport, ByocSyncReport, SyncV2ReplicaState,
};
use aether_core::models::{now_millis, Bookmark, SavedTab, Tab, Workspace};
use aether_core::storage::{harden_sensitive_file, StorageManager};
use aether_core::sync::{
    count_active_records, derive_deterministic_sync_salt, derive_sync_root_key,
    derive_sync_subkeys, filter_snapshot_by_collections, generate_recovery_secret,
    is_safe_synced_url, load_sync_state, merge_snapshots, migrate_flat_bookmarks_to_tree,
    normalize_sync_secret, open_envelope_with_passphrase, open_envelope_with_root_key,
    parse_and_normalize_recovery_secret, prune_expired_tombstones, read_sync_bundle_file,
    reconcile_local_storage, save_sync_state, seal_bearer_token_dpapi, seal_root_key_dpapi,
    seal_snapshot_with_passphrase, seal_snapshot_with_root_key, sync_now_millis, sync_with_byos,
    unseal_bearer_token_dpapi, unseal_root_key_dpapi, validate_sync_endpoint_syntax,
    wipe_sync_state_file, write_sync_bundle_atomic, zeroize_sync_string, BookmarkNodeKind,
    SyncCollectionsConfig, SyncCounts, SyncKdfMeta, SyncLocalState, SyncStatus,
};
use aether_vault::PasswordVault;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant, UNIX_EPOCH};
use tao::window::WindowId;
use uuid::Uuid;

pub(crate) const AUTO_SYNC_STARTUP_DELAY: Duration = Duration::from_secs(15);
pub(crate) const AUTO_SYNC_PERIODIC_INTERVAL: Duration = Duration::from_secs(600);
pub(crate) const AUTO_SYNC_DEBOUNCE: Duration = Duration::from_secs(30);

const AUTO_SYNC_CACHE_UNKNOWN: u8 = 0;
const AUTO_SYNC_CACHE_DISABLED: u8 = 1;
const AUTO_SYNC_CACHE_ENABLED: u8 = 2;

static SYNC_STATE_IO_LOCK: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));
static SYNC_IN_FLIGHT: AtomicBool = AtomicBool::new(false);
static SYNC_ENGINE_DIRTY: AtomicBool = AtomicBool::new(false);
static AUTO_SYNC_CONFIGURED_CACHE: AtomicU8 = AtomicU8::new(AUTO_SYNC_CACHE_UNKNOWN);
static AUTO_SYNC_OPTIONAL_MASK: AtomicU8 = AtomicU8::new(0);
static SYNCED_OPEN_TABS_PENDING: LazyLock<Mutex<Option<Vec<SavedTab>>>> =
    LazyLock::new(|| Mutex::new(None));
static AUTO_SYNC_SCHEDULER: LazyLock<Mutex<AutoSyncScheduler>> =
    LazyLock::new(|| Mutex::new(AutoSyncScheduler::new(Instant::now())));

const OPT_MASK_HISTORY: u8 = 1 << 0;
const OPT_MASK_OPEN_TABS: u8 = 1 << 1;
const OPT_MASK_VAULT: u8 = 1 << 2;

struct SyncInFlightGuard;

impl Drop for SyncInFlightGuard {
    fn drop(&mut self) {
        SYNC_IN_FLIGHT.store(false, Ordering::Release);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AutoSyncReason {
    StartupInitial,
    Periodic,
    DebouncedMutation,
}

#[derive(Debug)]
pub(crate) struct AutoSyncScheduler {
    pub(crate) started_at: Instant,
    pub(crate) initial_check_done: bool,
    pub(crate) last_sync_attempt: Option<Instant>,
    pub(crate) dirty_last_mutation: Option<Instant>,
    pub(crate) last_storage_fingerprint: Option<u64>,
}

impl AutoSyncScheduler {
    pub(crate) fn new(now: Instant) -> Self {
        Self {
            started_at: now,
            initial_check_done: false,
            last_sync_attempt: None,
            dirty_last_mutation: None,
            last_storage_fingerprint: None,
        }
    }

    pub(crate) fn mark_dirty(&mut self, now: Instant) {
        self.dirty_last_mutation = Some(now);
    }

    pub(crate) fn reset_runtime_state(&mut self, now: Instant) {
        self.last_sync_attempt = Some(now);
        self.dirty_last_mutation = None;
        self.last_storage_fingerprint = None;
    }

    pub(crate) fn note_manual_sync(&mut self, now: Instant) {
        self.initial_check_done = true;
        self.last_sync_attempt = Some(now);
        self.dirty_last_mutation = None;
    }

    pub(crate) fn try_acquire_sync(
        &mut self,
        now: Instant,
        auto_sync_ready: bool,
        is_private_window: bool,
        in_flight: &AtomicBool,
    ) -> Option<AutoSyncReason> {
        if is_private_window {
            return None;
        }
        if !auto_sync_ready {
            self.dirty_last_mutation = None;
            return None;
        }
        if in_flight.load(Ordering::Acquire) {
            return None;
        }

        let reason = if !self.initial_check_done
            && now.saturating_duration_since(self.started_at) >= AUTO_SYNC_STARTUP_DELAY
        {
            Some(AutoSyncReason::StartupInitial)
        } else if self
            .dirty_last_mutation
            .is_some_and(|mut_at| now.saturating_duration_since(mut_at) >= AUTO_SYNC_DEBOUNCE)
        {
            Some(AutoSyncReason::DebouncedMutation)
        } else {
            let elapsed_since_last = self.last_sync_attempt.map_or_else(
                || now.saturating_duration_since(self.started_at),
                |t| now.saturating_duration_since(t),
            );
            if self.initial_check_done && elapsed_since_last >= AUTO_SYNC_PERIODIC_INTERVAL {
                Some(AutoSyncReason::Periodic)
            } else {
                None
            }
        }?;

        if in_flight
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return None;
        }

        self.initial_check_done = true;
        self.last_sync_attempt = Some(now);
        self.dirty_last_mutation = None;
        Some(reason)
    }
}

fn set_auto_sync_configured_cache(ready: bool) {
    AUTO_SYNC_CONFIGURED_CACHE.store(
        if ready {
            AUTO_SYNC_CACHE_ENABLED
        } else {
            AUTO_SYNC_CACHE_DISABLED
        },
        Ordering::Release,
    );
}

fn update_auto_sync_cache_from_state(state: &SyncLocalState) {
    set_auto_sync_configured_cache(state.is_auto_sync_ready());
    let mut mask = 0u8;
    if state.collections.history {
        mask |= OPT_MASK_HISTORY;
    }
    if state.collections.open_tabs {
        mask |= OPT_MASK_OPEN_TABS;
    }
    if state.collections.vault {
        mask |= OPT_MASK_VAULT;
    }
    AUTO_SYNC_OPTIONAL_MASK.store(mask, Ordering::Release);
}

fn is_auto_sync_configured_cached(data_dir: &Path) -> bool {
    match AUTO_SYNC_CONFIGURED_CACHE.load(Ordering::Acquire) {
        AUTO_SYNC_CACHE_ENABLED => true,
        AUTO_SYNC_CACHE_DISABLED => false,
        _ => {
            let state_path = data_dir.join("sync.state.json");
            if !state_path.is_file() {
                set_auto_sync_configured_cache(false);
                return false;
            }
            let _io_guard = SYNC_STATE_IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            let state = load_sync_state(data_dir);
            let ready = state.is_auto_sync_ready();
            update_auto_sync_cache_from_state(&state);
            ready
        }
    }
}

pub(crate) fn mark_sync_dirty() {
    if AUTO_SYNC_CONFIGURED_CACHE.load(Ordering::Acquire) == AUTO_SYNC_CACHE_DISABLED {
        return;
    }
    if let Ok(mut sched) = AUTO_SYNC_SCHEDULER.lock() {
        sched.mark_dirty(Instant::now());
    }
}

fn compute_sync_storage_fingerprint(storage: &StorageManager) -> u64 {
    let mut hasher = DefaultHasher::new();

    let bookmarks = storage.bookmarks_ref();
    bookmarks.len().hash(&mut hasher);
    for bm in bookmarks {
        bm.id.hash(&mut hasher);
        bm.title.hash(&mut hasher);
        bm.url.hash(&mut hasher);
        bm.folder.hash(&mut hasher);
        bm.favicon.hash(&mut hasher);
        bm.created_at.hash(&mut hasher);
    }

    let reading_list = storage.list_reading_list();
    reading_list.len().hash(&mut hasher);
    for item in &reading_list {
        item.id.hash(&mut hasher);
        item.url.hash(&mut hasher);
        item.title.hash(&mut hasher);
        item.favicon.hash(&mut hasher);
        item.added_at.hash(&mut hasher);
        item.is_read.hash(&mut hasher);
    }

    let workspaces = storage.workspaces();
    for ws in &workspaces {
        if ws.is_private || ws.partition.trim().starts_with("private:") {
            continue;
        }
        ws.id.hash(&mut hasher);
        ws.name.hash(&mut hasher);
        ws.icon.hash(&mut hasher);
        ws.color.hash(&mut hasher);
        ws.partition.hash(&mut hasher);
        ws.strict_isolation.hash(&mut hasher);
        ws.theme_override.hash(&mut hasher);
        ws.accent_override.hash(&mut hasher);
    }

    if let Ok(settings_bytes) = serde_json::to_vec(&storage.settings_ref().redacted_for_ipc()) {
        settings_bytes.hash(&mut hasher);
    }

    let opt_mask = AUTO_SYNC_OPTIONAL_MASK.load(Ordering::Acquire);
    if (opt_mask & OPT_MASK_HISTORY) != 0 {
        let hist = storage.all_history();
        hist.len().hash(&mut hasher);
        for h in hist.iter().take(8) {
            h.id.hash(&mut hasher);
            h.visit_count.hash(&mut hasher);
            h.last_visited_at.hash(&mut hasher);
        }
    }
    if (opt_mask & OPT_MASK_OPEN_TABS) != 0 {
        if let Some(sess) = storage.session() {
            sess.tabs.len().hash(&mut hasher);
            for t in &sess.tabs {
                if !t.workspace_id.trim().starts_with("private:") {
                    t.id.hash(&mut hasher);
                    t.url.hash(&mut hasher);
                    t.workspace_id.hash(&mut hasher);
                }
            }
        }
    }
    if (opt_mask & OPT_MASK_VAULT) != 0 {
        if let Ok(meta) = std::fs::metadata(storage.data_dir().join("vault.enc.json")) {
            meta.len().hash(&mut hasher);
            if let Ok(mtime) = meta.modified() {
                if let Ok(dur) = mtime.duration_since(UNIX_EPOCH) {
                    dur.as_nanos().hash(&mut hasher);
                }
            }
        }
    }

    hasher.finish()
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SyncConfigPatch {
    collections: Option<SyncCollectionsPatch>,
    endpoint_url: Option<Value>,
    bearer_token: Option<Value>,
    auto_sync_enabled: Option<bool>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SyncCollectionsPatch {
    bookmarks: Option<bool>,
    settings: Option<bool>,
    workspaces: Option<bool>,
    reading_list: Option<bool>,
    history: Option<bool>,
    open_tabs: Option<bool>,
    vault: Option<bool>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncSetupResult {
    pub ok: bool,
    pub status: SyncStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recovery_secret: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncOperationResult {
    pub ok: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub canceled: bool,
    pub revision: u64,
    pub merged_counts: SyncCounts,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub status: SyncStatus,
}

/// Wipes persisted `sync.state.json` during `security:panic-burn` or explicit reset.
pub(super) fn wipe_sync_state(data_dir: &Path) {
    let _guard = SYNC_STATE_IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    wipe_sync_state_file(data_dir);
    SYNC_ENGINE_DIRTY.store(false, Ordering::Release);
    AUTO_SYNC_OPTIONAL_MASK.store(0, Ordering::Release);
    if let Ok(mut pending) = SYNCED_OPEN_TABS_PENDING.lock() {
        *pending = None;
    }
    set_auto_sync_configured_cache(false);
    if let Ok(mut sched) = AUTO_SYNC_SCHEDULER.lock() {
        sched.reset_runtime_state(Instant::now());
    }
}

/// Derives deterministic multi-device pairing material `(kdf, root_key, namespace_id)` from
/// an already-normalized passphrase or recovery secret.
pub(crate) fn derive_deterministic_pairing_material(
    normalized_secret: &str,
) -> Result<
    (
        SyncKdfMeta,
        impl std::ops::Deref<Target = [u8; aether_core::sync::SYNC_KEY_LEN]>,
        String,
    ),
    String,
> {
    let salt = derive_deterministic_sync_salt(normalized_secret);
    let kdf = SyncKdfMeta::new_scrypt(&salt);
    let root_key = derive_sync_root_key(normalized_secret, &salt, kdf.log_n, kdf.r, kdf.p)?;
    let subkeys = derive_sync_subkeys(&root_key, &salt)?;
    Ok((kdf, root_key, subkeys.namespace_id))
}

fn queue_synced_open_tabs(tabs: Vec<SavedTab>) {
    if tabs.is_empty() {
        return;
    }
    if let Ok(mut pending) = SYNCED_OPEN_TABS_PENDING.lock() {
        match pending.as_mut() {
            Some(existing) => {
                for tab in tabs {
                    if !existing.iter().any(|t| t.id == tab.id) {
                        existing.push(tab);
                    }
                }
            }
            None => *pending = Some(tabs),
        }
    }
}

/// Merges synced `SavedTab`s into `tabs` as hibernated tabs, skipping private, unsafe,
/// forgetful, and duplicate tabs. Returns the number of newly added tabs.
pub(crate) fn merge_synced_open_tabs_into_tabs(
    tabs: &mut Vec<Tab>,
    synced_tabs: &[SavedTab],
    workspaces: &[Workspace],
    default_workspace_id: &str,
    forgetful_domains: &[String],
) -> usize {
    let now = now_millis();
    let mut added = 0usize;
    for st in synced_tabs {
        if st.id.trim().is_empty()
            || st.workspace_id.trim().starts_with("private:")
            || !is_safe_synced_url(&st.url, true)
            || super::forgetful::is_url_forgetful(&st.url, forgetful_domains)
        {
            continue;
        }
        let target_ws = workspaces
            .iter()
            .find(|w| !w.is_private && w.id == st.workspace_id)
            .map(|w| w.id.clone())
            .unwrap_or_else(|| default_workspace_id.to_string());
        let dup = tabs.iter().any(|t| {
            t.id == st.id || (!t.is_private && t.workspace_id == target_ws && t.url == st.url)
        });
        if dup {
            continue;
        }
        tabs.push(Tab {
            id: if st.id.trim().is_empty() {
                Uuid::new_v4().to_string()
            } else {
                st.id.clone()
            },
            title: if st.title.trim().is_empty() {
                st.url.clone()
            } else {
                st.title.clone()
            },
            url: st.url.clone(),
            favicon: st.favicon.clone(),
            workspace_id: target_ws,
            group_id: st.group_id.clone(),
            is_pinned: st.is_pinned,
            is_hibernated: true,
            is_suspended: false,
            is_audible: false,
            is_muted: st.is_muted,
            is_loading: false,
            is_private: false,
            is_pip: false,
            can_go_back: false,
            can_go_forward: false,
            zoom_factor: st.zoom_factor.clamp(0.25, 3.0),
            scroll_y: st.scroll_y,
            last_active_at: now,
            memory_kb: 0,
            cpu_percent: 0.0,
            media_paused: false,
            parent_tab_id: None,
            blocked_count: None,
            island_id: st.island_id.clone(),
            thumbnail_url: None,
            pin_tier: "none".into(),
            essential_container_id: None,
            folder_id: None,
            last_touched_at: now,
        });
        added += 1;
    }
    added
}

/// Hardens the newly written `vault.enc.json` ACLs, zeroizes and reloads the in-memory
/// `PasswordVault`, and returns the enriched `VaultStatus`.
pub(crate) fn reload_vault_after_sync(
    data_dir: &Path,
    vault_arc: &Arc<Mutex<PasswordVault>>,
    vault_write_gen: &Arc<AtomicU64>,
) -> aether_core::models::VaultStatus {
    let vault_disk_path = data_dir.join("vault.enc.json");
    let _ = harden_sensitive_file(&vault_disk_path);
    vault_write_gen.fetch_add(1, Ordering::AcqRel);
    let mut guard = vault_arc.lock().unwrap_or_else(|e| e.into_inner());
    let vault_path = guard.vault_file_path().to_path_buf();
    let auto_lock_min = guard.auto_lock_minutes();
    guard.lock();
    let mut reloaded = PasswordVault::new(vault_path);
    reloaded.set_auto_lock_minutes(auto_lock_min);
    *guard = reloaded;
    crate::vault_hello::enrich_vault_status(data_dir, guard.kdf_salt().as_deref(), guard.status())
}

fn emit_sync_status_event(
    proxy: &tao::event_loop::EventLoopProxy<UserEvent>,
    window_id: Option<WindowId>,
    status: &SyncStatus,
) {
    if let Some(wid) = window_id {
        let _ = proxy.send_event(UserEvent::EmitEvent {
            window_id: wid,
            channel: "event:sync-status-updated".to_string(),
            payload: json!(status),
        });
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
struct SyncTierConfig {
    #[serde(default)]
    tier: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    byoc_provider: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    byoc_path: Option<String>,
}

fn load_sync_tier_config(data_dir: &Path) -> SyncTierConfig {
    let path = data_dir.join("sync_tier.json");
    std::fs::read(&path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<SyncTierConfig>(&bytes).ok())
        .unwrap_or_default()
}

fn save_sync_tier_config(data_dir: &Path, cfg: &SyncTierConfig) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(cfg)
        .map_err(|e| format!("Failed to serialize sync tier config: {e}"))?;
    aether_core::storage::write_bytes_atomic(&data_dir.join("sync_tier.json"), &bytes)
        .map_err(|e| format!("Failed to persist sync tier config: {e}"))
}

fn enrich_sync_status_json(data_dir: &Path, status: &SyncStatus) -> Value {
    let mut val = json!(status);
    let tier_cfg = load_sync_tier_config(data_dir);
    if let Some(obj) = val.as_object_mut() {
        if !tier_cfg.tier.is_empty() {
            obj.insert("tier".to_string(), json!(tier_cfg.tier));
        }
        if let Some(ref p) = tier_cfg.byoc_provider {
            obj.insert("byocProvider".to_string(), json!(p));
        }
        if let Some(ref path) = tier_cfg.byoc_path {
            obj.insert("byocPath".to_string(), json!(path));
        }
    }
    val
}

fn emit_sync_status_event_enriched(
    proxy: &tao::event_loop::EventLoopProxy<UserEvent>,
    window_id: Option<WindowId>,
    data_dir: &Path,
    status: &SyncStatus,
) {
    if let Some(wid) = window_id {
        let _ = proxy.send_event(UserEvent::EmitEvent {
            window_id: wid,
            channel: "event:sync-status-updated".to_string(),
            payload: enrich_sync_status_json(data_dir, status),
        });
    }
}

fn resolve_byoc_provider_hint(provider: Option<&str>) -> Option<PathBuf> {
    let mapped = match provider.map(|p| p.trim().to_ascii_lowercase()).as_deref() {
        Some("onedrive") => Some(ByocFolderProvider::OneDrive),
        Some("gdrive") => Some(ByocFolderProvider::GoogleDriveDesktop),
        Some("icloud") => Some(ByocFolderProvider::ICloudDrive),
        Some("dropbox") => Some(ByocFolderProvider::Dropbox),
        Some("nas") => Some(ByocFolderProvider::NasOrCustom),
        _ => None,
    }?;
    mapped.default_folder_hint()
}

fn validate_byoc_folder_path(raw: &str) -> Result<PathBuf, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.contains('\0') {
        return Err("BYOC folder path is empty or invalid".to_string());
    }
    let path = PathBuf::from(trimmed);
    if !path.is_absolute() {
        return Err("BYOC folder path must be an absolute directory path".to_string());
    }
    if !path.exists() {
        std::fs::create_dir_all(&path)
            .map_err(|e| format!("Failed to create BYOC folder {}: {e}", path.display()))?;
    } else if !path.is_dir() {
        return Err(format!("BYOC path {} is not a directory", path.display()));
    }
    Ok(path)
}

fn load_or_init_byoc_replica(
    data_dir: &Path,
    namespace_id: &str,
    device_id: &str,
) -> Result<SyncV2ReplicaState, String> {
    let replica_path = data_dir.join("sync_v2_byoc.json");
    if let Ok(bytes) = std::fs::read(&replica_path) {
        if let Ok(existing) = serde_json::from_slice::<SyncV2ReplicaState>(&bytes) {
            if existing.namespace_id == namespace_id {
                return Ok(existing);
            }
        }
    }
    SyncV2ReplicaState::new(namespace_id, device_id)
}

fn save_byoc_replica(data_dir: &Path, replica: &SyncV2ReplicaState) -> Result<(), String> {
    let replica_path = data_dir.join("sync_v2_byoc.json");
    let bytes = serde_json::to_vec_pretty(replica)
        .map_err(|e| format!("Failed to serialize BYOC replica state: {e}"))?;
    aether_core::storage::write_bytes_atomic(&replica_path, &bytes)
        .map_err(|e| format!("Failed to persist BYOC replica state: {e}"))?;
    let _ = harden_sensitive_file(&replica_path);
    Ok(())
}

fn reconcile_local_bookmarks_with_replica(
    storage: &StorageManager,
    replica: &mut SyncV2ReplicaState,
    now_ms: u64,
) {
    let local_bookmarks = storage.bookmarks_ref();
    let local_tree = migrate_flat_bookmarks_to_tree(local_bookmarks, &replica.device_id, now_ms);
    for (id, node) in &local_tree {
        match replica.bookmark_nodes.get(id) {
            None => {
                replica.upsert_bookmark_node(node.clone(), now_ms);
            }
            Some(existing) if !existing.deleted => {
                if existing.title != node.title
                    || existing.url != node.url
                    || existing.parent_id != node.parent_id
                {
                    replica.upsert_bookmark_node(node.clone(), now_ms);
                }
            }
            Some(_) => {}
        }
    }
    // Propagate local deletions of previously-synced bookmarks to other replicas.
    let to_delete: Vec<_> = replica
        .bookmark_nodes
        .iter()
        .filter(|(id, node)| {
            node.kind == BookmarkNodeKind::Bookmark
                && !node.deleted
                && !local_tree.contains_key(*id)
        })
        .map(|(_, node)| {
            let mut tomb = node.clone();
            tomb.deleted = true;
            tomb
        })
        .collect();
    for tomb in to_delete {
        replica.upsert_bookmark_node(tomb, now_ms);
    }
}

fn apply_replica_bookmarks_to_storage(
    storage: &mut StorageManager,
    replica: &SyncV2ReplicaState,
) -> usize {
    let folder_titles: std::collections::HashMap<&str, &str> = replica
        .bookmark_nodes
        .values()
        .filter(|n| n.kind == BookmarkNodeKind::Folder && !n.deleted)
        .map(|n| (n.id.as_str(), n.title.as_str()))
        .collect();

    let mut existing_by_id: std::collections::HashMap<String, Bookmark> = storage
        .bookmarks_ref()
        .iter()
        .map(|b| (b.id.clone(), b.clone()))
        .collect();

    let mut changed = 0usize;
    let mut to_import: Vec<Bookmark> = Vec::new();
    let mut to_remove: Vec<String> = Vec::new();

    for node in replica.bookmark_nodes.values() {
        if node.kind != BookmarkNodeKind::Bookmark {
            continue;
        }
        if node.deleted {
            if existing_by_id.contains_key(&node.id) {
                to_remove.push(node.id.clone());
            }
            continue;
        }
        let Some(ref raw_url) = node.url else {
            continue;
        };
        if !is_safe_synced_url(raw_url, true) {
            continue;
        }
        let folder = node
            .parent_id
            .as_deref()
            .and_then(|pid| folder_titles.get(pid).copied())
            .unwrap_or("")
            .to_string();
        match existing_by_id.remove(&node.id) {
            None => {
                to_import.push(Bookmark {
                    id: node.id.clone(),
                    title: node.title.clone(),
                    url: raw_url.clone(),
                    favicon: node.favicon.clone(),
                    folder,
                    created_at: node.created_at,
                });
            }
            Some(cur) => {
                if (cur.title != node.title || cur.url != *raw_url || cur.folder != folder)
                    && storage
                        .update_bookmark(
                            &node.id,
                            Some(node.title.clone()),
                            Some(raw_url.clone()),
                            Some(folder),
                        )
                        .is_some()
                {
                    changed += 1;
                }
            }
        }
    }

    for id in to_remove {
        if storage.remove_bookmark(&id) {
            changed += 1;
        }
    }
    if !to_import.is_empty() {
        let (added, _) = storage.import_bookmarks_batch(to_import);
        changed += added;
    }
    changed
}

#[derive(Debug, Clone)]
pub(crate) struct ByocSyncExecOutcome {
    pub(crate) status: SyncStatus,
    pub(crate) enriched_status: Value,
    pub(crate) folder_path: String,
    pub(crate) report: ByocSyncReport,
    pub(crate) merged_counts: SyncCounts,
    pub(crate) revision: u64,
}

pub(crate) fn run_byoc_folder_sync_core(
    data_dir: &Path,
    storage_arc: &Arc<Mutex<StorageManager>>,
    folder_override: Option<&str>,
) -> Result<ByocSyncExecOutcome, SyncTaskErr> {
    let _io_guard = SYNC_STATE_IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut state = load_sync_state(data_dir);
    let mut tier_cfg = load_sync_tier_config(data_dir);

    let candidate_folder = folder_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            tier_cfg
                .byoc_path
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(PathBuf::from)
        })
        .or_else(|| resolve_byoc_provider_hint(tier_cfg.byoc_provider.as_deref()));

    let Some(raw_folder) = candidate_folder else {
        return Err(sync_err(
            state.to_status(false),
            "No BYOC sync folder configured. Choose a folder first.".to_string(),
        ));
    };
    let folder_str = raw_folder.to_string_lossy().into_owned();
    let folder_path =
        validate_byoc_folder_path(&folder_str).map_err(|e| sync_err(state.to_status(false), e))?;
    let canonical_folder = folder_path.to_string_lossy().into_owned();
    if tier_cfg.byoc_path.as_deref() != Some(canonical_folder.as_str()) {
        if tier_cfg.tier.is_empty() {
            tier_cfg.tier = "tier2-byoc".to_string();
        }
        tier_cfg.byoc_path = Some(canonical_folder.clone());
        let _ = save_sync_tier_config(data_dir, &tier_cfg);
    }

    let Some(ref enc_root) = state.encrypted_root_key else {
        return Err(sync_err(
            state.to_status(false),
            "Configure a Sync Passphrase or Recovery Code first.".to_string(),
        ));
    };
    let root_key =
        unseal_root_key_dpapi(enc_root).map_err(|e| sync_err(state.to_status(false), e))?;
    let kdf = state.kdf.clone().ok_or_else(|| {
        sync_err(
            state.to_status(false),
            "Sync KDF metadata is not configured.".to_string(),
        )
    })?;
    let salt = aether_core::sync::validate_sync_kdf_meta(&kdf)
        .map_err(|e| sync_err(state.to_status(false), e))?;
    let subkeys =
        derive_sync_subkeys(&root_key, &salt).map_err(|e| sync_err(state.to_status(false), e))?;
    let namespace_id = state
        .namespace_id
        .clone()
        .unwrap_or_else(|| subkeys.namespace_id.clone());
    let device_id = if state.device_id.trim().is_empty() {
        "device-local".to_string()
    } else {
        state.device_id.clone()
    };

    let now_ms = sync_now_millis();
    let mut replica = load_or_init_byoc_replica(data_dir, &namespace_id, &device_id)
        .map_err(|e| sync_err(state.to_status(false), e))?;

    {
        let storage = storage_arc.lock().unwrap_or_else(|e| e.into_inner());
        reconcile_local_bookmarks_with_replica(&storage, &mut replica, now_ms);
    }

    let transport =
        ByocFsTransport::new(&folder_path).map_err(|e| sync_err(state.to_status(false), e))?;
    let report =
        sync_byoc_roundtrip(&transport, &mut replica, &subkeys.enc_key, now_ms).map_err(|err| {
            state.last_error = Some(err.clone());
            let _ = save_sync_state(data_dir, &state);
            sync_err(state.to_status(false), err)
        })?;

    let applied_bookmarks = {
        let mut storage = storage_arc.lock().unwrap_or_else(|e| e.into_inner());
        apply_replica_bookmarks_to_storage(&mut storage, &replica)
    };
    save_byoc_replica(data_dir, &replica).map_err(|e| sync_err(state.to_status(false), e))?;

    state.revision = state.revision.saturating_add(1);
    state.last_sync_at = Some(now_ms);
    state.last_error = None;
    save_sync_state(data_dir, &state).map_err(|e| sync_err(state.to_status(false), e))?;

    let status = state.to_status(false);
    let enriched_status = enrich_sync_status_json(data_dir, &status);
    let merged_counts = SyncCounts {
        bookmarks: applied_bookmarks,
        ..Default::default()
    };

    Ok(ByocSyncExecOutcome {
        status,
        enriched_status,
        folder_path: canonical_folder,
        report,
        merged_counts,
        revision: state.revision,
    })
}

fn emit_applied_collection_events(
    proxy: &tao::event_loop::EventLoopProxy<UserEvent>,
    window_id: Option<WindowId>,
    storage: &aether_core::storage::StorageManager,
    collections: &SyncCollectionsConfig,
    active_workspace_id: &str,
) {
    let Some(wid) = window_id else {
        return;
    };
    if collections.settings {
        let safe = BrowserEngine::redact_settings_with_key_status(storage, storage.settings_ref());
        let _ = proxy.send_event(UserEvent::EmitEvent {
            window_id: wid,
            channel: "event:settings-updated".to_string(),
            payload: json!(safe),
        });
    }
    if collections.workspaces {
        let workspaces = storage.workspaces();
        let _ = proxy.send_event(UserEvent::EmitEvent {
            window_id: wid,
            channel: "event:workspaces-updated".to_string(),
            payload: json!({
                "workspaces": workspaces,
                "activeWorkspaceId": active_workspace_id,
            }),
        });
    }
}

fn parse_setup_key_args(args: &[Value]) -> (String, bool) {
    if let Some(obj) = args.first().and_then(|v| v.as_object()) {
        let secret = obj
            .get("passphraseOrSecret")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let is_rec = obj
            .get("isRecoverySecret")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        (secret, is_rec)
    } else {
        let secret = arg_str(args, 0);
        let is_rec = args.get(1).and_then(|v| v.as_bool()).unwrap_or(false);
        (secret, is_rec)
    }
}

fn parse_bundle_args(args: &[Value]) -> (String, Option<String>) {
    if let Some(obj) = args.first().and_then(|v| v.as_object()) {
        let path = obj
            .get("filePath")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let pass = obj
            .get("passphrase")
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .filter(|s| !s.is_empty());
        (path, pass)
    } else {
        let path = arg_str(args, 0).trim().to_string();
        let pass = args
            .get(1)
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .filter(|s| !s.is_empty());
        (path, pass)
    }
}

fn looks_like_recovery_secret(raw: &str) -> bool {
    raw.trim().to_ascii_uppercase().starts_with("AETHER-")
        || parse_and_normalize_recovery_secret(raw).is_ok()
}

#[cfg(windows)]
fn pick_sync_bundle_path(save: bool, initial_dir: Option<&Path>) -> Option<PathBuf> {
    use windows::core::{PCWSTR, PWSTR};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::Controls::Dialogs::{
        GetOpenFileNameW, GetSaveFileNameW, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR,
        OFN_OVERWRITEPROMPT, OFN_PATHMUSTEXIST, OPENFILENAMEW,
    };

    let mut file_buf: Vec<u16> = if save {
        "aether-sync-backup.aethersync".encode_utf16().collect()
    } else {
        Vec::new()
    };
    file_buf.truncate(4095);
    file_buf.resize(4096, 0);

    let dir_str = initial_dir
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut dir_wide: Vec<u16> = dir_str.encode_utf16().collect();
    dir_wide.push(0);

    let filter_wide: Vec<u16> =
        "Aether Sync Bundle (*.aethersync)\0*.aethersync\0All Files (*.*)\0*.*\0\0"
            .encode_utf16()
            .collect();
    let def_ext_wide: Vec<u16> = "aethersync\0".encode_utf16().collect();

    let flags = if save {
        OFN_EXPLORER | OFN_NOCHANGEDIR | OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST
    } else {
        OFN_EXPLORER | OFN_NOCHANGEDIR | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST
    };

    let mut ofn = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: HWND::default(),
        lpstrFilter: PCWSTR(filter_wide.as_ptr()),
        nFilterIndex: 1,
        lpstrFile: PWSTR(file_buf.as_mut_ptr()),
        nMaxFile: file_buf.len() as u32,
        lpstrInitialDir: if dir_str.is_empty() {
            PCWSTR::null()
        } else {
            PCWSTR(dir_wide.as_ptr())
        },
        lpstrDefExt: PCWSTR(def_ext_wide.as_ptr()),
        Flags: flags,
        ..Default::default()
    };

    // SAFETY: `ofn` is fully initialized with valid `lStructSize`, NUL-terminated UTF-16
    // pointers (`filter_wide`, `dir_wide`, `def_ext_wide`) and a writable `file_buf` buffer
    // that all outlive the synchronous Win32 common file dialog call.
    let ok = unsafe {
        if save {
            GetSaveFileNameW(&mut ofn).as_bool()
        } else {
            GetOpenFileNameW(&mut ofn).as_bool()
        }
    };
    if !ok {
        return None;
    }
    let end = file_buf
        .iter()
        .position(|&c| c == 0)
        .unwrap_or(file_buf.len());
    let chosen = String::from_utf16_lossy(&file_buf[..end]);
    let trimmed = chosen.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(PathBuf::from(trimmed))
    }
}

#[cfg(not(windows))]
fn pick_sync_bundle_path(_save: bool, _initial_dir: Option<&Path>) -> Option<PathBuf> {
    None
}

type SyncTaskErr = Box<(SyncStatus, String)>;

fn sync_err(status: SyncStatus, err: String) -> SyncTaskErr {
    Box::new((status, err))
}

fn error_operation_result(status: SyncStatus, error: String) -> SyncOperationResult {
    SyncOperationResult {
        ok: false,
        canceled: false,
        revision: status.revision,
        merged_counts: SyncCounts::default(),
        file_path: None,
        error: Some(error),
        status,
    }
}

fn canceled_operation_result(status: SyncStatus) -> SyncOperationResult {
    SyncOperationResult {
        ok: false,
        canceled: true,
        revision: status.revision,
        merged_counts: SyncCounts::default(),
        file_path: None,
        error: None,
        status,
    }
}

struct ByosSyncJob {
    data_dir: PathBuf,
    storage_arc: Arc<Mutex<StorageManager>>,
    vault_arc: Arc<Mutex<PasswordVault>>,
    vault_write_gen: Arc<AtomicU64>,
    active_ws_id: String,
    proxy_url: Option<String>,
    proxy_is_tor: bool,
    proxy: tao::event_loop::EventLoopProxy<UserEvent>,
    window_id: Option<WindowId>,
    ipc_id: Option<String>,
    require_auto_sync_ready: bool,
}

/// Spawns a background thread to run a BYOS sync cycle. Caller must already hold `SYNC_IN_FLIGHT`.
fn spawn_byos_sync_task(job: ByosSyncJob) {
    std::thread::spawn(move || {
        let _in_flight_guard = SyncInFlightGuard;
        let res = (|| -> Result<Option<SyncOperationResult>, SyncTaskErr> {
            let _io_guard = SYNC_STATE_IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            let mut state = load_sync_state(&job.data_dir);
            update_auto_sync_cache_from_state(&state);
            if job.require_auto_sync_ready && !state.is_auto_sync_ready() {
                return Ok(None);
            }
            emit_sync_status_event(&job.proxy, job.window_id, &state.to_status(true));

            let Some(ref enc_root) = state.encrypted_root_key else {
                return Err(sync_err(
                    state.to_status(false),
                    "Configure a Sync Passphrase or Recovery Secret first".to_string(),
                ));
            };
            let Some(endpoint_url) = state.endpoint_url.clone() else {
                return Err(sync_err(
                    state.to_status(false),
                    "Configure an HTTPS BYOS endpoint URL first".to_string(),
                ));
            };
            let root_key =
                unseal_root_key_dpapi(enc_root).map_err(|e| sync_err(state.to_status(false), e))?;
            let bearer_token = match state.encrypted_bearer_token.as_deref() {
                Some(enc) if !enc.is_empty() => Some(
                    unseal_bearer_token_dpapi(enc)
                        .map_err(|e| sync_err(state.to_status(false), e))?,
                ),
                _ => None,
            };

            let now_ms = sync_now_millis();
            {
                let storage = job.storage_arc.lock().unwrap_or_else(|e| e.into_inner());
                reconcile_local_storage(&mut state, &storage, now_ms);
            }

            let sync_res = sync_with_byos(
                &mut state,
                &root_key,
                &endpoint_url,
                bearer_token.as_deref().map(|s| s.as_str()),
                job.proxy_url.as_deref(),
                job.proxy_is_tor,
                now_ms,
            );

            if let Err(err) = sync_res {
                state.last_error = Some(err.clone());
                let _ = save_sync_state(&job.data_dir, &state);
                let status = state.to_status(false);
                emit_sync_status_event(&job.proxy, job.window_id, &status);
                return Err(sync_err(status, err));
            }

            let collections = state.collections.clone();
            let (counts, post_fp) = {
                let mut storage = job.storage_arc.lock().unwrap_or_else(|e| e.into_inner());
                let counts = storage.apply_synced_snapshot(&state.records, &collections);
                let fp = compute_sync_storage_fingerprint(&storage);
                SYNC_ENGINE_DIRTY.store(true, Ordering::Release);
                emit_applied_collection_events(
                    &job.proxy,
                    job.window_id,
                    &storage,
                    &collections,
                    &job.active_ws_id,
                );
                (counts, fp)
            };
            if collections.open_tabs {
                if let Some(ref synced_tabs) = state.records.open_tabs {
                    queue_synced_open_tabs(synced_tabs.clone());
                }
            }
            if collections.vault && counts.vault > 0 {
                let vault_status =
                    reload_vault_after_sync(&job.data_dir, &job.vault_arc, &job.vault_write_gen);
                let _ = job
                    .proxy
                    .send_event(UserEvent::VaultStatusUpdated(vault_status));
            }
            if let Ok(mut sched) = AUTO_SYNC_SCHEDULER.lock() {
                sched.last_storage_fingerprint = Some(post_fp);
            }
            save_sync_state(&job.data_dir, &state)
                .map_err(|e| sync_err(state.to_status(false), e))?;
            update_auto_sync_cache_from_state(&state);

            let status = state.to_status(false);
            emit_sync_status_event(&job.proxy, job.window_id, &status);
            Ok(Some(SyncOperationResult {
                ok: true,
                canceled: false,
                revision: state.revision,
                merged_counts: counts,
                file_path: None,
                error: None,
                status,
            }))
        })();

        if let Some(ipc_id) = job.ipc_id {
            let payload = match res {
                Ok(Some(ok_res)) => json!(ok_res),
                Ok(None) => json!(canceled_operation_result(
                    SyncLocalState::default().to_status(false)
                )),
                Err(boxed) => {
                    let (status, err) = *boxed;
                    json!(error_operation_result(status, err))
                }
            };
            let _ = job.proxy.send_event(UserEvent::ResolveIpc {
                id: ipc_id,
                ok: true,
                payload,
            });
        }
    });
}

impl BrowserEngine {
    /// Checks for bookmark/settings/reading-list/workspace storage mutations when auto-sync is
    /// configured and marks the debounced auto-sync timer dirty without touching unconfigured profiles.
    pub(super) fn detect_sync_storage_mutations(&self) {
        if self.is_private_window_context()
            || !is_auto_sync_configured_cached(&self.runtime.data_dir)
        {
            return;
        }
        let fp = {
            let storage = self.storage_lock();
            compute_sync_storage_fingerprint(&storage)
        };
        if let Ok(mut sched) = AUTO_SYNC_SCHEDULER.lock() {
            match sched.last_storage_fingerprint {
                None => {
                    sched.last_storage_fingerprint = Some(fp);
                }
                Some(prev) if prev != fp => {
                    sched.last_storage_fingerprint = Some(fp);
                    sched.mark_dirty(Instant::now());
                }
                Some(_) => {}
            }
        }
    }

    /// Evaluates startup (~15s), debounced (~30s), and periodic (600s) auto-sync triggers on
    /// existing maintenance ticks; zero-cost no-op when unconfigured or inside a private window.
    pub(crate) fn maybe_tick_auto_sync(&mut self) {
        if self.session.shutdown_done || self.is_private_window_context() {
            return;
        }
        if !is_auto_sync_configured_cached(&self.runtime.data_dir) {
            return;
        }
        self.detect_sync_storage_mutations();

        let reason = {
            let Ok(mut sched) = AUTO_SYNC_SCHEDULER.lock() else {
                return;
            };
            sched.try_acquire_sync(Instant::now(), true, false, &SYNC_IN_FLIGHT)
        };
        if reason.is_none() {
            return;
        }

        spawn_byos_sync_task(ByosSyncJob {
            data_dir: self.runtime.data_dir.clone(),
            storage_arc: self.runtime.storage.clone(),
            vault_arc: self.runtime.vault.clone(),
            vault_write_gen: self.runtime.vault_write_gen.clone(),
            active_ws_id: self.tab_state.active_workspace_id.clone(),
            proxy_url: self.runtime.active_http_proxy_url(),
            proxy_is_tor: crate::translator::active_proxy_is_tor(),
            proxy: self.proxy.clone(),
            window_id: self.window_id,
            ipc_id: None,
            require_auto_sync_ready: true,
        });
    }

    /// Refreshes in-memory `workspaces`, `shield`, `hibernation`, and synced `open_tabs` after a
    /// background sync thread applies merged collections to `StorageManager`.
    pub(crate) fn refresh_from_sync_if_dirty(&mut self) {
        if !SYNC_ENGINE_DIRTY.swap(false, Ordering::AcqRel) {
            self.detect_sync_storage_mutations();
            return;
        }
        let (stored_ws, settings) = {
            let storage = self.storage_lock();
            (storage.workspaces(), storage.settings())
        };
        let private_ws: Vec<Workspace> = self
            .tab_state
            .workspaces
            .iter()
            .filter(|w| w.is_private)
            .cloned()
            .collect();
        let mut merged_ws = stored_ws;
        for pw in private_ws {
            if !merged_ws.iter().any(|w| w.id == pw.id) {
                merged_ws.push(pw);
            }
        }
        if !merged_ws.is_empty() {
            self.tab_state.workspaces = merged_ws;
            if !self
                .tab_state
                .workspaces
                .iter()
                .any(|w| w.id == self.tab_state.active_workspace_id)
            {
                self.tab_state.active_workspace_id = self.tab_state.workspaces[0].id.clone();
            }
        }
        let cur_shield = self.shield.read().ok().map(|s| s.config().clone());
        if cur_shield.as_ref() != Some(&settings.shield) {
            let blocklist_changed = cur_shield
                .as_ref()
                .is_some_and(|cur| Self::shield_blocklist_changed(cur, &settings.shield));
            if blocklist_changed {
                let disabled_changed = cur_shield.as_ref().is_some_and(|cur| {
                    cur.disabled_filter_lists != settings.shield.disabled_filter_lists
                });
                crate::webview2_hooks::resource_filter::set_shield_enabled_hint(
                    settings.shield.enabled,
                );
                self.spawn_shield_rebuild_off_thread(
                    settings.shield.clone(),
                    disabled_changed,
                    None,
                );
            } else if let Ok(mut sh) = self.shield.write() {
                sh.update_config(settings.shield.clone());
                crate::webview2_hooks::resource_filter::set_shield_enabled_hint(
                    settings.shield.enabled,
                );
            }
        }
        self.hibernation_lock().update_policy(settings.eco.clone());
        self.security
            .block_heavy_media
            .store(settings.eco.block_heavy_media, Ordering::Relaxed);

        let pending_tabs = SYNCED_OPEN_TABS_PENDING
            .lock()
            .ok()
            .and_then(|mut g| g.take());
        if let Some(synced_tabs) = pending_tabs {
            if !self.is_private_window_context() {
                let default_ws = self
                    .tab_state
                    .workspaces
                    .iter()
                    .find(|w| !w.is_private)
                    .map(|w| w.id.clone())
                    .unwrap_or_else(|| self.tab_state.active_workspace_id.clone());
                let added = merge_synced_open_tabs_into_tabs(
                    &mut self.tabs,
                    &synced_tabs,
                    &self.tab_state.workspaces,
                    &default_ws,
                    &settings.shield.forgetful_domains,
                );
                if added > 0 {
                    self.emit_tabs_now();
                    self.persist_session();
                }
            }
        }
    }

    pub(super) fn handle_ipc_sync_deferred(&mut self, msg: &IpcMessage) -> Option<IpcReply> {
        match msg.channel.as_str() {
            "sync:setup-key" => {
                let (mut secret_input, is_recovery_flag) = parse_setup_key_args(&msg.args);
                let data_dir = self.runtime.data_dir.clone();
                let proxy = self.proxy.clone();
                let window_id = self.window_id;
                let ipc_id = msg.id.clone();

                std::thread::spawn(move || {
                    let res = (|| -> Result<SyncSetupResult, SyncTaskErr> {
                        let _io_guard =
                            SYNC_STATE_IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                        let mut state = load_sync_state(&data_dir);

                        let (normalized_secret, generated_recovery) = if is_recovery_flag
                            && secret_input.trim().is_empty()
                        {
                            zeroize_sync_string(&mut secret_input);
                            let gen = generate_recovery_secret();
                            let s = gen.to_string();
                            (gen, Some(s))
                        } else {
                            let norm_res = normalize_sync_secret(&secret_input, is_recovery_flag);
                            zeroize_sync_string(&mut secret_input);
                            let norm = norm_res.map_err(|e| sync_err(state.to_status(false), e))?;
                            (norm, None)
                        };

                        let (kdf, root_key, namespace_id) =
                            derive_deterministic_pairing_material(&normalized_secret)
                                .map_err(|e| sync_err(state.to_status(false), e))?;
                        let sealed_root = seal_root_key_dpapi(&root_key)
                            .map_err(|e| sync_err(state.to_status(false), e))?;

                        state.kdf = Some(kdf);
                        state.namespace_id = Some(namespace_id);
                        state.encrypted_root_key = Some(sealed_root);
                        state.remote_etag = None;
                        state.last_remote_revision = 0;
                        state.last_error = None;
                        save_sync_state(&data_dir, &state)
                            .map_err(|e| sync_err(state.to_status(false), e))?;
                        update_auto_sync_cache_from_state(&state);

                        let status = state.to_status(false);
                        emit_sync_status_event(&proxy, window_id, &status);
                        Ok(SyncSetupResult {
                            ok: true,
                            status,
                            recovery_secret: generated_recovery,
                            error: None,
                        })
                    })();

                    let payload = match res {
                        Ok(ok_res) => json!(ok_res),
                        Err(boxed) => {
                            let (status, err) = *boxed;
                            json!(SyncSetupResult {
                                ok: false,
                                status,
                                recovery_secret: None,
                                error: Some(err),
                            })
                        }
                    };
                    let _ = proxy.send_event(UserEvent::ResolveIpc {
                        id: ipc_id,
                        ok: true,
                        payload,
                    });
                });
                Some(IpcReply::Deferred)
            }
            "sync:export-bundle" => {
                if !self.is_private_window_context() {
                    self.persist_session_now();
                }
                let (raw_path, mut passphrase) = parse_bundle_args(&msg.args);
                let data_dir = self.runtime.data_dir.clone();
                let storage_arc = self.runtime.storage.clone();
                let proxy = self.proxy.clone();
                let window_id = self.window_id;
                let ipc_id = msg.id.clone();

                std::thread::spawn(move || {
                    let chosen_path = if raw_path.is_empty() {
                        pick_sync_bundle_path(true, dirs::document_dir().as_deref())
                    } else {
                        Some(PathBuf::from(&raw_path))
                    };

                    let Some(target_path) = chosen_path else {
                        let status = {
                            let _g = SYNC_STATE_IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                            load_sync_state(&data_dir).to_status(false)
                        };
                        if let Some(ref mut p) = passphrase {
                            zeroize_sync_string(p);
                        }
                        let _ = proxy.send_event(UserEvent::ResolveIpc {
                            id: ipc_id,
                            ok: true,
                            payload: json!(canceled_operation_result(status)),
                        });
                        return;
                    };

                    let res = (|| -> Result<SyncOperationResult, SyncTaskErr> {
                        let _io_guard =
                            SYNC_STATE_IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                        let mut state = load_sync_state(&data_dir);
                        let now_ms = sync_now_millis();
                        {
                            let storage = storage_arc.lock().unwrap_or_else(|e| e.into_inner());
                            reconcile_local_storage(&mut state, &storage, now_ms);
                        }
                        let filtered =
                            filter_snapshot_by_collections(&state.records, &state.collections);
                        let counts = count_active_records(&filtered);
                        let next_rev = state.revision + 1;

                        let env = if let Some(ref pass) = passphrase {
                            let is_rec = looks_like_recovery_secret(pass);
                            seal_snapshot_with_passphrase(
                                &filtered,
                                pass,
                                is_rec,
                                &state.device_id,
                                next_rev,
                                now_ms,
                            )
                            .map_err(|e| sync_err(state.to_status(false), e))?
                        } else {
                            let (Some(enc_root), Some(kdf)) =
                                (&state.encrypted_root_key, &state.kdf)
                            else {
                                return Err(sync_err(
                                    state.to_status(false),
                                    "Sync key is not configured. Set a Sync Passphrase or provide an export passphrase.".to_string(),
                                ));
                            };
                            let root_key = unseal_root_key_dpapi(enc_root)
                                .map_err(|e| sync_err(state.to_status(false), e))?;
                            seal_snapshot_with_root_key(
                                &filtered,
                                &root_key,
                                kdf.clone(),
                                &state.device_id,
                                next_rev,
                                now_ms,
                            )
                            .map_err(|e| sync_err(state.to_status(false), e))?
                        };

                        write_sync_bundle_atomic(&target_path, &env)
                            .map_err(|e| sync_err(state.to_status(false), e))?;

                        state.revision = next_rev;
                        state.last_sync_at = Some(now_ms);
                        state.last_error = None;
                        save_sync_state(&data_dir, &state)
                            .map_err(|e| sync_err(state.to_status(false), e))?;

                        let status = state.to_status(false);
                        emit_sync_status_event(&proxy, window_id, &status);
                        Ok(SyncOperationResult {
                            ok: true,
                            canceled: false,
                            revision: next_rev,
                            merged_counts: counts,
                            file_path: Some(target_path.to_string_lossy().into_owned()),
                            error: None,
                            status,
                        })
                    })();

                    if let Some(ref mut p) = passphrase {
                        zeroize_sync_string(p);
                    }
                    let payload = match res {
                        Ok(ok_res) => json!(ok_res),
                        Err(boxed) => {
                            let (status, err) = *boxed;
                            json!(error_operation_result(status, err))
                        }
                    };
                    let _ = proxy.send_event(UserEvent::ResolveIpc {
                        id: ipc_id,
                        ok: true,
                        payload,
                    });
                });
                Some(IpcReply::Deferred)
            }
            "sync:import-bundle" => {
                let (raw_path, mut passphrase) = parse_bundle_args(&msg.args);
                let data_dir = self.runtime.data_dir.clone();
                let storage_arc = self.runtime.storage.clone();
                let vault_arc = self.runtime.vault.clone();
                let vault_write_gen = self.runtime.vault_write_gen.clone();
                let active_ws_id = self.tab_state.active_workspace_id.clone();
                let proxy = self.proxy.clone();
                let window_id = self.window_id;
                let ipc_id = msg.id.clone();

                std::thread::spawn(move || {
                    let chosen_path = if raw_path.is_empty() {
                        pick_sync_bundle_path(false, dirs::document_dir().as_deref())
                    } else {
                        Some(PathBuf::from(&raw_path))
                    };

                    let Some(target_path) = chosen_path else {
                        let status = {
                            let _g = SYNC_STATE_IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                            load_sync_state(&data_dir).to_status(false)
                        };
                        if let Some(ref mut p) = passphrase {
                            zeroize_sync_string(p);
                        }
                        let _ = proxy.send_event(UserEvent::ResolveIpc {
                            id: ipc_id,
                            ok: true,
                            payload: json!(canceled_operation_result(status)),
                        });
                        return;
                    };

                    let res = (|| -> Result<SyncOperationResult, SyncTaskErr> {
                        let _io_guard =
                            SYNC_STATE_IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                        let mut state = load_sync_state(&data_dir);
                        let env = read_sync_bundle_file(&target_path)
                            .map_err(|e| sync_err(state.to_status(false), e))?;

                        let remote_snap = if let Some(ref pass) = passphrase {
                            let is_rec = looks_like_recovery_secret(pass);
                            open_envelope_with_passphrase(&env, pass, is_rec)
                                .map_err(|e| sync_err(state.to_status(false), e))?
                        } else if let (Some(ref enc_root), Some(ref local_ns)) =
                            (&state.encrypted_root_key, &state.namespace_id)
                        {
                            if local_ns != &env.namespace_id {
                                return Err(sync_err(
                                    state.to_status(false),
                                    "Bundle uses a different sync salt/key; provide its passphrase or recovery secret.".to_string(),
                                ));
                            }
                            let root_key = unseal_root_key_dpapi(enc_root)
                                .map_err(|e| sync_err(state.to_status(false), e))?;
                            let opened = open_envelope_with_root_key(&env, &root_key)
                                .map_err(|e| sync_err(state.to_status(false), e))?;
                            if state.kdf.as_ref() != Some(&env.kdf) {
                                state.kdf = Some(env.kdf.clone());
                            }
                            opened
                        } else {
                            return Err(sync_err(
                                state.to_status(false),
                                "Sync key is not configured; provide the bundle's passphrase or recovery secret.".to_string(),
                            ));
                        };

                        let now_ms = sync_now_millis();
                        let collections = state.collections.clone();
                        let counts = {
                            let mut storage = storage_arc.lock().unwrap_or_else(|e| e.into_inner());
                            reconcile_local_storage(&mut state, &storage, now_ms);
                            state.records = merge_snapshots(&state.records, &remote_snap);
                            prune_expired_tombstones(&mut state.records, now_ms);
                            let counts =
                                storage.apply_synced_snapshot(&state.records, &collections);
                            SYNC_ENGINE_DIRTY.store(true, Ordering::Release);
                            emit_applied_collection_events(
                                &proxy,
                                window_id,
                                &storage,
                                &collections,
                                &active_ws_id,
                            );
                            counts
                        };
                        if collections.open_tabs {
                            if let Some(ref synced_tabs) = state.records.open_tabs {
                                queue_synced_open_tabs(synced_tabs.clone());
                            }
                        }
                        if collections.vault && counts.vault > 0 {
                            let vault_status =
                                reload_vault_after_sync(&data_dir, &vault_arc, &vault_write_gen);
                            let _ = proxy.send_event(UserEvent::VaultStatusUpdated(vault_status));
                        }

                        state.revision = state.revision.max(env.revision) + 1;
                        state.last_sync_at = Some(now_ms);
                        state.last_error = None;
                        save_sync_state(&data_dir, &state)
                            .map_err(|e| sync_err(state.to_status(false), e))?;

                        let status = state.to_status(false);
                        emit_sync_status_event(&proxy, window_id, &status);
                        Ok(SyncOperationResult {
                            ok: true,
                            canceled: false,
                            revision: state.revision,
                            merged_counts: counts,
                            file_path: Some(target_path.to_string_lossy().into_owned()),
                            error: None,
                            status,
                        })
                    })();

                    if let Some(ref mut p) = passphrase {
                        zeroize_sync_string(p);
                    }
                    let payload = match res {
                        Ok(ok_res) => json!(ok_res),
                        Err(boxed) => {
                            let (status, err) = *boxed;
                            json!(error_operation_result(status, err))
                        }
                    };
                    let _ = proxy.send_event(UserEvent::ResolveIpc {
                        id: ipc_id,
                        ok: true,
                        payload,
                    });
                });
                Some(IpcReply::Deferred)
            }
            "sync:run-now" => {
                if !self.is_private_window_context() {
                    self.persist_session_now();
                }
                if SYNC_IN_FLIGHT
                    .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                    .is_err()
                {
                    let status = {
                        let _g = SYNC_STATE_IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                        load_sync_state(&self.runtime.data_dir).to_status(true)
                    };
                    return Some(IpcReply::Immediate(
                        msg.id.clone(),
                        true,
                        json!(error_operation_result(
                            status,
                            "Sync is already in progress".to_string()
                        )),
                    ));
                }

                if let Ok(mut sched) = AUTO_SYNC_SCHEDULER.lock() {
                    sched.note_manual_sync(Instant::now());
                }

                spawn_byos_sync_task(ByosSyncJob {
                    data_dir: self.runtime.data_dir.clone(),
                    storage_arc: self.runtime.storage.clone(),
                    vault_arc: self.runtime.vault.clone(),
                    vault_write_gen: self.runtime.vault_write_gen.clone(),
                    active_ws_id: self.tab_state.active_workspace_id.clone(),
                    proxy_url: self.runtime.active_http_proxy_url(),
                    proxy_is_tor: crate::translator::active_proxy_is_tor(),
                    proxy: self.proxy.clone(),
                    window_id: self.window_id,
                    ipc_id: Some(msg.id.clone()),
                    require_auto_sync_ready: false,
                });
                Some(IpcReply::Deferred)
            }
            "sync:byoc-pick-folder" => {
                let initial_dir = msg
                    .args
                    .first()
                    .and_then(|v| {
                        v.get("initialDir")
                            .and_then(|d| d.as_str())
                            .or_else(|| v.as_str())
                    })
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(String::from)
                    .or_else(|| {
                        let cfg = load_sync_tier_config(&self.runtime.data_dir);
                        cfg.byoc_path.or_else(|| {
                            resolve_byoc_provider_hint(cfg.byoc_provider.as_deref())
                                .map(|p| p.to_string_lossy().into_owned())
                        })
                    });
                let data_dir = self.runtime.data_dir.clone();
                let proxy = self.proxy.clone();
                let window_id = self.window_id;
                let ipc_id = msg.id.clone();

                std::thread::spawn(move || {
                    let picked = crate::webview2_hooks::pick_folder_dialog_with_owner(
                        initial_dir.as_deref(),
                        None,
                    );
                    let payload = match picked {
                        Some(path) if !path.trim().is_empty() => {
                            let clean = path.trim().to_string();
                            {
                                let _io_guard =
                                    SYNC_STATE_IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                                let mut cfg = load_sync_tier_config(&data_dir);
                                if cfg.tier.is_empty() {
                                    cfg.tier = "tier2-byoc".to_string();
                                }
                                cfg.byoc_path = Some(clean.clone());
                                let _ = save_sync_tier_config(&data_dir, &cfg);
                                let status = load_sync_state(&data_dir)
                                    .to_status(SYNC_IN_FLIGHT.load(Ordering::Acquire));
                                emit_sync_status_event_enriched(
                                    &proxy, window_id, &data_dir, &status,
                                );
                            }
                            json!({ "canceled": false, "path": clean })
                        }
                        _ => json!({ "canceled": true }),
                    };
                    let _ = proxy.send_event(UserEvent::ResolveIpc {
                        id: ipc_id,
                        ok: true,
                        payload,
                    });
                });
                Some(IpcReply::Deferred)
            }
            "sync:byoc-sync-now" => {
                let folder_override = msg
                    .args
                    .first()
                    .and_then(|v| {
                        v.get("folderPath")
                            .and_then(|s| s.as_str())
                            .or_else(|| v.get("byocPath").and_then(|s| s.as_str()))
                            .or_else(|| v.get("path").and_then(|s| s.as_str()))
                            .or_else(|| v.as_str())
                    })
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(String::from);

                if SYNC_IN_FLIGHT
                    .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                    .is_err()
                {
                    let status = {
                        let _g = SYNC_STATE_IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                        load_sync_state(&self.runtime.data_dir).to_status(true)
                    };
                    return Some(IpcReply::Immediate(
                        msg.id.clone(),
                        true,
                        json!(error_operation_result(
                            status,
                            "Sync is already in progress".to_string()
                        )),
                    ));
                }

                let data_dir = self.runtime.data_dir.clone();
                let storage_arc = self.runtime.storage.clone();
                let proxy = self.proxy.clone();
                let window_id = self.window_id;
                let ipc_id = msg.id.clone();

                std::thread::spawn(move || {
                    let _in_flight = SyncInFlightGuard;
                    let start_status = load_sync_state(&data_dir).to_status(true);
                    emit_sync_status_event_enriched(&proxy, window_id, &data_dir, &start_status);

                    let payload = match run_byoc_folder_sync_core(
                        &data_dir,
                        &storage_arc,
                        folder_override.as_deref(),
                    ) {
                        Ok(outcome) => {
                            emit_sync_status_event_enriched(
                                &proxy,
                                window_id,
                                &data_dir,
                                &outcome.status,
                            );
                            json!({
                                "ok": true,
                                "canceled": false,
                                "revision": outcome.revision,
                                "mergedCounts": outcome.merged_counts,
                                "filePath": outcome.folder_path,
                                "deltasPulled": outcome.report.deltas_pulled,
                                "deltaPushed": outcome.report.delta_pushed,
                                "checkpointApplied": outcome.report.checkpoint_applied,
                                "error": Value::Null,
                                "status": outcome.enriched_status,
                            })
                        }
                        Err(boxed) => {
                            let (status, err) = *boxed;
                            emit_sync_status_event_enriched(&proxy, window_id, &data_dir, &status);
                            let mut err_val = json!(error_operation_result(status, err));
                            if let Some(obj) = err_val.as_object_mut() {
                                let enriched = enrich_sync_status_json(
                                    &data_dir,
                                    &load_sync_state(&data_dir).to_status(false),
                                );
                                obj.insert("status".to_string(), enriched);
                            }
                            err_val
                        }
                    };
                    let _ = proxy.send_event(UserEvent::ResolveIpc {
                        id: ipc_id,
                        ok: true,
                        payload,
                    });
                });
                Some(IpcReply::Deferred)
            }
            _ => None,
        }
    }

    pub(super) fn handle_ipc_sync(
        &mut self,
        channel: &str,
        args: &[Value],
    ) -> Option<Result<Value, String>> {
        let res = match channel {
            "sync:get-status" => {
                let _io_guard = SYNC_STATE_IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                let state = load_sync_state(&self.runtime.data_dir);
                let status = state.to_status(SYNC_IN_FLIGHT.load(Ordering::Acquire));
                Ok(enrich_sync_status_json(&self.runtime.data_dir, &status))
            }
            "sync:configure" => (|| -> Result<Value, String> {
                let patch: SyncConfigPatch = match args.first() {
                    None | Some(Value::Null) => SyncConfigPatch::default(),
                    Some(v) => serde_json::from_value(v.clone())
                        .map_err(|e| format!("Invalid SyncConfigPatch payload: {e}"))?,
                };

                let _io_guard = SYNC_STATE_IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                let mut state = load_sync_state(&self.runtime.data_dir);

                if let Some(cols) = patch.collections {
                    if let Some(b) = cols.bookmarks {
                        state.collections.bookmarks = b;
                    }
                    if let Some(s) = cols.settings {
                        state.collections.settings = s;
                    }
                    if let Some(w) = cols.workspaces {
                        state.collections.workspaces = w;
                    }
                    if let Some(r) = cols.reading_list {
                        state.collections.reading_list = r;
                    }
                    if let Some(h) = cols.history {
                        state.collections.history = h;
                    }
                    if let Some(t) = cols.open_tabs {
                        state.collections.open_tabs = t;
                    }
                    if let Some(v) = cols.vault {
                        state.collections.vault = v;
                    }
                }

                if let Some(ep_val) = patch.endpoint_url {
                    match ep_val {
                        Value::Null => {
                            state.endpoint_url = None;
                            state.remote_etag = None;
                            state.last_remote_revision = 0;
                        }
                        Value::String(raw) => {
                            let trimmed = raw.trim();
                            if trimmed.is_empty() {
                                state.endpoint_url = None;
                                state.remote_etag = None;
                                state.last_remote_revision = 0;
                            } else {
                                let (_, normalized, _) = validate_sync_endpoint_syntax(trimmed)?;
                                if state.endpoint_url.as_deref() != Some(normalized.as_str()) {
                                    state.remote_etag = None;
                                    state.last_remote_revision = 0;
                                }
                                state.endpoint_url = Some(normalized);
                            }
                        }
                        _ => return Err("endpointUrl must be a string or null".to_string()),
                    }
                }

                if let Some(enabled) = patch.auto_sync_enabled {
                    state.auto_sync_enabled = enabled;
                }

                if let Some(tok_val) = patch.bearer_token {
                    match tok_val {
                        Value::Null => {
                            state.encrypted_bearer_token = None;
                        }
                        Value::String(mut raw) => {
                            let trimmed = raw.trim();
                            if trimmed.is_empty() {
                                state.encrypted_bearer_token = None;
                            } else {
                                let sealed = seal_bearer_token_dpapi(trimmed)?;
                                state.encrypted_bearer_token = Some(sealed);
                            }
                            zeroize_sync_string(&mut raw);
                        }
                        _ => return Err("bearerToken must be a string or null".to_string()),
                    }
                }

                state.last_error = None;
                save_sync_state(&self.runtime.data_dir, &state)?;
                update_auto_sync_cache_from_state(&state);
                let status = state.to_status(SYNC_IN_FLIGHT.load(Ordering::Acquire));
                self.emit("event:sync-status-updated", json!(&status));
                Ok(json!(status))
            })(),
            "sync:disconnect" => (|| -> Result<Value, String> {
                let wipe_local = args
                    .first()
                    .and_then(|v| v.as_bool())
                    .or_else(|| {
                        args.first()
                            .and_then(|v| v.get("wipeLocalState"))
                            .and_then(|v| v.as_bool())
                    })
                    .unwrap_or(false);

                let _io_guard = SYNC_STATE_IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                let status = if wipe_local {
                    wipe_sync_state_file(&self.runtime.data_dir);
                    set_auto_sync_configured_cache(false);
                    if let Ok(mut sched) = AUTO_SYNC_SCHEDULER.lock() {
                        sched.reset_runtime_state(Instant::now());
                    }
                    SyncLocalState::default().to_status(false)
                } else {
                    let mut state = load_sync_state(&self.runtime.data_dir);
                    state.encrypted_root_key = None;
                    state.encrypted_bearer_token = None;
                    state.endpoint_url = None;
                    state.kdf = None;
                    state.namespace_id = None;
                    state.remote_etag = None;
                    state.last_remote_revision = 0;
                    state.auto_sync_enabled = true;
                    state.last_sync_at = None;
                    state.last_error = None;
                    state.revision = 0;
                    save_sync_state(&self.runtime.data_dir, &state)?;
                    set_auto_sync_configured_cache(false);
                    if let Ok(mut sched) = AUTO_SYNC_SCHEDULER.lock() {
                        sched.reset_runtime_state(Instant::now());
                    }
                    state.to_status(false)
                };
                self.emit("event:sync-status-updated", json!(&status));
                Ok(json!(status))
            })(),
            "sync:create-pairing" => {
                let code = aether_core::sync::generate_pairing_code();
                let salt = aether_core::sync::derive_deterministic_sync_salt(&code);
                let salt_hex: String = salt.iter().map(|b| format!("{b:02x}")).collect();
                Ok(json!({
                    "ok": true,
                    "pairingCode": code,
                    "saltFingerprint": &salt_hex[..16],
                }))
            }
            "sync:join-pairing" => self.handle_sync_join_pairing(args),
            "sync:set-tier" => self.handle_sync_set_tier(args),
            _ => return None,
        };
        Some(res)
    }

    fn handle_sync_join_pairing(&mut self, args: &[Value]) -> Result<Value, String> {
        let raw = args
            .first()
            .and_then(|v| {
                v.as_str()
                    .or_else(|| v.get("code").and_then(|c| c.as_str()))
            })
            .unwrap_or("");
        let normalized = aether_core::sync::validate_pairing_code(raw)?;
        let salt = aether_core::sync::derive_deterministic_sync_salt(&normalized);
        let salt_hex: String = salt.iter().map(|b| format!("{b:02x}")).collect();
        let _io_guard = SYNC_STATE_IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut state = load_sync_state(&self.runtime.data_dir);
        if state.kdf.is_none() {
            state.kdf = Some(aether_core::sync::SyncKdfMeta {
                algorithm: "pairing-v2".to_string(),
                salt: salt_hex.clone(),
                log_n: 15,
                r: 8,
                p: 1,
                key_len: 32,
            });
        }
        state.last_error = None;
        save_sync_state(&self.runtime.data_dir, &state)?;
        let status = state.to_status(SYNC_IN_FLIGHT.load(Ordering::Acquire));
        self.emit("event:sync-status-updated", json!(&status));
        Ok(json!({
            "ok": true,
            "normalizedCode": normalized,
            "saltFingerprint": &salt_hex[..16],
            "status": status,
        }))
    }

    fn handle_sync_set_tier(&self, args: &[Value]) -> Result<Value, String> {
        let obj = args.first().and_then(|v| v.as_object());
        let tier = args
            .first()
            .and_then(|v| {
                v.as_str()
                    .or_else(|| v.get("tier").and_then(|t| t.as_str()))
            })
            .map(str::trim)
            .filter(|s| matches!(*s, "tier1-spake2" | "tier2-byoc" | "tier3-byos"))
            .ok_or_else(|| {
                "Invalid sync tier: expected tier1-spake2, tier2-byoc, or tier3-byos".to_string()
            })?;
        let byoc_provider = obj
            .and_then(|o| o.get("byocProvider").and_then(|v| v.as_str()))
            .map(String::from);
        let byoc_path_arg = obj
            .and_then(|o| o.get("byocPath").and_then(|v| v.as_str()))
            .map(str::trim)
            .map(String::from);
        let mut cfg = load_sync_tier_config(&self.runtime.data_dir);
        cfg.tier = tier.to_string();
        if byoc_provider.is_some() {
            cfg.byoc_provider = byoc_provider.clone();
        }
        if let Some(p) = byoc_path_arg {
            cfg.byoc_path = if p.is_empty() { None } else { Some(p) };
        }
        save_sync_tier_config(&self.runtime.data_dir, &cfg)?;
        let status = load_sync_state(&self.runtime.data_dir)
            .to_status(SYNC_IN_FLIGHT.load(Ordering::Acquire));
        self.emit(
            "event:sync-status-updated",
            enrich_sync_status_json(&self.runtime.data_dir, &status),
        );
        Ok(json!({
            "ok": true,
            "tier": cfg.tier,
            "byocProvider": cfg.byoc_provider,
            "byocPath": cfg.byoc_path,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_sync_scheduler_gates_unconfigured_and_private_windows_as_noop() {
        let t0 = Instant::now();
        let mut sched = AutoSyncScheduler::new(t0);
        let in_flight = AtomicBool::new(false);

        // Unconfigured -> no-op at startup delay, debounce, and periodic intervals
        sched.mark_dirty(t0 + Duration::from_secs(1));
        assert_eq!(
            sched.try_acquire_sync(t0 + Duration::from_secs(20), false, false, &in_flight),
            None
        );
        assert!(!in_flight.load(Ordering::Acquire));
        assert_eq!(
            sched.try_acquire_sync(t0 + Duration::from_secs(700), false, false, &in_flight),
            None
        );
        assert!(!in_flight.load(Ordering::Acquire));

        // Private window -> no-op even when configured and past startup/debounce/periodic timers
        sched.mark_dirty(t0 + Duration::from_secs(5));
        assert_eq!(
            sched.try_acquire_sync(t0 + Duration::from_secs(40), true, true, &in_flight),
            None
        );
        assert!(!in_flight.load(Ordering::Acquire));
        // Dirty flag is preserved until a non-private window ticks
        assert!(sched.dirty_last_mutation.is_some());
    }

    #[test]
    fn auto_sync_scheduler_initial_debounce_and_periodic_windows() {
        let t0 = Instant::now();
        let mut sched = AutoSyncScheduler::new(t0);
        let in_flight = AtomicBool::new(false);

        // Before 15s startup delay -> no-op
        assert_eq!(
            sched.try_acquire_sync(t0 + Duration::from_secs(14), true, false, &in_flight),
            None
        );

        // At 15s -> triggers initial check
        assert_eq!(
            sched.try_acquire_sync(t0 + AUTO_SYNC_STARTUP_DELAY, true, false, &in_flight),
            Some(AutoSyncReason::StartupInitial)
        );
        assert!(in_flight.swap(false, Ordering::AcqRel));

        // Immediately afterwards -> no-op
        assert_eq!(
            sched.try_acquire_sync(t0 + Duration::from_secs(16), true, false, &in_flight),
            None
        );

        // Trailing debounce window (~30s after last mutation)
        sched.mark_dirty(t0 + Duration::from_secs(20));
        assert_eq!(
            sched.try_acquire_sync(t0 + Duration::from_secs(49), true, false, &in_flight),
            None
        );
        // Second mutation pushes debounce window out
        sched.mark_dirty(t0 + Duration::from_secs(40));
        assert_eq!(
            sched.try_acquire_sync(t0 + Duration::from_secs(69), true, false, &in_flight),
            None
        );
        assert_eq!(
            sched.try_acquire_sync(t0 + Duration::from_secs(70), true, false, &in_flight),
            Some(AutoSyncReason::DebouncedMutation)
        );
        assert!(in_flight.swap(false, Ordering::AcqRel));

        // Periodic tick every 600s since last sync attempt (t0 + 70s)
        assert_eq!(
            sched.try_acquire_sync(t0 + Duration::from_secs(669), true, false, &in_flight),
            None
        );
        assert_eq!(
            sched.try_acquire_sync(t0 + Duration::from_secs(670), true, false, &in_flight),
            Some(AutoSyncReason::Periodic)
        );
        assert!(in_flight.swap(false, Ordering::AcqRel));
    }

    #[test]
    fn auto_sync_scheduler_single_flight_guard_prevents_overlap() {
        let t0 = Instant::now();
        let mut sched = AutoSyncScheduler::new(t0);
        let in_flight = AtomicBool::new(true);

        // While another sync is already in flight, scheduler must not trigger
        assert_eq!(
            sched.try_acquire_sync(t0 + Duration::from_secs(20), true, false, &in_flight),
            None
        );
        assert!(!sched.initial_check_done);

        // Once the in-flight sync finishes, scheduler acquires the single-flight flag
        in_flight.store(false, Ordering::Release);
        assert_eq!(
            sched.try_acquire_sync(t0 + Duration::from_secs(20), true, false, &in_flight),
            Some(AutoSyncReason::StartupInitial)
        );
        assert!(in_flight.load(Ordering::Acquire));

        // A concurrent tick while still true is blocked
        sched.mark_dirty(t0 + Duration::from_secs(20));
        assert_eq!(
            sched.try_acquire_sync(t0 + Duration::from_secs(60), true, false, &in_flight),
            None
        );
    }

    #[test]
    fn deterministic_pairing_material_matches_across_devices_for_passphrase_and_recovery() {
        let pass = "multi-device-passphrase-2026";
        let (kdf1, rk1, ns1) = derive_deterministic_pairing_material(pass).unwrap();
        let (kdf2, rk2, ns2) = derive_deterministic_pairing_material(pass).unwrap();
        assert_eq!(kdf1, kdf2);
        assert_eq!(ns1, ns2);
        assert_eq!(*rk1, *rk2);

        let rec = generate_recovery_secret();
        let norm1 = normalize_sync_secret(&rec, true).unwrap();
        let rec_lower = rec.replace('-', "").to_ascii_lowercase();
        let norm2 = normalize_sync_secret(&rec_lower, true).unwrap();
        let (rkdf1, rkey1, rns1) = derive_deterministic_pairing_material(&norm1).unwrap();
        let (rkdf2, rkey2, rns2) = derive_deterministic_pairing_material(&norm2).unwrap();
        assert_eq!(rkdf1, rkdf2);
        assert_eq!(rns1, rns2);
        assert_eq!(*rkey1, *rkey2);
    }

    #[test]
    fn sync_collections_patch_supports_optional_history_open_tabs_and_vault() {
        let patch: SyncConfigPatch = serde_json::from_value(json!({
            "collections": {
                "bookmarks": true,
                "history": true,
                "openTabs": true,
                "vault": true
            }
        }))
        .unwrap();
        let cols = patch.collections.unwrap();
        assert_eq!(cols.bookmarks, Some(true));
        assert_eq!(cols.history, Some(true));
        assert_eq!(cols.open_tabs, Some(true));
        assert_eq!(cols.vault, Some(true));
    }

    #[test]
    fn merge_synced_open_tabs_adds_hibernated_safe_tabs_only() {
        let workspaces = aether_core::models::default_workspaces();
        let mut tabs = vec![Tab {
            id: "existing-1".into(),
            url: "https://already.example/".into(),
            title: "Existing".into(),
            favicon: String::new(),
            workspace_id: "ws-default".into(),
            group_id: None,
            island_id: None,
            is_pinned: false,
            is_private: false,
            is_loading: false,
            is_audible: false,
            is_muted: false,
            is_pip: false,
            is_hibernated: false,
            is_suspended: false,
            media_paused: false,
            can_go_back: false,
            can_go_forward: false,
            zoom_factor: 1.0,
            last_active_at: 0,
            memory_kb: 0,
            cpu_percent: 0.0,
            blocked_count: None,
            parent_tab_id: None,
            scroll_y: None,
            thumbnail_url: None,
            pin_tier: "none".into(),
            essential_container_id: None,
            folder_id: None,
            last_touched_at: 0,
        }];
        let synced = vec![
            SavedTab {
                id: "dup-url".into(),
                url: "https://already.example/".into(),
                title: "Dup".into(),
                favicon: String::new(),
                is_pinned: false,
                is_muted: false,
                group_id: None,
                workspace_id: "ws-default".into(),
                zoom_factor: 1.0,
                scroll_y: None,
                island_id: None,
            },
            SavedTab {
                id: "priv-1".into(),
                url: "https://secret.example/".into(),
                title: "Priv".into(),
                favicon: String::new(),
                is_pinned: false,
                is_muted: false,
                group_id: None,
                workspace_id: "private:ephemeral".into(),
                zoom_factor: 1.0,
                scroll_y: None,
                island_id: None,
            },
            SavedTab {
                id: "xss-1".into(),
                url: "javascript:alert(1)".into(),
                title: "Bad".into(),
                favicon: String::new(),
                is_pinned: false,
                is_muted: false,
                group_id: None,
                workspace_id: "ws-default".into(),
                zoom_factor: 1.0,
                scroll_y: None,
                island_id: None,
            },
            SavedTab {
                id: "remote-1".into(),
                url: "https://docs.rs/".into(),
                title: "Docs".into(),
                favicon: String::new(),
                is_pinned: true,
                is_muted: true,
                group_id: None,
                workspace_id: "ws-default".into(),
                zoom_factor: 1.25,
                scroll_y: Some(120),
                island_id: None,
            },
        ];
        let added = merge_synced_open_tabs_into_tabs(
            &mut tabs,
            &synced,
            &workspaces,
            "ws-default",
            &["bank.example".to_string()],
        );
        assert_eq!(added, 1);
        assert_eq!(tabs.len(), 2);
        assert!(tabs[1].is_hibernated);
        assert_eq!(tabs[1].url, "https://docs.rs/");
        assert!(tabs[1].is_pinned);
        assert!(tabs[1].is_muted);
    }

    #[test]
    fn reload_vault_after_sync_locks_and_reloads_encrypted_vault_envelope() {
        let dir = std::env::temp_dir().join(format!("aether-sync-vault-reload-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let remote_dir =
            std::env::temp_dir().join(format!("aether-sync-vault-remote-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&remote_dir).unwrap();

        let mut remote_vault = PasswordVault::new(remote_dir.clone());
        assert!(remote_vault.setup("remote-master-pw-123").unwrap());
        remote_vault
            .save(aether_core::models::VaultEntry {
                id: "e1".into(),
                title: "Synced Login".into(),
                origin: "https://synced.example".into(),
                username: "alice".into(),
                password: "synced-secret-password".into(),
                notes: None,
                created_at: 100,
                updated_at: 200,
                last_used_at: None,
                totp_secret: None,
                password_updated_at: 200,
            })
            .unwrap();
        let raw_envelope = std::fs::read_to_string(remote_dir.join("vault.enc.json")).unwrap();
        assert!(!raw_envelope.contains("synced-secret-password"));

        let mut local_storage = StorageManager::new(dir.clone());
        let local_vault = Arc::new(Mutex::new(PasswordVault::new(dir.clone())));
        let write_gen = Arc::new(AtomicU64::new(0));

        let snap = aether_core::sync::SyncSnapshot {
            vault_envelope_json: Some(raw_envelope),
            ..Default::default()
        };
        let cols = SyncCollectionsConfig {
            vault: true,
            ..Default::default()
        };
        let counts = local_storage.apply_synced_snapshot(&snap, &cols);
        assert_eq!(counts.vault, 1);

        let status = reload_vault_after_sync(&dir, &local_vault, &write_gen);
        assert!(status.initialized);
        assert!(!status.unlocked);
        assert_eq!(status.entry_count, 1);
        assert_eq!(write_gen.load(Ordering::Acquire), 1);
        assert!(local_vault
            .lock()
            .unwrap()
            .unlock("remote-master-pw-123")
            .unwrap());

        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&remote_dir);
    }

    #[test]
    fn byoc_folder_sync_roundtrip_pushes_and_pulls_encrypted_crdt_deltas() {
        let root_a = std::env::temp_dir().join(format!("aether-byoc-a-{}", Uuid::new_v4()));
        let root_b = std::env::temp_dir().join(format!("aether-byoc-b-{}", Uuid::new_v4()));
        let shared_folder =
            std::env::temp_dir().join(format!("aether-byoc-folder-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&root_a).unwrap();
        std::fs::create_dir_all(&root_b).unwrap();
        std::fs::create_dir_all(&shared_folder).unwrap();

        let (kdf, root_key, namespace_id) =
            derive_deterministic_pairing_material("correct-horse-battery-staple-99").unwrap();
        let sealed_key = seal_root_key_dpapi(&root_key).unwrap();

        for (dir, dev) in [(&root_a, "device-alpha"), (&root_b, "device-beta")] {
            let mut st = SyncLocalState {
                device_id: dev.to_string(),
                namespace_id: Some(namespace_id.clone()),
                kdf: Some(kdf.clone()),
                encrypted_root_key: Some(sealed_key.clone()),
                ..Default::default()
            };
            st.last_error = None;
            save_sync_state(dir, &st).unwrap();
        }

        let storage_a = Arc::new(Mutex::new(StorageManager::new(root_a.clone())));
        storage_a.lock().unwrap().add_bookmark(
            "Rust Book".into(),
            "https://doc.rust-lang.org/book/".into(),
            "Dev".into(),
            None,
        );
        let storage_b = Arc::new(Mutex::new(StorageManager::new(root_b.clone())));

        let folder_str = shared_folder.to_string_lossy().into_owned();
        let push_out = run_byoc_folder_sync_core(&root_a, &storage_a, Some(&folder_str))
            .expect("device A BYOC sync succeeds");
        assert!(push_out.report.delta_pushed.is_some());
        assert_eq!(push_out.revision, 1);

        let delta_rel = push_out.report.delta_pushed.as_ref().unwrap();
        let delta_file = shared_folder.join(delta_rel);
        assert!(delta_file.exists(), "encrypted delta file must exist");
        let raw_bytes = std::fs::read(&delta_file).unwrap();
        assert!(
            !String::from_utf8_lossy(&raw_bytes).contains("doc.rust-lang.org"),
            "delta file must be encrypted and not leak plaintext URLs"
        );

        let pull_out = run_byoc_folder_sync_core(&root_b, &storage_b, Some(&folder_str))
            .expect("device B BYOC sync succeeds");
        assert_eq!(pull_out.report.deltas_pulled, 1);
        assert_eq!(pull_out.merged_counts.bookmarks, 1);

        let b_bookmarks = storage_b.lock().unwrap().list_bookmarks();
        assert_eq!(b_bookmarks.len(), 1);
        assert_eq!(b_bookmarks[0].url, "https://doc.rust-lang.org/book/");
        assert_eq!(b_bookmarks[0].title, "Rust Book");
        assert_eq!(b_bookmarks[0].folder, "Dev");

        let _ = std::fs::remove_dir_all(&root_a);
        let _ = std::fs::remove_dir_all(&root_b);
        let _ = std::fs::remove_dir_all(&shared_folder);
    }
}
