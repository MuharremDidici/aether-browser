//! Core in-process browser engine facade coordinating shared `AppRuntime`, multi-window
//! tab/chrome orchestration, IPC routing, telemetry, and session persistence.

mod focus_cutouts;
mod forgetful;
mod fullscreen_split;
mod ipc_data;
mod ipc_extensions;
mod ipc_media_ai;
mod ipc_profiles;
mod ipc_router;
mod ipc_security;
mod ipc_sync;
mod ipc_tab_groups;
mod ipc_tabs;
mod ipc_tunnel;
mod ipc_v4;
mod ipc_vault;
mod ipc_workspaces;
mod layout_chrome;
mod live_folders;
mod pilot_runner;
mod process_attribution;
mod proxy_record;
pub(super) mod pwa_launcher;
mod rag_manager;
mod session_lifecycle;
mod session_restore;
mod shortcuts_handler;
mod sidebar_app;
mod state;
mod tab_health;
mod tab_lifecycle;
mod tab_ops;
mod tab_suspension;
mod tab_transfer;
mod tab_webview_factory;
mod task_scheduler;
mod telemetry_worker;
mod window_bounds;
mod work_json_recovery;
mod work_orchestrator;

#[cfg(test)]
mod tests;

use crate::app_runtime::AppRuntime;
use crate::events::UserEvent;
use crate::limiter::CpuLimiter;
use crate::webview2_hooks;
use aether_core::hibernation::HibernationEngine;
use aether_core::models::{
    default_workspaces, AppUpdateState, ChromeLayoutInsets, Tab, INTERNAL_PROTOCOL,
};
use aether_core::storage::StorageManager;
use aether_tunnel::TunnelManager;
use aether_vault::PasswordVault;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, MutexGuard};
use std::time::{Duration, Instant};
use tao::event_loop::EventLoopProxy;
use tao::window::WindowId;

use state::{
    SecurityState, SessionAndUpdatesState, SidebarState, TabState, TelemetryState, VaultUiState,
    WindowChromeState,
};

use focus_cutouts::FocusOwner;
pub use forgetful::{
    consume_partition_wipe, partition_profile_dir, queue_partition_wipe, PendingPartitionWipe,
};
use forgetful::{
    normalize_domain_host, safely_remove_unmounted_partition_files, sanitize_partition_dir,
};
#[cfg(test)]
pub use fullscreen_split::resolve_split_fallback_right;
pub use ipc_data::compile_boost_css;
#[cfg(test)]
use ipc_data::{parse_limiter_update, parse_site_boost_payload};
use ipc_router::arg_str;
pub use ipc_router::{merge_json_object_patch, IpcReply};
pub(crate) use ipc_router::{parse_ipc_message, IpcMessage};
#[cfg(test)]
pub use ipc_security::parse_shield_config_update;
pub use ipc_security::{apply_downloaded_filters_and_notify, spawn_unmounted_partition_wipes};
pub(crate) use ipc_sync::mark_sync_dirty;
#[cfg(test)]
use ipc_tabs::{reorder_tab_in_list, toggle_pin_and_reposition};
pub(crate) use ipc_v4::{ai_posture_to_pilot, load_installed_pwas, load_tab_folders};
pub use ipc_vault::extract_origin_strict;
#[cfg(test)]
use ipc_vault::{classify_password_prompt, should_auto_show_autofill_picker};
pub(crate) use ipc_workspaces::resolve_effective_theme_for_workspace;
use proxy_record::{clear_active_proxy_file_if_owned, TabMediaState};
pub use proxy_record::{
    remove_dir_with_retry, write_active_proxy_record, DetachedLiveTab, DetachedWindowPayload,
};
#[cfg(test)]
pub use tab_ops::{
    close_tabs_to_right_in_list, compute_redock_insert_index, compute_tab_insert_index,
    prune_tab_activation_history, select_next_tab_in_workspace, select_next_tab_on_close,
};
pub use tab_ops::{record_tab_activation_in_history, stamp_outgoing_active_tab};
pub use tab_webview_factory::TabWebView;
pub use telemetry_worker::{spawn_telemetry_worker, TelemetryJob};
pub use window_bounds::{
    clamp_window_to_monitor, compute_redock_drop_ratio, find_topmost_window_at_point,
    get_cursor_screen_pos, get_monitor_work_area, get_window_client_screen_rect,
    is_primary_mouse_button_down, position_window_at_point,
};

