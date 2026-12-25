//! BYOC folder-backed CRDT sync replica management, tier config, and bundle file dialog helpers.

use super::byos::{
    emit_applied_collection_events, queue_synced_open_tabs, reload_vault_after_sync, sync_err,
    SyncTaskErr,
};
use super::scheduler::{SYNC_ENGINE_DIRTY, SYNC_STATE_IO_LOCK};
use crate::events::UserEvent;
use aether_core::byoc_sync::{
    compact_byoc_checkpoint, seal_checkpoint_v2, sync_byoc_roundtrip, unseal_checkpoint_v2,
    ByocFolderProvider, ByocFsTransport, ByocSyncReport, ByocWebDavAuth, ByocWebDavTransport,
    SyncV2ReplicaState,
};
use aether_core::models::Bookmark;
use aether_core::secrets::{decrypt_secret_bytes_with_entropy, encrypt_secret_bytes_with_entropy};
use aether_core::storage::{harden_sensitive_file, StorageManager};
use aether_core::sync::{
    derive_relay_bearer_token, derive_sync_subkeys, filter_snapshot_by_collections,
    is_safe_synced_url, load_sync_state, merge_snapshots, migrate_flat_bookmarks_to_tree,
    reconcile_local_storage, save_sync_state, seal_delta_v2, sync_now_millis,
    unseal_bearer_token_dpapi, unseal_delta_v2, unseal_root_key_dpapi, validate_sync_kdf_meta,
    BookmarkNodeKind, PutCheckpointOutcome, SyncCollectionsConfig, SyncCounts, SyncLocalState,
    SyncRelayV2Client, SyncStatus,
};
use aether_vault::PasswordVault;
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tao::window::WindowId;
use aether_vault::Zeroizing;

const SYNC_BYOC_MAGIC_PREFIX: &str = "AETHERSYNCBYOC1:";
const SYNC_BYOC_DPAPI_ENTROPY: &[u8] = b"aether-sync:byoc-replica-v2";
const MAX_DELTA_PULL_PAGES: usize = 100;
const CHECKPOINT_COMPACT_INTERVAL: u64 = 20;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(super) struct SyncTierConfig {
    #[serde(default)]
    pub(super) tier: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) byoc_provider: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) byoc_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) relay_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) relay_allow_loopback_http: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) pairing_room_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) pairing_mode: Option<String>,
    /// DPAPI-sealed initiator room token for completing X25519 pairing (never exposed over IPC).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) encrypted_pairing_room_token: Option<String>,
    /// DPAPI-sealed initiator 80-bit pairing secret (never sent to relay, never exposed over IPC).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) encrypted_pairing_secret: Option<String>,
    /// DPAPI-sealed initiator ephemeral X25519 secret key (32 bytes hex).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) encrypted_pairing_sk_a: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) pairing_expires_at_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) relay_last_delta_seq: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) relay_checkpoint_etag: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) relay_last_send_tab_seq: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) webdav_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) webdav_username: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) encrypted_webdav_password: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) encrypted_webdav_token: Option<String>,
}

impl SyncTierConfig {
    pub(super) fn clear_pending_pairing_secrets(&mut self) {
        self.encrypted_pairing_room_token = None;
        self.encrypted_pairing_secret = None;
        self.encrypted_pairing_sk_a = None;
        self.pairing_expires_at_ms = None;
    }
}

pub(super) fn load_sync_tier_config(data_dir: &Path) -> SyncTierConfig {
    let path = data_dir.join("sync_tier.json");
    std::fs::read(&path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<SyncTierConfig>(&bytes).ok())
        .unwrap_or_default()
}

pub(super) fn save_sync_tier_config(data_dir: &Path, cfg: &SyncTierConfig) -> Result<(), String> {
    let path = data_dir.join("sync_tier.json");
    let bytes = serde_json::to_vec_pretty(cfg)
        .map_err(|e| format!("Failed to serialize sync tier config: {e}"))?;
    aether_core::storage::write_bytes_atomic(&path, &bytes)
        .map_err(|e| format!("Failed to persist sync tier config: {e}"))?;
    let _ = harden_sensitive_file(&path);
    Ok(())
}

pub(super) fn resolve_tier1_relay_url(
    tier_cfg: &SyncTierConfig,
    state: &SyncLocalState,
    url_override: Option<&str>,
) -> Option<String> {
    url_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .or_else(|| {
            tier_cfg
                .relay_url
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from)
        })
        .or_else(|| {
            if tier_cfg.tier == "tier1-spake2" {
                state
                    .endpoint_url
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(String::from)
            } else {
                None
            }
        })
}

