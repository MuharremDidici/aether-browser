//! Cohesive domain sub-structs decomposing [`super::BrowserEngine`] state.

use super::focus_cutouts::FocusOwner;
use super::forgetful::PendingPartitionWipe;
use super::process_attribution::TabPidCache;
use super::proxy_record::TabMediaState;
use super::tab_webview_factory::TabWebView;
use super::telemetry_worker::TelemetryJob;
use super::{PendingAiJob, PendingPasswordPrompt, TabNavStack, WebViewVisualState};
use crate::webview2_hooks::{self, DownloadSettings, PermissionsStore};
use aether_core::models::{
    AppUpdateState, CertificateSummary, ClosedTabEntry, EcoMode, SavedTab, SplitViewState,
    SystemMetrics, TabGroup, WindowState, Workspace, APP_VERSION,
};
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// Tab collection metadata, workspace/split routing, live WebView handles, and suspension/thumbnail timers.
pub(super) struct TabState {
    pub active_tab_id: Option<String>,
    pub closed_tabs: Vec<ClosedTabEntry>,
    pub tab_groups: Vec<TabGroup>,
    pub workspaces: Vec<Workspace>,
    pub active_workspace_id: String,
    pub split_view: SplitViewState,
    pub tab_webviews: HashMap<String, TabWebView>,
    pub tab_visual_state: HashMap<String, WebViewVisualState>,
    pub tab_media_states: HashMap<String, TabMediaState>,
    pub tab_nav_history: HashMap<String, TabNavStack>,
    pub tab_activation_history: Vec<String>,
    pub tab_env_proxy_ports: HashMap<String, u16>,
    pub pending_env_migration_tabs: HashSet<String>,
    pub pending_suspend_tabs: HashMap<String, Instant>,
    pub last_thumbnail_capture: HashMap<String, Instant>,
    pub last_any_thumbnail_capture: Option<Instant>,
    pub thumbnail_seq: u64,
}

impl TabState {
    pub fn new(
        workspaces: Vec<Workspace>,
        active_workspace_id: String,
        tab_groups: Vec<TabGroup>,
    ) -> Self {
        Self {
            active_tab_id: None,
            closed_tabs: Vec::new(),
            tab_groups,
            workspaces,
            active_workspace_id,
            split_view: SplitViewState::default(),
            tab_webviews: HashMap::new(),
            tab_visual_state: HashMap::new(),
            tab_media_states: HashMap::new(),
            tab_nav_history: HashMap::new(),
            tab_activation_history: Vec::new(),
            tab_env_proxy_ports: HashMap::new(),
            pending_env_migration_tabs: HashSet::new(),
            pending_suspend_tabs: HashMap::new(),
            last_thumbnail_capture: HashMap::new(),
            last_any_thumbnail_capture: None,
            thumbnail_seq: 0,
        }
    }
}

/// Chrome shell WebView, focus ownership, overlay cutouts, theme transition, and resize-emit throttle.
pub(super) struct WindowChromeState {
    pub chrome_webview: Option<Rc<webview2_hooks::AetherWebView>>,
    pub viewport_corner_radius: i32,
    pub overlay_cutouts: Vec<webview2_hooks::OverlayCutoutRect>,
    pub was_maximized_before_fullscreen: bool,
    pub focus_owner: Cell<FocusOwner>,
    pub suppress_chrome_focus_until: Cell<Option<Instant>>,
    pub last_applied_chrome_theme: String,
    pub last_selection_open: Instant,
    pub last_window_state_emit: Option<Instant>,
    pub last_window_state_flags: Option<(bool, bool, bool)>,
    pub pending_window_state: Option<WindowState>,
    pub reported_chrome_dpr: Option<f64>,
    pub reported_chrome_viewport: Option<(f64, f64, u32, u32)>,
    pub last_applied_chrome_scale: f64,
    pub last_com_scale: Option<f64>,
    pub raw_max_button_rect: Option<crate::window_subclass::MaxButtonRect>,
}

impl WindowChromeState {
    pub fn new(now: Instant, selection_cooldown: std::time::Duration) -> Self {
        Self {
            chrome_webview: None,
            viewport_corner_radius: 0,
            overlay_cutouts: Vec::new(),
            was_maximized_before_fullscreen: false,
            focus_owner: Cell::new(FocusOwner::ChromeUi),
            suppress_chrome_focus_until: Cell::new(None),
            last_applied_chrome_theme: String::new(),
            last_selection_open: now - selection_cooldown,
            last_window_state_emit: None,
            last_window_state_flags: None,
            pending_window_state: None,
            reported_chrome_dpr: None,
            reported_chrome_viewport: None,
            last_applied_chrome_scale: 0.0,
            last_com_scale: None,
            raw_max_button_rect: None,
        }
    }
}

/// Per-window security, certificate, forgetful-burn, partition, boost, and proxy routing state.
pub(super) struct SecurityState {
    pub effective_proxy_port: u16,
    pub pending_burn_webviews: HashMap<String, TabWebView>,
    pub pending_burn_navigations: HashMap<String, (String, String)>,
    pub pending_allowed_local_files: HashMap<String, String>,
    pub tab_certificates: HashMap<String, CertificateSummary>,
    pub boost_css_map: Arc<Mutex<HashMap<String, String>>>,
    pub permissions_map: PermissionsStore,
    pub block_heavy_media: Arc<AtomicBool>,
    pub mounted_partitions: HashSet<String>,
    pub pending_partition_wipes: HashMap<String, PendingPartitionWipe>,
}

