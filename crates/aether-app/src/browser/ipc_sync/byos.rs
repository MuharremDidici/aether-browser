//! BYOS background sync worker, pairing key derivation, vault reload, and synced tab merge helpers.

use super::super::BrowserEngine;
use super::byoc::{emit_sync_status_event_enriched, enrich_sync_status_json};
use super::scheduler::{
    compute_sync_storage_fingerprint, update_auto_sync_cache_from_state, SyncInFlightGuard,
    AUTO_SYNC_SCHEDULER, SYNCED_OPEN_TABS_PENDING, SYNC_ENGINE_DIRTY, SYNC_STATE_IO_LOCK,
};
use crate::events::UserEvent;
use aether_core::models::{now_millis, SavedTab, Tab, Workspace};
use aether_core::storage::{harden_sensitive_file, StorageManager};
use aether_core::sync::{
    derive_deterministic_sync_salt, derive_sync_root_key, derive_sync_subkeys,
    is_private_partition_or_workspace, is_safe_synced_url, load_sync_state, random_sync_salt,
    reconcile_local_storage, save_sync_state, sync_now_millis, sync_with_byos,
    unseal_bearer_token_dpapi, unseal_root_key_dpapi, SyncCollectionsConfig, SyncCounts,
    SyncKdfMeta, SyncLocalState, SyncStatus,
};
use aether_vault::PasswordVault;
use serde::Serialize;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tao::window::WindowId;
use uuid::Uuid;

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

pub(super) type SyncTaskErr = Box<(SyncStatus, String)>;

pub(super) fn sync_err(status: SyncStatus, err: String) -> SyncTaskErr {
    Box::new((status, err))
}