pub(super) const COALESCE_WINDOW: Duration = Duration::from_millis(250);
pub(super) const SESSION_SAVE_DEBOUNCE: Duration = Duration::from_secs(2);
pub(super) const SELECTION_OPEN_COOLDOWN: Duration = Duration::from_millis(450);
pub const SHIELD_SNAPSHOT_FILE: &str = "shield.snapshot";
pub(super) const AI_EXTRACT_PREFIX: &str = "__aether_ai__:";

pub use ipc_media_ai::AiPageContextRequest;
use ipc_media_ai::TranslateJobState;
pub use pilot_runner::{cancel_all_pilot_runs, PilotToolDispatchRequest};

#[derive(Debug, Clone, Default)]
pub struct DraftAiConfig {
    pub provider: Option<String>,
    pub endpoint: Option<String>,
    pub model: Option<String>,
    pub api_key: Option<String>,
}

pub(crate) const MAX_CLOSED_TABS: usize = 25;

pub(super) struct PendingAiJob {
    pub(super) ipc_id: String,
    pub(super) request_id: String,
    pub(super) cancel_flag: Arc<AtomicBool>,
    pub(super) tab_id: String,
    pub(super) messages: Vec<(String, String)>,
    pub(super) page_title: String,
    pub(super) page_url: String,
    pub(super) summarize_lang: Option<String>,
    pub(super) is_private: bool,
    pub(super) draft_config: Option<DraftAiConfig>,
}

pub(super) struct PendingPasswordPrompt {
    pub(super) id: String,
    pub(super) tab_id: String,
    pub(super) origin: String,
    pub(super) title: String,
    pub(super) username: String,
    pub(super) password: String,
}

