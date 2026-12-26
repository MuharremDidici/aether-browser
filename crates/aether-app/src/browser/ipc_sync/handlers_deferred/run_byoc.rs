//! Manual sync execution and BYOC folder picker deferred IPC handlers.

use super::super::super::{BrowserEngine, IpcMessage, IpcReply};
use super::super::byoc::{
    emit_sync_status_event_enriched, enrich_sync_status_json, load_sync_tier_config,
    resolve_byoc_provider_hint, resolve_tier1_relay_url, run_byoc_sync_core_with_ctx,
    run_relay_v2_sync_core_with_ctx, save_sync_tier_config, validate_safe_local_path,
};
use super::super::byos::{error_operation_result, spawn_byos_sync_task, ByosSyncJob};
use super::super::scheduler::{
    SyncInFlightGuard, AUTO_SYNC_SCHEDULER, SYNC_IN_FLIGHT, SYNC_STATE_IO_LOCK,
};
use crate::events::UserEvent;
use aether_core::sync::load_sync_state;
use serde_json::{json, Value};
use std::sync::atomic::Ordering;
use std::time::Instant;

impl BrowserEngine {
    pub(super) fn handle_sync_run_now(&mut self, msg: &IpcMessage) -> IpcReply {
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
            return IpcReply::Immediate(
                msg.id.clone(),
                true,
                json!(error_operation_result(
                    status,
                    "Sync is already in progress".to_string()
                )),
            );
        }

        if let Ok(mut sched) = AUTO_SYNC_SCHEDULER.lock() {
            sched.note_manual_sync(Instant::now());
        }

        let tier_cfg = load_sync_tier_config(&self.runtime.data_dir);
        let state_snapshot = load_sync_state(&self.runtime.data_dir);
        let use_relay = tier_cfg.tier == "tier1-spake2"
            && resolve_tier1_relay_url(&tier_cfg, &state_snapshot, None).is_some();
        let use_byoc = tier_cfg.tier == "tier2-byoc";

        if use_relay || use_byoc {
            let data_dir = self.runtime.data_dir.clone();
            let storage_arc = self.runtime.storage.clone();
            let vault_arc = self.runtime.vault.clone();
            let vault_write_gen = self.runtime.vault_write_gen.clone();
            let active_ws_id = self.tab_state.active_workspace_id.clone();
            let proxy_url = self.runtime.active_http_proxy_url();
            let proxy = self.proxy.clone();
            let window_id = self.window_id;
            let ipc_id = msg.id.clone();

            let err_proxy = self.proxy.clone();
            let err_data_dir = self.runtime.data_dir.clone();
            let err_ipc_id = msg.id.clone();
            if let Err(pool_err) = crate::browser::bg_pool::shared_bg_io_pool().submit(move || {
                let _in_flight = SyncInFlightGuard;
                let start_status = load_sync_state(&data_dir).to_status(true);
                emit_sync_status_event_enriched(&proxy, window_id, &data_dir, &start_status);

                let result = if use_relay {
                    run_relay_v2_sync_core_with_ctx(
                        &data_dir,
                        &storage_arc,
                        Some(&vault_arc),
                        Some(&vault_write_gen),
                        Some(&active_ws_id),
                        Some(&proxy),
                        window_id,
                        proxy_url.as_deref(),
                    )
                } else {
                    run_byoc_sync_core_with_ctx(
                        &data_dir,
                        &storage_arc,
                        Some(&vault_arc),
                        Some(&vault_write_gen),
                        Some(&active_ws_id),
                        Some(&proxy),
                        window_id,
                        None,
                        proxy_url.as_deref(),
                    )
                };
                let payload = match result {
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
            }) {
                SYNC_IN_FLIGHT.store(false, Ordering::Release);
                let status = load_sync_state(&err_data_dir).to_status(false);
                let mut err_val = json!(error_operation_result(
                    status.clone(),
                    format!("Sync background worker unavailable: {pool_err}"),
                ));
                if let Some(obj) = err_val.as_object_mut() {
                    obj.insert(
                        "status".to_string(),
                        enrich_sync_status_json(&err_data_dir, &status),
                    );
                }
                let _ = err_proxy.send_event(UserEvent::ResolveIpc {
                    id: err_ipc_id,
                    ok: true,
                    payload: err_val,
                });
            }
            return IpcReply::Deferred;
        }

        spawn_byos_sync_task(ByosSyncJob {
            data_dir: self.runtime.data_dir.clone(),
            storage_arc: self.runtime.storage.clone(),
            vault_arc: self.runtime.vault.clone(),
            vault_write_gen: self.runtime.vault_write_gen.clone(),
            active_ws_id: self.tab_state.active_workspace_id.clone(),
            proxy_url: self.runtime.active_http_proxy_url(),
            proxy: self.proxy.clone(),
            window_id: self.window_id,
            ipc_id: Some(msg.id.clone()),
            require_auto_sync_ready: false,
        });
        IpcReply::Deferred
    }

