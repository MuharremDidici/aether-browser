mod forgetful;
mod ipc_data;
mod ipc_media_ai;
mod ipc_security;
mod ipc_tab_groups;
mod ipc_tabs;
mod ipc_tunnel;
mod ipc_vault;
mod ipc_workspaces;
mod layout_chrome;
mod process_attribution;
mod tab_lifecycle;
mod window_bounds;

#[allow(unused_imports)]
pub(crate) use forgetful::{
    collect_origins_to_burn_for_tabs, consume_partition_wipe, extract_domain_host_from_url,
    normalize_domain_host, partition_profile_dir, queue_partition_wipe,
    safely_remove_unmounted_partition_files, should_burn_domain_for_tabs, PendingPartitionWipe,
};
#[allow(unused_imports)]
pub use ipc_data::{compile_boost_css, parse_limiter_update, parse_site_boost_payload};
#[allow(unused_imports)]
pub use ipc_security::parse_shield_config_update;
#[allow(unused_imports)]
pub use ipc_vault::{
    classify_password_prompt, extract_origin_strict, should_auto_show_autofill_picker,
};
#[allow(unused_imports)]
pub use ipc_tabs::{reorder_tab_in_list, toggle_pin_and_reposition};
#[allow(unused_imports)]
pub use layout_chrome::resolve_split_fallback_right;
#[allow(unused_imports)]
pub use process_attribution::{
    attribute_renderers_to_tabs, EnvProcessBatch, TabAttributionCandidate,
};
#[allow(unused_imports)]
pub use tab_lifecycle::{
    close_tabs_to_right_in_list, compute_tab_insert_index, select_next_tab_in_workspace,
    stamp_outgoing_active_tab,
};
#[allow(unused_imports)]
pub use window_bounds::{
    clamp_window_to_monitor, compute_clamped_window_rect, compute_detached_window_rect,
    get_cursor_screen_pos, position_window_at_point,
};

use crate::events::UserEvent;
use crate::limiter::CpuLimiter;
use crate::webview2_hooks::{self, DownloadSettings, PermissionsStore};
use aether_core::hibernation::HibernationEngine;
use aether_core::models::{
    now_millis, AppUpdateState, BrowserSnapshot, CertificateSummary, ChromeLayoutInsets,
    ClosedTabEntry, DownloadItem, EcoMode, SavedTab, SplitViewState, SystemMetrics, Tab, TabGroup,
    Workspace, APP_VERSION,
};
use aether_core::storage::StorageManager;
use aether_core::telemetry::{ProcessRole, TelemetryCollector};
use aether_shield::ShieldEngine;
use aether_tunnel::TunnelManager;
use aether_vault::PasswordVault;
use ipc_workspaces::resolve_effective_theme_for_workspace;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tao::event_loop::EventLoopProxy;
use tao::window::Window;
use wry::{WebContext, WebView};

pub(super) const COALESCE_WINDOW: Duration = Duration::from_millis(250);
pub(super) const SESSION_SAVE_DEBOUNCE: Duration = Duration::from_secs(2);
pub(super) const SELECTION_OPEN_COOLDOWN: Duration = Duration::from_millis(450);
pub(super) const MAX_SELECTION_TEXT_LEN: usize = 8192;
pub(super) const SHIELD_SNAPSHOT_FILE: &str = "shield.snapshot";
pub(super) const AI_EXTRACT_PREFIX: &str = "__aether_ai__:";
pub const LAUNCH_PAYLOAD_ENV: &str = "AETHER_LAUNCH_PAYLOAD";
pub const PARENT_TUNNEL_PORT_ENV: &str = "AETHER_PARENT_TUNNEL_PORT";
pub const ACTIVE_PROXY_FILE: &str = "active-proxy.json";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActiveProxyRecord {
    pub pid: u32,
    pub port: u16,
}

pub fn active_proxy_record_path(data_dir: &std::path::Path) -> PathBuf {
    data_dir.join(ACTIVE_PROXY_FILE)
}

pub fn read_active_proxy_record(data_dir: &std::path::Path) -> Option<ActiveProxyRecord> {
    let raw = std::fs::read_to_string(active_proxy_record_path(data_dir)).ok()?;
    serde_json::from_str::<ActiveProxyRecord>(&raw)
        .ok()
        .filter(|r| r.pid > 0 && r.port > 0)
}

pub fn write_active_proxy_record(data_dir: &std::path::Path, pid: u32, port: u16) {
    if pid == 0 || port == 0 {
        return;
    }
    let path = active_proxy_record_path(data_dir);
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let rec = ActiveProxyRecord { pid, port };
    if let Ok(json) = serde_json::to_string(&rec) {
        let tmp = data_dir.join(format!("{ACTIVE_PROXY_FILE}.{pid}.tmp"));
        if std::fs::write(&tmp, json).is_ok() && std::fs::rename(&tmp, &path).is_err() {
            let _ = std::fs::copy(&tmp, &path);
            let _ = std::fs::remove_file(&tmp);
        }
    }
}

