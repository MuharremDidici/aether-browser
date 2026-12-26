//! Auto-sync scheduler, configured-state cache, storage fingerprinting, and dirty-refresh engine hooks.

use super::super::BrowserEngine;
use super::byos::{merge_synced_open_tabs_into_tabs, spawn_byos_sync_task, ByosSyncJob};
use aether_core::models::{SavedTab, Workspace};
use aether_core::storage::StorageManager;
use aether_core::sync::{
    is_private_partition_or_workspace, load_sync_state, secure_wipe_file, wipe_sync_state_file,
    SyncLocalState,
};
use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant, UNIX_EPOCH};

pub(crate) const AUTO_SYNC_STARTUP_DELAY: Duration = Duration::from_secs(15);
pub(crate) const AUTO_SYNC_PERIODIC_INTERVAL: Duration = Duration::from_secs(600);
pub(crate) const AUTO_SYNC_DEBOUNCE: Duration = Duration::from_secs(30);

const AUTO_SYNC_CACHE_UNKNOWN: u8 = 0;
const AUTO_SYNC_CACHE_DISABLED: u8 = 1;
const AUTO_SYNC_CACHE_ENABLED: u8 = 2;

pub(super) static SYNC_STATE_IO_LOCK: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));
pub(super) static SYNC_IN_FLIGHT: AtomicBool = AtomicBool::new(false);
pub(super) static SYNC_ENGINE_DIRTY: AtomicBool = AtomicBool::new(false);
static BURN_GENERATIONS: LazyLock<Mutex<HashMap<String, u64>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn burn_gen_key(data_dir: &Path) -> String {
    data_dir.to_string_lossy().to_ascii_lowercase()
}

pub(super) fn current_burn_generation(data_dir: &Path) -> u64 {
    let key = burn_gen_key(data_dir);
    BURN_GENERATIONS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&key)
        .copied()
        .unwrap_or(0)
}

pub(super) fn bump_burn_generation(data_dir: &Path) {
    let key = burn_gen_key(data_dir);
    let mut map = BURN_GENERATIONS.lock().unwrap_or_else(|e| e.into_inner());
    let entry = map.entry(key).or_insert(0);
    *entry = entry.wrapping_add(1);
}
static AUTO_SYNC_CONFIGURED_CACHE: AtomicU8 = AtomicU8::new(AUTO_SYNC_CACHE_UNKNOWN);
pub(super) static AUTO_SYNC_OPTIONAL_MASK: AtomicU8 = AtomicU8::new(0);
pub(super) static SYNCED_OPEN_TABS_PENDING: LazyLock<Mutex<Option<Vec<SavedTab>>>> =
    LazyLock::new(|| Mutex::new(None));
pub(super) static AUTO_SYNC_SCHEDULER: LazyLock<Mutex<AutoSyncScheduler>> =
    LazyLock::new(|| Mutex::new(AutoSyncScheduler::new(Instant::now())));

const OPT_MASK_HISTORY: u8 = 1 << 0;
const OPT_MASK_OPEN_TABS: u8 = 1 << 1;
pub(super) const OPT_MASK_VAULT: u8 = 1 << 2;

pub(super) struct SyncInFlightGuard;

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
    pub(crate) last_fp_check: Option<Instant>,
}