    pub(super) fn handle_sync_byoc_pick_folder(&mut self, msg: &IpcMessage) -> IpcReply {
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
            .filter(|s| validate_safe_local_path(s).is_ok())
            .map(String::from)
            .or_else(|| {
                let cfg = load_sync_tier_config(&self.runtime.data_dir);
                cfg.byoc_path
                    .filter(|p| validate_safe_local_path(p).is_ok())
                    .or_else(|| {
                        resolve_byoc_provider_hint(cfg.byoc_provider.as_deref())
                            .map(|p| p.to_string_lossy().into_owned())
                    })
            });
        let data_dir = self.runtime.data_dir.clone();
        let proxy = self.proxy.clone();
        let window_id = self.window_id;
        let ipc_id = msg.id.clone();

        let err_proxy = self.proxy.clone();
        let err_data_dir = self.runtime.data_dir.clone();
        let err_ipc_id = msg.id.clone();
        if let Err(pool_err) = crate::browser::bg_pool::shared_bg_io_pool().submit(move || {
            let picked =
                crate::webview2_hooks::pick_folder_dialog_with_owner(initial_dir.as_deref(), None);
            let payload = match picked {
                Some(path) if !path.trim().is_empty() => {
                    let clean = path.trim().to_string();
                    match validate_safe_local_path(&clean) {
                        Ok(_) => {
                            {
                                let _io_guard =
                                    SYNC_STATE_IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                                let mut cfg = load_sync_tier_config(&data_dir);
                                if cfg.tier.is_empty() {
                                    cfg.tier = "tier2-byoc".to_string();
                                }
                                cfg.byoc_path = Some(clean.clone());
                                if let Err(err) = save_sync_tier_config(&data_dir, &cfg) {
                                    eprintln!("[aether-sync] warning: failed to save picked BYOC folder config: {err}");
                                }
                                let status = load_sync_state(&data_dir)
                                    .to_status(SYNC_IN_FLIGHT.load(Ordering::Acquire));
                                emit_sync_status_event_enriched(
                                    &proxy, window_id, &data_dir, &status,
                                );
                            }
                            json!({ "canceled": false, "path": clean })
                        }
                        Err(err) => json!({ "canceled": true, "error": err }),
                    }
                }
                _ => json!({ "canceled": true }),
            };
            let _ = proxy.send_event(UserEvent::ResolveIpc {
                id: ipc_id,
                ok: true,
                payload,
            });
        }) {
            let _ = err_data_dir;
            let _ = err_proxy.send_event(UserEvent::ResolveIpc {
                id: err_ipc_id,
                ok: true,
                payload: json!({
                    "canceled": true,
                    "error": format!("Sync background worker unavailable: {pool_err}"),
                }),
            });
        }
        IpcReply::Deferred
    }

    pub(super) fn handle_sync_byoc_sync_now(&mut self, msg: &IpcMessage) -> IpcReply {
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

        if let Some(ref ov) = folder_override {
            let is_url = ov.starts_with("https://") || ov.starts_with("http://");
            let check = if is_url {
                aether_core::byoc_sync::ByocWebDavTransport::validate_url_syntax(ov).map(|_| ())
            } else {
                validate_safe_local_path(ov).map(|_| ())
            };
            if let Err(err) = check {
                let status = {
                    let _g = SYNC_STATE_IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                    load_sync_state(&self.runtime.data_dir).to_status(false)
                };
                return IpcReply::Immediate(
                    msg.id.clone(),
                    true,
                    json!(error_operation_result(status, err)),
                );
            }
        }

        if SYNC_IN_FLIGHT
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            let status = {
                let _g = SYNC_STATE_IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                load_sync_state(&self.runtime.data_dir).to_status(true)
            };
            return IpcReply::Immediate(
                msg.id.clone(),
                true,
                json!(error_operation_result(
                    status,
                    "Sync is already in progress".to_string()
                )),
            );
        }

        let data_dir = self.runtime.data_dir.clone();
        let storage_arc = self.runtime.storage.clone();
        let vault_arc = self.runtime.vault.clone();
        let vault_write_gen = self.runtime.vault_write_gen.clone();
        let active_ws_id = self.tab_state.active_workspace_id.clone();
        let proxy_url = self.runtime.active_http_proxy_url();
        let proxy = self.proxy.clone();
        let window_id = self.window_id;
        let ipc_id = msg.id.clone();

        let err_proxy = self.proxy.clone();
        let err_data_dir = self.runtime.data_dir.clone();
        let err_ipc_id = msg.id.clone();
        if let Err(pool_err) = crate::browser::bg_pool::shared_bg_io_pool().submit(move || {
            let _in_flight = SyncInFlightGuard;
            let start_status = load_sync_state(&data_dir).to_status(true);
            emit_sync_status_event_enriched(&proxy, window_id, &data_dir, &start_status);

            let payload = match run_byoc_sync_core_with_ctx(
                &data_dir,
                &storage_arc,
                Some(&vault_arc),
                Some(&vault_write_gen),
                Some(&active_ws_id),
                Some(&proxy),
                window_id,
                folder_override.as_deref(),
                proxy_url.as_deref(),
            ) {
                Ok(outcome) => {
                    emit_sync_status_event_enriched(&proxy, window_id, &data_dir, &outcome.status);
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
        }) {
            SYNC_IN_FLIGHT.store(false, Ordering::Release);
            let status = load_sync_state(&err_data_dir).to_status(false);
            let mut err_val = json!(error_operation_result(
                status.clone(),
                format!("Sync background worker unavailable: {pool_err}"),
            ));
            if let Some(obj) = err_val.as_object_mut() {
                obj.insert(
                    "status".to_string(),
                    enrich_sync_status_json(&err_data_dir, &status),
                );
            }
            let _ = err_proxy.send_event(UserEvent::ResolveIpc {
                id: err_ipc_id,
                ok: true,
                payload: err_val,
            });
        }
        IpcReply::Deferred
    }
}
