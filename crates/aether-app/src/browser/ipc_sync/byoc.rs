//! BYOC folder-backed CRDT sync replica management, tier config, and bundle file dialog helpers.

use super::byos::{sync_err, SyncTaskErr};
use super::scheduler::SYNC_STATE_IO_LOCK;
use crate::events::UserEvent;
use aether_core::byoc_sync::{
    sync_byoc_roundtrip, ByocFolderProvider, ByocFsTransport, ByocSyncReport, SyncV2ReplicaState,
};
use aether_core::models::Bookmark;
use aether_core::storage::{harden_sensitive_file, StorageManager};
use aether_core::sync::{
    derive_sync_subkeys, is_safe_synced_url, load_sync_state, migrate_flat_bookmarks_to_tree,
    save_sync_state, sync_now_millis, unseal_root_key_dpapi, BookmarkNodeKind, SyncCounts,
    SyncStatus,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tao::window::WindowId;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(super) struct SyncTierConfig {
    #[serde(default)]
    pub(super) tier: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) byoc_provider: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) byoc_path: Option<String>,
}

pub(super) fn load_sync_tier_config(data_dir: &Path) -> SyncTierConfig {
    let path = data_dir.join("sync_tier.json");
    std::fs::read(&path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<SyncTierConfig>(&bytes).ok())
        .unwrap_or_default()
}

pub(super) fn save_sync_tier_config(data_dir: &Path, cfg: &SyncTierConfig) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(cfg)
        .map_err(|e| format!("Failed to serialize sync tier config: {e}"))?;
    aether_core::storage::write_bytes_atomic(&data_dir.join("sync_tier.json"), &bytes)
        .map_err(|e| format!("Failed to persist sync tier config: {e}"))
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
