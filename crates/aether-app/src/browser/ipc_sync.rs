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
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};
use tao::window::WindowId;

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
static AUTO_SYNC_SCHEDULER: LazyLock<Mutex<AutoSyncScheduler>> =
    LazyLock::new(|| Mutex::new(AutoSyncScheduler::new(Instant::now())));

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

fn compute_sync_storage_fingerprint(storage: &aether_core::storage::StorageManager) -> u64 {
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
    set_auto_sync_configured_cache(false);
    if let Ok(mut sched) = AUTO_SYNC_SCHEDULER.lock() {
        sched.reset_runtime_state(Instant::now());
    }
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

struct ByosSyncJob {
    data_dir: PathBuf,
    storage_arc: Arc<Mutex<aether_core::storage::StorageManager>>,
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
        if self.shutdown_done || self.is_private_window_context() {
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
            active_ws_id: self.active_workspace_id.clone(),
            proxy_url: self.runtime.active_http_proxy_url(),
            proxy_is_tor: crate::translator::active_proxy_is_tor(),
            proxy: self.proxy.clone(),
            window_id: self.window_id,
            ipc_id: None,
            require_auto_sync_ready: true,
        });
    }

    /// Refreshes in-memory `workspaces`, `shield`, and `hibernation` policy after a background
    /// sync thread applies merged collections to `StorageManager`.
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

                if let Ok(mut sched) = AUTO_SYNC_SCHEDULER.lock() {
                    sched.note_manual_sync(Instant::now());
                }

                spawn_byos_sync_task(ByosSyncJob {
                    data_dir: self.runtime.data_dir.clone(),
                    storage_arc: self.runtime.storage.clone(),
                    active_ws_id: self.active_workspace_id.clone(),
                    proxy_url: self.runtime.active_http_proxy_url(),
                    proxy_is_tor: crate::translator::active_proxy_is_tor(),
                    proxy: self.proxy.clone(),
                    window_id: self.window_id,
                    ipc_id: Some(msg.id.clone()),
                    require_auto_sync_ready: false,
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
            _ => return None,
        };
        Some(res)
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
}