impl SecurityState {
    pub fn new(
        effective_proxy_port: u16,
        boost_css_map: Arc<Mutex<HashMap<String, String>>>,
        permissions_map: PermissionsStore,
        block_heavy_media: Arc<AtomicBool>,
    ) -> Self {
        Self {
            effective_proxy_port,
            pending_burn_webviews: HashMap::new(),
            pending_burn_navigations: HashMap::new(),
            pending_allowed_local_files: HashMap::new(),
            tab_certificates: HashMap::new(),
            boost_css_map,
            permissions_map,
            block_heavy_media,
            mounted_partitions: HashSet::new(),
            pending_partition_wipes: HashMap::new(),
        }
    }
}

/// In-window vault prompt and password-form tracking state.
#[derive(Default)]
pub(super) struct VaultUiState {
    pub pending_password_prompt: Option<PendingPasswordPrompt>,
    pub password_form_tabs: HashSet<String>,
}

/// Native sidebar WebView panel state.
pub(super) struct SidebarState {
    pub webview: Option<webview2_hooks::AetherWebView>,
    pub open: bool,
    pub app_id: Option<String>,
    pub app_url: Option<String>,
    pub panel_width: i32,
    pub proxy_port: u16,
}

impl Default for SidebarState {
    fn default() -> Self {
        Self {
            webview: None,
            open: false,
            app_id: None,
            app_url: None,
            panel_width: 360,
            proxy_port: 0,
        }
    }
}

/// Background telemetry, PID attribution cache, EcoQoS tracking, and RAM/GC enforcement timers.
pub(super) struct TelemetryState {
    pub tx: Sender<TelemetryJob>,
    pub active_flag: Arc<AtomicBool>,
    pub renderer_active: bool,
    pub latest_metrics: SystemMetrics,
    pub tracked_pids: Vec<u32>,
    pub chrome_process_pids: Vec<(u32, String)>,
    pub tab_pid_cache: TabPidCache,
    pub last_ram_enforce: Instant,
    pub last_aggressive_gc_ms: u64,
}

impl TelemetryState {
    pub fn new(tx: Sender<TelemetryJob>, active_flag: Arc<AtomicBool>, now: Instant) -> Self {
        Self {
            tx,
            active_flag,
            renderer_active: false,
            latest_metrics: SystemMetrics {
                timestamp: 0,
                total_cpu_percent: 0.0,
                total_memory_mb: 0,
                gpu_memory_mb: 0,
                gpu_cpu_percent: 0.0,
                gpu_vram_mb: 0.0,
                gpu_usage_pct: 0.0,
                gpu_adapter_name: None,
                active_tab_count: 0,
                hibernated_tab_count: 0,
                estimated_memory_saved_mb: 0,
                estimated_cpu_saved_percent: 0.0,
                eco_mode: EcoMode::Performance,
                processes: Vec::new(),
            },
            tracked_pids: Vec::new(),
            chrome_process_pids: Vec::new(),
            tab_pid_cache: TabPidCache::default(),
            last_ram_enforce: now,
            last_aggressive_gc_ms: 0,
        }
    }
}

/// Coalesced UI event emission and debounced session persistence timers.
pub(super) struct CoalesceState {
    pub last_shield_emit: Instant,
    pub shield_stats_dirty: bool,
    pub last_blocked_emit: Instant,
    pub last_tabs_emit: Instant,
    pub tabs_dirty: bool,
    pub last_downloads_emit: Instant,
    pub downloads_dirty: bool,
    pub last_session_persist: Instant,
    pub session_dirty: bool,
    pub local_dirty: bool,
    pub shared_dirty: Arc<AtomicBool>,
}

impl CoalesceState {
    pub fn new(now: Instant, shared_dirty: Arc<AtomicBool>) -> Self {
        Self {
            last_shield_emit: now,
            shield_stats_dirty: false,
            last_blocked_emit: now,
            last_tabs_emit: now,
            tabs_dirty: false,
            last_downloads_emit: now,
            downloads_dirty: false,
            last_session_persist: now,
            session_dirty: false,
            local_dirty: false,
            shared_dirty,
        }
    }
}

/// Downloads, updater, crash-recovery/shutdown, active AI jobs, and coalesced flush state.
pub(super) struct SessionAndUpdatesState {
    pub private_download_ids: HashSet<String>,
    pub download_settings: Arc<Mutex<DownloadSettings>>,
    pub unclean_shutdown: bool,
    pub crash_session_tabs: Vec<SavedTab>,
    pub shutdown_done: bool,
    pub update_state: AppUpdateState,
    pub update_check_in_flight: Arc<AtomicBool>,
    pub update_download_in_flight: Arc<AtomicBool>,
    pub pending_ai_jobs: HashMap<String, PendingAiJob>,
    pub active_ai_requests: HashMap<String, (String, Arc<AtomicBool>)>,
    pub coalesce: CoalesceState,
}

impl SessionAndUpdatesState {
    pub fn new(
        runtime: &crate::app_runtime::AppRuntime,
        is_secondary_window: bool,
        now: Instant,
    ) -> Self {
        Self {
            private_download_ids: HashSet::new(),
            download_settings: runtime.download_settings.clone(),
            unclean_shutdown: !is_secondary_window && runtime.unclean_shutdown_at_start,
            crash_session_tabs: if is_secondary_window {
                Vec::new()
            } else {
                runtime.crash_session_tabs_at_start.clone()
            },
            shutdown_done: false,
            update_state: AppUpdateState::idle(APP_VERSION),
            update_check_in_flight: runtime.update_check_in_flight.clone(),
            update_download_in_flight: runtime.update_download_in_flight.clone(),
            pending_ai_jobs: HashMap::new(),
            active_ai_requests: HashMap::new(),
            coalesce: CoalesceState::new(now, runtime.shared_coalesced_dirty.clone()),
        }
    }
}