impl AutoSyncScheduler {
    pub(crate) fn new(now: Instant) -> Self {
        Self {
            started_at: now,
            initial_check_done: false,
            last_sync_attempt: None,
            dirty_last_mutation: None,
            last_storage_fingerprint: None,
            last_fp_check: None,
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

pub(super) fn set_auto_sync_configured_cache(ready: bool) {
    AUTO_SYNC_CONFIGURED_CACHE.store(
        if ready {
            AUTO_SYNC_CACHE_ENABLED
        } else {
            AUTO_SYNC_CACHE_DISABLED
        },
        Ordering::Release,
    );
}

pub(super) fn update_auto_sync_cache_from_state(data_dir: &Path, state: &SyncLocalState) {
    let tier_cfg = super::byoc::load_sync_tier_config(data_dir);
    set_auto_sync_configured_cache(super::byoc::is_tier_auto_sync_ready(state, &tier_cfg));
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
            let tier_cfg = super::byoc::load_sync_tier_config(data_dir);
            let ready = super::byoc::is_tier_auto_sync_ready(&state, &tier_cfg);
            update_auto_sync_cache_from_state(data_dir, &state);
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

struct HashWriter<'a>(&'a mut DefaultHasher);

impl std::io::Write for HashWriter<'_> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        buf.hash(self.0);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

pub(super) fn compute_sync_storage_fingerprint(storage: &StorageManager) -> u64 {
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
        if ws.is_private || is_private_partition_or_workspace(&ws.partition) {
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

    fn canonicalize_json(val: serde_json::Value) -> serde_json::Value {
        match val {
            serde_json::Value::Object(map) => {
                let mut keys: Vec<String> = map.keys().cloned().collect();
                keys.sort_unstable();
                let mut sorted = serde_json::Map::with_capacity(keys.len());
                for k in keys {
                    if let Some(v) = map.get(&k) {
                        sorted.insert(k, canonicalize_json(v.clone()));
                    }
                }
                serde_json::Value::Object(sorted)
            }
            serde_json::Value::Array(items) => {
                serde_json::Value::Array(items.into_iter().map(canonicalize_json).collect())
            }
            other => other,
        }
    }
    let mut hw = HashWriter(&mut hasher);
    if let Ok(val) = serde_json::to_value(storage.settings_ref().redacted_for_ipc()) {
        let canonical = canonicalize_json(val);
        if let Err(err) = serde_json::to_writer(&mut hw, &canonical) {
            eprintln!("[aether-sync] warning: failed to hash redacted settings: {err}");
        }
    }

    let opt_mask = AUTO_SYNC_OPTIONAL_MASK.load(Ordering::Acquire);
    if (opt_mask & OPT_MASK_HISTORY) != 0 {
        let hist = storage.all_history();
        hist.len().hash(&mut hasher);
        for h in hist.iter().take(64) {
            h.id.hash(&mut hasher);
            h.visit_count.hash(&mut hasher);
            h.last_visited_at.hash(&mut hasher);
        }
    }
    if (opt_mask & OPT_MASK_OPEN_TABS) != 0 {
        if let Some(sess) = storage.session() {
            sess.tabs.len().hash(&mut hasher);
            for t in &sess.tabs {
                if !is_private_partition_or_workspace(&t.workspace_id) {
                    t.id.hash(&mut hasher);
                    t.url.hash(&mut hasher);
                    t.workspace_id.hash(&mut hasher);
                }
            }
        }
    }

    hasher.finish()
}

/// Overwrites and deletes `sync.state.json`, `sync_tier.json`, and `sync_v2_byoc.json`
/// during `security:panic-burn` or explicit reset.
pub(in crate::browser) fn wipe_sync_state(data_dir: &Path) {
    let _guard = SYNC_STATE_IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    bump_burn_generation(data_dir);
    super::handlers_deferred::cancel_active_pairing_watcher();
    wipe_sync_state_file(data_dir);
    secure_wipe_file(&data_dir.join("sync_tier.json"));
    secure_wipe_file(&data_dir.join("sync_v2_byoc.json"));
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

impl BrowserEngine {
    /// Checks for bookmark/settings/reading-list/workspace storage mutations when auto-sync is
    /// configured and marks the debounced auto-sync timer dirty without touching unconfigured profiles.
    pub(in crate::browser) fn detect_sync_storage_mutations(&self) {
        const SYNC_FP_POLL_INTERVAL: Duration = Duration::from_secs(15);
        if self.is_private_window_context()
            || !is_auto_sync_configured_cached(&self.runtime.data_dir)
        {
            return;
        }
        let now = Instant::now();
        if let Ok(mut sched) = AUTO_SYNC_SCHEDULER.lock() {
            if let Some(last_check) = sched.last_fp_check {
                if now.duration_since(last_check) < SYNC_FP_POLL_INTERVAL {
                    return;
                }
            }
            sched.last_fp_check = Some(now);
        }
        let (mut fp, vault_path_opt) = {
            let storage = self.storage_lock();
            let base_fp = compute_sync_storage_fingerprint(&storage);
            let vp = if (AUTO_SYNC_OPTIONAL_MASK.load(Ordering::Acquire) & OPT_MASK_VAULT) != 0 {
                Some(storage.data_dir().join("vault.enc.json"))
            } else {
                None
            };
            (base_fp, vp)
        };
        // Stat vault file outside `storage_lock()` so filesystem I/O never stalls storage readers.
        if let Some(vault_path) = vault_path_opt {
            if let Ok(meta) = std::fs::metadata(&vault_path) {
                let mut h = DefaultHasher::new();
                fp.hash(&mut h);
                meta.len().hash(&mut h);
                if let Ok(mtime) = meta.modified() {
                    if let Ok(dur) = mtime.duration_since(UNIX_EPOCH) {
                        dur.as_nanos().hash(&mut h);
                    }
                }
                fp = h.finish();
            }
        }
        if let Ok(mut sched) = AUTO_SYNC_SCHEDULER.lock() {
            match sched.last_storage_fingerprint {
                None => {
                    sched.last_storage_fingerprint = Some(fp);
                }
                Some(prev) if prev != fp => {
                    sched.last_storage_fingerprint = Some(fp);
                    sched.mark_dirty(now);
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

        let tier_cfg = super::byoc::load_sync_tier_config(&self.runtime.data_dir);
        let state_snapshot = load_sync_state(&self.runtime.data_dir);
        let active_tier = tier_cfg.tier.as_str();
        let is_tier1 = active_tier == "tier1-spake2"
            && super::byoc::resolve_tier1_relay_url(&tier_cfg, &state_snapshot, None).is_some();
        let is_tier2 = active_tier == "tier2-byoc";

        if is_tier1 || is_tier2 {
            let data_dir = self.runtime.data_dir.clone();
            let storage_arc = self.runtime.storage.clone();
            let vault_arc = self.runtime.vault.clone();
            let vault_write_gen = self.runtime.vault_write_gen.clone();
            let active_ws_id = self.tab_state.active_workspace_id.clone();
            let proxy_url = self.runtime.active_http_proxy_url();
            let proxy = self.proxy.clone();
            let window_id = self.window_id;
            let in_flight_guard = SyncInFlightGuard;
            let err_proxy = proxy.clone();
            let err_data_dir = data_dir.clone();
            if let Err(err) = crate::browser::bg_pool::shared_bg_io_pool().submit(move || {
                let _in_flight_guard = in_flight_guard;
                let start_status = load_sync_state(&data_dir).to_status(true);
                super::byoc::emit_sync_status_event_enriched(
                    &proxy,
                    window_id,
                    &data_dir,
                    &start_status,
                );
                let result = if is_tier1 {
                    super::byoc::run_relay_v2_sync_core_with_ctx(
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
                    super::byoc::run_byoc_sync_core_with_ctx(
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
                match result {
                    Ok(outcome) => {
                        super::byoc::emit_sync_status_event_enriched(
                            &proxy,
                            window_id,
                            &data_dir,
                            &outcome.status,
                        );
                    }
                    Err(boxed) => {
                        let (status, _) = *boxed;
                        super::byoc::emit_sync_status_event_enriched(
                            &proxy, window_id, &data_dir, &status,
                        );
                    }
                }
            }) {
                eprintln!("[aether-sync] failed to queue auto-sync task: {err}");
                let mut status = load_sync_state(&err_data_dir).to_status(false);
                status.last_error = Some(format!("Failed to queue auto-sync task: {err}"));
                super::byoc::emit_sync_status_event_enriched(
                    &err_proxy,
                    window_id,
                    &err_data_dir,
                    &status,
                );
            }
            return;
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
}