pub(super) fn is_tier_auto_sync_ready(state: &SyncLocalState, tier_cfg: &SyncTierConfig) -> bool {
    if !state.auto_sync_enabled || !state.has_key_configured() {
        return false;
    }
    match tier_cfg.tier.as_str() {
        "tier1-spake2" => resolve_tier1_relay_url(tier_cfg, state, None).is_some(),
        "tier2-byoc" => {
            let is_webdav = tier_cfg
                .byoc_provider
                .as_deref()
                .is_some_and(|p| p.eq_ignore_ascii_case("webdav"));
            if is_webdav {
                tier_cfg
                    .webdav_url
                    .as_deref()
                    .is_some_and(|u| !u.trim().is_empty())
                    || tier_cfg
                        .byoc_path
                        .as_deref()
                        .is_some_and(|p| p.trim().starts_with("https://"))
            } else {
                tier_cfg
                    .byoc_path
                    .as_deref()
                    .is_some_and(|p| !p.trim().is_empty())
                    || resolve_byoc_provider_hint(tier_cfg.byoc_provider.as_deref()).is_some()
            }
        }
        _ => state.has_endpoint_configured(),
    }
}

pub(super) fn enrich_sync_status_json(data_dir: &Path, status: &SyncStatus) -> Value {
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
        if let Some(ref relay_url) = tier_cfg.relay_url {
            obj.insert("relayUrl".to_string(), json!(relay_url));
        }
        if let Some(allow_loopback) = tier_cfg.relay_allow_loopback_http {
            obj.insert("relayAllowLoopbackHttp".to_string(), json!(allow_loopback));
        }
        if let Some(ref room_id) = tier_cfg.pairing_room_id {
            obj.insert("pairingRoomId".to_string(), json!(room_id));
        }
        if let Some(ref mode) = tier_cfg.pairing_mode {
            obj.insert("pairingMode".to_string(), json!(mode));
        }
        if let Some(ref webdav_url) = tier_cfg.webdav_url {
            obj.insert("webdavUrl".to_string(), json!(webdav_url));
        }
        if let Some(ref webdav_username) = tier_cfg.webdav_username {
            obj.insert("webdavUsername".to_string(), json!(webdav_username));
        }
        obj.insert(
            "hasWebdavPassword".to_string(),
            json!(tier_cfg
                .encrypted_webdav_password
                .as_deref()
                .is_some_and(|s| !s.is_empty())),
        );
        obj.insert(
            "hasWebdavToken".to_string(),
            json!(tier_cfg
                .encrypted_webdav_token
                .as_deref()
                .is_some_and(|s| !s.is_empty())),
        );
    }
    val
}

