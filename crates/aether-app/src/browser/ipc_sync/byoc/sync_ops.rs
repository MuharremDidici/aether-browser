//! BYOC folder/WebDAV and Tier-1 Relay v2 sync execution and collection reconciliation.

use super::super::byos::{
    emit_applied_collection_events, queue_synced_open_tabs, reload_vault_after_sync, sync_err,
    SyncTaskErr,
};
use super::super::scheduler::{SYNC_ENGINE_DIRTY, SYNC_STATE_IO_LOCK};
use super::{
    enrich_sync_status_json, load_or_init_byoc_replica, load_sync_tier_config,
    resolve_byoc_provider_hint, resolve_tier1_relay_url, save_byoc_replica, save_sync_tier_config,
    validate_byoc_folder_path, SyncTierConfig,
};
use crate::events::UserEvent;
use aether_core::byoc_sync::{
    compact_byoc_checkpoint, seal_checkpoint_v2, sync_byoc_roundtrip, unseal_checkpoint_v2,
    ByocFsTransport, ByocSyncReport, ByocWebDavAuth, ByocWebDavTransport, SyncV2ReplicaState,
};
use aether_core::models::Bookmark;
use aether_core::storage::StorageManager;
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
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tao::window::WindowId;

const MAX_DELTA_PULL_PAGES: usize = 100;
const CHECKPOINT_COMPACT_INTERVAL: u64 = 20;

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
            if let Err(err) = save_sync_tier_config(data_dir, &tier_cfg) {
                eprintln!("[aether-sync] warning: failed to persist WebDAV tier config: {err}");
            }
        }
        let rep = sync_byoc_roundtrip(&transport, &mut replica, &subkeys.enc_key, now_ms).map_err(
            |err| {
                state.last_error = Some(err.clone());
                if let Err(save_err) = save_sync_state(data_dir, &state) {
                    eprintln!(
                        "[aether-sync] warning: failed to persist sync error state: {save_err}"
                    );
                }
                sync_err(state.to_status(false), err)
            },
        )?;
        // Periodically compact BYOC checkpoint every 20 deltas.
        if rep.delta_pushed.is_some()
            && replica.local_seq > 0
            && replica
                .local_seq
                .is_multiple_of(CHECKPOINT_COMPACT_INTERVAL)
        {
            if let Err(err) =
                compact_byoc_checkpoint(&transport, &mut replica, &subkeys.enc_key, now_ms, true)
            {
                eprintln!("[aether-sync] warning: BYOC WebDAV checkpoint compaction failed: {err}");
            }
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
            if let Err(err) = save_sync_tier_config(data_dir, &tier_cfg) {
                eprintln!("[aether-sync] warning: failed to persist BYOC folder config: {err}");
            }
        }
        let rep = sync_byoc_roundtrip(&transport, &mut replica, &subkeys.enc_key, now_ms).map_err(
            |err| {
                state.last_error = Some(err.clone());
                if let Err(save_err) = save_sync_state(data_dir, &state) {
                    eprintln!(
                        "[aether-sync] warning: failed to persist sync error state: {save_err}"
                    );
                }
                sync_err(state.to_status(false), err)
            },
        )?;
        // Periodically compact BYOC checkpoint every 20 deltas.
        if rep.delta_pushed.is_some()
            && replica.local_seq > 0
            && replica
                .local_seq
                .is_multiple_of(CHECKPOINT_COMPACT_INTERVAL)
        {
            if let Err(err) =
                compact_byoc_checkpoint(&transport, &mut replica, &subkeys.enc_key, now_ms, true)
            {
                eprintln!("[aether-sync] warning: BYOC folder checkpoint compaction failed: {err}");
            }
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
            if let Err(save_err) = save_sync_state(data_dir, &state) {
                eprintln!("[aether-sync] warning: failed to persist sync error state: {save_err}");
            }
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
                if let Err(save_err) = save_sync_state(data_dir, &state) {
                    eprintln!(
                "[aether-sync] warning: failed to persist sync error state at '{}': {save_err}",
                data_dir.join("sync.state.json").display()
            );
                }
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
                if let Err(save_err) = save_sync_state(data_dir, &state) {
                    eprintln!(
                        "[aether-sync] warning: failed to persist sync error state: {save_err}"
                    );
                }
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
                if let Err(save_err) = save_sync_state(data_dir, &state) {
                    eprintln!(
                        "[aether-sync] warning: failed to persist sync error state: {save_err}"
                    );
                }
                sync_err(state.to_status(false), err)
            })?;
            contiguous_seq = re_seq;
            report.deltas_pulled += re_pulled;
        }

        // Periodically compact checkpoint passing ONLY highest locally merged contiguous_seq (never head_seq).
        if contiguous_seq > 0
            && (current_etag.is_none()
                || contiguous_seq.is_multiple_of(CHECKPOINT_COMPACT_INTERVAL))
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
    if let Err(err) = save_sync_tier_config(data_dir, &tier_cfg) {
        eprintln!("[aether-sync] warning: failed to persist relay cursor state: {err}");
    }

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