pub fn clear_active_proxy_file_if_owned(data_dir: &std::path::Path, expected_pid: u32) {
    if let Some(rec) = read_active_proxy_record(data_dir) {
        if rec.pid == expected_pid {
            let _ = std::fs::remove_file(active_proxy_record_path(data_dir));
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DetachedWindowPayload {
    pub url: Option<String>,
    pub title: Option<String>,
    pub workspace_id: Option<String>,
    pub is_private: Option<bool>,
    pub is_muted: Option<bool>,
    pub zoom_factor: Option<f64>,
    pub scroll_y: Option<u32>,
    pub screen_x: Option<i32>,
    pub screen_y: Option<i32>,
    pub width: Option<u32>,
    pub height: Option<u32>,
}

#[derive(Debug, Deserialize)]
pub(super) struct IpcMessage {
    pub(super) id: String,
    pub(super) channel: String,
    #[serde(default)]
    pub(super) args: Vec<Value>,
}

pub enum IpcReply {
    Immediate(String, bool, Value),
    Deferred,
}

pub(super) struct TelemetryJob {
    roles: HashMap<u32, ProcessRole>,
    tab_map: HashMap<u32, (String, String)>,
    eco_mode: EcoMode,
    active_tab_count: usize,
    hibernated_tab_count: usize,
    estimated_memory_saved_mb: u64,
    estimated_cpu_saved_percent: f32,
}

pub(super) struct PendingAiJob {
    pub(super) ipc_id: String,
    pub(super) tab_id: String,
    pub(super) messages: Vec<(String, String)>,
    pub(super) page_title: String,
    pub(super) page_url: String,
    pub(super) summarize_lang: Option<String>,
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
        self.password.clear();
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct WebViewVisualState {
    pub(super) visible: bool,
    pub(super) low_memory: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct TabMediaState {
    pub(super) is_pip: bool,
}

pub(super) fn arg_str(args: &[Value], idx: usize) -> String {
    args.get(idx)
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string()
}

/// Returns `Some(next_effective)` only when the resolved theme differs from `last_applied`,
/// updating `last_applied` in place so idle ticks incur zero COM / event overhead.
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

fn spawn_telemetry_worker(proxy: EventLoopProxy<UserEvent>) -> Sender<TelemetryJob> {
    let (tx, rx) = mpsc::channel::<TelemetryJob>();
    let _ = std::thread::Builder::new()
        .name("aether-telemetry".into())
        .spawn(move || {
            let mut collector = TelemetryCollector::new();
            while let Ok(mut job) = rx.recv() {
                while let Ok(newer) = rx.try_recv() {
                    job = newer;
                }
                if !job.roles.is_empty() {
                    collector.set_tracked_processes(job.roles, job.tab_map);
                }
                let metrics = collector.collect(
                    job.eco_mode,
                    job.active_tab_count,
                    job.hibernated_tab_count,
                    job.estimated_memory_saved_mb,
                    job.estimated_cpu_saved_percent,
                );
                if proxy.send_event(UserEvent::MetricsReady(metrics)).is_err() {
                    break;
                }
            }
        });
    tx
}

pub(super) fn remove_dir_with_retry(dir: PathBuf) {
    if std::fs::remove_dir_all(&dir).is_ok() {
        return;
    }
    std::thread::spawn(move || {
        for delay_ms in [150u64, 500, 1500] {
            std::thread::sleep(Duration::from_millis(delay_ms));
            if !dir.exists() || std::fs::remove_dir_all(&dir).is_ok() {
                break;
            }
        }
    });
}

pub struct BrowserEngine {
    pub storage: StorageManager,
    pub hibernation: HibernationEngine,
    pub shield: Arc<Mutex<ShieldEngine>>,
    pub tunnel: Option<Arc<TunnelManager>>,
    pub vault: PasswordVault,

    pub tabs: Vec<Tab>,
    pub active_tab_id: Option<String>,
    pub closed_tabs: Vec<ClosedTabEntry>,
    pub tab_groups: Vec<TabGroup>,
    pub workspaces: Vec<Workspace>,
    pub active_workspace_id: String,
    pub split_view: SplitViewState,
    pub insets: ChromeLayoutInsets,
    pub overlay_visible: bool,
    pub(super) overlay_cutouts: Vec<webview2_hooks::OverlayCutoutRect>,
    pub(super) overlay_interactive: bool,
    pub html_fullscreen: bool,
    pub f11_fullscreen: bool,
    pub(super) was_maximized_before_fs: bool,
    pub downloads: Vec<DownloadItem>,
    pub unclean_shutdown: bool,
    pub is_secondary_window: bool,
    pub(super) crash_session_tabs: Vec<SavedTab>,
    pub(super) effective_proxy_port: u16,
    pub(super) shutdown_done: bool,

    pub(super) tab_webviews: HashMap<String, WebView>,
    pub(super) tab_visual_state: HashMap<String, WebViewVisualState>,
    pub(super) tab_certificates: HashMap<String, CertificateSummary>,
    pub(super) tab_media_states: HashMap<String, TabMediaState>,
    pub(super) boost_css_map: Arc<Mutex<HashMap<String, String>>>,
    pub(super) permissions_map: PermissionsStore,
    pub(super) download_settings: Arc<Mutex<DownloadSettings>>,
    pub(super) block_heavy_media: Arc<AtomicBool>,
    pub(super) workspace_contexts: HashMap<String, WebContext>,
    pub(super) pending_partition_wipes: HashMap<String, PendingPartitionWipe>,
    pub(super) private_web_context: Option<WebContext>,
    pub(super) private_profile_dir: Option<PathBuf>,
    pub(super) proxy: EventLoopProxy<UserEvent>,
    pub(super) last_applied_chrome_theme: String,

    // Opera GX+ resource controls & background telemetry (zero UI-thread sysinfo)
    pub(super) cpu_limiter: CpuLimiter,
    pub(super) telemetry_tx: Sender<TelemetryJob>,
    pub(super) telemetry_active_flag: Arc<AtomicBool>,
    pub(super) renderer_telemetry_active: bool,
    pub(super) latest_metrics: SystemMetrics,
    pub(super) tracked_pids: Vec<u32>,
    pub(super) chrome_process_pids: Vec<(u32, String)>,
    pub(super) pending_ai_jobs: HashMap<String, PendingAiJob>,
    pub(super) pending_password_prompt: Option<PendingPasswordPrompt>,
    pub(super) password_form_tabs: HashSet<String>,
    pub(super) pending_suspend_tabs: HashSet<String>,
    pub(super) update_state: AppUpdateState,
    pub(super) update_op_in_flight: Arc<AtomicBool>,

    // Coalescing & rate-limiting state
    pub(super) last_shield_emit: Instant,
    pub(super) shield_stats_dirty: bool,
    pub(super) last_blocked_emit: Instant,
    pub(super) last_tabs_emit: Instant,
    pub(super) tabs_dirty: bool,
    pub(super) last_downloads_emit: Instant,
    pub(super) downloads_dirty: bool,
    pub(super) last_session_persist: Instant,
    pub(super) session_dirty: bool,
    pub(super) coalesced_dirty: Arc<AtomicBool>,
    pub(super) last_selection_open: Instant,
    pub(super) last_ram_enforce: Instant,
}

impl BrowserEngine {
    #[allow(dead_code)]
    pub fn new(proxy: EventLoopProxy<UserEvent>) -> Self {
        Self::new_with_mode(proxy, false, None)
    }

    pub fn new_with_mode(
        proxy: EventLoopProxy<UserEvent>,
        is_secondary_window: bool,
        tunnel: Option<Arc<TunnelManager>>,
    ) -> Self {
        let data_dir = StorageManager::default_data_dir();
        let mut storage = StorageManager::new(data_dir.clone());
        let (unclean_shutdown, crash_session_tabs) = if is_secondary_window {
            (false, Vec::new())
        } else {
            let unclean = storage.was_unclean_shutdown();
            let crash_tabs = storage.session().map(|s| s.tabs).unwrap_or_default();
            storage.mark_session_active();
            (unclean, crash_tabs)
        };

        let settings = storage.settings();
        let hibernation = HibernationEngine::new(settings.eco.clone());

        let filters_dir = data_dir.join("filters");
        let snapshot_path = filters_dir.join(SHIELD_SNAPSHOT_FILE);
        let mut shield_engine = ShieldEngine::new(settings.shield.clone());
        let snapshot_fresh = Self::is_snapshot_fresh(&snapshot_path, &filters_dir);
        let cached_rules =
            if snapshot_fresh && shield_engine.load_snapshot_from_disk(&snapshot_path).is_ok() {
                shield_engine.filter_lists_status().0
            } else {
                let count = shield_engine.load_cached_lists(&filters_dir);
                if count > 0 {
                    let bytes = shield_engine.serialize_engine_snapshot();
                    let snap_target = snapshot_path.clone();
                    std::thread::spawn(move || {
                        if let Some(parent) = snap_target.parent() {
                            let _ = std::fs::create_dir_all(parent);
                        }
                        let _ = std::fs::write(&snap_target, bytes);
                    });
                }
                count
            };
        #[allow(clippy::arc_with_non_send_sync)]
        let shield = Arc::new(Mutex::new(shield_engine));

        // Background community filter list auto-updater (2s after startup, refreshes if missing or >24h old)
        {
            let bg_dir = filters_dir.clone();
            let bg_proxy = proxy.clone();
            let needs_refresh = cached_rules < 5000
                || std::fs::read_dir(&bg_dir)
                    .ok()
                    .and_then(|mut it| {
                        let mut newest: Option<std::time::SystemTime> = None;
                        for entry in it.by_ref().flatten() {
                            if entry.path().extension().and_then(|e| e.to_str()) == Some("txt") {
                                if let Ok(meta) = entry.metadata() {
                                    if let Ok(m) = meta.modified() {
                                        newest = Some(match newest {
                                            Some(prev) if prev > m => prev,
                                            _ => m,
                                        });
                                    }
                                }
                            }
                        }
                        newest
                    })
                    .and_then(|t| t.elapsed().ok())
                    .map(|age| age > Duration::from_secs(24 * 60 * 60))
                    .unwrap_or(true);

            if needs_refresh {
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_secs(2));
                    let res = aether_shield::update_filter_lists_sync(&bg_dir);
                    if res.any_changed && !res.extra_rules.is_empty() {
                        let _ = bg_proxy.send_event(UserEvent::FilterListsUpdated {
                            rules: res.extra_rules,
                            statuses: res.statuses,
                            any_changed: res.any_changed,
                            ipc_id: None,
                        });
                    }
                });
            }
        }

        let mut vault = PasswordVault::new(data_dir.join("vault.enc.json"));
        vault.set_auto_lock_minutes(settings.vault_auto_lock_minutes);
        let workspaces = storage.workspaces();
        let active_workspace_id = workspaces
            .first()
            .map(|w| w.id.clone())
            .unwrap_or_else(|| "ws-default".into());
        let last_applied_chrome_theme =
            resolve_effective_theme_for_workspace(&workspaces, &settings, &active_workspace_id);
        let tab_groups = storage.tab_groups();
        let downloads = storage.list_downloads();
        let past = Instant::now() - Duration::from_secs(60);

        let mut initial_boost_css = HashMap::new();
        for (origin, cfg) in storage.list_boost_configs() {
            let compiled = compile_boost_css(&cfg, None);
            if !compiled.trim().is_empty() {
                initial_boost_css.insert(origin, compiled);
            }
        }
        let boost_css_map = Arc::new(Mutex::new(initial_boost_css));

        let mut perms = HashMap::new();
        for p in storage.list_permissions(None) {
            perms.insert((p.origin, p.permission), p.setting);
        }
        let permissions_map: PermissionsStore = Arc::new(Mutex::new(perms));

        let mut cpu_limiter = CpuLimiter::new();
        let lim = settings.resource_limiter.clone().clamped();
        cpu_limiter.set_limit(lim.cpu_limit_enabled, lim.cpu_limit_percent);

        let telemetry_tx = spawn_telemetry_worker(proxy.clone());
        let latest_metrics = SystemMetrics {
            timestamp: now_millis(),
            total_cpu_percent: 0.0,
            total_memory_mb: 0,
            gpu_memory_mb: 0,
            gpu_cpu_percent: 0.0,
            active_tab_count: 0,
            hibernated_tab_count: 0,
            estimated_memory_saved_mb: 0,
            estimated_cpu_saved_percent: 0.0,
            eco_mode: settings.eco.mode,
            processes: Vec::new(),
        };

        let initial_download_dir = if !settings.download_directory.trim().is_empty() {
            PathBuf::from(&settings.download_directory)
        } else {
            dirs::download_dir().unwrap_or_else(|| PathBuf::from("."))
        };
        let download_settings = Arc::new(Mutex::new(DownloadSettings {
            download_dir: initial_download_dir,
            ask_where_to_save: settings.ask_where_to_save,
        }));
        let block_heavy_media = Arc::new(AtomicBool::new(settings.eco.block_heavy_media));
        let initial_proxy_port = tunnel.as_ref().map(|t| t.proxy_port()).unwrap_or(0);

        Self {
            storage,
            hibernation,
            shield,
            tunnel,
            vault,
            tabs: Vec::new(),
            active_tab_id: None,
            closed_tabs: Vec::new(),
            tab_groups,
            workspaces,
            active_workspace_id,
            split_view: SplitViewState::default(),
            insets: ChromeLayoutInsets::default(),
            overlay_visible: false,
            overlay_cutouts: Vec::new(),
            overlay_interactive: false,
            html_fullscreen: false,
            f11_fullscreen: false,
            was_maximized_before_fs: false,
            downloads,
            unclean_shutdown,
            is_secondary_window,
            crash_session_tabs,
            effective_proxy_port: initial_proxy_port,
            shutdown_done: false,
            tab_webviews: HashMap::new(),
            tab_visual_state: HashMap::new(),
            tab_certificates: HashMap::new(),
            tab_media_states: HashMap::new(),
            boost_css_map,
            permissions_map,
            download_settings,
            block_heavy_media,
            workspace_contexts: HashMap::new(),
            pending_partition_wipes: HashMap::new(),
            private_web_context: None,
            private_profile_dir: None,
            proxy,
            last_applied_chrome_theme,
            cpu_limiter,
            telemetry_tx,
            telemetry_active_flag: Arc::new(AtomicBool::new(false)),
            renderer_telemetry_active: false,
            latest_metrics,
            tracked_pids: vec![std::process::id()],
            chrome_process_pids: Vec::new(),
            pending_ai_jobs: HashMap::new(),
            pending_password_prompt: None,
            password_form_tabs: HashSet::new(),
            pending_suspend_tabs: HashSet::new(),
            update_state: AppUpdateState::idle(APP_VERSION),
            update_op_in_flight: Arc::new(AtomicBool::new(false)),
            last_shield_emit: past,
            shield_stats_dirty: false,
            last_blocked_emit: past,
            last_tabs_emit: past,
            tabs_dirty: false,
            last_downloads_emit: past,
            downloads_dirty: false,
            last_session_persist: past,
            session_dirty: false,
            coalesced_dirty: Arc::new(AtomicBool::new(false)),
            last_selection_open: past,
            last_ram_enforce: past,
        }
    }

    pub fn coalesced_dirty_flag(&self) -> Arc<AtomicBool> {
        self.coalesced_dirty.clone()
    }

    pub fn telemetry_active_flag(&self) -> Arc<AtomicBool> {
        self.telemetry_active_flag.clone()
    }

    pub(super) fn sync_telemetry_active(&self) {
        let active_is_perf = self
            .active_tab_id
            .as_deref()
            .and_then(|id| self.tabs.iter().find(|t| t.id == id))
            .map(|t| t.url.starts_with("aether://performance"))
            .unwrap_or(false);
        self.telemetry_active_flag
            .store(self.renderer_telemetry_active || active_is_perf, Ordering::Relaxed);
    }

    pub(super) fn mark_coalesced_dirty(&self) {
        self.coalesced_dirty.store(true, Ordering::Release);
    }

    pub fn auto_check_updates_enabled(&self) -> bool {
        self.storage.settings_ref().auto_check_updates
    }

    pub fn on_app_update_state_changed(&mut self, state: AppUpdateState) {
        self.update_state = state;
        self.emit("event:app-update-state", json!(self.update_state));
    }

    pub fn refresh_chrome_process_pids(&mut self, chrome_webview: &WebView) {
        self.chrome_process_pids = webview2_hooks::get_webview_process_pids(chrome_webview);
    }

    pub fn set_effective_proxy_port(&mut self, port: u16) {
        if port > 0 {
            self.effective_proxy_port = port;
        }
    }

    pub fn shutdown_cleanly(&mut self) {
        if self.shutdown_done {
            return;
        }
        self.shutdown_done = true;

        if !self.is_secondary_window {
            self.persist_session_now();
        }
        let all_tab_ids: Vec<String> = self.tabs.iter().map(|t| t.id.clone()).collect();
        self.burn_forgetful_origins_for_closing_tabs(&all_tab_ids);
        self.vault.lock();

        // Release child WebView2 instances before shutting down the local tunnel proxy.
        self.tab_webviews.clear();
        self.workspace_contexts.clear();
        self.private_web_context = None;

        if let Some(ref tunnel) = self.tunnel {
            tunnel.shutdown();
        }
        clear_active_proxy_file_if_owned(self.storage.data_dir(), std::process::id());
        self.cleanup_private_profile();
        if !self.is_secondary_window {
            self.storage.mark_session_clean_exit();
        } else {
            self.storage.flush();
        }
    }

    /// Spawns a new independent Aether Browser window process with optional detached tab payload.
    pub fn spawn_new_browser_window(
        &self,
        payload: &DetachedWindowPayload,
        source_window: &Window,
    ) -> Result<bool, String> {
        let exe = std::env::current_exe()
            .map_err(|e| format!("Failed to locate executable: {e}"))?;

        let mut clean_payload = payload.clone();
        if let Some(raw_url) = clean_payload.url.take() {
            clean_payload.url = self.sanitize_and_validate_url(raw_url);
        }
        if (clean_payload.width.is_none() || clean_payload.height.is_none())
            && !source_window.is_minimized()
        {
            let size = source_window.inner_size();
            if size.width > 0 && size.height > 0 {
                clean_payload.width.get_or_insert(size.width);
                clean_payload.height.get_or_insert(size.height);
            }
        }

        let payload_json = serde_json::to_string(&clean_payload)
            .map_err(|e| format!("Failed to serialize window payload: {e}"))?;

        let mut cmd = std::process::Command::new(&exe);
        cmd.arg("--new-window")
            .env_remove("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS")
            .env(LAUNCH_PAYLOAD_ENV, payload_json);
        let shared_port = if self.effective_proxy_port > 0 {
            self.effective_proxy_port
        } else {
            self.tunnel.as_ref().map(|t| t.proxy_port()).unwrap_or(0)
        };
        if shared_port > 0 {
            cmd.env(PARENT_TUNNEL_PORT_ENV, shared_port.to_string());
        }
        cmd.spawn()
            .map_err(|e| format!("Failed to launch new browser window: {e}"))?;

        Ok(true)
    }

    pub fn snapshot(&self, window: &Window) -> BrowserSnapshot {
        let shield_stats = self.shield.lock().map(|s| s.stats()).unwrap_or_default();
        let active_site_security = self
            .active_tab_id
            .as_deref()
            .and_then(|id| self.tabs.iter().find(|t| t.id == id))
            .map(|tab| self.site_security_with_permissions(&tab.url, Some(&tab.id)));

        BrowserSnapshot {
            tabs: self.tabs.clone(),
            active_tab_id: self.active_tab_id.clone(),
            tab_groups: self.tab_groups.clone(),
            workspaces: self.workspaces.clone(),
            active_workspace_id: self.active_workspace_id.clone(),
            split_view: self.split_view.clone(),
            settings: self.storage.settings(),
            window_state: self.window_state(window),
            shield_stats,
            active_site_security,
        }
    }

    pub(super) fn emit(&self, channel: &str, payload: Value) {
        let _ = self.proxy.send_event(UserEvent::EmitEvent {
            channel: channel.to_string(),
            payload,
        });
    }

    pub(super) fn emit_tabs_now(&mut self) {
        self.tabs_dirty = false;
        self.last_tabs_emit = Instant::now();
        self.emit(
            "event:tabs-updated",
            json!({
                "tabs": self.tabs,
                "activeTabId": self.active_tab_id,
            }),
        );
    }

    pub(super) fn emit_tabs_throttled(&mut self) {
        if self.last_tabs_emit.elapsed() >= COALESCE_WINDOW {
            self.emit_tabs_now();
        } else {
            self.tabs_dirty = true;
            self.mark_coalesced_dirty();
        }
    }

    pub(super) fn emit_downloads_throttled(&mut self) {
        if self.last_downloads_emit.elapsed() >= COALESCE_WINDOW {
            self.downloads_dirty = false;
            self.last_downloads_emit = Instant::now();
            self.emit("event:downloads-updated", json!(self.downloads));
        } else {
            self.downloads_dirty = true;
            self.mark_coalesced_dirty();
        }
    }

    pub fn flush_coalesced(&mut self) {
        if self.shield_stats_dirty && self.last_shield_emit.elapsed() >= COALESCE_WINDOW {
            self.emit_shield_stats_now();
        }
        if self.tabs_dirty && self.last_tabs_emit.elapsed() >= COALESCE_WINDOW {
            self.emit_tabs_now();
        }
        if self.downloads_dirty && self.last_downloads_emit.elapsed() >= COALESCE_WINDOW {
            self.downloads_dirty = false;
            self.last_downloads_emit = Instant::now();
            self.emit("event:downloads-updated", json!(self.downloads));
        }
        if self.session_dirty && self.last_session_persist.elapsed() >= SESSION_SAVE_DEBOUNCE {
            self.persist_session_now();
        }
        let still_dirty = self.shield_stats_dirty
            || self.tabs_dirty
            || self.downloads_dirty
            || self.session_dirty;
        self.coalesced_dirty.store(still_dirty, Ordering::Release);
    }

    pub(super) fn clear_pending_password_prompt(&mut self) {
        if self.pending_password_prompt.take().is_some() {
            self.emit("event:vault-password-prompt", Value::Null);
        }
    }

    pub(super) fn sync_scheduled_themes_if_changed(&mut self) {
        let active_effective = self.effective_theme_for_workspace(&self.active_workspace_id);
        if let Some(next_chrome) =
            check_chrome_theme_transition(&mut self.last_applied_chrome_theme, &active_effective)
        {
            for (tid, wv) in &self.tab_webviews {
                let tab_meta = self.tabs.iter().find(|t| &t.id == tid);
                if tab_meta
                    .map(|t| t.is_hibernated || t.is_suspended)
                    .unwrap_or(false)
                {
                    continue;
                }
                let ws_id = tab_meta
                    .map(|t| t.workspace_id.as_str())
                    .unwrap_or(self.active_workspace_id.as_str());
                let effective_tab_theme = self.effective_theme_for_workspace(ws_id);
                webview2_hooks::set_preferred_color_scheme(wv, &effective_tab_theme);
            }
            let _ = self.proxy.send_event(UserEvent::ThemeChanged(next_chrome));
        }
    }

    /// Triggers non-blocking background telemetry collection (zero `sysinfo` on UI thread).
    pub fn request_background_metrics(&mut self, window: &Window) {
        if window.is_minimized() {
            return;
        }
        self.sync_scheduled_themes_if_changed();
        self.check_vault_auto_lock();
        self.sweep_delayed_suspends();

        let hibernated = self.tabs.iter().filter(|t| t.is_hibernated).count();
        let active = self.tabs.len().saturating_sub(hibernated);
        let blocked = self
            .shield
            .lock()
            .map(|s| s.stats().total_blocked)
            .unwrap_or(0);
        let (mem_saved, cpu_saved) = self.hibernation.estimate_savings(hibernated, blocked);
        let (roles, tab_map) = self.collect_webview_roles();
        let pids: Vec<u32> = roles.keys().copied().collect();
        if !pids.is_empty() {
            self.cpu_limiter.assign_pids(&pids);
            self.tracked_pids = pids;
        }

        let _ = self.telemetry_tx.send(TelemetryJob {
            roles,
            tab_map,
            eco_mode: self.hibernation.policy().mode,
            active_tab_count: active,
            hibernated_tab_count: hibernated,
            estimated_memory_saved_mb: mem_saved,
            estimated_cpu_saved_percent: cpu_saved,
        });
    }

    pub fn on_metrics_ready(&mut self, metrics: SystemMetrics, window: &Window) {
        let pids: Vec<u32> = metrics.processes.iter().map(|p| p.pid).collect();
        if !pids.is_empty() {
            self.tracked_pids = pids;
        }

        let mut tab_changed = false;
        for proc_m in &metrics.processes {
            if let Some(ref tid) = proc_m.tab_id {
                if let Some(tab) = self.tabs.iter_mut().find(|t| &t.id == tid) {
                    if tab.memory_kb != proc_m.memory_kb
                        || (tab.cpu_percent - proc_m.cpu_percent).abs() > 0.1
                    {
                        tab.memory_kb = proc_m.memory_kb;
                        tab.cpu_percent = proc_m.cpu_percent;
                        tab_changed = true;
                    }
                }
            }
        }
        if tab_changed {
            self.emit_tabs_throttled();
        }

        let current_ram_mb = metrics.total_memory_mb;
        self.latest_metrics = metrics.clone();
        self.emit("event:metrics-updated", json!(metrics));

        let (ram_limit_enabled, ram_limit_mb, ram_hard_limit) = {
            let lim = self.storage.settings_ref().resource_limiter.clone().clamped();
            (lim.ram_limit_enabled, lim.ram_limit_mb, lim.ram_hard_limit)
        };
        if ram_limit_enabled
            && ram_limit_mb > 0
            && current_ram_mb > ram_limit_mb
            && self.last_ram_enforce.elapsed() >= Duration::from_secs(6)
        {
            self.last_ram_enforce = Instant::now();
            self.enforce_ram_limit(current_ram_mb, ram_limit_mb, ram_hard_limit, window);
        }
    }

    // --- JSON-RPC IPC Dispatcher ---
    pub fn handle_ipc_raw(&mut self, raw: &str, window: &Window) -> Option<IpcReply> {
        let msg: IpcMessage = serde_json::from_str(raw).ok()?;

        if let Some(reply) = self.handle_ipc_tabs_deferred(&msg) {
            return Some(reply);
        }
        if let Some(reply) = self.handle_ipc_media_ai_deferred(&msg) {
            return Some(reply);
        }
        if let Some(reply) = self.handle_ipc_security_deferred(&msg) {
            return Some(reply);
        }
        if let Some(reply) = self.handle_ipc_tunnel_deferred(&msg) {
            return Some(reply);
        }
        if let Some(reply) = self.handle_ipc_vault_deferred(&msg) {
            return Some(reply);
        }
        if let Some(reply) = self.handle_ipc_data_deferred(&msg) {
            return Some(reply);
        }

        let result = self.dispatch_channel(&msg.channel, &msg.args, window);
        match result {
            Ok(val) => Some(IpcReply::Immediate(msg.id, true, val)),
            Err(err) => Some(IpcReply::Immediate(msg.id, false, json!(err))),
        }
    }

    fn dispatch_channel(
        &mut self,
        channel: &str,
        args: &[Value],
        window: &Window,
    ) -> Result<Value, String> {
        if let Some(res) = self.handle_ipc_layout_chrome(channel, args, window) {
            return res;
        }
        if let Some(res) = self.handle_ipc_tab_groups(channel, args) {
            return res;
        }
        if let Some(res) = self.handle_ipc_workspaces(channel, args, window) {
            return res;
        }
        if let Some(res) = self.handle_ipc_tabs(channel, args, window) {
            return res;
        }
        if let Some(res) = self.handle_ipc_security(channel, args, window) {
            return res;
        }
        if let Some(res) = self.handle_ipc_tunnel(channel, args) {
            return res;
        }
        if let Some(res) = self.handle_ipc_vault(channel, args) {
            return res;
        }
        if let Some(res) = self.handle_ipc_data(channel, args, window) {
            return res;
        }
        if let Some(res) = self.handle_ipc_media_ai(channel, args, window) {
            return res;
        }
        Ok(Value::Null)
    }
}

pub fn merge_json_object_patch(
    cur: &mut Value,
    patch: Option<&Value>,
    label: &str,
) -> Result<(), String> {
    let Some(arg) = patch else {
        return Ok(());
    };
    if arg.is_null() {
        return Ok(());
    }
    let Some(src) = arg.as_object() else {
        return Err(format!("Invalid {label} payload: expected JSON object"));
    };
    if let Some(dst) = cur.as_object_mut() {
        for (k, v) in src {
            dst.insert(k.clone(), v.clone());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::ipc_data::theme_or_schedule_changed;
    use super::ipc_security::{
        apply_permission_prompt_response, toggle_forgetful_domain_and_persist,
        toggle_forgetful_domain_in_list,
    };
    use super::ipc_workspaces::{
        resolve_effective_theme_for_workspace, resolve_effective_theme_for_workspace_at,
    };
    use super::{
        check_chrome_theme_transition, classify_password_prompt, close_tabs_to_right_in_list,
        compile_boost_css, extract_origin_strict, parse_limiter_update, parse_shield_config_update,
        parse_site_boost_payload, resolve_split_fallback_right, should_auto_show_autofill_picker,
        stamp_outgoing_active_tab,
    };
    use crate::webview2_hooks::PermissionsStore;
    use aether_core::models::{
        default_workspaces, BrowserSettings, ResourceLimiterConfig, ShieldConfig, Tab,
    };
    use aether_core::storage::StorageManager;
    use aether_shield::ShieldEngine;
    use serde_json::json;
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};
    use uuid::Uuid;

    #[test]
    fn extracts_strict_http_https_origins_only() {
        assert_eq!(
            extract_origin_strict("https://accounts.google.com/v3/signin?hl=tr").as_deref(),
            Some("https://accounts.google.com")
        );
        assert_eq!(
            extract_origin_strict("http://localhost:5173/login").as_deref(),
            Some("http://localhost:5173")
        );
        assert_eq!(extract_origin_strict("aether://vault"), None);
        assert_eq!(extract_origin_strict("file:///C:/test.html"), None);
    }

    #[test]
    fn classifies_save_update_and_unchanged_credentials() {
        let existing = vec![(
            "id-1".to_string(),
            "ali@example.com".to_string(),
            "OldPass!1".to_string(),
        )];

        assert_eq!(
            classify_password_prompt(&existing, "ALI@example.com", "OldPass!1"),
            None
        );
        assert_eq!(
            classify_password_prompt(&existing, "ALI@example.com", "NewPass!2"),
            Some(("update".to_string(), Some("id-1".to_string())))
        );
        assert_eq!(
            classify_password_prompt(&existing, "", "NewPass!2"),
            Some(("update".to_string(), Some("id-1".to_string())))
        );
        assert_eq!(
            classify_password_prompt(&existing, "other@example.com", "Another!3"),
            Some(("save".to_string(), None))
        );
    }

    #[test]
    fn never_auto_opens_autofill_picker_without_multiple_unlocked_matches() {
        assert!(!should_auto_show_autofill_picker(true, false, false, 0));
        assert!(!should_auto_show_autofill_picker(true, false, false, 2));
        assert!(!should_auto_show_autofill_picker(true, false, true, 0));
        assert!(!should_auto_show_autofill_picker(true, false, true, 1));
        assert!(!should_auto_show_autofill_picker(true, true, true, 2));
        assert!(!should_auto_show_autofill_picker(false, false, true, 2));
        assert!(should_auto_show_autofill_picker(true, false, true, 2));
    }

    fn dummy_tab(id: &str, ws: &str, is_pinned: bool, last_active_at: u64) -> Tab {
        Tab {
            id: id.to_string(),
            url: format!("https://{id}.example"),
            title: id.to_string(),
            favicon: String::new(),
            is_loading: false,
            can_go_back: false,
            can_go_forward: false,
            is_pinned,
            is_muted: false,
            is_audible: false,
            is_hibernated: false,
            group_id: None,
            workspace_id: ws.to_string(),
            memory_kb: 0,
            cpu_percent: 0.0,
            last_active_at,
            is_private: false,
            zoom_factor: 1.0,
            scroll_y: None,
            blocked_count: None,
            parent_tab_id: None,
            island_id: None,
            is_suspended: false,
            media_paused: false,
        }
    }

    #[test]
    fn site_boost_dual_custom_css_and_css_preserves_all_fields() {
        let payload = json!({
            "forceDark": true,
            "fontScale": 115,
            "sepiaTint": true,
            "grayscale": false,
            "hideImages": true,
            "customCss": "article { max-width: 72ch; }",
            "css": "html { filter: invert(0.92); }\narticle { max-width: 72ch; }"
        });
        let cfg = parse_site_boost_payload("https://docs.example", &payload)
            .expect("dual customCss + css payload must succeed");
        assert_eq!(cfg.host, "https://docs.example");
        assert!(cfg.force_dark);
        assert!(cfg.sepia_tint);
        assert!(!cfg.grayscale);
        assert!(cfg.hide_images);
        assert_eq!(cfg.custom_css, "article { max-width: 72ch; }");
        assert!(cfg.css.is_some());

        let compiled = compile_boost_css(&cfg, None);
        assert!(compiled.contains("sepia(0.28)"));
        assert!(compiled.contains("opacity: 0.04"));
        assert!(compiled.contains("article { max-width: 72ch; }"));
    }

    #[test]
    fn invalid_config_payloads_return_err_instead_of_silently_wiping() {
        let bad_boost = json!({ "forceDark": "not-a-bool" });
        assert!(parse_site_boost_payload("https://example.com", &bad_boost).is_err());
        assert!(parse_site_boost_payload("https://example.com", &json!("bad")).is_err());

        let cur_lim = ResourceLimiterConfig {
            cpu_limit_enabled: true,
            cpu_limit_percent: 40,
            ..Default::default()
        };
        assert!(parse_limiter_update(&cur_lim, Some(&json!({ "cpuLimitPercent": "nope" }))).is_err());
        assert!(parse_limiter_update(&cur_lim, Some(&json!(123))).is_err());

        let cur_shield = ShieldConfig::default();
        assert!(
            parse_shield_config_update(&cur_shield, Some(&json!({ "blockAds": "invalid" })))
                .is_err()
        );
        assert!(parse_shield_config_update(&cur_shield, Some(&json!(["bad"]))).is_err());
    }

    #[test]
    fn outgoing_tab_last_active_at_is_stamped_on_tab_switch() {
        let mut tabs = vec![
            dummy_tab("t1", "ws-default", false, 1_000),
            dummy_tab("t2", "ws-default", false, 2_000),
        ];
        stamp_outgoing_active_tab(&mut tabs, Some("t1"), "t2", 99_000);
        assert_eq!(tabs[0].last_active_at, 99_000);
        assert_eq!(tabs[1].last_active_at, 2_000);

        stamp_outgoing_active_tab(&mut tabs, Some("t2"), "t2", 105_000);
        assert_eq!(tabs[1].last_active_at, 2_000);
    }

    #[test]
    fn close_tabs_to_right_respects_workspace_and_pinned_tabs() {
        let mut tabs = vec![
            dummy_tab("t1", "ws-default", false, 10),
            dummy_tab("t2-anchor", "ws-default", false, 20),
            dummy_tab("t3-pinned", "ws-default", true, 30),
            dummy_tab("t4-work", "ws-work", false, 40),
            dummy_tab("t5-close", "ws-default", false, 50),
            dummy_tab("t6-close", "ws-default", false, 60),
        ];
        let removed = close_tabs_to_right_in_list(&mut tabs, "t2-anchor");
        let removed_ids: Vec<&str> = removed.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(removed_ids, vec!["t5-close", "t6-close"]);
        let remaining_ids: Vec<&str> = tabs.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(
            remaining_ids,
            vec!["t1", "t2-anchor", "t3-pinned", "t4-work"]
        );
    }

    #[test]
    fn forgetful_domain_toggle_normalizes_and_persists() {
        let mut list = Vec::new();
        let (dom, enabled) = toggle_forgetful_domain_in_list(&mut list, "HTTPS://Bank.Example./login");
        assert_eq!(dom, "bank.example");
        assert!(enabled);
        assert_eq!(list, vec!["bank.example".to_string()]);

        let (dom2, enabled2) = toggle_forgetful_domain_in_list(&mut list, "bank.example");
        assert_eq!(dom2, "bank.example");
        assert!(!enabled2);
        assert!(list.is_empty());

        let temp_dir = std::env::temp_dir().join(format!("aether-test-{}", Uuid::new_v4()));
        let mut storage = StorageManager::new(temp_dir.clone());
        #[allow(clippy::arc_with_non_send_sync)]
        let shield = Arc::new(Mutex::new(ShieldEngine::new(ShieldConfig::default())));

        let (d, en, saved) =
            toggle_forgetful_domain_and_persist(&mut storage, &shield, "https://News.Example/top");
        assert_eq!(d, "news.example");
        assert!(en);
        assert_eq!(saved.shield.forgetful_domains, vec!["news.example"]);
        assert_eq!(
            shield.lock().unwrap().config().forgetful_domains,
            vec!["news.example"]
        );

        let (d_off, en_off, saved_off) =
            toggle_forgetful_domain_and_persist(&mut storage, &shield, "NEWS.example");
        assert_eq!(d_off, "news.example");
        assert!(!en_off);
        assert!(saved_off.shield.forgetful_domains.is_empty());

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn permission_prompt_response_persists_only_when_remembered() {
        let temp_dir = std::env::temp_dir().join(format!("aether-perm-test-{}", Uuid::new_v4()));
        let mut storage = StorageManager::new(temp_dir.clone());
        let perms: PermissionsStore = Arc::new(Mutex::new(HashMap::new()));

        let res_ephemeral = apply_permission_prompt_response(
            &mut storage,
            &perms,
            "req-1",
            "https://meet.example",
            "camera",
            "allow",
            false,
        );
        assert_eq!(res_ephemeral["ok"], json!(true));
        assert!(storage.list_permissions(Some("https://meet.example")).is_empty());
        assert!(perms.lock().unwrap().is_empty());

        let res_remember = apply_permission_prompt_response(
            &mut storage,
            &perms,
            "req-2",
            "https://meet.example",
            "microphone",
            "allow",
            true,
        );
        assert_eq!(res_remember["ok"], json!(true));
        assert_eq!(res_remember["decision"], json!("allow"));
        let stored = storage.list_permissions(Some("https://meet.example"));
        assert_eq!(stored.len(), 1);
        assert_eq!(stored[0].permission, "microphone");
        assert_eq!(stored[0].setting, "allow");
        assert_eq!(
            perms
                .lock()
                .unwrap()
                .get(&("https://meet.example".into(), "microphone".into()))
                .map(String::as_str),
            Some("allow")
        );

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn split_fallback_right_respects_workspace_and_privacy_isolation() {
        let workspaces = default_workspaces();
        let mut priv_tab = dummy_tab("t-priv", "ws-private", false, 1000);
        priv_tab.is_private = true;
        let work_tab = dummy_tab("t-work", "ws-work", false, 1000);
        let personal_tab = dummy_tab("t-pers", "ws-default", false, 1000);

        let tabs = vec![personal_tab.clone(), work_tab, priv_tab];
        // No second tab in ws-default: must NOT pick t-work or t-priv!
        let (ws, is_priv, right) =
            resolve_split_fallback_right(&tabs, &workspaces, Some("t-pers"), "ws-default");
        assert_eq!(ws, "ws-default");
        assert!(!is_priv);
        assert!(right.is_none());

        let personal_tab_2 = dummy_tab("t-pers-2", "ws-default", false, 2000);
        let tabs2 = vec![personal_tab, tabs[1].clone(), tabs[2].clone(), personal_tab_2];
        let (ws2, is_priv2, right2) =
            resolve_split_fallback_right(&tabs2, &workspaces, Some("t-pers"), "ws-default");
        assert_eq!(ws2, "ws-default");
        assert!(!is_priv2);
        assert_eq!(right2.as_deref(), Some("t-pers-2"));
    }

    #[test]
    fn effective_theme_for_workspace_uses_scheduled_global_theme_when_not_overridden() {
        let mut workspaces = default_workspaces();
        if let Some(work_ws) = workspaces.iter_mut().find(|w| w.id == "ws-work") {
            work_ws.theme_override = Some("midnight".into());
        }
        let mut settings = BrowserSettings {
            theme: "nord".into(),
            theme_schedule_enabled: true,
            theme_schedule_light_start: "07:00".into(),
            theme_schedule_dark_start: "20:00".into(),
            theme_schedule_light_theme: "paper".into(),
            theme_schedule_dark_theme: "rose-pine".into(),
            ..Default::default()
        };

        // Daytime (12:00 = 720m) -> scheduled light theme for non-overridden workspace
        assert_eq!(
            resolve_effective_theme_for_workspace_at(&workspaces, &settings, "ws-default", 12 * 60),
            "paper"
        );
        // Nighttime (22:00 = 1320m) -> scheduled dark theme for non-overridden workspace
        assert_eq!(
            resolve_effective_theme_for_workspace_at(&workspaces, &settings, "ws-default", 22 * 60),
            "rose-pine"
        );
        // Workspace override always wins over schedule
        assert_eq!(
            resolve_effective_theme_for_workspace_at(&workspaces, &settings, "ws-work", 12 * 60),
            "midnight"
        );

        // When schedule is disabled, falls back to raw settings.theme
        settings.theme_schedule_enabled = false;
        assert_eq!(
            resolve_effective_theme_for_workspace(&workspaces, &settings, "ws-default"),
            "nord"
        );
    }

    #[test]
    fn theme_or_schedule_changed_detects_theme_and_all_schedule_fields() {
        let base = BrowserSettings::default();
        assert!(!theme_or_schedule_changed(&base, &base));

        let mut same_unrelated = base.clone();
        same_unrelated.homepage_url = "https://example.com".into();
        assert!(!theme_or_schedule_changed(&base, &same_unrelated));

        let mut changed_theme = base.clone();
        changed_theme.theme = "light".into();
        assert!(theme_or_schedule_changed(&base, &changed_theme));

        let mut changed_enabled = base.clone();
        changed_enabled.theme_schedule_enabled = true;
        assert!(theme_or_schedule_changed(&base, &changed_enabled));

        let mut changed_light_start = base.clone();
        changed_light_start.theme_schedule_light_start = "06:30".into();
        assert!(theme_or_schedule_changed(&base, &changed_light_start));

        let mut changed_dark_start = base.clone();
        changed_dark_start.theme_schedule_dark_start = "21:30".into();
        assert!(theme_or_schedule_changed(&base, &changed_dark_start));

        let mut changed_light_theme = base.clone();
        changed_light_theme.theme_schedule_light_theme = "paper".into();
        assert!(theme_or_schedule_changed(&base, &changed_light_theme));

        let mut changed_dark_theme = base.clone();
        changed_dark_theme.theme_schedule_dark_theme = "midnight".into();
        assert!(theme_or_schedule_changed(&base, &changed_dark_theme));
    }

    #[test]
    fn chrome_theme_transition_fires_only_when_resolved_theme_changes() {
        let mut last_applied = "paper".to_string();

        // Idle ticks with identical resolved theme: 0 transitions
        assert_eq!(check_chrome_theme_transition(&mut last_applied, "paper"), None);
        assert_eq!(check_chrome_theme_transition(&mut last_applied, "paper"), None);
        assert_eq!(last_applied, "paper");

        // Boundary transition from daytime "paper" to nighttime "midnight": fires once
        assert_eq!(
            check_chrome_theme_transition(&mut last_applied, "midnight"),
            Some("midnight".to_string())
        );
        assert_eq!(last_applied, "midnight");

        // Subsequent idle ticks with "midnight": 0 transitions
        assert_eq!(
            check_chrome_theme_transition(&mut last_applied, "midnight"),
            None
        );
    }

    #[test]
    fn hibp_breach_check_deduplicates_prefixes_and_ignores_padding() {
        use super::ipc_vault::{parse_hibp_range_suffixes, run_hibp_breach_check_with_fetcher};

        let body = "1E4C9B93F3F0682250B6CF8331B7EE68FD8:9800000\r\n00000000000000000000000000000000000:0\r\n";
        let map = parse_hibp_range_suffixes(body);
        assert_eq!(
            map.get("1E4C9B93F3F0682250B6CF8331B7EE68FD8"),
            Some(&9_800_000)
        );
        assert!(!map.contains_key("00000000000000000000000000000000000"));

        // "password" -> 5BAA61E4C9B93F3F0682250B6CF8331B7EE68FD8
        // "passwore" -> same prefix 5BAA6... with another suffix
        let hashes = vec![
            (
                "e1".to_string(),
                "Entry1".to_string(),
                "5BAA61E4C9B93F3F0682250B6CF8331B7EE68FD8".to_string(),
            ),
            (
                "e2".to_string(),
                "Entry2".to_string(),
                "5BAA6AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA".to_string(),
            ),
        ];
        let mut queried_prefixes = Vec::new();
        let report = run_hibp_breach_check_with_fetcher(hashes, |prefix| {
            queried_prefixes.push(prefix.to_string());
            Ok(body.to_string())
        });
        assert_eq!(queried_prefixes, vec!["5BAA6".to_string()]);
        assert_eq!(report.checked_count, 2);
        assert_eq!(report.breached_entries.len(), 1);
        assert_eq!(report.breached_entries[0].id, "e1");
        assert_eq!(report.breached_entries[0].count, 9_800_000);
        assert!(report.error.is_none());
    }

    #[test]
    fn screenshot_args_importer_args_and_session_fallback_parse_cleanly() {
        use super::ipc_data::{parse_importer_run_args, resolve_session_save_tabs};
        use super::ipc_tabs::parse_screenshot_request;

        let (id1, mode1, clip1) = parse_screenshot_request(
            &[json!("region"), json!({ "x": 5, "y": 10, "width": 100, "height": 50 })],
            Some("tab-active"),
        );
        assert_eq!(id1, "tab-active");
        assert_eq!(mode1, "region");
        assert_eq!(clip1.map(|c| (c.x, c.y, c.width, c.height)), Some((5, 10, 100, 50)));

        let (id2, mode2, clip2) = parse_screenshot_request(
            &[json!({ "tabId": "t2", "mode": "region", "clip": { "x": 1, "y": 2, "width": 3, "height": 4 } })],
            Some("tab-active"),
        );
        assert_eq!(id2, "t2");
        assert_eq!(mode2, "region");
        assert_eq!(clip2.map(|c| (c.width, c.height)), Some((3, 4)));

        let (bid, opts) = parse_importer_run_args(&[json!({
            "browserId": "chrome",
            "bookmarks": false,
            "history": true,
            "passwords": true,
            "passwordsCsv": "name,url,username,password\n"
        })]);
        assert_eq!(bid, "chrome");
        assert!(!opts.bookmarks);
        assert!(opts.history);
        assert!(opts.passwords);
        assert!(opts.passwords_csv.is_some());

        let fallback = json!([
            { "url": "aether://newtab", "title": "New Tab" },
            { "url": "https://rust-lang.org", "title": "Rust" }
        ]);
        let saved = resolve_session_save_tabs(&[], "ws-default", Some(&fallback));
        assert_eq!(saved.len(), 1);
        assert_eq!(saved[0].url, "https://rust-lang.org");
        assert_eq!(saved[0].title, "Rust");
    }

    #[test]
    fn select_next_tab_in_workspace_isolates_containers_and_prefers_adjacent() {
        use super::select_next_tab_in_workspace;
        let personal_1 = dummy_tab("p1", "ws-default", false, 100);
        let work_1 = dummy_tab("w1", "ws-work", false, 200);
        let container_left = dummy_tab("c-left", "ws-ig", false, 300);
        let container_right = dummy_tab("c-right", "ws-ig", false, 400);
        let personal_2 = dummy_tab("p2", "ws-default", false, 500);

        // Removing the only tab in ws-ig when other workspaces have tabs must return None
        // (never jump to ws-default or ws-work).
        let remaining_only_other_ws = vec![personal_1.clone(), work_1.clone(), personal_2.clone()];
        assert_eq!(
            select_next_tab_in_workspace(&remaining_only_other_ws, 1, "ws-ig"),
            None
        );

        // Removing middle tab in ws-ig prefers adjacent right tab in ws-ig, ignoring closer
        // tabs from other workspaces.
        let remaining_both = vec![
            personal_1.clone(),
            container_left.clone(),
            work_1.clone(),
            container_right.clone(),
        ];
        assert_eq!(
            select_next_tab_in_workspace(&remaining_both, 2, "ws-ig").as_deref(),
            Some("c-right")
        );

        // When no tab exists to the right in ws-ig, falls back to closest left tab in ws-ig.
        assert_eq!(
            select_next_tab_in_workspace(&remaining_both, 4, "ws-ig").as_deref(),
            Some("c-right")
        );
        let remaining_left_only = vec![personal_1, container_left, work_1, personal_2];
        assert_eq!(
            select_next_tab_in_workspace(&remaining_left_only, 3, "ws-ig").as_deref(),
            Some("c-left")
        );
    }

    #[test]
    fn compute_tab_insert_index_opens_adjacent_after_parent_and_keeps_pinned_grouped() {
        use super::compute_tab_insert_index;
        let pinned = dummy_tab("pin1", "ws-default", true, 10);
        let t1 = dummy_tab("t1", "ws-default", false, 20);
        let mut t1_child = dummy_tab("t1-c1", "ws-default", false, 25);
        t1_child.parent_tab_id = Some("t1".into());
        let t2 = dummy_tab("t2", "ws-default", false, 30);

        let tabs = vec![pinned, t1, t1_child, t2];

        // Opening another child from t1 inserts after t1-c1 (index 3), before t2
        assert_eq!(
            compute_tab_insert_index(&tabs, "ws-default", false, Some("t1")),
            3
        );
        // Opening a normal unpinned tab without parent appends at end (index 4)
        assert_eq!(compute_tab_insert_index(&tabs, "ws-default", false, None), 4);
        // Opening a pinned tab inserts right after existing pinned tabs (index 1)
        assert_eq!(compute_tab_insert_index(&tabs, "ws-default", true, None), 1);
    }

    #[test]
    fn toggle_pin_and_reorder_preserve_pinned_boundary_and_place_after() {
        use super::{reorder_tab_in_list, toggle_pin_and_reposition};
        let mut tabs = vec![
            dummy_tab("t1", "ws-default", false, 10),
            dummy_tab("t2", "ws-default", false, 20),
            dummy_tab("t3", "ws-default", false, 30),
        ];

        // Pinning t3 moves it to index 0 (ahead of unpinned tabs)
        let pinned = toggle_pin_and_reposition(&mut tabs, "t3").unwrap();
        assert!(pinned.is_pinned);
        assert_eq!(
            tabs.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(),
            vec!["t3", "t1", "t2"]
        );

        // Unpinning t3 places it at the pinned/unpinned boundary (index 0 since no other pinned tabs)
        let unpinned = toggle_pin_and_reposition(&mut tabs, "t3").unwrap();
        assert!(!unpinned.is_pinned);
        assert_eq!(
            tabs.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(),
            vec!["t3", "t1", "t2"]
        );

        // Reorder t3 after t2 -> [t1, t2, t3]
        assert!(reorder_tab_in_list(&mut tabs, "t3", Ok("t2"), true));
        assert_eq!(
            tabs.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(),
            vec!["t1", "t2", "t3"]
        );

        // Pin t1, then verify pinned t1 cannot be reordered into unpinned t2
        toggle_pin_and_reposition(&mut tabs, "t1");
        assert!(!reorder_tab_in_list(&mut tabs, "t1", Ok("t2"), true));
    }

    #[test]
    fn detached_window_payload_serializes_and_deserializes_camel_case() {
        use super::DetachedWindowPayload;
        let payload = DetachedWindowPayload {
            url: Some("https://example.com".into()),
            title: Some("Example".into()),
            workspace_id: Some("ws-default".into()),
            is_private: Some(false),
            is_muted: Some(true),
            zoom_factor: Some(1.25),
            scroll_y: Some(420),
            screen_x: Some(320),
            screen_y: Some(180),
            width: Some(1280),
            height: Some(820),
        };
        let json_str = serde_json::to_string(&payload).unwrap();
        assert!(json_str.contains("\"workspaceId\":\"ws-default\""));
        assert!(json_str.contains("\"screenX\":320"));
        let decoded: DetachedWindowPayload = serde_json::from_str(&json_str).unwrap();
        assert_eq!(decoded.url.as_deref(), Some("https://example.com"));
        assert_eq!(decoded.scroll_y, Some(420));
        assert_eq!(decoded.is_muted, Some(true));
    }
}