pub(super) fn emit_sync_status_event_enriched(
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

pub(super) fn resolve_byoc_provider_hint(provider: Option<&str>) -> Option<PathBuf> {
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

pub(super) fn is_unc_or_device_path(raw: &str) -> bool {
    let trimmed = raw.trim();
    let norm = trimmed.replace('/', "\\");
    let lower = norm.to_ascii_lowercase();
    lower.starts_with("\\\\")
        || lower.starts_with("\\??\\")
        || lower.starts_with("\\\\?\\globalroot\\")
        || lower.starts_with("\\\\?\\unc\\")
        || lower.starts_with("\\\\.\\")
}

/// Validates a renderer-supplied local filesystem path BEFORE any filesystem syscall (`exists`,
/// `create_dir_all`, `open`, `metadata`): rejects empty/NUL, `..` traversal, and UNC/device paths.
pub(super) fn validate_safe_local_path(raw: &str) -> Result<PathBuf, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.contains('\0') {
        return Err("Path is empty or invalid".to_string());
    }
    if is_unc_or_device_path(trimmed) {
        return Err("UNC and device paths are not allowed for sync storage".to_string());
    }
    let path = PathBuf::from(trimmed);
    for comp in path.components() {
        if matches!(comp, std::path::Component::ParentDir) {
            return Err("Path must not contain parent '..' segments".to_string());
        }
        #[cfg(windows)]
        if let std::path::Component::Prefix(pref) = comp {
            if matches!(
                pref.kind(),
                std::path::Prefix::UNC(_, _)
                    | std::path::Prefix::VerbatimUNC(_, _)
                    | std::path::Prefix::DeviceNS(_)
                    | std::path::Prefix::Verbatim(_)
            ) {
                return Err("UNC and device paths are not allowed for sync storage".to_string());
            }
        }
    }
    Ok(path)
}

pub(super) fn validate_byoc_folder_path(raw: &str) -> Result<PathBuf, String> {
    let path = validate_safe_local_path(raw)?;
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

fn byoc_dpapi_entropy(data_dir: &Path, namespace_id: &str) -> Vec<u8> {
    let dir_norm = data_dir.to_string_lossy().to_ascii_lowercase();
    format!("aether-sync:byoc-replica-v2:{dir_norm}:{namespace_id}").into_bytes()
}

pub(super) fn load_or_init_byoc_replica(
    data_dir: &Path,
    namespace_id: &str,
    device_id: &str,
) -> Result<SyncV2ReplicaState, String> {
    let replica_path = data_dir.join("sync_v2_byoc.json");
    if let Ok(raw) = std::fs::read_to_string(&replica_path) {
        let trimmed = raw.trim();
        if let Some(b64_payload) = trimmed.strip_prefix(SYNC_BYOC_MAGIC_PREFIX) {
            if let Ok(sealed_bytes) = B64.decode(b64_payload.trim()) {
                if let Ok(sealed_str) = std::str::from_utf8(&sealed_bytes) {
                    let scoped_entropy = byoc_dpapi_entropy(data_dir, namespace_id);
                    if let Ok(plain_bytes) =
                        decrypt_secret_bytes_with_entropy(sealed_str, &scoped_entropy)
                            .map(Zeroizing::new)
                    {
                        if let Ok(existing) =
                            serde_json::from_slice::<SyncV2ReplicaState>(&plain_bytes)
                        {
                            if existing.namespace_id == namespace_id {
                                return Ok(existing);
                            }
                        }
                    }
                    // Transparent migration from legacy static-entropy DPAPI envelope.
                    if let Ok(plain_bytes) =
                        decrypt_secret_bytes_with_entropy(sealed_str, SYNC_BYOC_DPAPI_ENTROPY)
                            .map(Zeroizing::new)
                    {
                        if let Ok(existing) =
                            serde_json::from_slice::<SyncV2ReplicaState>(&plain_bytes)
                        {
                            if existing.namespace_id == namespace_id {
                                let _ = save_byoc_replica(data_dir, &existing);
                                return Ok(existing);
                            }
                        }
                    }
                }
            }
        } else if trimmed.starts_with('{') {
            // Transparent backward-compatible read migration from legacy plaintext JSON.
            if let Ok(existing) = serde_json::from_str::<SyncV2ReplicaState>(trimmed) {
                if existing.namespace_id == namespace_id {
                    let _ = save_byoc_replica(data_dir, &existing);
                    return Ok(existing);
                }
            }
        }
    }
    SyncV2ReplicaState::new(namespace_id, device_id)
}

pub(super) fn save_byoc_replica(
    data_dir: &Path,
    replica: &SyncV2ReplicaState,
) -> Result<(), String> {
    let replica_path = data_dir.join("sync_v2_byoc.json");
    let json_bytes = Zeroizing::new(
        serde_json::to_vec_pretty(replica)
            .map_err(|e| format!("Failed to serialize BYOC replica state: {e}"))?,
    );
    let entropy = byoc_dpapi_entropy(data_dir, &replica.namespace_id);
    let sealed = Zeroizing::new(encrypt_secret_bytes_with_entropy(&json_bytes, &entropy)?);
    let payload = Zeroizing::new(format!(
        "{SYNC_BYOC_MAGIC_PREFIX}{}",
        B64.encode(sealed.as_bytes())
    ));
    aether_core::storage::write_bytes_atomic(&replica_path, payload.as_bytes())
        .map_err(|e| format!("Failed to persist BYOC replica state: {e}"))?;
    let _ = harden_sensitive_file(&replica_path);
    Ok(())
}

fn non_bookmark_collections(cols: &SyncCollectionsConfig) -> SyncCollectionsConfig {
    let mut copy = cols.clone();
    copy.bookmarks = false;
    copy
}

fn has_any_non_bookmark_collection(cols: &SyncCollectionsConfig) -> bool {
    cols.settings
        || cols.workspaces
        || cols.reading_list
        || cols.history
        || cols.open_tabs
        || cols.vault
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

fn prepare_local_replica_collections(
    storage: &StorageManager,
    state: &mut SyncLocalState,
    replica: &mut SyncV2ReplicaState,
    now_ms: u64,
) {
    let cols = state.collections.clone();
    if cols.bookmarks {
        reconcile_local_bookmarks_with_replica(storage, replica, now_ms);
    }
    if has_any_non_bookmark_collection(&cols) {
        reconcile_local_storage(state, storage, now_ms);
        let non_bm_cols = non_bookmark_collections(&cols);
        let filtered = filter_snapshot_by_collections(&state.records, &non_bm_cols);
        replica.stage_snapshot_patch(filtered, now_ms);
    }
}

struct ApplyCollectionsCtx<'a> {
    data_dir: &'a Path,
    storage_arc: &'a Arc<Mutex<StorageManager>>,
    vault_arc: Option<&'a Arc<Mutex<PasswordVault>>>,
    vault_write_gen: Option<&'a Arc<AtomicU64>>,
    active_ws_id: Option<&'a str>,
    proxy: Option<&'a tao::event_loop::EventLoopProxy<UserEvent>>,
    window_id: Option<WindowId>,
}

fn apply_replica_collections_to_storage(
    ctx: &ApplyCollectionsCtx<'_>,
    state: &mut SyncLocalState,
    replica: &SyncV2ReplicaState,
) -> SyncCounts {
    let data_dir = ctx.data_dir;
    let storage_arc = ctx.storage_arc;
    let vault_arc = ctx.vault_arc;
    let vault_write_gen = ctx.vault_write_gen;
    let active_ws_id = ctx.active_ws_id;
    let proxy = ctx.proxy;
    let window_id = ctx.window_id;
    let cols = state.collections.clone();
    let non_bm_cols = non_bookmark_collections(&cols);
    let has_non_bm = has_any_non_bookmark_collection(&cols);

    if has_non_bm {
        if let Some(ref remote_snap) = replica.snapshot {
            let filtered_remote = filter_snapshot_by_collections(remote_snap, &non_bm_cols);
            state.records = merge_snapshots(&state.records, &filtered_remote);
        }
    }

    let mut counts = {
        let mut storage = storage_arc.lock().unwrap_or_else(|e| e.into_inner());
        let mut c = if has_non_bm {
            storage.apply_synced_snapshot(&state.records, &non_bm_cols)
        } else {
            SyncCounts::default()
        };
        if cols.bookmarks {
            c.bookmarks = apply_replica_bookmarks_to_storage(&mut storage, replica);
        }
        if has_non_bm || c.bookmarks > 0 {
            SYNC_ENGINE_DIRTY.store(true, Ordering::Release);
            if let Some(p) = proxy {
                emit_applied_collection_events(
                    p,
                    window_id,
                    &storage,
                    &cols,
                    active_ws_id.unwrap_or("ws-default"),
                );
            }
        }
        c
    };

    if cols.open_tabs {
        if let Some(ref synced_tabs) = state.records.open_tabs {
            queue_synced_open_tabs(synced_tabs.clone());
        }
    }
    if cols.vault && counts.vault > 0 {
        if let (Some(va), Some(vg)) = (vault_arc, vault_write_gen) {
            let vault_status = reload_vault_after_sync(data_dir, va, vg);
            if let Some(p) = proxy {
                let _ = p.send_event(UserEvent::VaultStatusUpdated(vault_status));
            }
        }
    }
    if !cols.bookmarks {
        counts.bookmarks = 0;
    }
    counts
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

fn resolve_webdav_auth(tier_cfg: &SyncTierConfig) -> Result<ByocWebDavAuth, String> {
    if let Some(enc_tok) = tier_cfg
        .encrypted_webdav_token
        .as_deref()
        .filter(|s| !s.is_empty())
    {
        let token = unseal_bearer_token_dpapi(enc_tok)?;
        return Ok(ByocWebDavAuth::Bearer(token.to_string()));
    }
    if let Some(enc_pw) = tier_cfg
        .encrypted_webdav_password
        .as_deref()
        .filter(|s| !s.is_empty())
    {
        let password = unseal_bearer_token_dpapi(enc_pw)?;
        let username = tier_cfg.webdav_username.clone().unwrap_or_default();
        return Ok(ByocWebDavAuth::Basic {
            username,
            password: password.to_string(),
        });
    }
    Ok(ByocWebDavAuth::None)
}

#[cfg(test)]
pub(crate) fn run_byoc_folder_sync_core(
    data_dir: &Path,
    storage_arc: &Arc<Mutex<StorageManager>>,
    folder_override: Option<&str>,
) -> Result<ByocSyncExecOutcome, SyncTaskErr> {
    run_byoc_sync_core(data_dir, storage_arc, folder_override, None)
}

#[cfg(test)]
pub(crate) fn run_byoc_sync_core(
    data_dir: &Path,
    storage_arc: &Arc<Mutex<StorageManager>>,
    location_override: Option<&str>,
    proxy_url: Option<&str>,
) -> Result<ByocSyncExecOutcome, SyncTaskErr> {
    run_byoc_sync_core_with_ctx(
        data_dir,
        storage_arc,
        None,
        None,
        None,
        None,
        None,
        location_override,
        proxy_url,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn run_byoc_sync_core_with_ctx(
    data_dir: &Path,
    storage_arc: &Arc<Mutex<StorageManager>>,
    vault_arc: Option<&Arc<Mutex<PasswordVault>>>,
    vault_write_gen: Option<&Arc<AtomicU64>>,
    active_ws_id: Option<&str>,
    proxy: Option<&tao::event_loop::EventLoopProxy<UserEvent>>,
    window_id: Option<WindowId>,
    location_override: Option<&str>,
    proxy_url: Option<&str>,
) -> Result<ByocSyncExecOutcome, SyncTaskErr> {
    let _io_guard = SYNC_STATE_IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut state = load_sync_state(data_dir);
    let mut tier_cfg = load_sync_tier_config(data_dir);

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
    let salt = validate_sync_kdf_meta(&kdf).map_err(|e| sync_err(state.to_status(false), e))?;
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

    let is_webdav = tier_cfg
        .byoc_provider
        .as_deref()
        .is_some_and(|p| p.eq_ignore_ascii_case("webdav"));

    let now_ms = sync_now_millis();
    let mut replica = load_or_init_byoc_replica(data_dir, &namespace_id, &device_id)
        .map_err(|e| sync_err(state.to_status(false), e))?;

    {
        let storage = storage_arc.lock().unwrap_or_else(|e| e.into_inner());
        prepare_local_replica_collections(&storage, &mut state, &mut replica, now_ms);
    }

    let (target_location, report) = if is_webdav {
        let candidate_url = location_override
            .map(str::trim)
            .filter(|s| s.starts_with("https://") || s.starts_with("http://"))
            .map(String::from)
            .or_else(|| {
                tier_cfg
                    .webdav_url
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(String::from)
            })
            .or_else(|| {
                tier_cfg
                    .byoc_path
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| s.starts_with("https://") || s.starts_with("http://"))
                    .map(String::from)
            });
        let Some(raw_url) = candidate_url else {
            return Err(sync_err(
                state.to_status(false),
                "No WebDAV HTTPS URL configured. Enter your WebDAV server URL first.".to_string(),
            ));
        };
        let normalized_url = ByocWebDavTransport::validate_url_syntax(&raw_url)
            .map_err(|e| sync_err(state.to_status(false), e))?;
        let auth =
            resolve_webdav_auth(&tier_cfg).map_err(|e| sync_err(state.to_status(false), e))?;
        let transport = ByocWebDavTransport::new(&normalized_url, auth, proxy_url)
            .map_err(|e| sync_err(state.to_status(false), e))?;
        if tier_cfg.webdav_url.as_deref() != Some(normalized_url.as_str()) {
            if tier_cfg.tier.is_empty() {
                tier_cfg.tier = "tier2-byoc".to_string();
            }
            tier_cfg.webdav_url = Some(normalized_url.clone());
            let _ = save_sync_tier_config(data_dir, &tier_cfg);
        }
        let rep = sync_byoc_roundtrip(&transport, &mut replica, &subkeys.enc_key, now_ms).map_err(
            |err| {
                state.last_error = Some(err.clone());
                let _ = save_sync_state(data_dir, &state);
                sync_err(state.to_status(false), err)
            },
        )?;
        // Periodically compact BYOC checkpoint every 20 deltas.
        if rep.delta_pushed.is_some()
            && replica.local_seq > 0
            && replica.local_seq.is_multiple_of(CHECKPOINT_COMPACT_INTERVAL)
        {
            let _ = compact_byoc_checkpoint(&transport, &mut replica, &subkeys.enc_key, now_ms, true);
        }
        (normalized_url, rep)
    } else {
        let candidate_folder = location_override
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
        let folder_path = validate_byoc_folder_path(&folder_str)
            .map_err(|e| sync_err(state.to_status(false), e))?;
        let transport =
            ByocFsTransport::new(&folder_path).map_err(|e| sync_err(state.to_status(false), e))?;
        let canonical_folder = folder_path.to_string_lossy().into_owned();
        if tier_cfg.byoc_path.as_deref() != Some(canonical_folder.as_str()) {
            if tier_cfg.tier.is_empty() {
                tier_cfg.tier = "tier2-byoc".to_string();
            }
            tier_cfg.byoc_path = Some(canonical_folder.clone());
            let _ = save_sync_tier_config(data_dir, &tier_cfg);
        }
        let rep = sync_byoc_roundtrip(&transport, &mut replica, &subkeys.enc_key, now_ms).map_err(
            |err| {
                state.last_error = Some(err.clone());
                let _ = save_sync_state(data_dir, &state);
                sync_err(state.to_status(false), err)
            },
        )?;
        // Periodically compact BYOC checkpoint every 20 deltas.
        if rep.delta_pushed.is_some()
            && replica.local_seq > 0
            && replica.local_seq.is_multiple_of(CHECKPOINT_COMPACT_INTERVAL)
        {
            let _ = compact_byoc_checkpoint(&transport, &mut replica, &subkeys.enc_key, now_ms, true);
        }
        (canonical_folder, rep)
    };

    let merged_counts = apply_replica_collections_to_storage(
        &ApplyCollectionsCtx {
            data_dir,
            storage_arc,
            vault_arc,
            vault_write_gen,
            active_ws_id,
            proxy,
            window_id,
        },
        &mut state,
        &replica,
    );
    save_byoc_replica(data_dir, &replica).map_err(|e| sync_err(state.to_status(false), e))?;

    state.revision = state.revision.saturating_add(1);
    state.last_sync_at = Some(now_ms);
    state.last_error = None;
    save_sync_state(data_dir, &state).map_err(|e| sync_err(state.to_status(false), e))?;

    let status = state.to_status(false);
    let enriched_status = enrich_sync_status_json(data_dir, &status);

    Ok(ByocSyncExecOutcome {
        status,
        enriched_status,
        folder_path: target_location,
        report,
        merged_counts,
        revision: state.revision,
    })
}

struct DeltaPullCtx<'a> {
    client: &'a SyncRelayV2Client,
    namespace_id: &'a str,
    bearer_token: &'a str,
    enc_key: &'a [u8; aether_core::sync::SYNC_KEY_LEN],
    now_ms: u64,
}

fn pull_and_merge_deltas_paginated(
    ctx: &DeltaPullCtx<'_>,
    replica: &mut SyncV2ReplicaState,
    start_since_seq: u64,
    stop_after_seq: Option<u64>,
) -> Result<(u64, usize), String> {
    let client = ctx.client;
    let namespace_id = ctx.namespace_id;
    let bearer_token = ctx.bearer_token;
    let enc_key = ctx.enc_key;
    let now_ms = ctx.now_ms;
    let mut cursor = start_since_seq;
    let mut contiguous_seq = start_since_seq;
    let mut has_gap = false;
    let mut pulled_count = 0usize;

    for _ in 0..MAX_DELTA_PULL_PAGES {
        let pulled = match client.pull_deltas(namespace_id, bearer_token, cursor, Some(100)) {
            Ok(p) => p,
            Err(err) if err.contains("HTTP 404") => break,
            Err(err) => return Err(err),
        };
        let missing_set: std::collections::HashSet<u64> =
            pulled.missing_seqs.iter().copied().collect();
        if pulled.deltas.is_empty() && missing_set.is_empty() && !pulled.has_more {
            break;
        }
        let mut max_batch_seq = cursor.max(pulled.next_since_seq);
        for rec in pulled.deltas {
            if let Some(limit_seq) = stop_after_seq {
                if rec.seq > limit_seq {
                    max_batch_seq = max_batch_seq.max(rec.seq);
                    continue;
                }
            }
            let raw = B64
                .decode(rec.payload_b64.trim())
                .map_err(|e| format!("Invalid delta base64: {e}"))?;
            let delta = unseal_delta_v2(&raw, enc_key)?;
            replica.apply_delta(&delta, now_ms)?;
            pulled_count += 1;
            max_batch_seq = max_batch_seq.max(rec.seq);
            if !has_gap {
                while missing_set.contains(&(contiguous_seq + 1)) {
                    contiguous_seq += 1;
                }
                if rec.seq == contiguous_seq + 1 {
                    contiguous_seq = rec.seq;
                } else if rec.seq > contiguous_seq + 1 {
                    has_gap = true;
                }
            }
        }
        if !has_gap {
            while missing_set.contains(&(contiguous_seq + 1)) {
                if let Some(limit_seq) = stop_after_seq {
                    if contiguous_seq + 1 > limit_seq {
                        break;
                    }
                }
                contiguous_seq += 1;
            }
        }
        if max_batch_seq <= cursor {
            break;
        }
        cursor = max_batch_seq;
        if !pulled.has_more && cursor >= pulled.head_seq {
            break;
        }
        if let Some(limit_seq) = stop_after_seq {
            if cursor >= limit_seq {
                break;
            }
        }
    }
    Ok((contiguous_seq, pulled_count))
}

#[cfg(test)]
pub(crate) fn run_relay_v2_sync_core(
    data_dir: &Path,
    storage_arc: &Arc<Mutex<StorageManager>>,
    proxy_url: Option<&str>,
) -> Result<ByocSyncExecOutcome, SyncTaskErr> {
    run_relay_v2_sync_core_with_ctx(
        data_dir,
        storage_arc,
        None,
        None,
        None,
        None,
        None,
        proxy_url,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn run_relay_v2_sync_core_with_ctx(
    data_dir: &Path,
    storage_arc: &Arc<Mutex<StorageManager>>,
    vault_arc: Option<&Arc<Mutex<PasswordVault>>>,
    vault_write_gen: Option<&Arc<AtomicU64>>,
    active_ws_id: Option<&str>,
    proxy: Option<&tao::event_loop::EventLoopProxy<UserEvent>>,
    window_id: Option<WindowId>,
    proxy_url: Option<&str>,
) -> Result<ByocSyncExecOutcome, SyncTaskErr> {
    let _io_guard = SYNC_STATE_IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut state = load_sync_state(data_dir);
    let mut tier_cfg = load_sync_tier_config(data_dir);

    let Some(relay_url) = resolve_tier1_relay_url(&tier_cfg, &state, None) else {
        return Err(sync_err(
            state.to_status(false),
            "No Sync v2 Relay Server URL configured.".to_string(),
        ));
    };
    let allow_loopback = tier_cfg.relay_allow_loopback_http.unwrap_or(false);
    let Some(ref enc_root) = state.encrypted_root_key else {
        return Err(sync_err(
            state.to_status(false),
            "Pair a device or configure a sync key first.".to_string(),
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
    let salt = validate_sync_kdf_meta(&kdf).map_err(|e| sync_err(state.to_status(false), e))?;
    let subkeys =
        derive_sync_subkeys(&root_key, &salt).map_err(|e| sync_err(state.to_status(false), e))?;
    let namespace_id = state
        .namespace_id
        .clone()
        .unwrap_or_else(|| subkeys.namespace_id.clone());
    let bearer_token = match state.encrypted_bearer_token.as_deref() {
        Some(enc) if !enc.is_empty() => {
            unseal_bearer_token_dpapi(enc).map_err(|e| sync_err(state.to_status(false), e))?
        }
        _ => derive_relay_bearer_token(&root_key, &salt)
            .map_err(|e| sync_err(state.to_status(false), e))?,
    };
    let device_id = if state.device_id.trim().is_empty() {
        "device-local".to_string()
    } else {
        state.device_id.clone()
    };

    let client = SyncRelayV2Client::new(&relay_url, allow_loopback, proxy_url)
        .map_err(|e| sync_err(state.to_status(false), e))?;

    let now_ms = sync_now_millis();
    let mut replica = load_or_init_byoc_replica(data_dir, &namespace_id, &device_id)
        .map_err(|e| sync_err(state.to_status(false), e))?;
    {
        let storage = storage_arc.lock().unwrap_or_else(|e| e.into_inner());
        prepare_local_replica_collections(&storage, &mut state, &mut replica, now_ms);
    }

    let mut report = ByocSyncReport::default();

    // 1. Fetch latest checkpoint if we don't yet have its ETag (or cold-start).
    let mut contiguous_seq = tier_cfg.relay_last_delta_seq.unwrap_or(0);
    let mut current_etag = tier_cfg.relay_checkpoint_etag.clone();
    if let Some(ckpt) = client
        .get_checkpoint(&namespace_id, &bearer_token)
        .map_err(|err| {
            state.last_error = Some(err.clone());
            let _ = save_sync_state(data_dir, &state);
            sync_err(state.to_status(false), err)
        })?
    {
        if ckpt.etag.is_none() || ckpt.etag != current_etag {
            let decoded = unseal_checkpoint_v2(&ckpt.bytes, &subkeys.enc_key)
                .map_err(|e| sync_err(state.to_status(false), e))?;
            replica
                .apply_checkpoint(&decoded, now_ms)
                .map_err(|e| sync_err(state.to_status(false), e))?;
            report.checkpoint_applied = ckpt.etag.clone().or_else(|| Some("checkpoint".into()));
            current_etag = ckpt.etag;
            contiguous_seq = contiguous_seq.max(ckpt.checkpoint_seq);
        }
    }

    // 2. Paginate pull_deltas until exhausted (tracking highest locally merged contiguous seq).
    let pull_ctx = DeltaPullCtx {
        client: &client,
        namespace_id: &namespace_id,
        bearer_token: &bearer_token,
        enc_key: &subkeys.enc_key,
        now_ms,
    };
    let (after_pull_seq, pulled_count) =
        pull_and_merge_deltas_paginated(&pull_ctx, &mut replica, contiguous_seq, None).map_err(
            |err| {
                state.last_error = Some(err.clone());
                let _ = save_sync_state(data_dir, &state);
                sync_err(state.to_status(false), err)
            },
        )?;
    contiguous_seq = after_pull_seq;
    report.deltas_pulled += pulled_count;

    // 3. Push any pending local delta and ONLY advance contiguous_seq safely.
    if let Some(delta) = replica.take_pending_delta(now_ms) {
        let prev_since_seq = contiguous_seq;
        let sealed = seal_delta_v2(&delta, &subkeys.enc_key)
            .map_err(|e| sync_err(state.to_status(false), e))?;
        let pushed = client
            .push_deltas(&namespace_id, &bearer_token, &sealed)
            .map_err(|err| {
                state.last_error = Some(err.clone());
                let _ = save_sync_state(data_dir, &state);
                sync_err(state.to_status(false), err)
            })?;
        report.delta_pushed = Some(format!("relay-seq:{}", pushed.seq));

        if pushed.seq == prev_since_seq + 1 {
            contiguous_seq = pushed.seq;
        } else {
            // Concurrent writer landed deltas in (prev_since_seq, pushed.seq): pull and merge them BEFORE advancing!
            let (re_seq, re_pulled) = pull_and_merge_deltas_paginated(
                &pull_ctx,
                &mut replica,
                prev_since_seq,
                Some(pushed.seq),
            )
            .map_err(|err| {
                state.last_error = Some(err.clone());
                let _ = save_sync_state(data_dir, &state);
                sync_err(state.to_status(false), err)
            })?;
            contiguous_seq = re_seq;
            report.deltas_pulled += re_pulled;
        }

        // Periodically compact checkpoint passing ONLY highest locally merged contiguous_seq (never head_seq).
        if contiguous_seq > 0
            && (current_etag.is_none() || contiguous_seq.is_multiple_of(CHECKPOINT_COMPACT_INTERVAL))
        {
            let ckpt_bytes = seal_checkpoint_v2(&replica.to_checkpoint(), &subkeys.enc_key)
                .map_err(|e| sync_err(state.to_status(false), e))?;
            if let Ok(PutCheckpointOutcome::Success(ck_res)) = client.put_checkpoint(
                &namespace_id,
                &bearer_token,
                &ckpt_bytes,
                current_etag.as_deref(),
                Some(contiguous_seq),
            ) {
                current_etag = Some(ck_res.etag);
            }
        }
    }

    let merged_counts = apply_replica_collections_to_storage(
        &ApplyCollectionsCtx {
            data_dir,
            storage_arc,
            vault_arc,
            vault_write_gen,
            active_ws_id,
            proxy,
            window_id,
        },
        &mut state,
        &replica,
    );
    save_byoc_replica(data_dir, &replica).map_err(|e| sync_err(state.to_status(false), e))?;

    tier_cfg.relay_last_delta_seq = Some(contiguous_seq);
    tier_cfg.relay_checkpoint_etag = current_etag;
    let _ = save_sync_tier_config(data_dir, &tier_cfg);

    state.revision = state.revision.saturating_add(1);
    state.last_sync_at = Some(now_ms);
    state.last_error = None;
    save_sync_state(data_dir, &state).map_err(|e| sync_err(state.to_status(false), e))?;

    let status = state.to_status(false);
    let enriched_status = enrich_sync_status_json(data_dir, &status);
    Ok(ByocSyncExecOutcome {
        status,
        enriched_status,
        folder_path: client.base_url().to_string(),
        report,
        merged_counts,
        revision: state.revision,
    })
}

#[cfg(windows)]
pub(super) fn pick_sync_bundle_path(save: bool, initial_dir: Option<&Path>) -> Option<PathBuf> {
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
pub(super) fn pick_sync_bundle_path(_save: bool, _initial_dir: Option<&Path>) -> Option<PathBuf> {
    None
}