pub(super) fn error_operation_result(status: SyncStatus, error: String) -> SyncOperationResult {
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

pub(super) fn canceled_operation_result(status: SyncStatus) -> SyncOperationResult {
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

/// **Legacy import compatibility only.** Derives deterministic multi-device pairing material
/// `(kdf, root_key, namespace_id)` from an already-normalized passphrase or recovery secret.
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

/// Derives per-vault random-salt sync material `(kdf, root_key, namespace_id)` for new setups.
pub(crate) fn derive_random_sync_material(
    normalized_secret: &str,
) -> Result<
    (
        SyncKdfMeta,
        impl std::ops::Deref<Target = [u8; aether_core::sync::SYNC_KEY_LEN]>,
        String,
    ),
    String,
> {
    let salt = random_sync_salt();
    let kdf = SyncKdfMeta::new_scrypt(&salt);
    let root_key = derive_sync_root_key(normalized_secret, &salt, kdf.log_n, kdf.r, kdf.p)?;
    let subkeys = derive_sync_subkeys(&root_key, &salt)?;
    Ok((kdf, root_key, subkeys.namespace_id))
}

pub(super) fn queue_synced_open_tabs(tabs: Vec<SavedTab>) {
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
            || is_private_partition_or_workspace(&st.workspace_id)
            || !is_safe_synced_url(&st.url, true)
            || super::super::forgetful::is_url_forgetful(&st.url, forgetful_domains)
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
            pin_tier: if st.pin_tier.trim().is_empty() {
                if st.is_pinned {
                    "workspace".into()
                } else {
                    "none".into()
                }
            } else {
                st.pin_tier.clone()
            },
            essential_container_id: st.essential_container_id.clone(),
            folder_id: st.folder_id.clone(),
            last_touched_at: if st.last_touched_at > 0 {
                st.last_touched_at
            } else {
                now
            },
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
    if let Err(err) = harden_sensitive_file(&vault_disk_path) {
        eprintln!(
            "[aether-sync] warning: could not harden ACL on {}: {err}",
            vault_disk_path.display()
        );
    }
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

pub(super) fn emit_applied_collection_events(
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

pub(super) struct ByosSyncJob {
    pub(super) data_dir: PathBuf,
    pub(super) storage_arc: Arc<Mutex<StorageManager>>,
    pub(super) vault_arc: Arc<Mutex<PasswordVault>>,
    pub(super) vault_write_gen: Arc<AtomicU64>,
    pub(super) active_ws_id: String,
    pub(super) proxy_url: Option<String>,
    pub(super) proxy: tao::event_loop::EventLoopProxy<UserEvent>,
    pub(super) window_id: Option<WindowId>,
    pub(super) ipc_id: Option<String>,
    pub(super) require_auto_sync_ready: bool,
}

/// Spawns a background task on `shared_bg_io_pool()` to run a BYOS sync cycle.
/// Caller must already hold `SYNC_IN_FLIGHT`.
pub(super) fn spawn_byos_sync_task(job: ByosSyncJob) {
    let in_flight_guard = SyncInFlightGuard;
    let err_proxy = job.proxy.clone();
    let err_window_id = job.window_id;
    let err_data_dir = job.data_dir.clone();
    let err_ipc_id = job.ipc_id.clone();
    if let Err(err) = crate::browser::bg_pool::shared_bg_io_pool().submit(move || {
        let _in_flight_guard = in_flight_guard;
        let res = (|| -> Result<Option<SyncOperationResult>, SyncTaskErr> {
            let _io_guard = SYNC_STATE_IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            let mut state = load_sync_state(&job.data_dir);
            let tier_cfg = super::byoc::load_sync_tier_config(&job.data_dir);
            update_auto_sync_cache_from_state(&job.data_dir, &state);
            if job.require_auto_sync_ready
                && !super::byoc::is_tier_auto_sync_ready(&state, &tier_cfg)
            {
                return Ok(None);
            }
            if job.require_auto_sync_ready
                && matches!(tier_cfg.tier.as_str(), "tier1-spake2" | "tier2-byoc")
            {
                return Ok(None);
            }
            emit_sync_status_event_enriched(
                &job.proxy,
                job.window_id,
                &job.data_dir,
                &state.to_status(true),
            );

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
                now_ms,
            );

            if let Err(err) = sync_res {
                state.last_error = Some(err.clone());
                if let Err(save_err) = save_sync_state(&job.data_dir, &state) {
                    eprintln!("[aether-sync] warning: failed to save sync error state: {save_err}");
                }
                let status = state.to_status(false);
                emit_sync_status_event_enriched(&job.proxy, job.window_id, &job.data_dir, &status);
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
            update_auto_sync_cache_from_state(&job.data_dir, &state);

            let status = state.to_status(false);
            emit_sync_status_event_enriched(&job.proxy, job.window_id, &job.data_dir, &status);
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
                Ok(Some(ok_res)) => {
                    let mut val = json!(ok_res);
                    if let Some(obj) = val.as_object_mut() {
                        obj.insert(
                            "status".to_string(),
                            enrich_sync_status_json(&job.data_dir, &ok_res.status),
                        );
                    }
                    val
                }
                Ok(None) => {
                    let st = SyncLocalState::default().to_status(false);
                    let mut val = json!(canceled_operation_result(st.clone()));
                    if let Some(obj) = val.as_object_mut() {
                        obj.insert(
                            "status".to_string(),
                            enrich_sync_status_json(&job.data_dir, &st),
                        );
                    }
                    val
                }
                Err(boxed) => {
                    let (status, err) = *boxed;
                    let mut val = json!(error_operation_result(status.clone(), err));
                    if let Some(obj) = val.as_object_mut() {
                        obj.insert(
                            "status".to_string(),
                            enrich_sync_status_json(&job.data_dir, &status),
                        );
                    }
                    val
                }
            };
            let _ = job.proxy.send_event(UserEvent::ResolveIpc {
                id: ipc_id,
                ok: true,
                payload,
            });
        }
    }) {
        eprintln!("[aether-sync] failed to queue BYOS sync task: {err}");
        let mut status = load_sync_state(&err_data_dir).to_status(false);
        let msg = format!("Failed to queue BYOS sync task: {err}");
        status.last_error = Some(msg.clone());
        emit_sync_status_event_enriched(&err_proxy, err_window_id, &err_data_dir, &status);
        if let Some(ipc_id) = err_ipc_id {
            let mut val = json!(error_operation_result(status.clone(), msg));
            if let Some(obj) = val.as_object_mut() {
                obj.insert(
                    "status".to_string(),
                    enrich_sync_status_json(&err_data_dir, &status),
                );
            }
            let _ = err_proxy.send_event(UserEvent::ResolveIpc {
                id: ipc_id,
                ok: true,
                payload: val,
            });
        }
    }
}
