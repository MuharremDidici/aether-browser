//! IPC handlers for the Zero-Knowledge E2EE Sync Engine (`sync:*` channels).

use super::{arg_str, BrowserEngine, IpcMessage, IpcReply};
use crate::events::UserEvent;
use aether_core::models::Workspace;
use aether_core::sync::{
    count_active_records, derive_sync_root_key, derive_sync_subkeys,
    filter_snapshot_by_collections, generate_recovery_secret, load_sync_state, merge_snapshots,
    normalize_sync_secret, open_envelope_with_passphrase, open_envelope_with_root_key,
    parse_and_normalize_recovery_secret, prune_expired_tombstones, random_sync_salt,
    read_sync_bundle_file, reconcile_local_storage, save_sync_state, seal_bearer_token_dpapi,
    seal_root_key_dpapi, seal_snapshot_with_passphrase, seal_snapshot_with_root_key,
    sync_now_millis, sync_with_byos, unseal_bearer_token_dpapi, unseal_root_key_dpapi,
    validate_sync_endpoint_syntax, wipe_sync_state_file, write_sync_bundle_atomic,
    zeroize_sync_string, SyncCollectionsConfig, SyncCounts, SyncKdfMeta, SyncLocalState,
    SyncStatus,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{LazyLock, Mutex};
use tao::window::WindowId;

static SYNC_STATE_IO_LOCK: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));
static SYNC_IN_FLIGHT: AtomicBool = AtomicBool::new(false);
static SYNC_ENGINE_DIRTY: AtomicBool = AtomicBool::new(false);

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SyncConfigPatch {
    collections: Option<SyncCollectionsPatch>,
    endpoint_url: Option<Value>,
    bearer_token: Option<Value>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SyncCollectionsPatch {
    bookmarks: Option<bool>,
    settings: Option<bool>,
    workspaces: Option<bool>,
    reading_list: Option<bool>,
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

impl BrowserEngine {
    /// Refreshes in-memory `workspaces`, `shield`, and `hibernation` policy after a background
    /// sync thread applies merged collections to `StorageManager`.
    pub(super) fn refresh_from_sync_if_dirty(&mut self) {
        if !SYNC_ENGINE_DIRTY.swap(false, Ordering::AcqRel) {
            return;
        }
        let (stored_ws, settings) = {
            let storage = self.storage_lock();
            (storage.workspaces(), storage.settings())
        };
        let private_ws: Vec<Workspace> = self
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
            self.workspaces = merged_ws;
            if !self
                .workspaces
                .iter()
                .any(|w| w.id == self.active_workspace_id)
            {
                self.active_workspace_id = self.workspaces[0].id.clone();
            }
        }
        if let Ok(mut sh) = self.shield.lock() {
            sh.update_config(settings.shield.clone());
        }
        self.hibernation_lock().update_policy(settings.eco.clone());
        self.block_heavy_media
            .store(settings.eco.block_heavy_media, Ordering::Relaxed);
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

                        let salt = random_sync_salt();
                        let kdf = SyncKdfMeta::new_scrypt(&salt);
                        let root_key = derive_sync_root_key(
                            &normalized_secret,
                            &salt,
                            kdf.log_n,
                            kdf.r,
                            kdf.p,
                        )
                        .map_err(|e| sync_err(state.to_status(false), e))?;
                        let subkeys = derive_sync_subkeys(&root_key, &salt)
                            .map_err(|e| sync_err(state.to_status(false), e))?;
                        let sealed_root = seal_root_key_dpapi(&root_key)
                            .map_err(|e| sync_err(state.to_status(false), e))?;

                        state.kdf = Some(kdf);
                        state.namespace_id = Some(subkeys.namespace_id);
                        state.encrypted_root_key = Some(sealed_root);
                        state.remote_etag = None;
                        state.last_error = None;
                        save_sync_state(&data_dir, &state)
                            .map_err(|e| sync_err(state.to_status(false), e))?;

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
                let active_ws_id = self.active_workspace_id.clone();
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
                            open_envelope_with_root_key(&env, &root_key)
                                .map_err(|e| sync_err(state.to_status(false), e))?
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
                let active_ws_id = self.active_workspace_id.clone();
                let proxy_url = self.runtime.active_http_proxy_url();
                let proxy_is_tor = crate::translator::active_proxy_is_tor();
                let proxy = self.proxy.clone();
                let window_id = self.window_id;
                let ipc_id = msg.id.clone();

                std::thread::spawn(move || {
                    let res = (|| -> Result<SyncOperationResult, SyncTaskErr> {
                        let _io_guard =
                            SYNC_STATE_IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                        let mut state = load_sync_state(&data_dir);
                        emit_sync_status_event(&proxy, window_id, &state.to_status(true));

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
                        let root_key = unseal_root_key_dpapi(enc_root)
                            .map_err(|e| sync_err(state.to_status(false), e))?;
                        let bearer_token = match state.encrypted_bearer_token.as_deref() {
                            Some(enc) if !enc.is_empty() => Some(
                                unseal_bearer_token_dpapi(enc)
                                    .map_err(|e| sync_err(state.to_status(false), e))?,
                            ),
                            _ => None,
                        };

                        let now_ms = sync_now_millis();
                        {
                            let storage = storage_arc.lock().unwrap_or_else(|e| e.into_inner());
                            reconcile_local_storage(&mut state, &storage, now_ms);
                        }

                        let sync_res = sync_with_byos(
                            &mut state,
                            &root_key,
                            &endpoint_url,
                            bearer_token.as_deref().map(|s| s.as_str()),
                            proxy_url.as_deref(),
                            proxy_is_tor,
                            now_ms,
                        );

                        if let Err(err) = sync_res {
                            state.last_error = Some(err.clone());
                            let _ = save_sync_state(&data_dir, &state);
                            let status = state.to_status(false);
                            emit_sync_status_event(&proxy, window_id, &status);
                            return Err(sync_err(status, err));
                        }

                        let collections = state.collections.clone();
                        let counts = {
                            let mut storage = storage_arc.lock().unwrap_or_else(|e| e.into_inner());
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
                        save_sync_state(&data_dir, &state)
                            .map_err(|e| sync_err(state.to_status(false), e))?;

                        let status = state.to_status(false);
                        emit_sync_status_event(&proxy, window_id, &status);
                        Ok(SyncOperationResult {
                            ok: true,
                            canceled: false,
                            revision: state.revision,
                            merged_counts: counts,
                            file_path: None,
                            error: None,
                            status,
                        })
                    })();

                    SYNC_IN_FLIGHT.store(false, Ordering::Release);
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
                Ok(json!(
                    state.to_status(SYNC_IN_FLIGHT.load(Ordering::Acquire))
                ))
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
                }

                if let Some(ep_val) = patch.endpoint_url {
                    match ep_val {
                        Value::Null => {
                            state.endpoint_url = None;
                            state.remote_etag = None;
                        }
                        Value::String(raw) => {
                            let trimmed = raw.trim();
                            if trimmed.is_empty() {
                                state.endpoint_url = None;
                                state.remote_etag = None;
                            } else {
                                let (_, normalized, _) = validate_sync_endpoint_syntax(trimmed)?;
                                if state.endpoint_url.as_deref() != Some(normalized.as_str()) {
                                    state.remote_etag = None;
                                }
                                state.endpoint_url = Some(normalized);
                            }
                        }
                        _ => return Err("endpointUrl must be a string or null".to_string()),
                    }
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
                    SyncLocalState::default().to_status(false)
                } else {
                    let mut state = load_sync_state(&self.runtime.data_dir);
                    state.encrypted_root_key = None;
                    state.encrypted_bearer_token = None;
                    state.endpoint_url = None;
                    state.kdf = None;
                    state.namespace_id = None;
                    state.remote_etag = None;
                    state.last_sync_at = None;
                    state.last_error = None;
                    state.revision = 0;
                    save_sync_state(&self.runtime.data_dir, &state)?;
                    state.to_status(false)
                };
                self.emit("event:sync-status-updated", json!(&status));
                Ok(json!(status))
            })(),
            _ => return None,
        };
        Some(res)
    }
}