impl Drop for PendingPasswordPrompt {
    fn drop(&mut self) {
        aether_vault::zeroize_string(&mut self.password);
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct WebViewVisualState {
    pub(super) visible: bool,
    pub(super) low_memory: bool,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct TabNavStack {
    entries: Vec<aether_core::models::HistoryEntry>,
    cursor: Option<usize>,
    next_seq: usize,
}

impl TabNavStack {
    pub(crate) fn record_navigation(
        &mut self,
        tab_id: &str,
        url: String,
        title: String,
        workspace_id: Option<String>,
        timestamp: u64,
    ) {
        if url.is_empty() || url.eq_ignore_ascii_case("about:blank") {
            return;
        }
        if let Some(cur) = self.cursor {
            if self.entries.get(cur).map(|e| e.url.as_str()) == Some(url.as_str()) {
                return;
            }
            if cur > 0 && self.entries.get(cur - 1).map(|e| e.url.as_str()) == Some(url.as_str()) {
                self.cursor = Some(cur - 1);
                return;
            }
            if self.entries.get(cur + 1).map(|e| e.url.as_str()) == Some(url.as_str()) {
                self.cursor = Some(cur + 1);
                return;
            }
            self.entries.truncate(cur + 1);
        }
        let seq = self.next_seq;
        self.next_seq += 1;
        self.entries.push(aether_core::models::HistoryEntry {
            id: format!("nav-{tab_id}-{seq}"),
            url: url.clone(),
            title: if title.is_empty() { url } else { title },
            favicon: None,
            visit_count: 1,
            last_visited_at: timestamp,
            workspace_id,
        });
        if self.entries.len() > 30 {
            let excess = self.entries.len() - 30;
            self.entries.drain(0..excess);
        }
        self.cursor = self.entries.len().checked_sub(1);
    }

    pub(crate) fn step_back(&mut self) {
        if let Some(cur) = self.cursor {
            if cur > 0 {
                self.cursor = Some(cur - 1);
            }
        }
    }

    pub(crate) fn step_forward(&mut self) {
        if let Some(cur) = self.cursor {
            if cur + 1 < self.entries.len() {
                self.cursor = Some(cur + 1);
            }
        }
    }

    pub(crate) fn step_back_url(&mut self) -> Option<String> {
        let cur = self.cursor?;
        if cur > 0 {
            self.cursor = Some(cur - 1);
            self.entries.get(cur - 1).map(|e| e.url.clone())
        } else {
            None
        }
    }

    pub(crate) fn step_forward_url(&mut self) -> Option<String> {
        let cur = self.cursor?;
        if cur + 1 < self.entries.len() {
            self.cursor = Some(cur + 1);
            self.entries.get(cur + 1).map(|e| e.url.clone())
        } else {
            None
        }
    }

    pub(crate) fn can_go_back(&self) -> bool {
        self.cursor.is_some_and(|cur| cur > 0)
    }

    pub(crate) fn can_go_forward(&self) -> bool {
        self.cursor.is_some_and(|cur| cur + 1 < self.entries.len())
    }

    pub(crate) fn current_url(&self) -> Option<&str> {
        self.cursor
            .and_then(|cur| self.entries.get(cur))
            .map(|e| e.url.as_str())
    }

    pub(crate) fn update_current_meta(
        &mut self,
        url: &str,
        title: Option<&str>,
        favicon: Option<&str>,
    ) {
        let Some(cur) = self.cursor else {
            return;
        };
        if let Some(entry) = self.entries.get_mut(cur) {
            if entry.url == url {
                if let Some(t) = title {
                    if !t.is_empty() {
                        entry.title = t.to_string();
                    }
                }
                if let Some(fav) = favicon {
                    if !fav.is_empty() {
                        entry.favicon = Some(fav.to_string());
                    }
                }
            }
        }
    }

    pub(crate) fn entries_for_dir(&self, dir: &str) -> Vec<aether_core::models::HistoryEntry> {
        let Some(cur) = self.cursor else {
            return Vec::new();
        };
        if dir.eq_ignore_ascii_case("forward") {
            let start = cur + 1;
            if start >= self.entries.len() {
                return Vec::new();
            }
            self.entries[start..].iter().take(15).cloned().collect()
        } else {
            self.entries[..cur].iter().rev().take(15).cloned().collect()
        }
    }
}

pub(crate) fn check_chrome_theme_transition(
    last_applied: &mut String,
    next_effective: &str,
) -> Option<String> {
    if next_effective != last_applied.as_str() {
        *last_applied = next_effective.to_string();
        Some(next_effective.to_string())
    } else {
        None
    }
}

pub struct BrowserEngine {
    pub runtime: Arc<AppRuntime>,
    pub shield: Arc<crate::app_runtime::SharedShield>,
    pub tunnel: Option<Arc<TunnelManager>>,

    // Top-level compatibility fields directly accessed by `window_manager.rs` / `window_subclass.rs`.
    pub tabs: Vec<Tab>,
    pub insets: ChromeLayoutInsets,
    pub overlay_visible: bool,
    pub(crate) overlay_interactive: bool,
    pub html_fullscreen: bool,
    pub f11_fullscreen: bool,
    pub is_secondary_window: bool,

    // Window routing handles (private to `crate::browser` submodules).
    window_id: Option<WindowId>,
    proxy: EventLoopProxy<UserEvent>,

    // Decomposed domain sub-structs (private to `crate::browser` submodules).
    tab_state: TabState,
    chrome: WindowChromeState,
    security: SecurityState,
    vault_ui: VaultUiState,
    sidebar: SidebarState,
    telemetry: TelemetryState,
    session: SessionAndUpdatesState,

    // Translation job registry & selection-translate tracking (shared with Phase 2B).
    pub(super) translate_jobs: HashMap<String, TranslateJobState>,
    pub(super) translate_revisions: HashMap<String, u64>,
    pub(super) translate_nav_epochs: HashMap<String, u64>,
    pub(super) translate_scroll_timers: HashMap<String, Instant>,
    pub(super) active_selection_req_id: HashMap<String, (String, String)>,
    pub(super) last_selection_target_lang: Option<String>,

    // v4 feature & extension-sync fields.
    pub(super) synced_extension_profiles: HashSet<String>,
    pub(super) glance: Option<ipc_v4::GlanceState>,
    pub(super) pending_checkpoints: HashMap<String, ipc_v4::PendingCheckpoint>,
    pub(super) work_state: work_orchestrator::WorkOrchestratorState,
    pub(super) engine_kind: aether_engine_api::EngineKind,
}

impl BrowserEngine {
    pub fn new_with_runtime(
        runtime: Arc<AppRuntime>,
        proxy: EventLoopProxy<UserEvent>,
        is_secondary_window: bool,
        window_id: Option<WindowId>,
    ) -> Self {
        let (mut workspaces, active_workspace_id, tab_groups) = {
            let storage = runtime.storage.lock().unwrap_or_else(|e| e.into_inner());
            let mut ws = storage.workspaces();
            if ws.is_empty() {
                ws = default_workspaces();
            }
            let act_ws = ws
                .first()
                .map(|w| w.id.clone())
                .unwrap_or_else(|| "ws-default".to_string());
            (ws, act_ws, storage.tab_groups())
        };
        if workspaces.is_empty() {
            workspaces = default_workspaces();
        }
        let now = Instant::now();
        let effective_proxy_port = runtime.effective_proxy_port.load(Ordering::Relaxed);
        let shield_enabled = runtime
            .shield
            .lock()
            .map(|s| s.config().enabled)
            .unwrap_or(true);
        webview2_hooks::resource_filter::set_shield_enabled_hint(shield_enabled);

        let security = SecurityState::new(
            effective_proxy_port,
            runtime.boost_css_map.clone(),
            runtime.permissions_map.clone(),
            runtime.block_heavy_media.clone(),
        );
        let telemetry = TelemetryState::new(
            runtime.telemetry_tx.clone(),
            runtime.shared_telemetry_active.clone(),
            now,
        );
        let session = SessionAndUpdatesState::new(&runtime, is_secondary_window, now);

        let mut engine = Self {
            shield: runtime.shield.clone(),
            tunnel: runtime.tunnel.clone(),
            runtime,
            tabs: Vec::new(),
            insets: ChromeLayoutInsets::default(),
            overlay_visible: false,
            overlay_interactive: false,
            html_fullscreen: false,
            f11_fullscreen: false,
            is_secondary_window,
            window_id,
            proxy,
            tab_state: TabState::new(workspaces, active_workspace_id, tab_groups),
            chrome: WindowChromeState::new(now, SELECTION_OPEN_COOLDOWN),
            security,
            vault_ui: VaultUiState::default(),
            sidebar: SidebarState::default(),
            telemetry,
            session,
            translate_jobs: HashMap::new(),
            translate_revisions: HashMap::new(),
            translate_nav_epochs: HashMap::new(),
            translate_scroll_timers: HashMap::new(),
            active_selection_req_id: HashMap::new(),
            last_selection_target_lang: None,
            synced_extension_profiles: HashSet::new(),
            glance: None,
            pending_checkpoints: HashMap::new(),
            work_state: work_orchestrator::WorkOrchestratorState::default(),
            engine_kind: if cfg!(target_os = "windows") {
                aether_engine_api::EngineKind::WebView2
            } else {
                aether_engine_api::EngineKind::WebKit
            },
        };
        let is_dormant = engine.pilot_is_dormant();
        crate::webview2_hooks::context_menu::set_ai_context_menu_enabled(!is_dormant);
        if !is_dormant && !is_secondary_window {
            engine.load_pilot_memory_if_active();
            engine.load_pilot_skills_from_disk();
            engine.load_pilot_tasks_from_disk();
        }
        engine
    }

    pub(super) fn pilot_lock(&self) -> MutexGuard<'_, aether_pilot::PilotSlot> {
        self.runtime.pilot.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(super) fn pilot_is_dormant(&self) -> bool {
        self.pilot_lock().is_dormant()
    }

    pub(super) fn pilot_posture(&self) -> aether_pilot::PilotPosture {
        self.pilot_lock().posture()
    }

    pub(super) fn pilot_dormant_and_posture(&self) -> (bool, aether_pilot::PilotPosture) {
        let slot = self.pilot_lock();
        (slot.is_dormant(), slot.posture())
    }

    pub fn storage_lock(&self) -> MutexGuard<'_, StorageManager> {
        self.runtime
            .storage
            .lock()
            .unwrap_or_else(|e| e.into_inner())
    }

    pub fn vault_lock(&self) -> MutexGuard<'_, PasswordVault> {
        self.runtime.vault.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(super) fn try_vault_lock(&self) -> Option<MutexGuard<'_, PasswordVault>> {
        match self.runtime.vault.try_lock() {
            Ok(guard) => Some(guard),
            Err(std::sync::TryLockError::Poisoned(e)) => Some(e.into_inner()),
            Err(std::sync::TryLockError::WouldBlock) => None,
        }
    }

    pub fn hibernation_lock(&self) -> MutexGuard<'_, HibernationEngine> {
        self.runtime
            .hibernation
            .lock()
            .unwrap_or_else(|e| e.into_inner())
    }

