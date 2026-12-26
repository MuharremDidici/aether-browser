//! Sync key setup and `.aethersync` bundle import/export deferred IPC handlers.

use super::super::super::{arg_str, BrowserEngine, IpcMessage, IpcReply};
use super::super::byoc::{
    emit_sync_status_event_enriched, enrich_sync_status_json, pick_sync_bundle_path,
    validate_safe_local_path,
};
use super::super::byos::{
    canceled_operation_result, derive_deterministic_pairing_material, derive_random_sync_material,
    emit_applied_collection_events, error_operation_result, queue_synced_open_tabs,
    reload_vault_after_sync, sync_err, SyncOperationResult, SyncSetupResult, SyncTaskErr,
};
use super::super::scheduler::{
    update_auto_sync_cache_from_state, SYNC_ENGINE_DIRTY, SYNC_STATE_IO_LOCK,
};
use crate::events::UserEvent;
use aether_core::sync::{
    count_active_records, filter_snapshot_by_collections, generate_recovery_secret,
    is_kdf_downgrade, load_sync_state, merge_snapshots, normalize_sync_secret,
    open_envelope_with_passphrase, open_envelope_with_root_key,
    parse_and_normalize_recovery_secret, prune_expired_tombstones, read_sync_bundle_file,
    reconcile_local_storage, save_sync_state, seal_root_key_dpapi, seal_snapshot_with_passphrase,
    seal_snapshot_with_root_key, sync_now_millis, unseal_root_key_dpapi, write_sync_bundle_atomic,
    zeroize_sync_string,
};
use serde_json::{json, Value};
use std::sync::atomic::Ordering;

fn parse_setup_key_args(args: &[Value]) -> (String, bool, bool) {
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
        let legacy_det = obj
            .get("legacyDeterministic")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        (secret, is_rec, legacy_det)
    } else {
        let secret = arg_str(args, 0);
        let is_rec = args.get(1).and_then(|v| v.as_bool()).unwrap_or(false);
        (secret, is_rec, false)
    }
}

fn parse_bundle_args(args: &[Value]) -> (String, Option<String>, bool) {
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
        let allow_kdf_downgrade = obj
            .get("allowKdfDowngrade")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        (path, pass, allow_kdf_downgrade)
    } else {
        let path = arg_str(args, 0).trim().to_string();
        let pass = args
            .get(1)
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .filter(|s| !s.is_empty());
        (path, pass, false)
    }
}

pub(super) fn looks_like_recovery_secret(raw: &str) -> bool {
    raw.trim().to_ascii_uppercase().starts_with("AETHER-")
        || parse_and_normalize_recovery_secret(raw).is_ok()
}

