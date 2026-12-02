mod ipc_data;
mod ipc_media_ai;
mod ipc_security;
mod ipc_tabs;
mod ipc_vault;

#[allow(unused_imports)]
pub use ipc_data::{compile_boost_css, parse_limiter_update, parse_site_boost_payload};
#[allow(unused_imports)]
pub use ipc_security::parse_shield_config_update;
#[allow(unused_imports)]
pub use ipc_tabs::{close_tabs_to_right_in_list, stamp_outgoing_active_tab};
#[allow(unused_imports)]
pub use ipc_vault::{
    classify_password_prompt, extract_origin_strict, should_auto_show_autofill_picker,
};

use crate::events::UserEvent;
use crate::limiter::{self, CpuLimiter};
use crate::webview2_hooks::{self, DownloadSettings, PermissionsStore};
use aether_core::hibernation::{
    select_tabs_for_ram_limit, select_tabs_to_suspend, HibernationEngine,
};
use aether_core::layout::{compute_single_bounds, compute_split_bounds};
use aether_core::models::{
    now_millis, AppUpdateState, BrowserSnapshot, ChromeLayoutInsets, ClosedTabEntry, DownloadItem,
    EcoMode, ResourceLimiterConfig, SavedTab, SessionData, SitePermissionRecord, SplitViewState,
    SystemMetrics, Tab, TabGroup, WindowState, Workspace, APP_VERSION, INTERNAL_PROTOCOL,
};
use aether_core::storage::StorageManager;
use aether_core::telemetry::{ProcessRole, TelemetryCollector};
use aether_shield::ShieldEngine;
use aether_vault::PasswordVault;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tao::dpi::{PhysicalPosition as TaoPhysicalPosition, PhysicalSize as TaoPhysicalSize};
use tao::event_loop::EventLoopProxy;
use tao::window::{Fullscreen, Window};
use uuid::Uuid;
use wry::dpi::{LogicalPosition, LogicalSize, PhysicalPosition, PhysicalSize};
use wry::{Rect, WebContext, WebView, WebViewBuilder};

pub(super) const COALESCE_WINDOW: Duration = Duration::from_millis(250);
pub(super) const SESSION_SAVE_DEBOUNCE: Duration = Duration::from_secs(2);
pub(super) const SELECTION_OPEN_COOLDOWN: Duration = Duration::from_millis(450);
pub(super) const MAX_SELECTION_TEXT_LEN: usize = 8192;
pub(super) const SHIELD_SNAPSHOT_FILE: &str = "shield.snapshot";
pub(super) const AI_EXTRACT_PREFIX: &str = "__aether_ai__:";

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
    pub(super) messages: Vec<(String, String)>,
    pub(super) page_title: String,
    pub(super) page_url: String,
    pub(super) summarize_lang: Option<String>,
}