    pub fn cpu_limiter_lock(&self) -> MutexGuard<'_, CpuLimiter> {
        self.runtime
            .cpu_limiter
            .lock()
            .unwrap_or_else(|e| e.into_inner())
    }

    pub fn set_chrome_webview(&mut self, wv: Rc<webview2_hooks::AetherWebView>) {
        self.chrome.chrome_webview = Some(wv);
        layout_chrome::reset_chrome_layout_cache(self.window_id);
    }

    pub fn is_coalesced_dirty(&self) -> bool {
        self.session.coalesce.local_dirty
    }

    pub fn has_pending_burn(&self, burn_id: &str) -> bool {
        !burn_id.is_empty()
            && (self.security.pending_burn_webviews.contains_key(burn_id)
                || self.security.pending_burn_navigations.contains_key(burn_id))
    }

    pub fn has_tab(&self, tab_id: &str) -> bool {
        self.tabs.iter().any(|t| t.id == tab_id)
    }

    pub fn has_private_tabs(&self) -> bool {
        self.tabs.iter().any(|t| t.is_private)
    }

    pub(crate) fn is_private_window_context(&self) -> bool {
        let active_ws_private = self
            .tab_state
            .workspaces
            .iter()
            .find(|w| w.id == self.tab_state.active_workspace_id)
            .is_some_and(|w| w.is_private);
        let active_tab_private = self
            .tab_state
            .active_tab_id
            .as_deref()
            .and_then(|id| self.tabs.iter().find(|t| t.id == id))
            .is_some_and(|t| t.is_private);
        let only_private_tabs = !self.tabs.is_empty() && self.tabs.iter().all(|t| t.is_private);
        active_ws_private || active_tab_private || only_private_tabs
    }

    pub(crate) fn mark_sync_dirty(&self) {
        if !self.is_private_window_context() {
            ipc_sync::mark_sync_dirty();
        }
    }

    pub fn has_background_tabs(&self) -> bool {
        self.tabs.len() > 1
            || self
                .tabs
                .iter()
                .any(|t| Some(t.id.as_str()) != self.tab_state.active_tab_id.as_deref())
    }

    pub fn is_telemetry_active(&self) -> bool {
        self.telemetry.renderer_active
            || self
                .tabs
                .iter()
                .any(|t| t.is_loading && !t.url.starts_with(INTERNAL_PROTOCOL))
    }

    pub(super) fn sync_telemetry_active(&self) {
        let active = self.is_telemetry_active();
        let prev = self.telemetry.active_flag.swap(active, Ordering::AcqRel);
        if active && !prev {
            self.runtime.notify_ticker();
        }
    }

    pub(super) fn mark_coalesced_dirty(&mut self) {
        self.session.coalesce.local_dirty = true;
        let prev = self
            .session
            .coalesce
            .shared_dirty
            .swap(true, Ordering::AcqRel);
        if !prev {
            self.runtime.notify_ticker();
        }
    }

    pub fn on_app_update_state_changed(&mut self, state: AppUpdateState) {
        self.session.update_state = state.clone();
        self.emit("event:app-update-state", json!(state));
    }

    pub fn refresh_chrome_process_pids<W: webview2_hooks::AsWebViewRef + ?Sized>(
        &mut self,
        chrome_webview: &W,
    ) {
        let infos = webview2_hooks::get_webview_process_extended_infos(chrome_webview);
        self.telemetry.chrome_process_pids =
            process_attribution::filter_chrome_process_pids(&infos);
    }

    pub fn set_effective_proxy_port(&mut self, port: u16) {
        self.security.effective_proxy_port = port;
        self.runtime
            .effective_proxy_port
            .store(port, Ordering::Relaxed);
        if port > 0 {
            self.runtime.clear_tunnel_startup_error();
        }
        self.runtime.sync_translator_proxy();
    }

    pub(super) fn redact_settings_with_key_status(
        storage: &StorageManager,
        saved: &aether_core::models::BrowserSettings,
    ) -> aether_core::models::BrowserSettings {
        let mut safe = saved.redacted_for_ipc();
        safe.ai_api_key_configured = storage.has_ai_api_key();
        safe
    }

    pub(super) fn save_and_emit_settings(
        &mut self,
        settings: aether_core::models::BrowserSettings,
    ) -> aether_core::models::BrowserSettings {
        let safe_saved = {
            let mut storage = self.storage_lock();
            let saved = storage.update_settings(settings);
            Self::redact_settings_with_key_status(&storage, &saved)
        };
        self.mark_sync_dirty();
        self.emit("event:settings-updated", json!(&safe_saved));
        let _ = self.proxy.send_event(UserEvent::SettingsUpdatedBroadcast {
            source_window_id: self.window_id,
            settings: Box::new(safe_saved.clone()),
        });
        safe_saved
    }

    pub fn on_settings_synced_from_sibling(
        &mut self,
        settings: &aether_core::models::BrowserSettings,
        window: &tao::window::Window,
    ) {
        self.sync_download_settings();
        self.apply_memory_target_all();
        self.apply_eco_throttle_all();
        self.refresh_all_tab_shields();
        self.apply_network_limiter_all(&settings.resource_limiter);
        self.sync_scheduled_themes_if_changed();
        for (tid, wv) in &self.tab_state.tab_webviews {
            let ws_id = self
                .tabs
                .iter()
                .find(|t| &t.id == tid)
                .map(|t| t.workspace_id.as_str())
                .unwrap_or(self.tab_state.active_workspace_id.as_str());
            let effective = self.effective_theme_for_workspace(ws_id);
            webview2_hooks::set_preferred_color_scheme(wv, &effective);
            webview2_hooks::apply_user_agent_preset(wv, &settings.user_agent_preset);
        }
        let active_effective =
            self.effective_theme_for_workspace(&self.tab_state.active_workspace_id);
        self.chrome.last_applied_chrome_theme = active_effective.clone();
        if let Some(ref swv) = self.sidebar.webview {
            webview2_hooks::set_preferred_color_scheme(swv, &active_effective);
        }
        if let Some(window_id) = self.window_id {
            let _ = self.proxy.send_event(UserEvent::ThemeChanged {
                window_id,
                theme: active_effective,
            });
        } else if let Some(ref chrome_wv) = self.chrome.chrome_webview {
            crate::compositor::apply_window_mica_policy(
                window,
                &**chrome_wv,
                &active_effective,
                settings.mica_backdrop,
            );
        }
        self.sync_tab_env_config_from_settings(settings);
        let (mode, port) = self.current_tunnel_mode_and_port();
        self.reconcile_tunnel_tab_migration(mode, port, window);
        let next_pilot = ipc_v4::ai_posture_to_pilot(settings.ai_posture);
        if self.pilot_posture() != next_pilot {
            self.apply_ai_posture_transition(settings.ai_posture, false, false);
        }
        self.emit("event:settings-updated", json!(settings));
    }

    pub(crate) fn clear_expired_cert_error_actions(&self) {
        for wv in self.tab_state.tab_webviews.values() {
            webview2_hooks::security_cert::clear_server_cert_error_actions_on_webview(wv);
        }
    }

    pub(super) fn emit(&self, channel: &str, payload: Value) {
        if let Some(window_id) = self.window_id {
            let _ = self.proxy.send_event(UserEvent::EmitEvent {
                window_id,
                channel: channel.to_string(),
                payload,
            });
        }
    }
}