impl BrowserEngine {
    pub(super) fn handle_sync_setup_key(&mut self, msg: &IpcMessage) -> IpcReply {
        let (mut secret_input, is_recovery_flag, legacy_deterministic) =
            parse_setup_key_args(&msg.args);
        let data_dir = self.runtime.data_dir.clone();
        let proxy = self.proxy.clone();
        let window_id = self.window_id;
        let ipc_id = msg.id.clone();

        let err_proxy = self.proxy.clone();
        let err_data_dir = self.runtime.data_dir.clone();
        let err_ipc_id = msg.id.clone();
        if let Err(pool_err) = crate::browser::bg_pool::shared_bg_io_pool().submit(move || {
            let res = (|| -> Result<SyncSetupResult, SyncTaskErr> {
                let _io_guard = SYNC_STATE_IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                let mut state = load_sync_state(&data_dir);

                let (normalized_secret, generated_recovery) =
                    if is_recovery_flag && secret_input.trim().is_empty() {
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

                // Use fresh per-vault random salt by default; deterministic salt only for explicit legacy import.
                let (kdf, root_key, namespace_id) = if legacy_deterministic {
                    let (kdf, rk, ns) = derive_deterministic_pairing_material(&normalized_secret)
                        .map_err(|e| sync_err(state.to_status(false), e))?;
                    let sealed = seal_root_key_dpapi(&rk)
                        .map_err(|e| sync_err(state.to_status(false), e))?;
                    (kdf, sealed, ns)
                } else {
                    let (kdf, rk, ns) = derive_random_sync_material(&normalized_secret)
                        .map_err(|e| sync_err(state.to_status(false), e))?;
                    let sealed = seal_root_key_dpapi(&rk)
                        .map_err(|e| sync_err(state.to_status(false), e))?;
                    (kdf, sealed, ns)
                };

                state.kdf = Some(kdf);
                state.namespace_id = Some(namespace_id);
                state.encrypted_root_key = Some(root_key);
                state.remote_etag = None;
                state.last_remote_revision = 0;
                state.last_error = None;
                save_sync_state(&data_dir, &state)
                    .map_err(|e| sync_err(state.to_status(false), e))?;
                update_auto_sync_cache_from_state(&data_dir, &state);

                let status = state.to_status(false);
                emit_sync_status_event_enriched(&proxy, window_id, &data_dir, &status);
                Ok(SyncSetupResult {
                    ok: true,
                    status,
                    recovery_secret: generated_recovery,
                    error: None,
                })
            })();

            let payload = match res {
                Ok(ok_res) => {
                    let mut val = json!(ok_res);
                    if let Some(obj) = val.as_object_mut() {
                        obj.insert(
                            "status".to_string(),
                            enrich_sync_status_json(&data_dir, &ok_res.status),
                        );
                    }
                    val
                }
                Err(boxed) => {
                    let (status, err) = *boxed;
                    let mut val = json!(SyncSetupResult {
                        ok: false,
                        status: status.clone(),
                        recovery_secret: None,
                        error: Some(err),
                    });
                    if let Some(obj) = val.as_object_mut() {
                        obj.insert(
                            "status".to_string(),
                            enrich_sync_status_json(&data_dir, &status),
                        );
                    }
                    val
                }
            };
            let _ = proxy.send_event(UserEvent::ResolveIpc {
                id: ipc_id,
                ok: true,
                payload,
            });
        }) {
            let status = load_sync_state(&err_data_dir).to_status(false);
            let mut val = json!(SyncSetupResult {
                ok: false,
                status: status.clone(),
                recovery_secret: None,
                error: Some(format!("Sync background worker unavailable: {pool_err}")),
            });
            if let Some(obj) = val.as_object_mut() {
                obj.insert(
                    "status".to_string(),
                    enrich_sync_status_json(&err_data_dir, &status),
                );
            }
            let _ = err_proxy.send_event(UserEvent::ResolveIpc {
                id: err_ipc_id,
                ok: true,
                payload: val,
            });
        }
        IpcReply::Deferred
    }

    pub(super) fn handle_sync_export_bundle(&mut self, msg: &IpcMessage) -> IpcReply {
        if !self.is_private_window_context() {
            self.persist_session_now();
        }
        let (raw_path, mut passphrase, _) = parse_bundle_args(&msg.args);
        let data_dir = self.runtime.data_dir.clone();
        let storage_arc = self.runtime.storage.clone();
        let proxy = self.proxy.clone();
        let window_id = self.window_id;
        let ipc_id = msg.id.clone();

        let err_proxy = self.proxy.clone();
        let err_data_dir = self.runtime.data_dir.clone();
        let err_ipc_id = msg.id.clone();
        if let Err(pool_err) = crate::browser::bg_pool::shared_bg_io_pool().submit(move || {
            let chosen_path = if raw_path.is_empty() {
                pick_sync_bundle_path(true, dirs::document_dir().as_deref())
            } else {
                match validate_safe_local_path(&raw_path) {
                    Ok(p) => Some(p),
                    Err(err) => {
                        if let Some(ref mut p) = passphrase {
                            zeroize_sync_string(p);
                        }
                        let status = {
                            let _g = SYNC_STATE_IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                            load_sync_state(&data_dir).to_status(false)
                        };
                        let mut val = json!(error_operation_result(status.clone(), err));
                        if let Some(obj) = val.as_object_mut() {
                            obj.insert(
                                "status".to_string(),
                                enrich_sync_status_json(&data_dir, &status),
                            );
                        }
                        let _ = proxy.send_event(UserEvent::ResolveIpc {
                            id: ipc_id,
                            ok: true,
                            payload: val,
                        });
                        return;
                    }
                }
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
                let _io_guard = SYNC_STATE_IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                let mut state = load_sync_state(&data_dir);
                let now_ms = sync_now_millis();
                {
                    let storage = storage_arc.lock().unwrap_or_else(|e| e.into_inner());
                    reconcile_local_storage(&mut state, &storage, now_ms);
                }
                let filtered = filter_snapshot_by_collections(&state.records, &state.collections);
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
                    let (Some(enc_root), Some(kdf)) = (&state.encrypted_root_key, &state.kdf)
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
                emit_sync_status_event_enriched(&proxy, window_id, &data_dir, &status);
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
                Ok(ok_res) => {
                    let mut val = json!(ok_res);
                    if let Some(obj) = val.as_object_mut() {
                        obj.insert(
                            "status".to_string(),
                            enrich_sync_status_json(&data_dir, &ok_res.status),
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
                            enrich_sync_status_json(&data_dir, &status),
                        );
                    }
                    val
                }
            };
            let _ = proxy.send_event(UserEvent::ResolveIpc {
                id: ipc_id,
                ok: true,
                payload,
            });
        }) {
            let status = load_sync_state(&err_data_dir).to_status(false);
            let mut val = json!(error_operation_result(
                status.clone(),
                format!("Sync background worker unavailable: {pool_err}"),
            ));
            if let Some(obj) = val.as_object_mut() {
                obj.insert(
                    "status".to_string(),
                    enrich_sync_status_json(&err_data_dir, &status),
                );
            }
            let _ = err_proxy.send_event(UserEvent::ResolveIpc {
                id: err_ipc_id,
                ok: true,
                payload: val,
            });
        }
        IpcReply::Deferred
    }

    pub(super) fn handle_sync_import_bundle(&mut self, msg: &IpcMessage) -> IpcReply {
        let (raw_path, mut passphrase, allow_kdf_downgrade) = parse_bundle_args(&msg.args);
        let data_dir = self.runtime.data_dir.clone();
        let storage_arc = self.runtime.storage.clone();
        let vault_arc = self.runtime.vault.clone();
        let vault_write_gen = self.runtime.vault_write_gen.clone();
        let active_ws_id = self.tab_state.active_workspace_id.clone();
        let proxy = self.proxy.clone();
        let window_id = self.window_id;
        let ipc_id = msg.id.clone();

        let err_proxy = self.proxy.clone();
        let err_data_dir = self.runtime.data_dir.clone();
        let err_ipc_id = msg.id.clone();
        if let Err(pool_err) = crate::browser::bg_pool::shared_bg_io_pool().submit(move || {
            let chosen_path = if raw_path.is_empty() {
                pick_sync_bundle_path(false, dirs::document_dir().as_deref())
            } else {
                match validate_safe_local_path(&raw_path) {
                    Ok(p) => Some(p),
                    Err(err) => {
                        if let Some(ref mut p) = passphrase {
                            zeroize_sync_string(p);
                        }
                        let status = {
                            let _g = SYNC_STATE_IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                            load_sync_state(&data_dir).to_status(false)
                        };
                        let mut val = json!(error_operation_result(status.clone(), err));
                        if let Some(obj) = val.as_object_mut() {
                            obj.insert(
                                "status".to_string(),
                                enrich_sync_status_json(&data_dir, &status),
                            );
                        }
                        let _ = proxy.send_event(UserEvent::ResolveIpc {
                            id: ipc_id,
                            ok: true,
                            payload: val,
                        });
                        return;
                    }
                }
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
                let _io_guard = SYNC_STATE_IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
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
                        let downgraded = state
                            .kdf
                            .as_ref()
                            .is_some_and(|cur| is_kdf_downgrade(cur, &env.kdf));
                        if downgraded && !allow_kdf_downgrade {
                            return Err(sync_err(
                                state.to_status(false),
                                "Rejected downward sync KDF parameter change unless explicitly confirmed.".to_string(),
                            ));
                        }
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
                    let counts = storage.apply_synced_snapshot(&state.records, &collections);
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
                emit_sync_status_event_enriched(&proxy, window_id, &data_dir, &status);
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
                Ok(ok_res) => {
                    let mut val = json!(ok_res);
                    if let Some(obj) = val.as_object_mut() {
                        obj.insert(
                            "status".to_string(),
                            enrich_sync_status_json(&data_dir, &ok_res.status),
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
                            enrich_sync_status_json(&data_dir, &status),
                        );
                    }
                    val
                }
            };
            let _ = proxy.send_event(UserEvent::ResolveIpc {
                id: ipc_id,
                ok: true,
                payload,
            });
        }) {
            let status = load_sync_state(&err_data_dir).to_status(false);
            let mut val = json!(error_operation_result(
                status.clone(),
                format!("Sync background worker unavailable: {pool_err}"),
            ));
            if let Some(obj) = val.as_object_mut() {
                obj.insert(
                    "status".to_string(),
                    enrich_sync_status_json(&err_data_dir, &status),
                );
            }
            let _ = err_proxy.send_event(UserEvent::ResolveIpc {
                id: err_ipc_id,
                ok: true,
                payload: val,
            });
        }
        IpcReply::Deferred
    }
}