pub(super) struct PendingPasswordPrompt {
    pub(super) id: String,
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

pub(super) fn arg_str(args: &[Value], idx: usize) -> String {
    args.get(idx)
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string()
}

/// Normalizes a domain or URL string into a lowercase hostname without trailing dots.
pub(crate) fn normalize_domain_host(input: &str) -> String {
    let trimmed = input.trim().to_ascii_lowercase();
    if trimmed.is_empty() {
        return String::new();
    }
    let candidate = if trimmed.contains("://") {
        trimmed.clone()
    } else {
        format!("https://{trimmed}")
    };
    if let Ok(parsed) = url::Url::parse(&candidate) {
        if let Some(host) = parsed.host_str() {
            return host.trim_end_matches('.').to_ascii_lowercase();
        }
    }
    trimmed
        .trim_start_matches("http://")
        .trim_start_matches("https://")
        .split(['/', '?', '#', ':'])
        .next()
        .unwrap_or("")
        .trim_end_matches('.')
        .to_ascii_lowercase()
}

#[allow(dead_code)]
pub(crate) fn extract_domain_host_from_url(raw_url: &str) -> Option<String> {
    let parsed = url::Url::parse(raw_url.trim()).ok()?;
    let scheme = parsed.scheme();
    if scheme != "http" && scheme != "https" {
        return None;
    }
    let host = parsed.host_str()?.trim_end_matches('.').to_ascii_lowercase();
    if host.is_empty() {
        None
    } else {
        Some(host)
    }
}

#[allow(dead_code)]
pub(crate) fn is_host_forgetful(host: &str, forgetful_domains: &[String]) -> bool {
    if host.is_empty() || forgetful_domains.is_empty() {
        return false;
    }
    forgetful_domains.iter().any(|entry| {
        let d = normalize_domain_host(entry);
        !d.is_empty() && (host == d || host.ends_with(&format!(".{d}")))
    })
}

#[allow(dead_code)]
pub(crate) fn should_burn_domain_for_tabs(
    tabs: &[Tab],
    forgetful_domains: &[String],
    host: &str,
    excluding_tab_id: &str,
) -> bool {
    let norm = normalize_domain_host(host);
    if norm.is_empty() || !is_host_forgetful(&norm, forgetful_domains) {
        return false;
    }
    !tabs.iter().any(|t| {
        t.id != excluding_tab_id
            && !t.is_private
            && extract_domain_host_from_url(&t.url).as_deref() == Some(norm.as_str())
    })
}

#[allow(dead_code)]
pub(crate) fn collect_origins_to_burn_for_tabs(
    tabs: &[Tab],
    forgetful_domains: &[String],
    closing_tab_ids: &[String],
) -> Vec<String> {
    if forgetful_domains.is_empty() || closing_tab_ids.is_empty() {
        return Vec::new();
    }
    let closing_set: HashSet<&str> = closing_tab_ids.iter().map(String::as_str).collect();
    let remaining_hosts: HashSet<String> = tabs
        .iter()
        .filter(|t| !t.is_private && !closing_set.contains(t.id.as_str()))
        .filter_map(|t| extract_domain_host_from_url(&t.url))
        .collect();

    let mut origins = Vec::new();
    let mut seen_origins = HashSet::new();
    for tab in tabs {
        if tab.is_private || !closing_set.contains(tab.id.as_str()) {
            continue;
        }
        let Some(host) = extract_domain_host_from_url(&tab.url) else {
            continue;
        };
        if is_host_forgetful(&host, forgetful_domains) && !remaining_hosts.contains(&host) {
            if let Some(origin) = extract_origin_strict(&tab.url) {
                if seen_origins.insert(origin.clone()) {
                    origins.push(origin);
                }
            }
        }
    }
    origins
}

fn sanitize_partition_dir(partition: &str) -> String {
    let cleaned: String = partition
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if cleaned.is_empty() {
        "persist_personal".into()
    } else {
        cleaned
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

fn remove_dir_with_retry(dir: PathBuf) {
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

fn map_kind_to_role(kind: &str) -> ProcessRole {
    let lower = kind.to_ascii_lowercase();
    if lower.contains("gpu") {
        ProcessRole::Gpu
    } else if lower.contains("renderer") {
        ProcessRole::Renderer
    } else if lower.contains("browser") {
        ProcessRole::Browser
    } else if lower.contains("plugin") || lower.contains("ppapi") {
        ProcessRole::Plugin
    } else {
        ProcessRole::Utility
    }
}

pub struct BrowserEngine {
    pub storage: StorageManager,
    pub hibernation: HibernationEngine,
    pub shield: Arc<Mutex<ShieldEngine>>,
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
    pub(super) crash_session_tabs: Vec<SavedTab>,

    pub(super) tab_webviews: HashMap<String, WebView>,
    pub(super) tab_visual_state: HashMap<String, WebViewVisualState>,
    pub(super) boost_css_map: Arc<Mutex<HashMap<String, String>>>,
    pub(super) permissions_map: PermissionsStore,
    pub(super) download_settings: Arc<Mutex<DownloadSettings>>,
    pub(super) block_heavy_media: Arc<AtomicBool>,
    pub(super) workspace_contexts: HashMap<String, WebContext>,
    pub(super) private_web_context: Option<WebContext>,
    pub(super) private_profile_dir: Option<PathBuf>,
    pub(super) proxy: EventLoopProxy<UserEvent>,

    // Opera GX+ resource controls & background telemetry (zero UI-thread sysinfo)
    pub(super) cpu_limiter: CpuLimiter,
    pub(super) telemetry_tx: Sender<TelemetryJob>,
    pub(super) latest_metrics: SystemMetrics,
    pub(super) tracked_pids: Vec<u32>,
    pub(super) chrome_process_pids: Vec<(u32, String)>,
    pub(super) pending_ai_jobs: HashMap<String, PendingAiJob>,
    pub(super) pending_password_prompt: Option<PendingPasswordPrompt>,
    pub(super) password_form_tabs: HashSet<String>,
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
    pub fn new(proxy: EventLoopProxy<UserEvent>) -> Self {
        let data_dir = StorageManager::default_data_dir();
        let mut storage = StorageManager::new(data_dir.clone());
        let unclean_shutdown = storage.was_unclean_shutdown();
        let crash_session_tabs = storage.session().map(|s| s.tabs).unwrap_or_default();
        storage.mark_session_active();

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

        let vault = PasswordVault::new(data_dir.join("vault.enc.json"));
        let workspaces = storage.workspaces();
        let active_workspace_id = workspaces
            .first()
            .map(|w| w.id.clone())
            .unwrap_or_else(|| "ws-default".into());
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

        Self {
            storage,
            hibernation,
            shield,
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
            crash_session_tabs,
            tab_webviews: HashMap::new(),
            tab_visual_state: HashMap::new(),
            boost_css_map,
            permissions_map,
            download_settings,
            block_heavy_media,
            workspace_contexts: HashMap::new(),
            private_web_context: None,
            private_profile_dir: None,
            proxy,
            cpu_limiter,
            telemetry_tx,
            latest_metrics,
            tracked_pids: vec![std::process::id()],
            chrome_process_pids: Vec::new(),
            pending_ai_jobs: HashMap::new(),
            pending_password_prompt: None,
            password_form_tabs: HashSet::new(),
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

    pub(crate) fn should_burn_domain_on_leave(&self, host: &str, excluding_tab_id: &str) -> bool {
        let forgetful = self.storage.settings().shield.forgetful_domains;
        should_burn_domain_for_tabs(&self.tabs, &forgetful, host, excluding_tab_id)
    }

    pub(crate) fn collect_origins_to_burn_on_close(&self, closing_tab_ids: &[String]) -> Vec<String> {
        let forgetful = self.storage.settings().shield.forgetful_domains;
        collect_origins_to_burn_for_tabs(&self.tabs, &forgetful, closing_tab_ids)
    }

    fn pick_webview_for_origin_burn(
        &self,
        preferred_tab_id: &str,
        closing_set: &HashSet<&str>,
    ) -> Option<&WebView> {
        let preferred_ws = self
            .tabs
            .iter()
            .find(|t| t.id == preferred_tab_id)
            .map(|t| t.workspace_id.as_str());

        if let Some(ws) = preferred_ws {
            if let Some(wv) = self
                .tabs
                .iter()
                .filter(|t| {
                    !t.is_private
                        && t.workspace_id == ws
                        && !closing_set.contains(t.id.as_str())
                })
                .find_map(|t| self.tab_webviews.get(&t.id))
            {
                return Some(wv);
            }
        }

        if let Some(wv) = self.tab_webviews.get(preferred_tab_id) {
            return Some(wv);
        }

        self.active_tab_id
            .as_deref()
            .and_then(|id| self.tab_webviews.get(id))
            .or_else(|| self.tab_webviews.values().next())
    }

    pub(crate) fn burn_forgetful_origins_for_closing_tabs(&self, closing_tab_ids: &[String]) {
        let origins = self.collect_origins_to_burn_on_close(closing_tab_ids);
        if origins.is_empty() {
            return;
        }
        let closing_set: HashSet<&str> = closing_tab_ids.iter().map(String::as_str).collect();
        for origin in origins {
            let origin_host = extract_domain_host_from_url(&origin);
            let preferred_tab_id = self
                .tabs
                .iter()
                .find(|t| {
                    !t.is_private
                        && closing_set.contains(t.id.as_str())
                        && extract_domain_host_from_url(&t.url) == origin_host
                })
                .map(|t| t.id.as_str())
                .or_else(|| closing_tab_ids.first().map(String::as_str))
                .unwrap_or("");
            if let Some(wv) = self.pick_webview_for_origin_burn(preferred_tab_id, &closing_set) {
                let _ = webview2_hooks::clear_origin_storage_cdp(wv, &origin);
            }
        }
    }

    pub(crate) fn maybe_burn_origin_on_leave(&self, tab_id: &str, old_url: &str, new_url: &str) {
        let is_private = self
            .tabs
            .iter()
            .find(|t| t.id == tab_id)
            .map(|t| t.is_private)
            .unwrap_or(false);
        if is_private {
            return;
        }
        let Some(old_host) = extract_domain_host_from_url(old_url) else {
            return;
        };
        if extract_domain_host_from_url(new_url).as_deref() == Some(old_host.as_str()) {
            return;
        }
        if !self.should_burn_domain_on_leave(&old_host, tab_id) {
            return;
        }
        let Some(old_origin) = extract_origin_strict(old_url) else {
            return;
        };
        let empty = HashSet::new();
        if let Some(wv) = self.pick_webview_for_origin_burn(tab_id, &empty) {
            let _ = webview2_hooks::clear_origin_storage_cdp(wv, &old_origin);
        }
    }

    pub fn coalesced_dirty_flag(&self) -> Arc<AtomicBool> {
        self.coalesced_dirty.clone()
    }

    pub(super) fn mark_coalesced_dirty(&self) {
        self.coalesced_dirty.store(true, Ordering::Release);
    }

    pub fn auto_check_updates_enabled(&self) -> bool {
        self.storage.settings().auto_check_updates
    }

    pub fn on_app_update_state_changed(&mut self, state: AppUpdateState) {
        self.update_state = state;
        self.emit("event:app-update-state", json!(self.update_state));
    }

    pub fn refresh_chrome_process_pids(&mut self, chrome_webview: &WebView) {
        self.chrome_process_pids = webview2_hooks::get_webview_process_pids(chrome_webview);
    }

    pub(super) fn sync_download_settings(&self) {
        let settings = self.storage.settings();
        let dir = self.resolve_download_dir();
        if let Ok(mut g) = self.download_settings.lock() {
            g.download_dir = dir;
            g.ask_where_to_save = settings.ask_where_to_save;
        }
    }

    fn is_snapshot_fresh(snapshot_path: &Path, filters_dir: &Path) -> bool {
        let Ok(snap_mtime) = std::fs::metadata(snapshot_path).and_then(|m| m.modified()) else {
            return false;
        };
        let Ok(entries) = std::fs::read_dir(filters_dir) else {
            return true;
        };
        for entry in entries.flatten() {
            if entry.path().extension().and_then(|e| e.to_str()) == Some("txt") {
                if let Ok(m) = entry.metadata().and_then(|md| md.modified()) {
                    if m > snap_mtime {
                        return false;
                    }
                }
            }
        }
        true
    }

    pub fn shutdown_cleanly(&mut self) {
        self.persist_session_now();
        let all_tab_ids: Vec<String> = self.tabs.iter().map(|t| t.id.clone()).collect();
        self.burn_forgetful_origins_for_closing_tabs(&all_tab_ids);
        self.vault.lock();
        self.cleanup_private_profile();
        self.storage.mark_session_clean_exit();
    }

    pub fn restore_or_create_initial_tab(&mut self, window: &Window) {
        let settings = self.storage.settings();
        if settings.restore_session_on_startup {
            if let Some(saved) = self.storage.session() {
                if !saved.tabs.is_empty() {
                    if !saved.workspaces.is_empty() {
                        self.workspaces = saved.workspaces;
                    }
                    self.tab_groups = saved.tab_groups;
                    if self
                        .workspaces
                        .iter()
                        .any(|w| w.id == saved.active_workspace_id)
                    {
                        self.active_workspace_id = saved.active_workspace_id;
                    }
                    for closed in saved.closed_tabs {
                        if !closed.is_private && !closed.url.starts_with(INTERNAL_PROTOCOL) {
                            self.closed_tabs.push(ClosedTabEntry {
                                url: closed.url,
                                title: closed.title,
                                favicon: closed.favicon,
                                workspace_id: closed.workspace_id,
                                group_id: closed.group_id,
                                is_pinned: closed.is_pinned,
                                closed_at: closed.last_active_at,
                            });
                        }
                    }
                    self.closed_tabs.truncate(30);

                    let split_left = saved.split_view.left_tab_id.clone();
                    let split_right = saved.split_view.right_tab_id.clone();

                    for st in saved.tabs {
                        let is_private = self
                            .workspaces
                            .iter()
                            .find(|w| w.id == st.workspace_id)
                            .map(|w| w.is_private)
                            .unwrap_or(false);
                        if is_private {
                            continue;
                        }
                        let is_active = saved.active_tab_id.as_deref() == Some(st.id.as_str());
                        let in_split = saved.split_view.enabled
                            && (split_left.as_deref() == Some(st.id.as_str())
                                || split_right.as_deref() == Some(st.id.as_str()));
                        let hibernated =
                            !is_active && !in_split && !st.url.starts_with(INTERNAL_PROTOCOL);
                        self.tabs.push(Tab {
                            id: st.id,
                            url: st.url,
                            title: st.title,
                            favicon: st.favicon,
                            is_loading: false,
                            can_go_back: false,
                            can_go_forward: false,
                            is_pinned: st.is_pinned,
                            is_muted: st.is_muted,
                            is_audible: false,
                            is_hibernated: hibernated,
                            group_id: st.group_id,
                            workspace_id: st.workspace_id,
                            memory_kb: 0,
                            cpu_percent: 0.0,
                            last_active_at: now_millis(),
                            is_private: false,
                            zoom_factor: st.zoom_factor,
                            scroll_y: st.scroll_y,
                            blocked_count: Some(0),
                            parent_tab_id: None,
                            island_id: None,
                            is_suspended: false,
                            media_paused: false,
                        });
                    }

                    if saved.split_view.enabled {
                        let has_l = split_left
                            .as_deref()
                            .map(|id| self.tabs.iter().any(|t| t.id == id))
                            .unwrap_or(false);
                        let has_r = split_right
                            .as_deref()
                            .map(|id| self.tabs.iter().any(|t| t.id == id))
                            .unwrap_or(false);
                        if has_l && has_r {
                            self.split_view = saved.split_view;
                            if let Some(lid) = self.split_view.left_tab_id.clone() {
                                if let Some(u) =
                                    self.tabs.iter().find(|t| t.id == lid).map(|t| t.url.clone())
                                {
                                    self.ensure_tab_webview(&lid, &u, window);
                                }
                            }
                            if let Some(rid) = self.split_view.right_tab_id.clone() {
                                if let Some(u) =
                                    self.tabs.iter().find(|t| t.id == rid).map(|t| t.url.clone())
                                {
                                    self.ensure_tab_webview(&rid, &u, window);
                                }
                            }
                        }
                    }

                    if let Some(active_id) = saved
                        .active_tab_id
                        .filter(|id| self.tabs.iter().any(|t| &t.id == id))
                        .or_else(|| self.tabs.first().map(|t| t.id.clone()))
                    {
                        self.activate_tab(&active_id, window);
                        return;
                    }
                }
            }
        }

        self.create_tab(
            Some(settings.homepage_url),
            None,
            None,
            true,
            false,
            None,
            None,
            window,
        );
    }

    pub fn window_state(&self, window: &Window) -> WindowState {
        let size = window.inner_size().to_logical::<u32>(window.scale_factor());
        WindowState {
            is_maximized: window.is_maximized(),
            is_full_screen: self.html_fullscreen || window.fullscreen().is_some(),
            is_focused: window.is_focused(),
            width: size.width,
            height: size.height,
        }
    }

    pub(super) fn site_security_with_permissions(
        &self,
        url: &str,
        tab_id: Option<&str>,
    ) -> aether_core::models::SiteSecurityInfo {
        let mut info = self
            .shield
            .lock()
            .map(|s| s.site_security_info(url, tab_id))
            .unwrap_or_else(|_| aether_core::models::SiteSecurityInfo::from_url(url));
        info.permissions = self
            .storage
            .list_permissions(Some(&info.origin))
            .into_iter()
            .map(|p| SitePermissionRecord {
                origin: p.origin,
                permission: p.permission,
                decision: p.setting,
                updated_at: p.updated_at,
            })
            .collect();
        info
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

    pub fn focus_chrome_ui(&self) {
        let _ = self.proxy.send_event(UserEvent::FocusChromeUi);
    }

    pub fn focus_active_tab(&self) {
        if let Some(ref active_id) = self.active_tab_id {
            if let Some(tab) = self.tabs.iter().find(|t| &t.id == active_id) {
                if !tab.url.starts_with(INTERNAL_PROTOCOL) && !tab.is_hibernated {
                    if let Some(wv) = self.tab_webviews.get(active_id) {
                        webview2_hooks::focus_webview(wv);
                    }
                }
            }
        }
    }

    pub fn on_window_focused(&self) {
        if !self.overlay_visible {
            let is_web_tab = self
                .active_tab_id
                .as_deref()
                .and_then(|id| self.tabs.iter().find(|t| t.id == id))
                .map(|t| !t.url.starts_with(INTERNAL_PROTOCOL) && !t.is_hibernated)
                .unwrap_or(false);
            if is_web_tab {
                self.focus_active_tab();
                return;
            }
        }
        self.focus_chrome_ui();
    }

    pub fn sync_window_title(&self, window: &Window) {
        let title = self
            .active_tab_id
            .as_deref()
            .and_then(|id| self.tabs.iter().find(|t| t.id == id))
            .map(|tab| {
                if tab.url.starts_with(INTERNAL_PROTOCOL)
                    || tab.title.trim().is_empty()
                    || tab.title == "New Tab"
                {
                    "Aether Browser".to_string()
                } else {
                    format!("{} — Aether", tab.title)
                }
            })
            .unwrap_or_else(|| "Aether Browser".to_string());
        window.set_title(&title);
    }

    pub(super) fn visible_tab_ids(&self) -> Vec<String> {
        let mut visible_ids = Vec::new();
        if self.split_view.enabled {
            if let Some(ref l) = self.split_view.left_tab_id {
                visible_ids.push(l.clone());
            }
            if let Some(ref r) = self.split_view.right_tab_id {
                if !visible_ids.contains(r) {
                    visible_ids.push(r.clone());
                }
            }
        } else if let Some(ref active) = self.active_tab_id {
            visible_ids.push(active.clone());
        }
        visible_ids
    }

    pub(super) fn remove_tab_webview(&mut self, tab_id: &str) {
        self.tab_visual_state.remove(tab_id);
        if self.tab_webviews.remove(tab_id).is_some() {
            webview2_hooks::cleanup_tab_hooks(tab_id);
        }
    }

    pub(super) fn refresh_all_tab_shields(&self) {
        if let Ok(guard) = self.shield.lock() {
            let block_3p = guard.config().enabled && guard.config().block_third_party_cookies;
            let cosmetic_js = guard.cosmetic_script("*");
            for (tid, wv) in &self.tab_webviews {
                webview2_hooks::update_tracking_prevention(wv, block_3p);
                webview2_hooks::refresh_tab_shield_script_with_js(wv, tid, &cosmetic_js);
            }
        }
    }

    pub(super) fn apply_network_limiter_all(&self, cfg: &ResourceLimiterConfig) {
        for wv in self.tab_webviews.values() {
            let _ = webview2_hooks::apply_network_throttle_cdp(
                wv,
                cfg.network_limit_enabled,
                cfg.network_download_kbps,
                cfg.network_upload_kbps,
            );
        }
    }

    pub(super) fn apply_memory_target_all(&mut self) {
        let low_bg = self.hibernation.policy().memory_usage_target_low;
        let visible = self.visible_tab_ids();
        for (tid, wv) in &self.tab_webviews {
            let is_vis = visible.contains(tid);
            let want_low = low_bg && !is_vis;
            let _ = webview2_hooks::set_memory_usage_target_low(wv, want_low);
            let entry = self
                .tab_visual_state
                .entry(tid.clone())
                .or_insert(WebViewVisualState {
                    visible: is_vis,
                    low_memory: want_low,
                });
            entry.low_memory = want_low;
        }
    }

    pub(super) fn apply_eco_throttle_for_tab(&self, tab_id: &str) {
        let Some(tab) = self.tabs.iter().find(|t| t.id == tab_id) else {
            return;
        };
        if tab.is_hibernated || tab.is_suspended || tab.url.starts_with(INTERNAL_PROTOCOL) {
            return;
        }
        let Some(wv) = self.tab_webviews.get(tab_id) else {
            return;
        };
        let policy = self.hibernation.policy();
        let is_visible = self.visible_tab_ids().iter().any(|id| id == tab_id);
        if is_visible {
            webview2_hooks::apply_background_eco_throttle(
                wv,
                false,
                false,
                policy.background_frame_rate,
            );
            return;
        }
        let policy_throttles_bg = policy.mode != EcoMode::Performance
            || policy.suspend_audioless_background_media
            || (policy.background_frame_rate > 0 && policy.background_frame_rate < 60);
        if policy_throttles_bg {
            webview2_hooks::apply_background_eco_throttle(
                wv,
                true,
                policy.suspend_audioless_background_media,
                policy.background_frame_rate,
            );
        } else {
            webview2_hooks::apply_background_eco_throttle(wv, false, false, 60);
        }
    }

    pub(super) fn apply_eco_throttle_all(&self) {
        let tab_ids: Vec<String> = self.tab_webviews.keys().cloned().collect();
        for tid in tab_ids {
            self.apply_eco_throttle_for_tab(&tid);
        }
    }

    fn collect_webview_roles(&self) -> (HashMap<u32, ProcessRole>, HashMap<u32, (String, String)>) {
        let mut roles: HashMap<u32, ProcessRole> = HashMap::new();
        let mut tab_map: HashMap<u32, (String, String)> = HashMap::new();
        roles.insert(std::process::id(), ProcessRole::Browser);

        for (pid, kind) in &self.chrome_process_pids {
            if *pid == 0 {
                continue;
            }
            roles.entry(*pid).or_insert_with(|| map_kind_to_role(kind));
        }

        let tab_lookup: HashMap<&str, (&str, &str)> = self
            .tabs
            .iter()
            .map(|t| (t.id.as_str(), (t.title.as_str(), t.workspace_id.as_str())))
            .collect();

        let mut seen_envs: HashSet<usize> = HashSet::new();
        let mut seen_partitions: HashSet<String> = HashSet::new();
        let mut env_procs: Vec<(String, Vec<(u32, String)>)> = Vec::new();

        for (tid, wv) in &self.tab_webviews {
            let ws_part = tab_lookup
                .get(tid.as_str())
                .map(|(_, ws)| self.workspace_partition(ws))
                .unwrap_or_default();
            let already_queried = if let Some(env_key) = webview2_hooks::get_webview_env_key(wv) {
                !seen_envs.insert(env_key)
            } else if !ws_part.is_empty() {
                !seen_partitions.insert(ws_part)
            } else {
                false
            };
            if already_queried {
                continue;
            }
            let pids = webview2_hooks::get_webview_process_pids(wv);
            env_procs.push((tid.clone(), pids));
        }

        for (tid, pids) in env_procs {
            let tab_title = tab_lookup
                .get(tid.as_str())
                .map(|(title, _)| (*title).to_string())
                .unwrap_or_default();
            for (pid, kind) in pids {
                if pid == 0 {
                    continue;
                }
                let role = map_kind_to_role(&kind);
                roles.entry(pid).or_insert(role);
                if role == ProcessRole::Renderer {
                    tab_map
                        .entry(pid)
                        .or_insert_with(|| (tid.clone(), tab_title.clone()));
                }
            }
        }
        (roles, tab_map)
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

    /// Triggers non-blocking background telemetry collection (zero `sysinfo` on UI thread).
    pub fn request_background_metrics(&mut self, window: &Window) {
        if window.is_minimized() {
            return;
        }
        self.vault.check_auto_lock(now_millis());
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
            self.cpu_limiter.assign_pids(&pids);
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

        let lim = self.storage.settings().resource_limiter.clamped();
        if lim.ram_limit_enabled
            && lim.ram_limit_mb > 0
            && current_ram_mb > lim.ram_limit_mb
            && self.last_ram_enforce.elapsed() >= Duration::from_secs(6)
        {
            self.last_ram_enforce = Instant::now();
            self.enforce_ram_limit(current_ram_mb, lim.ram_limit_mb, lim.ram_hard_limit, window);
        }
    }

    pub(super) fn enforce_ram_limit(
        &mut self,
        current_ram_mb: u64,
        limit_mb: u64,
        hard_limit: bool,
        window: &Window,
    ) {
        let _ = limiter::trim_process_memory(&self.tracked_pids);
        let visible = self.visible_tab_ids();
        let active_refs: Vec<&str> = visible.iter().map(String::as_str).collect();
        let victims =
            select_tabs_for_ram_limit(&self.tabs, &active_refs, current_ram_mb, limit_mb);
        for id in victims {
            if hard_limit {
                self.hibernate_tab(&id, window);
            } else if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id) {
                if !tab.is_suspended {
                    if let Some(wv) = self.tab_webviews.get(&id) {
                        let _ = webview2_hooks::set_memory_usage_target_low(wv, true);
                        webview2_hooks::suspend_webview(wv);
                        tab.is_suspended = true;
                    }
                }
            }
        }
    }

    /// Smart delayed `TrySuspend()` sweep respecting audio, pinned, active/split, and `try_suspend_delay_secs`.
    pub fn sweep_delayed_suspends(&mut self) {
        let policy = self.hibernation.policy();
        let visible = self.visible_tab_ids();
        let active_refs: Vec<&str> = visible.iter().map(String::as_str).collect();
        let to_suspend = select_tabs_to_suspend(&self.tabs, now_millis(), &active_refs, &policy);
        if to_suspend.is_empty() {
            return;
        }
        let mut changed = false;
        for id in to_suspend {
            if let Some(wv) = self.tab_webviews.get(&id) {
                if policy.memory_usage_target_low {
                    let _ = webview2_hooks::set_memory_usage_target_low(wv, true);
                }
                webview2_hooks::suspend_webview(wv);
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id) {
                    tab.is_suspended = true;
                    changed = true;
                }
            }
        }
        if changed {
            self.emit_tabs_throttled();
        }
    }

    pub fn sweep_idle_tabs(&mut self, window: &Window) {
        self.sweep_delayed_suspends();
        self.vault.check_auto_lock(now_millis());

        let to_hibernate = self.hibernation.find_tabs_to_hibernate(
            &self.tabs,
            self.active_tab_id.as_deref(),
            &self.split_view,
            now_millis(),
        );
        for id in to_hibernate {
            self.hibernate_tab(&id, window);
        }

        if self.hibernation.policy().memory_trim_enabled {
            let _ = limiter::trim_process_memory(&self.tracked_pids);
        }
    }

    pub(super) fn resolve_download_dir(&self) -> PathBuf {
        let configured = self.storage.settings().download_directory;
        if !configured.trim().is_empty() {
            return PathBuf::from(configured);
        }
        dirs::download_dir().unwrap_or_else(|| PathBuf::from("."))
    }

    pub(super) fn workspace_partition(&self, workspace_id: &str) -> String {
        self.workspaces
            .iter()
            .find(|w| w.id == workspace_id)
            .map(|w| w.partition.clone())
            .filter(|p| !p.trim().is_empty())
            .unwrap_or_else(|| format!("persist:{workspace_id}"))
    }

    pub(super) fn wipe_private_context_if_empty(&mut self) {
        if self.tabs.iter().any(|t| t.is_private) {
            return;
        }
        self.private_web_context = None;
        if let Some(dir) = self.private_profile_dir.take() {
            remove_dir_with_retry(dir);
        }
    }

    // --- Native Child WebView2 Lifecycle ---
    pub(super) fn ensure_tab_webview(&mut self, tab_id: &str, url: &str, window: &Window) {
        if url.starts_with(INTERNAL_PROTOCOL) || self.tab_webviews.contains_key(tab_id) {
            return;
        }

        let size = window.inner_size().to_logical::<i32>(window.scale_factor());
        let rect = compute_single_bounds(size.width, size.height, self.insets);
        let tab_id_title = tab_id.to_string();
        let tab_id_nav = tab_id.to_string();
        let tab_id_load = tab_id.to_string();
        let proxy_title = self.proxy.clone();
        let proxy_nav = self.proxy.clone();
        let proxy_load = self.proxy.clone();

        let (is_private, ws_id) = self
            .tabs
            .iter()
            .find(|t| t.id == tab_id)
            .map(|t| (t.is_private, t.workspace_id.clone()))
            .unwrap_or((false, self.active_workspace_id.clone()));

        let partition = self.workspace_partition(&ws_id);
        let data_dir = self.storage.data_dir().to_path_buf();

        let web_ctx: &mut WebContext = if is_private {
            let profile_dir_slot = &mut self.private_profile_dir;
            self.private_web_context.get_or_insert_with(|| {
                let dir = std::env::temp_dir()
                    .join(format!("AetherBrowserPrivate-{}", Uuid::new_v4()));
                let _ = std::fs::create_dir_all(&dir);
                *profile_dir_slot = Some(dir.clone());
                WebContext::new(Some(dir))
            })
        } else {
            self.workspace_contexts
                .entry(partition.clone())
                .or_insert_with(|| {
                    let dir = if partition == "persist:personal"
                        || partition == "persist:ws-default"
                    {
                        data_dir.join("WebView2Profile")
                    } else {
                        data_dir
                            .join("Profiles")
                            .join(sanitize_partition_dir(&partition))
                    };
                    let _ = std::fs::create_dir_all(&dir);
                    WebContext::new(Some(dir))
                })
        };

        let shield_nav_gate = self.shield.clone();
        let builder = WebViewBuilder::with_web_context(web_ctx)
            .with_url(url)
            .with_bounds(Rect {
                position: LogicalPosition::new(rect.x, rect.y).into(),
                size: LogicalSize::new(rect.width.max(1), rect.height.max(1)).into(),
            })
            .with_document_title_changed_handler(move |title| {
                let _ = proxy_title.send_event(UserEvent::TabTitleChanged {
                    tab_id: tab_id_title.clone(),
                    title,
                });
            })
            .with_navigation_handler(move |next_url| {
                let allowed = shield_nav_gate
                    .lock()
                    .map(|s| s.is_url_allowed(&next_url))
                    .unwrap_or(true);
                if !allowed {
                    return false;
                }
                let _ = proxy_nav.send_event(UserEvent::TabNavigated {
                    tab_id: tab_id_nav.clone(),
                    url: next_url,
                });
                true
            })
            .with_on_page_load_handler(move |event, _url| {
                let loading = matches!(event, wry::PageLoadEvent::Started);
                let _ = proxy_load.send_event(UserEvent::TabLoadingChanged {
                    tab_id: tab_id_load.clone(),
                    loading,
                });
            });

        if let Ok(wv) = builder.build_as_child(window) {
            webview2_hooks::attach_tab_hooks(
                &wv,
                tab_id.to_string(),
                is_private,
                self.shield.clone(),
                self.boost_css_map.clone(),
                self.download_settings.clone(),
                self.block_heavy_media.clone(),
                self.proxy.clone(),
            );
            webview2_hooks::attach_permission_handler(
                &wv,
                self.permissions_map.clone(),
                is_private,
            );
            let settings = self.storage.settings();
            if settings.user_agent_preset != "default" {
                webview2_hooks::apply_user_agent_preset(&wv, &settings.user_agent_preset);
            }
            if settings.resource_limiter.network_limit_enabled {
                let _ = webview2_hooks::apply_network_throttle_cdp(
                    &wv,
                    true,
                    settings.resource_limiter.network_download_kbps,
                    settings.resource_limiter.network_upload_kbps,
                );
            }
            if let Some(tab) = self.tabs.iter().find(|t| t.id == tab_id) {
                if tab.is_muted {
                    webview2_hooks::set_webview_muted(&wv, true);
                }
                if (tab.zoom_factor - 1.0).abs() > 0.01 {
                    webview2_hooks::set_zoom_factor(&wv, tab.zoom_factor);
                }
            }
            self.tab_webviews.insert(tab_id.to_string(), wv);
        }
    }

    pub fn notify_tabs_position_changed(&self) {
        for wv in self.tab_webviews.values() {
            webview2_hooks::notify_parent_position_changed(wv);
        }
    }

    pub fn layout_webviews(&mut self, window: &Window) {
        let size = window.inner_size().to_logical::<i32>(window.scale_factor());

        let visible_ids: Vec<String> = if self.overlay_visible {
            Vec::new()
        } else {
            self.visible_tab_ids()
        };

        let low_bg_target = self.hibernation.policy().memory_usage_target_low;

        for (id, wv) in &self.tab_webviews {
            let is_internal = self
                .tabs
                .iter()
                .find(|t| &t.id == id)
                .map(|t| t.url.starts_with(INTERNAL_PROTOCOL))
                .unwrap_or(true);
            if !visible_ids.contains(id) || is_internal {
                let prev = self.tab_visual_state.get(id).copied();
                if prev.map(|s| s.visible) != Some(false) {
                    let _ = wv.set_visible(false);
                }
                let want_low = low_bg_target && !self.overlay_visible && !is_internal;
                let next_low = if want_low && prev.map(|s| s.low_memory) != Some(true) {
                    let _ = webview2_hooks::set_memory_usage_target_low(wv, true);
                    true
                } else {
                    prev.map(|s| s.low_memory).unwrap_or(false)
                };
                self.tab_visual_state.insert(
                    id.clone(),
                    WebViewVisualState {
                        visible: false,
                        low_memory: next_low,
                    },
                );
            }
        }

        if self.overlay_visible {
            return;
        }

        if self.html_fullscreen || window.fullscreen().is_some() {
            if let Some(active_id) = self.active_tab_id.clone() {
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == active_id) {
                    if !tab.is_hibernated && !tab.url.starts_with(INTERNAL_PROTOCOL) {
                        if let Some(wv) = self.tab_webviews.get(&active_id) {
                            let phys = window.inner_size();
                            let scale = window.scale_factor();
                            if tab.is_suspended {
                                webview2_hooks::resume_webview(wv);
                                tab.is_suspended = false;
                            }
                            let prev = self.tab_visual_state.get(&active_id).copied();
                            if prev.map(|s| s.low_memory) != Some(false) {
                                let _ = webview2_hooks::set_memory_usage_target_low(wv, false);
                            }
                            let _ = wv.set_bounds(Rect {
                                position: PhysicalPosition::new(0, 0).into(),
                                size: PhysicalSize::new(phys.width.max(1), phys.height.max(1))
                                    .into(),
                            });
                            webview2_hooks::apply_webview_cutouts(
                                wv,
                                0.0,
                                0.0,
                                (phys.width.max(1) as f64) / scale,
                                (phys.height.max(1) as f64) / scale,
                                scale,
                                &self.overlay_cutouts,
                            );
                            if prev.map(|s| s.visible) != Some(true) {
                                let _ = wv.set_visible(true);
                            }
                            self.tab_visual_state.insert(
                                active_id,
                                WebViewVisualState {
                                    visible: true,
                                    low_memory: false,
                                },
                            );
                        }
                    }
                }
            }
            return;
        }

        let scale = window.scale_factor();
        if self.split_view.enabled {
            let split = compute_split_bounds(
                size.width,
                size.height,
                self.insets,
                self.split_view.ratio,
                4,
            );
            if let Some(left_id) = self.split_view.left_tab_id.clone() {
                self.show_tab_at(&left_id, split.left, scale);
            }
            if let Some(right_id) = self.split_view.right_tab_id.clone() {
                self.show_tab_at(&right_id, split.right, scale);
            }
        } else if let Some(active_id) = self.active_tab_id.clone() {
            let rect = compute_single_bounds(size.width, size.height, self.insets);
            self.show_tab_at(&active_id, rect, scale);
        }
    }

    fn show_tab_at(&mut self, tab_id: &str, rect: aether_core::layout::Rect, scale: f64) {
        let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) else {
            return;
        };
        if tab.is_hibernated || tab.url.starts_with(INTERNAL_PROTOCOL) {
            return;
        }
        if let Some(wv) = self.tab_webviews.get(tab_id) {
            if tab.is_suspended {
                webview2_hooks::resume_webview(wv);
                tab.is_suspended = false;
            }
            let prev = self.tab_visual_state.get(tab_id).copied();
            if prev.map(|s| s.low_memory) != Some(false) {
                let _ = webview2_hooks::set_memory_usage_target_low(wv, false);
            }
            let _ = wv.set_bounds(Rect {
                position: LogicalPosition::new(rect.x, rect.y).into(),
                size: LogicalSize::new(rect.width.max(1), rect.height.max(1)).into(),
            });
            webview2_hooks::apply_webview_cutouts(
                wv,
                rect.x as f64,
                rect.y as f64,
                rect.width.max(1) as f64,
                rect.height.max(1) as f64,
                scale,
                &self.overlay_cutouts,
            );
            if prev.map(|s| s.visible) != Some(true) {
                let _ = wv.set_visible(true);
            }
            self.tab_visual_state.insert(
                tab_id.to_string(),
                WebViewVisualState {
                    visible: true,
                    low_memory: false,
                },
            );
        }
    }

    pub(super) fn apply_cutouts_to_visible(&self, window: &Window) {
        if self.overlay_visible {
            return;
        }
        let scale = window.scale_factor();
        if self.html_fullscreen || window.fullscreen().is_some() {
            if let Some(active_id) = self.active_tab_id.as_deref() {
                let is_web = self
                    .tabs
                    .iter()
                    .find(|t| t.id == active_id)
                    .map(|t| !t.is_hibernated && !t.url.starts_with(INTERNAL_PROTOCOL))
                    .unwrap_or(false);
                if is_web {
                    if let Some(wv) = self.tab_webviews.get(active_id) {
                        let phys = window.inner_size();
                        webview2_hooks::apply_webview_cutouts(
                            wv,
                            0.0,
                            0.0,
                            (phys.width.max(1) as f64) / scale,
                            (phys.height.max(1) as f64) / scale,
                            scale,
                            &self.overlay_cutouts,
                        );
                    }
                }
            }
            return;
        }

        let size = window.inner_size().to_logical::<i32>(scale);
        if self.split_view.enabled {
            let split = compute_split_bounds(
                size.width,
                size.height,
                self.insets,
                self.split_view.ratio,
                4,
            );
            for (opt_id, rect) in [
                (&self.split_view.left_tab_id, split.left),
                (&self.split_view.right_tab_id, split.right),
            ] {
                if let Some(id) = opt_id.as_deref() {
                    let is_web = self
                        .tabs
                        .iter()
                        .find(|t| t.id == id)
                        .map(|t| !t.is_hibernated && !t.url.starts_with(INTERNAL_PROTOCOL))
                        .unwrap_or(false);
                    if is_web {
                        if let Some(wv) = self.tab_webviews.get(id) {
                            webview2_hooks::apply_webview_cutouts(
                                wv,
                                rect.x as f64,
                                rect.y as f64,
                                rect.width.max(1) as f64,
                                rect.height.max(1) as f64,
                                scale,
                                &self.overlay_cutouts,
                            );
                        }
                    }
                }
            }
        } else if let Some(active_id) = self.active_tab_id.as_deref() {
            let is_web = self
                .tabs
                .iter()
                .find(|t| t.id == active_id)
                .map(|t| !t.is_hibernated && !t.url.starts_with(INTERNAL_PROTOCOL))
                .unwrap_or(false);
            if is_web {
                if let Some(wv) = self.tab_webviews.get(active_id) {
                    let rect = compute_single_bounds(size.width, size.height, self.insets);
                    webview2_hooks::apply_webview_cutouts(
                        wv,
                        rect.x as f64,
                        rect.y as f64,
                        rect.width.max(1) as f64,
                        rect.height.max(1) as f64,
                        scale,
                        &self.overlay_cutouts,
                    );
                }
            }
        }
    }

    pub(super) fn sanitize_and_validate_url(&self, candidate: String) -> Option<String> {
        if candidate.starts_with(INTERNAL_PROTOCOL) || candidate.starts_with("view-source:") {
            return Some(candidate);
        }
        if let Ok(mut sh) = self.shield.lock() {
            if !sh.is_url_allowed(&candidate) {
                return None;
            }
            let (clean, stripped) = sh.sanitize_url_with_count(&candidate);
            if stripped > 0 {
                let _ = self.proxy.send_event(UserEvent::ShieldStatsChanged);
            }
            Some(clean)
        } else {
            Some(candidate)
        }
    }

    pub(super) fn enter_borderless_fullscreen(&mut self, window: &Window) {
        if window.fullscreen().is_none() {
            self.was_maximized_before_fs = window.is_maximized();
            if self.was_maximized_before_fs {
                window.set_maximized(false);
            }
            window.set_fullscreen(Some(Fullscreen::Borderless(None)));
        }
    }

    pub(super) fn exit_borderless_fullscreen(&mut self, window: &Window) {
        self.html_fullscreen = false;
        self.f11_fullscreen = false;
        window.set_fullscreen(None);
        if self.was_maximized_before_fs {
            window.set_maximized(true);
        }
    }

    pub fn exit_html_fullscreen_if_active(&mut self, window: &Window) {
        if !self.html_fullscreen {
            return;
        }
        if let Some(ref active_id) = self.active_tab_id {
            if let Some(wv) = self.tab_webviews.get(active_id) {
                let _ = wv.evaluate_script(
                    "if (document.fullscreenElement) { document.exitFullscreen().catch(() => {}); }",
                );
            }
        }
        self.html_fullscreen = false;
        if !self.f11_fullscreen {
            self.exit_borderless_fullscreen(window);
        }
        self.layout_webviews(window);
        let st = self.window_state(window);
        self.emit("event:window-state-updated", json!(st));
    }

    pub fn on_html_fullscreen_changed(
        &mut self,
        _tab_id: &str,
        is_fullscreen: bool,
        window: &Window,
    ) {
        if is_fullscreen {
            self.html_fullscreen = true;
            self.enter_borderless_fullscreen(window);
        } else {
            self.html_fullscreen = false;
            if !self.f11_fullscreen {
                self.exit_borderless_fullscreen(window);
            }
        }
        self.layout_webviews(window);
        let st = self.window_state(window);
        self.emit("event:window-state-updated", json!(st));
        if !self.overlay_visible {
            self.focus_active_tab();
        }
    }

    pub fn on_tab_webview_focused(&mut self, _tab_id: String, window: &Window) {
        if self.overlay_interactive {
            self.overlay_interactive = false;
            self.overlay_cutouts.clear();
            self.apply_cutouts_to_visible(window);
            self.emit("event:dismiss-overlays", Value::Null);
        }
    }

    /// Handles global native shortcuts intercepted via `add_AcceleratorKeyPressed`.
    pub fn handle_shortcut(&mut self, shortcut_id: &str, window: &Window) {
        match shortcut_id {
            "window.fullscreen" => {
                if self.html_fullscreen || self.f11_fullscreen || window.fullscreen().is_some() {
                    if self.html_fullscreen {
                        self.exit_html_fullscreen_if_active(window);
                    }
                    self.exit_borderless_fullscreen(window);
                } else {
                    self.f11_fullscreen = true;
                    self.enter_borderless_fullscreen(window);
                }
                self.layout_webviews(window);
                let st = self.window_state(window);
                self.emit("event:window-state-updated", json!(st));
                if !self.overlay_visible {
                    self.focus_active_tab();
                }
            }
            "tools.devTools" => {
                if let Some(id) = self.active_tab_id.clone() {
                    if let Some(wv) = self.tab_webviews.get(&id) {
                        webview2_hooks::open_devtools(wv);
                    }
                }
            }
            "nav.reload" => {
                if let Some(id) = self.active_tab_id.clone() {
                    if let Some(wv) = self.tab_webviews.get(&id) {
                        webview2_hooks::reload(wv, false);
                    }
                }
            }
            "nav.hardReload" => {
                if let Some(id) = self.active_tab_id.clone() {
                    if let Some(wv) = self.tab_webviews.get(&id) {
                        webview2_hooks::reload(wv, true);
                    }
                }
            }
            "nav.back" => {
                if let Some(id) = self.active_tab_id.clone() {
                    if let Some(wv) = self.tab_webviews.get(&id) {
                        webview2_hooks::go_back(wv);
                    }
                }
            }
            "nav.forward" => {
                if let Some(id) = self.active_tab_id.clone() {
                    if let Some(wv) = self.tab_webviews.get(&id) {
                        webview2_hooks::go_forward(wv);
                    }
                }
            }
            "nav.home" => {
                if let Some(id) = self.active_tab_id.clone() {
                    let home = self.storage.settings().homepage_url;
                    self.navigate(&id, &home, window);
                }
            }
            "tools.print" => {
                if let Some(id) = self.active_tab_id.clone() {
                    if let Some(wv) = self.tab_webviews.get(&id) {
                        let _ = wv.evaluate_script("window.print()");
                    }
                }
            }
            "tools.viewSource" => {
                if let Some(tab) = self
                    .active_tab_id
                    .as_deref()
                    .and_then(|id| self.tabs.iter().find(|t| t.id == id))
                    .cloned()
                {
                    if !tab.url.starts_with(INTERNAL_PROTOCOL)
                        && !tab.url.starts_with("view-source:")
                    {
                        let vs = format!("view-source:{}", tab.url);
                        self.create_tab(
                            Some(vs),
                            Some(tab.workspace_id),
                            tab.group_id,
                            true,
                            false,
                            Some(tab.is_private),
                            Some(tab.id),
                            window,
                        );
                    }
                }
            }
            _ => {
                if matches!(
                    shortcut_id,
                    "tab.new"
                        | "nav.focusOmnibox"
                        | "nav.focus-omnibox"
                        | "view.commandPalette"
                        | "ui.command-palette"
                        | "tools.findInPage"
                        | "tab.find"
                        | "tab.search"
                        | "tab.visual-switcher"
                        | "privacy.clear-data"
                        | "app.settings"
                        | "view.settings"
                        | "security.shieldPopover"
                ) {
                    self.exit_html_fullscreen_if_active(window);
                    self.focus_chrome_ui();
                }
                self.emit("event:shortcut-triggered", json!(shortcut_id));
            }
        }
    }

    pub fn cleanup_private_profile(&mut self) {
        let all_ids: Vec<String> = self.tab_webviews.keys().cloned().collect();
        for id in all_ids {
            self.remove_tab_webview(&id);
        }
        self.private_web_context = None;
        if let Some(dir) = self.private_profile_dir.take() {
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// Marks session state dirty; flushed after `SESSION_SAVE_DEBOUNCE` (~2s) and on shutdown.
    pub fn persist_session(&mut self) {
        self.session_dirty = true;
        self.mark_coalesced_dirty();
    }

    pub fn persist_session_now(&mut self) {
        self.session_dirty = false;
        self.last_session_persist = Instant::now();
        let active_is_private = self
            .active_tab_id
            .as_deref()
            .and_then(|id| self.tabs.iter().find(|t| t.id == id))
            .map(|t| t.is_private)
            .unwrap_or(false);

        let closed_tabs: Vec<Tab> = self
            .closed_tabs
            .iter()
            .take(20)
            .map(|c| Tab {
                id: Uuid::new_v4().to_string(),
                url: c.url.clone(),
                title: c.title.clone(),
                favicon: c.favicon.clone(),
                is_loading: false,
                can_go_back: false,
                can_go_forward: false,
                is_pinned: c.is_pinned,
                is_muted: false,
                is_audible: false,
                is_hibernated: true,
                group_id: c.group_id.clone(),
                workspace_id: c.workspace_id.clone(),
                memory_kb: 0,
                cpu_percent: 0.0,
                last_active_at: c.closed_at,
                is_private: false,
                zoom_factor: 1.0,
                scroll_y: None,
                blocked_count: None,
                parent_tab_id: None,
                island_id: None,
                is_suspended: false,
                media_paused: false,
            })
            .collect();

        let session = SessionData {
            version: 2,
            saved_at: now_millis(),
            active_workspace_id: self.active_workspace_id.clone(),
            active_tab_id: if active_is_private {
                None
            } else {
                self.active_tab_id.clone()
            },
            split_view: self.split_view.clone(),
            workspaces: self.workspaces.clone(),
            tab_groups: self.tab_groups.clone(),
            tabs: self
                .tabs
                .iter()
                .filter(|t| !t.is_private)
                .map(|t| SavedTab {
                    id: t.id.clone(),
                    url: t.url.clone(),
                    title: t.title.clone(),
                    favicon: t.favicon.clone(),
                    is_pinned: t.is_pinned,
                    is_muted: t.is_muted,
                    group_id: t.group_id.clone(),
                    workspace_id: t.workspace_id.clone(),
                    zoom_factor: t.zoom_factor,
                    scroll_y: t.scroll_y,
                })
                .collect(),
            closed_tabs,
            unclean_shutdown: true,
        };
        self.storage.save_session(session);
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
        if let Some(res) = self.handle_ipc_tabs(channel, args, window) {
            return res;
        }
        if let Some(res) = self.handle_ipc_security(channel, args, window) {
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

/// Computes a clamped physical `(x, y, width, height)` rectangle so a restored or newly created
/// borderless window never overflows off-screen (keeping top-right window controls reachable).
/// Returns `None` when the current rect already sits comfortably inside the work area and does
/// not need shrinking.
#[allow(clippy::too_many_arguments)]
pub fn compute_clamped_window_rect(
    win_x: i32,
    win_y: i32,
    win_w: u32,
    win_h: u32,
    mon_x: i32,
    mon_y: i32,
    mon_w: u32,
    mon_h: u32,
    scale_factor: f64,
    min_w: u32,
    min_h: u32,
    shrink_if_near_full: bool,
) -> Option<(i32, i32, u32, u32)> {
    if mon_w == 0 || mon_h == 0 || win_w == 0 || win_h == 0 {
        return None;
    }

    let scale = if scale_factor.is_finite() && scale_factor > 0.0 {
        scale_factor
    } else {
        1.0
    };
    let taskbar_margin = (48.0 * scale).round() as u32;
    let work_h = mon_h
        .saturating_sub(taskbar_margin)
        .max(min_h.min(mon_h))
        .max(1);

    let effective_min_w = min_w.min(mon_w).max(1);
    let effective_min_h = min_h.min(work_h).max(1);

    let max_w = (((mon_w as f64) * 0.94).round() as u32).clamp(effective_min_w, mon_w);
    let max_h = (((work_h as f64) * 0.92).round() as u32).clamp(effective_min_h, work_h);

    let near_full = shrink_if_near_full
        && (win_w >= mon_w.saturating_sub(16) || win_h >= work_h.saturating_sub(16));

    let (target_w, target_h, center_requested) = if near_full {
        let w = (((mon_w as f64) * 0.82).round().min(1360.0 * scale) as u32)
            .clamp(effective_min_w, max_w);
        let h = (((work_h as f64) * 0.82).round().min(860.0 * scale) as u32)
            .clamp(effective_min_h, max_h);
        (w, h, true)
    } else {
        (win_w.min(max_w), win_h.min(max_h), false)
    };

    let mut target_x = if center_requested {
        mon_x + ((mon_w.saturating_sub(target_w)) / 2) as i32
    } else {
        win_x
    };
    let mut target_y = if center_requested {
        mon_y + ((work_h.saturating_sub(target_h)) / 2) as i32
    } else {
        win_y
    };

    let max_x = mon_x + (mon_w.saturating_sub(target_w)) as i32;
    let max_y = mon_y + (work_h.saturating_sub(target_h)) as i32;
    target_x = target_x.clamp(mon_x, max_x.max(mon_x));
    target_y = target_y.clamp(mon_y, max_y.max(mon_y));

    if !center_requested
        && target_x == win_x
        && target_y == win_y
        && target_w == win_w
        && target_h == win_h
    {
        None
    } else {
        Some((target_x, target_y, target_w, target_h))
    }
}

/// Ensures the native window fits inside its current monitor's usable work area and optionally
/// shrinks oversized restored windows so the top-right window controls stay visible.
pub fn clamp_window_to_monitor(window: &Window, shrink_if_near_full: bool) {
    if window.is_maximized() || window.is_minimized() || window.fullscreen().is_some() {
        return;
    }
    let Some(monitor) = window.current_monitor() else {
        return;
    };
    let Ok(pos) = window.outer_position() else {
        return;
    };
    let size = window.inner_size();
    let mon_pos = monitor.position();
    let mon_size = monitor.size();
    let scale = window.scale_factor();
    let min_w = (760.0 * scale).round() as u32;
    let min_h = (520.0 * scale).round() as u32;

    if let Some((x, y, w, h)) = compute_clamped_window_rect(
        pos.x,
        pos.y,
        size.width,
        size.height,
        mon_pos.x,
        mon_pos.y,
        mon_size.width,
        mon_size.height,
        scale,
        min_w,
        min_h,
        shrink_if_near_full,
    ) {
        window.set_inner_size(TaoPhysicalSize::new(w, h));
        window.set_outer_position(TaoPhysicalPosition::new(x, y));
    }
}

#[cfg(test)]
mod tests {
    use super::ipc_security::{
        apply_permission_prompt_response, toggle_forgetful_domain_and_persist,
        toggle_forgetful_domain_in_list,
    };
    use super::{
        classify_password_prompt, close_tabs_to_right_in_list, collect_origins_to_burn_for_tabs,
        compile_boost_css, compute_clamped_window_rect, extract_origin_strict,
        parse_limiter_update, parse_shield_config_update, parse_site_boost_payload,
        should_auto_show_autofill_picker, should_burn_domain_for_tabs, stamp_outgoing_active_tab,
    };
    use crate::webview2_hooks::PermissionsStore;
    use aether_core::models::{ResourceLimiterConfig, ShieldConfig, Tab};
    use aether_core::storage::StorageManager;
    use aether_shield::ShieldEngine;
    use serde_json::json;
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};
    use uuid::Uuid;

    #[test]
    fn preserves_window_cleanly_inside_large_monitor() {
        let res = compute_clamped_window_rect(
            200, 100, 1400, 900, 0, 0, 2560, 1440, 1.0, 760, 520, true,
        );
        assert_eq!(res, None);
    }

    #[test]
    fn clamps_oversized_window_to_small_monitor_width() {
        let res = compute_clamped_window_rect(
            100, 40, 1400, 900, 0, 0, 1280, 1024, 1.0, 760, 520, false,
        );
        let (x, y, w, h) = res.expect("expected clamp on 1280px wide monitor");
        assert!(w <= 1203, "expected width <= 1203, got {w}");
        assert!(x >= 0 && x + w as i32 <= 1280);
        assert!(y >= 0 && y + h as i32 <= 976);
    }

    #[test]
    fn shrinks_and_centers_when_restored_rect_is_near_fullscreen() {
        let res = compute_clamped_window_rect(
            0, 0, 2560, 1388, 0, 0, 2560, 1440, 1.0, 760, 520, true,
        );
        let (x, y, w, h) = res.expect("expected shrink from near-fullscreen");
        assert_eq!((w, h), (1360, 860));
        assert!(x > 0 && y > 0);
        assert!(x + w as i32 <= 2560);
    }

    #[test]
    fn clamps_window_shifted_off_right_edge_back_into_monitor() {
        let res = compute_clamped_window_rect(
            1900, 50, 1200, 800, 0, 0, 2560, 1440, 1.0, 760, 520, false,
        );
        let (x, y, w, h) = res.expect("expected off-screen x clamp");
        assert_eq!((w, h), (1200, 800));
        assert_eq!((x, y), (1360, 50));
        assert!(x + w as i32 <= 2560);
    }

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
    fn should_burn_domain_on_leave_and_collect_origins_respects_other_tabs() {
        let mut t1 = dummy_tab("t1", "ws-default", false, 10);
        t1.url = "https://bank.example/account".into();
        let mut t2 = dummy_tab("t2", "ws-default", false, 20);
        t2.url = "https://bank.example/transfer".into();
        let mut t3 = dummy_tab("t3", "ws-default", false, 30);
        t3.url = "https://sub.news.example/article".into();
        let mut t4 = dummy_tab("t4-priv", "ws-private", false, 40);
        t4.url = "https://news.example/home".into();
        t4.is_private = true;

        let tabs = vec![t1, t2, t3, t4];
        let forgetful = vec!["bank.example".to_string(), "news.example".to_string()];

        // Another non-private tab still holds bank.example
        assert!(!should_burn_domain_for_tabs(&tabs, &forgetful, "bank.example", "t1"));
        // t3 is the only non-private tab on sub.news.example (t4 is private)
        assert!(should_burn_domain_for_tabs(
            &tabs,
            &forgetful,
            "sub.news.example",
            "t3"
        ));
        // Non-forgetful domain never burns
        assert!(!should_burn_domain_for_tabs(&tabs, &forgetful, "docs.example", "t1"));

        // Closing only t1 keeps bank.example alive via t2, while closing t3 burns sub.news.example
        let origins_partial =
            collect_origins_to_burn_for_tabs(&tabs, &forgetful, &["t1".into(), "t3".into()]);
        assert_eq!(origins_partial, vec!["https://sub.news.example".to_string()]);

        // Closing both t1 and t2 burns bank.example once (deduplicated)
        let origins_both =
            collect_origins_to_burn_for_tabs(&tabs, &forgetful, &["t1".into(), "t2".into()]);
        assert_eq!(origins_both, vec!["https://bank.example".to_string()]);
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
}