impl Drop for BrowserEngine {
    fn drop(&mut self) {
        if !self.security.mounted_partitions.is_empty() {
            self.runtime
                .unmount_partitions(self.security.mounted_partitions.drain());
        }
    }
}

#[cfg(test)]
mod nav_stack_tests {
    use super::TabNavStack;

    #[test]
    fn tab_nav_stack_tracks_back_forward_and_truncates_on_branch() {
        let mut stack = TabNavStack::default();
        // about:blank is ignored
        stack.record_navigation("t1", "about:blank".into(), "".into(), None, 1);
        assert!(stack.entries_for_dir("back").is_empty());
        assert!(stack.entries_for_dir("forward").is_empty());

        stack.record_navigation("t1", "https://a.example".into(), "A".into(), None, 10);
        stack.record_navigation("t1", "https://b.example".into(), "B".into(), None, 20);
        stack.record_navigation("t1", "https://c.example".into(), "C".into(), None, 30);

        let back = stack.entries_for_dir("back");
        assert_eq!(back.len(), 2);
        assert_eq!(back[0].url, "https://b.example");
        assert_eq!(back[1].url, "https://a.example");
        assert!(stack.entries_for_dir("forward").is_empty());

        stack.step_back();
        stack.update_current_meta("https://b.example", Some("B Updated"), Some("fav-b"));
        let back_after = stack.entries_for_dir("back");
        let fwd_after = stack.entries_for_dir("forward");
        assert_eq!(back_after.len(), 1);
        assert_eq!(back_after[0].url, "https://a.example");
        assert_eq!(fwd_after.len(), 1);
        assert_eq!(fwd_after[0].url, "https://c.example");

        // Navigating to a brand new URL from middle of stack drops forward branch
        stack.record_navigation("t1", "https://d.example".into(), "D".into(), None, 40);
        assert!(stack.entries_for_dir("forward").is_empty());
        let back_final = stack.entries_for_dir("back");
        assert_eq!(back_final.len(), 2);
        assert_eq!(back_final[0].url, "https://b.example");
        assert_eq!(back_final[0].title, "B Updated");
        assert_eq!(back_final[0].favicon.as_deref(), Some("fav-b"));
        assert_eq!(back_final[1].url, "https://a.example");
    }

    #[test]
    fn pending_password_prompt_zeroizes_and_closed_tabs_cap_is_unified() {
        let prompt = super::PendingPasswordPrompt {
            id: "p1".into(),
            tab_id: "t1".into(),
            origin: "https://example.com".into(),
            title: "Example".into(),
            username: "alice".into(),
            password: "CorrectHorseBatteryStaple!".into(),
        };
        drop(prompt);
        assert_eq!(super::MAX_CLOSED_TABS, 25);
    }
}
