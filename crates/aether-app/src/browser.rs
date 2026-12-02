use crate::events::UserEvent;
use crate::limiter::{self, CpuLimiter};
use crate::translator;
use crate::webview2_hooks::{self, DownloadSettings, PermissionsStore};
use aether_core::hibernation::{
    select_tabs_for_ram_limit, select_tabs_to_suspend, HibernationEngine,
};
use aether_core::importer;
use aether_core::layout::{compute_single_bounds, compute_split_bounds};
use aether_core::models::{
    now_millis, BrowserSettings, BrowserSnapshot, ChromeLayoutInsets, ClearBrowsingDataOptions,
    ClosedTabEntry, DownloadItem, EcoMode, EcoPolicy, HistoryEntry, ImportResult,
    ResourceLimiterConfig, SavedTab, SecurityAuditSummary, SessionData, ShieldConfig,
    SiteBoostConfig, SitePermissionRecord, SiteShieldOverride, SplitViewState, SystemMetrics, Tab,
    TabGroup, VaultEntry, WindowState, Workspace, INTERNAL_NEW_TAB_URL, INTERNAL_PROTOCOL,
};
use aether_core::omnibox::{
    build_omnibox_suggestions_with_workspace, resolve_omnibox_input_with_custom,
    OmniboxWorkspaceContext,
};
use aether_core::storage::StorageManager;
use aether_core::telemetry::{ProcessRole, TelemetryCollector};
use aether_shield::{FilterListStatus, ShieldEngine};
use aether_vault::PasswordVault;
use base64::Engine as _;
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

const COALESCE_WINDOW: Duration = Duration::from_millis(250);
const SESSION_SAVE_DEBOUNCE: Duration = Duration::from_secs(2);
const SELECTION_OPEN_COOLDOWN: Duration = Duration::from_millis(450);
const MAX_SELECTION_TEXT_LEN: usize = 8192;
const SHIELD_SNAPSHOT_FILE: &str = "shield.snapshot";
const AI_EXTRACT_PREFIX: &str = "__aether_ai__:";

#[derive(Debug, Deserialize)]
struct IpcMessage {
    id: String,
    channel: String,
    #[serde(default)]
    args: Vec<Value>,
}

pub enum IpcReply {
    Immediate(String, bool, Value),
    Deferred,
}

struct TelemetryJob {
    roles: HashMap<u32, ProcessRole>,
    tab_map: HashMap<u32, (String, String)>,
    eco_mode: EcoMode,
    active_tab_count: usize,
    hibernated_tab_count: usize,
    estimated_memory_saved_mb: u64,
    estimated_cpu_saved_percent: f32,
}

struct PendingAiJob {
    ipc_id: String,
    messages: Vec<(String, String)>,
    page_title: String,
    page_url: String,
    summarize_lang: Option<String>,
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

/// Compiles a typed `SiteBoostConfig` into live CSS matching `aetherClient.ts::compileBoostCss`.
pub fn compile_boost_css(cfg: &SiteBoostConfig, raw_extra: Option<&Value>) -> String {
    if !cfg.enabled {
        return String::new();
    }
    let mut rules: Vec<String> = Vec::new();
    let mut filters: Vec<&str> = Vec::new();

    let sepia_extra = cfg.sepia_tint
        || raw_extra
            .and_then(|v| v.get("sepiaTint"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
    let grayscale_extra = cfg.grayscale
        || raw_extra
            .and_then(|v| v.get("grayscale"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
    let hide_images = cfg.hide_images
        || raw_extra
            .and_then(|v| v.get("hideImages"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false);

    if cfg.force_dark {
        filters.push("invert(0.92) hue-rotate(180deg)");
    }
    if sepia_extra || cfg.reader_tint.eq_ignore_ascii_case("sepia") {
        filters.push("sepia(0.28) contrast(0.96)");
    }
    if grayscale_extra || cfg.reader_tint.eq_ignore_ascii_case("grayscale") {
        filters.push("grayscale(1)");
    }
    if !filters.is_empty() {
        rules.push(format!("html {{ filter: {} !important; }}", filters.join(" ")));
    }
    if cfg.force_dark {
        rules.push(
            "img, video, picture, canvas, svg, [style*=\"background-image\"] { filter: invert(1) hue-rotate(180deg) !important; }"
                .to_string(),
        );
    }
    if cfg.font_scale > 0.0 {
        let pct = if cfg.font_scale <= 4.0 {
            (cfg.font_scale * 100.0).round() as i32
        } else {
            cfg.font_scale.round() as i32
        };
        if pct != 100 && (50..=300).contains(&pct) {
            rules.push(format!("html {{ font-size: {pct}% !important; }}"));
        }
    }
    if hide_images {
        rules.push("img, picture, svg, video { opacity: 0.04 !important; }".into());
    }
    if !cfg.custom_css.trim().is_empty() {
        rules.push(cfg.custom_css.trim().to_string());
    }
    rules.join("\n")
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

struct PendingPasswordPrompt {
    id: String,
    origin: String,
    title: String,
    username: String,
    password: String,
}

impl Drop for PendingPasswordPrompt {
    fn drop(&mut self) {
        self.password.clear();
    }
}

/// Extracts canonical `scheme://host[:port]` origin for `http`/`https` URLs only.
pub fn extract_origin_strict(raw_url: &str) -> Option<String> {
    let parsed = url::Url::parse(raw_url.trim()).ok()?;
    let scheme = parsed.scheme();
    if scheme != "http" && scheme != "https" {
        return None;
    }
    let host = parsed.host_str()?;
    match parsed.port() {
        Some(port) => Some(format!("{scheme}://{host}:{port}")),
        None => Some(format!("{scheme}://{host}")),
    }
}

/// Classifies a submitted `(username, password)` pair against decrypted matching-origin vault
/// entries `(id, username, password)`.
/// Returns:
/// - `None` if identical `(username, password)` already exists (no prompt needed),
/// - `Some(("update", Some(id)))` if the username matches (or a single entry exists for password-only change) with a new password,
/// - `Some(("save", None))` otherwise.
pub fn classify_password_prompt(
    existing: &[(String, String, String)],
    username: &str,
    password: &str,
) -> Option<(String, Option<String>)> {
    let trimmed_user = username.trim();
    if let Some((id, _, saved_pass)) = existing
        .iter()
        .find(|(_, u, _)| u.trim().eq_ignore_ascii_case(trimmed_user))
    {
        if saved_pass == password {
            return None;
        }
        return Some(("update".to_string(), Some(id.clone())));
    }
    if trimmed_user.is_empty() && existing.len() == 1 {
        let (id, _, saved_pass) = &existing[0];
        if saved_pass == password {
            return None;
        }
        return Some(("update".to_string(), Some(id.clone())));
    }
    if existing.iter().any(|(_, _, p)| p == password) && trimmed_user.is_empty() {
        return None;
    }
    Some(("save".to_string(), None))
}

/// Only auto-open the autofill account picker when the user focuses a login field on a
/// non-private tab, the vault is already unlocked, and multiple credentials exist to choose from.
pub fn should_auto_show_autofill_picker(
    focused: bool,
    is_private: bool,
    vault_unlocked: bool,
    matching_entries: usize,
) -> bool {
    focused && !is_private && vault_unlocked && matching_entries > 1
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct WebViewVisualState {
    visible: bool,
    low_memory: bool,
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
    overlay_cutouts: Vec<webview2_hooks::OverlayCutoutRect>,
    overlay_interactive: bool,
    pub html_fullscreen: bool,
    pub f11_fullscreen: bool,
    was_maximized_before_fs: bool,
    pub downloads: Vec<DownloadItem>,
    pub unclean_shutdown: bool,
    crash_session_tabs: Vec<SavedTab>,

    tab_webviews: HashMap<String, WebView>,
    tab_visual_state: HashMap<String, WebViewVisualState>,
    boost_css_map: Arc<Mutex<HashMap<String, String>>>,
    permissions_map: PermissionsStore,
    download_settings: Arc<Mutex<DownloadSettings>>,
    block_heavy_media: Arc<AtomicBool>,
    workspace_contexts: HashMap<String, WebContext>,
    private_web_context: Option<WebContext>,
    private_profile_dir: Option<PathBuf>,
    proxy: EventLoopProxy<UserEvent>,

    // Opera GX+ resource controls & background telemetry (zero UI-thread sysinfo)
    cpu_limiter: CpuLimiter,
    telemetry_tx: Sender<TelemetryJob>,
    latest_metrics: SystemMetrics,
    tracked_pids: Vec<u32>,
    chrome_process_pids: Vec<(u32, String)>,
    pending_ai_jobs: HashMap<String, PendingAiJob>,
    pending_password_prompt: Option<PendingPasswordPrompt>,
    password_form_tabs: HashSet<String>,

    // Coalescing & rate-limiting state
    last_shield_emit: Instant,
    shield_stats_dirty: bool,
    last_blocked_emit: Instant,
    last_tabs_emit: Instant,
    tabs_dirty: bool,
    last_downloads_emit: Instant,
    downloads_dirty: bool,
    last_session_persist: Instant,
    session_dirty: bool,
    coalesced_dirty: Arc<AtomicBool>,
    last_selection_open: Instant,
    last_ram_enforce: Instant,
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

    fn mark_coalesced_dirty(&self) {
        self.coalesced_dirty.store(true, Ordering::Release);
    }

    pub fn refresh_chrome_process_pids(&mut self, chrome_webview: &WebView) {
        self.chrome_process_pids = webview2_hooks::get_webview_process_pids(chrome_webview);
    }

    fn sync_download_settings(&self) {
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

    fn site_security_with_permissions(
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

    fn emit(&self, channel: &str, payload: Value) {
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

    fn visible_tab_ids(&self) -> Vec<String> {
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

    fn remove_tab_webview(&mut self, tab_id: &str) {
        self.tab_visual_state.remove(tab_id);
        if self.tab_webviews.remove(tab_id).is_some() {
            webview2_hooks::cleanup_tab_hooks(tab_id);
        }
    }

    fn refresh_all_tab_shields(&self) {
        if let Ok(guard) = self.shield.lock() {
            let block_3p = guard.config().enabled && guard.config().block_third_party_cookies;
            let cosmetic_js = guard.cosmetic_script("*");
            for (tid, wv) in &self.tab_webviews {
                webview2_hooks::update_tracking_prevention(wv, block_3p);
                webview2_hooks::refresh_tab_shield_script_with_js(wv, tid, &cosmetic_js);
            }
        }
    }

    fn apply_network_limiter_all(&self, cfg: &ResourceLimiterConfig) {
        for wv in self.tab_webviews.values() {
            let _ = webview2_hooks::apply_network_throttle_cdp(
                wv,
                cfg.network_limit_enabled,
                cfg.network_download_kbps,
                cfg.network_upload_kbps,
            );
        }
    }

    fn apply_memory_target_all(&mut self) {
        let low_bg = self.hibernation.policy().memory_usage_target_low;
        let visible = self.visible_tab_ids();
        for (tid, wv) in &self.tab_webviews {
            let is_vis = visible.contains(tid);
            let want_low = low_bg && !is_vis;
            let _ = webview2_hooks::set_memory_usage_target_low(wv, want_low);
            let entry = self.tab_visual_state.entry(tid.clone()).or_insert(WebViewVisualState {
                visible: is_vis,
                low_memory: want_low,
            });
            entry.low_memory = want_low;
        }
    }

    fn collect_webview_roles(&self) -> (HashMap<u32, ProcessRole>, HashMap<u32, (String, String)>) {
        let mut roles: HashMap<u32, ProcessRole> = HashMap::new();
        let mut tab_map: HashMap<u32, (String, String)> = HashMap::new();
        roles.insert(std::process::id(), ProcessRole::Browser);

        // Include Chrome UI WebView2 processes (browser, GPU, renderer, utility) so telemetry
        // and CpuLimiter cover the browser shell even when only aether:// tabs are open.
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

        // Deduplicate GetProcessInfos() COM calls strictly to 1 per unique WebView2 environment.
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

    pub fn on_shield_blocked_request(
        &mut self,
        tab_id: String,
        url: String,
        resource_type: String,
        category: String,
        rule_matched: String,
        timestamp: u64,
    ) {
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
            tab.blocked_count = Some(tab.blocked_count.unwrap_or(0) + 1);
            self.emit_tabs_throttled();
        }
        if self.last_blocked_emit.elapsed() >= COALESCE_WINDOW {
            self.last_blocked_emit = Instant::now();
            self.emit(
                "event:shield-blocked-request",
                json!({
                    "tabId": tab_id,
                    "url": url,
                    "resourceType": resource_type,
                    "category": category,
                    "ruleMatched": rule_matched,
                    "timestamp": timestamp,
                }),
            );
        }
    }

    fn emit_tabs_now(&mut self) {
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

    fn emit_tabs_throttled(&mut self) {
        if self.last_tabs_emit.elapsed() >= COALESCE_WINDOW {
            self.emit_tabs_now();
        } else {
            self.tabs_dirty = true;
            self.mark_coalesced_dirty();
        }
    }

    fn emit_downloads_throttled(&mut self) {
        if self.last_downloads_emit.elapsed() >= COALESCE_WINDOW {
            self.downloads_dirty = false;
            self.last_downloads_emit = Instant::now();
            self.emit("event:downloads-updated", json!(self.downloads));
        } else {
            self.downloads_dirty = true;
            self.mark_coalesced_dirty();
        }
    }

    pub fn on_shield_stats_changed(&mut self) {
        if self.last_shield_emit.elapsed() >= COALESCE_WINDOW {
            self.emit_shield_stats_now();
        } else {
            self.shield_stats_dirty = true;
            self.mark_coalesced_dirty();
        }
    }

    pub fn emit_shield_stats_now(&mut self) {
        self.shield_stats_dirty = false;
        self.last_shield_emit = Instant::now();
        if let Ok(guard) = self.shield.lock() {
            let stats = guard.stats();
            self.emit("event:shield-stats-updated", json!(stats));
        }
    }

    fn save_shield_snapshot_bg(&self) {
        let snapshot_path = self
            .storage
            .data_dir()
            .join("filters")
            .join(SHIELD_SNAPSHOT_FILE);
        if let Ok(guard) = self.shield.lock() {
            let bytes = guard.serialize_engine_snapshot();
            std::thread::spawn(move || {
                if let Some(parent) = snapshot_path.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                let _ = std::fs::write(&snapshot_path, bytes);
            });
        }
    }

    pub fn on_filter_lists_updated(
        &mut self,
        rules: Vec<String>,
        statuses: Vec<FilterListStatus>,
        any_changed: bool,
        ipc_id: Option<String>,
    ) {
        let (total_rules, lists) = if let Ok(mut guard) = self.shield.lock() {
            if any_changed {
                guard.apply_downloaded_rules(rules, statuses);
                let cosmetic_js = guard.cosmetic_script("*");
                for (tid, wv) in &self.tab_webviews {
                    webview2_hooks::refresh_tab_shield_script_with_js(wv, tid, &cosmetic_js);
                }
            }
            guard.filter_lists_status()
        } else {
            (0, Vec::new())
        };
        if any_changed {
            self.save_shield_snapshot_bg();
            self.emit_shield_stats_now();
        }
        if let Some(id) = ipc_id {
            let _ = self.proxy.send_event(UserEvent::ResolveIpc {
                id,
                ok: true,
                payload: json!({
                    "ok": true,
                    "totalRules": total_rules,
                    "lists": lists,
                }),
            });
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
                        || (tab.cpu_percent - proc_m.cpu_percent).abs() > 0.2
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

    fn enforce_ram_limit(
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

    fn resolve_download_dir(&self) -> PathBuf {
        let configured = self.storage.settings().download_directory;
        if !configured.trim().is_empty() {
            return PathBuf::from(configured);
        }
        dirs::download_dir().unwrap_or_else(|| PathBuf::from("."))
    }

    fn workspace_partition(&self, workspace_id: &str) -> String {
        self.workspaces
            .iter()
            .find(|w| w.id == workspace_id)
            .map(|w| w.partition.clone())
            .filter(|p| !p.trim().is_empty())
            .unwrap_or_else(|| format!("persist:{workspace_id}"))
    }

    fn wipe_private_context_if_empty(&mut self) {
        if self.tabs.iter().any(|t| t.is_private) {
            return;
        }
        self.private_web_context = None;
        if let Some(dir) = self.private_profile_dir.take() {
            remove_dir_with_retry(dir);
        }
    }

    // --- Native Child WebView2 Lifecycle ---
    fn ensure_tab_webview(&mut self, tab_id: &str, url: &str, window: &Window) {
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

        // Hide non-visible background WebViews cleanly, skipping redundant COM calls when unchanged.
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

        // True pixel-exact fullscreen matching the exact Win32 client rect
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

    fn apply_cutouts_to_visible(&self, window: &Window) {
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

    fn sanitize_and_validate_url(&self, candidate: String) -> Option<String> {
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

    // --- Tab Operations ---
    #[allow(clippy::too_many_arguments)]
    pub fn create_tab(
        &mut self,
        url: Option<String>,
        workspace_id: Option<String>,
        group_id: Option<String>,
        activate: bool,
        is_pinned: bool,
        is_private: Option<bool>,
        parent_tab_id: Option<String>,
        window: &Window,
    ) -> Tab {
        let settings = self.storage.settings();
        let ws_id = workspace_id.unwrap_or_else(|| self.active_workspace_id.clone());
        let private = is_private.unwrap_or_else(|| {
            self.workspaces
                .iter()
                .find(|w| w.id == ws_id)
                .map(|w| w.is_private)
                .unwrap_or(false)
        });
        let raw_resolved = url
            .map(|u| {
                if u.starts_with("view-source:") {
                    u
                } else {
                    resolve_omnibox_input_with_custom(
                        &u,
                        &settings.default_search_engine_id,
                        &settings.custom_search_engines,
                    )
                }
            })
            .unwrap_or_else(|| INTERNAL_NEW_TAB_URL.to_string());

        let resolved_url = self
            .sanitize_and_validate_url(raw_resolved)
            .unwrap_or_else(|| INTERNAL_NEW_TAB_URL.to_string());

        let island_id = if settings.auto_tab_islands {
            if let Some(ref pid) = parent_tab_id {
                if let Some(parent) = self.tabs.iter_mut().find(|t| &t.id == pid) {
                    let isl = parent
                        .island_id
                        .clone()
                        .unwrap_or_else(|| format!("isl-{}", &pid[..pid.len().min(8)]));
                    parent.island_id = Some(isl.clone());
                    Some(isl)
                } else {
                    None
                }
            } else {
                None
            }
        } else {
            None
        };

        let tab = Tab {
            id: Uuid::new_v4().to_string(),
            url: resolved_url.clone(),
            title: if resolved_url == INTERNAL_NEW_TAB_URL {
                "New Tab".into()
            } else {
                resolved_url.clone()
            },
            favicon: String::new(),
            is_loading: false,
            can_go_back: false,
            can_go_forward: false,
            is_pinned,
            is_muted: false,
            is_audible: false,
            is_hibernated: false,
            group_id,
            workspace_id: ws_id.clone(),
            memory_kb: 0,
            cpu_percent: 0.0,
            last_active_at: now_millis(),
            is_private: private,
            zoom_factor: settings.default_zoom_factor,
            scroll_y: None,
            blocked_count: Some(0),
            parent_tab_id,
            island_id,
            is_suspended: false,
            media_paused: false,
        };

        let id = tab.id.clone();
        let now = now_millis();
        self.tabs.push(tab.clone());
        if !resolved_url.starts_with(INTERNAL_PROTOCOL) {
            self.ensure_tab_webview(&id, &resolved_url, window);
        }
        if activate {
            stamp_outgoing_active_tab(
                &mut self.tabs,
                self.active_tab_id.as_deref(),
                &id,
                now,
            );
            self.exit_html_fullscreen_if_active(window);
            self.active_tab_id = Some(id.clone());
            self.active_workspace_id = ws_id;
        }
        self.layout_webviews(window);
        self.sync_window_title(window);
        self.emit_tabs_now();
        self.emit_autofill_state_for_active_tab(false);
        self.persist_session();

        if activate && resolved_url == INTERNAL_NEW_TAB_URL {
            self.focus_chrome_ui();
            self.emit("event:shortcut-triggered", json!("nav.focusOmnibox"));
        }
        tab
    }

    pub fn open_new_tab_from_link(&mut self, url: String, source_tab_id: &str, window: &Window) {
        let (ws_id, grp_id, is_priv) = self
            .tabs
            .iter()
            .find(|t| t.id == source_tab_id)
            .map(|t| {
                (
                    Some(t.workspace_id.clone()),
                    t.group_id.clone(),
                    Some(t.is_private),
                )
            })
            .unwrap_or((None, None, None));
        self.create_tab(
            Some(url),
            ws_id,
            grp_id,
            true,
            false,
            is_priv,
            Some(source_tab_id.to_string()),
            window,
        );
    }

    pub fn activate_tab(&mut self, tab_id: &str, window: &Window) {
        let Some(idx) = self.tabs.iter().position(|t| t.id == tab_id) else {
            return;
        };
        let now = now_millis();
        stamp_outgoing_active_tab(
            &mut self.tabs,
            self.active_tab_id.as_deref(),
            tab_id,
            now,
        );
        if self.active_tab_id.as_deref() != Some(tab_id) {
            self.exit_html_fullscreen_if_active(window);
        }
        self.active_tab_id = Some(tab_id.to_string());
        self.active_workspace_id = self.tabs[idx].workspace_id.clone();
        self.tabs[idx].last_active_at = now;

        let url = self.tabs[idx].url.clone();
        if self.tabs[idx].is_hibernated {
            self.tabs[idx].is_hibernated = false;
        }
        if !url.starts_with(INTERNAL_PROTOCOL) {
            self.ensure_tab_webview(tab_id, &url, window);
        }
        self.layout_webviews(window);
        self.sync_window_title(window);
        self.emit_tabs_now();
        self.emit_autofill_state_for_active_tab(false);
        self.persist_session();
        if !self.overlay_visible && !url.starts_with(INTERNAL_PROTOCOL) {
            self.focus_active_tab();
        }
    }

    pub fn close_tab(&mut self, tab_id: &str, window: &Window) {
        if self.active_tab_id.as_deref() == Some(tab_id) {
            self.exit_html_fullscreen_if_active(window);
        }
        let Some(idx) = self.tabs.iter().position(|t| t.id == tab_id) else {
            return;
        };
        let removed = self.tabs.remove(idx);
        self.password_form_tabs.remove(tab_id);
        self.remove_tab_webview(tab_id);
        if let Ok(mut guard) = self.shield.lock() {
            guard.prune_tab(tab_id);
        }

        if removed.is_private {
            self.wipe_private_context_if_empty();
        } else if !removed.url.starts_with(INTERNAL_PROTOCOL) {
            self.closed_tabs.insert(
                0,
                ClosedTabEntry {
                    url: removed.url,
                    title: removed.title,
                    favicon: removed.favicon,
                    workspace_id: removed.workspace_id,
                    group_id: removed.group_id,
                    is_pinned: removed.is_pinned,
                    closed_at: now_millis(),
                },
            );
            self.closed_tabs.truncate(30);
        }

        if self.split_view.enabled
            && (self.split_view.left_tab_id.as_deref() == Some(tab_id)
                || self.split_view.right_tab_id.as_deref() == Some(tab_id))
        {
            self.split_view.enabled = false;
            self.split_view.left_tab_id = None;
            self.split_view.right_tab_id = None;
            self.emit("event:split-view-updated", json!(self.split_view));
        }

        if self.active_tab_id.as_deref() == Some(tab_id) {
            if let Some(next) = self
                .tabs
                .iter()
                .find(|t| t.workspace_id == self.active_workspace_id)
                .or_else(|| self.tabs.first())
                .map(|t| t.id.clone())
            {
                self.activate_tab(&next, window);
                return;
            } else {
                self.create_tab(
                    None,
                    Some(self.active_workspace_id.clone()),
                    None,
                    true,
                    false,
                    None,
                    None,
                    window,
                );
                return;
            }
        }

        self.layout_webviews(window);
        self.emit_tabs_now();
        self.persist_session();
    }

    pub fn close_tabs_to_right(&mut self, anchor_tab_id: &str, window: &Window) -> usize {
        let removed = close_tabs_to_right_in_list(&mut self.tabs, anchor_tab_id);
        if removed.is_empty() {
            return 0;
        }
        let closed_count = removed.len();
        let mut closed_active = false;
        let mut closed_private = false;
        let mut split_broken = false;
        let now = now_millis();

        if let Ok(mut guard) = self.shield.lock() {
            for tab in &removed {
                guard.prune_tab(&tab.id);
            }
        }

        for tab in removed {
            if self.active_tab_id.as_deref() == Some(tab.id.as_str()) {
                closed_active = true;
            }
            if self.split_view.enabled
                && (self.split_view.left_tab_id.as_deref() == Some(tab.id.as_str())
                    || self.split_view.right_tab_id.as_deref() == Some(tab.id.as_str()))
            {
                split_broken = true;
            }
            self.password_form_tabs.remove(&tab.id);
            self.remove_tab_webview(&tab.id);
            if tab.is_private {
                closed_private = true;
            } else if !tab.url.starts_with(INTERNAL_PROTOCOL) {
                self.closed_tabs.insert(
                    0,
                    ClosedTabEntry {
                        url: tab.url,
                        title: tab.title,
                        favicon: tab.favicon,
                        workspace_id: tab.workspace_id,
                        group_id: tab.group_id,
                        is_pinned: tab.is_pinned,
                        closed_at: now,
                    },
                );
            }
        }
        self.closed_tabs.truncate(30);

        if closed_private {
            self.wipe_private_context_if_empty();
        }
        if split_broken {
            self.split_view.enabled = false;
            self.split_view.left_tab_id = None;
            self.split_view.right_tab_id = None;
            self.emit("event:split-view-updated", json!(self.split_view));
        }
        if closed_active {
            self.activate_tab(anchor_tab_id, window);
        } else {
            self.layout_webviews(window);
            self.emit_tabs_now();
            self.persist_session();
        }
        closed_count
    }

    pub fn navigate(&mut self, tab_id: &str, raw_input: &str, window: &Window) {
        let settings = self.storage.settings();
        let raw_target = if raw_input.starts_with("view-source:") {
            raw_input.to_string()
        } else {
            resolve_omnibox_input_with_custom(
                raw_input,
                &settings.default_search_engine_id,
                &settings.custom_search_engines,
            )
        };
        let Some(target) = self.sanitize_and_validate_url(raw_target) else {
            return;
        };
        let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) else {
            return;
        };
        tab.url = target.clone();
        tab.is_hibernated = false;
        tab.is_suspended = false;
        tab.last_active_at = now_millis();

        if target.starts_with(INTERNAL_PROTOCOL) {
            tab.title = "New Tab".into();
            tab.is_loading = false;
            self.remove_tab_webview(tab_id);
        } else if let Some(wv) = self.tab_webviews.get(tab_id) {
            let _ = wv.load_url(&target);
        } else {
            self.ensure_tab_webview(tab_id, &target, window);
        }

        self.layout_webviews(window);
        self.sync_window_title(window);
        self.emit_tabs_now();
        self.emit_autofill_state_for_active_tab(false);
        self.persist_session();

        if !target.starts_with(INTERNAL_PROTOCOL) && self.active_tab_id.as_deref() == Some(tab_id) {
            self.focus_active_tab();
        }
    }

    pub fn hibernate_tab(&mut self, tab_id: &str, window: &Window) -> bool {
        if self.active_tab_id.as_deref() == Some(tab_id) {
            return false;
        }
        if self.split_view.enabled
            && (self.split_view.left_tab_id.as_deref() == Some(tab_id)
                || self.split_view.right_tab_id.as_deref() == Some(tab_id))
        {
            return false;
        }
        let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) else {
            return false;
        };
        if tab.is_hibernated || tab.url.starts_with(INTERNAL_PROTOCOL) {
            return false;
        }

        tab.is_hibernated = true;
        tab.is_suspended = false;
        tab.is_loading = false;
        tab.is_audible = false;
        tab.memory_kb = 0;
        tab.cpu_percent = 0.0;
        self.remove_tab_webview(tab_id);
        self.layout_webviews(window);
        self.emit_tabs_now();
        true
    }

    pub fn kill_tab_process(&mut self, tab_id: &str, window: &Window) -> bool {
        let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) else {
            return false;
        };
        if tab.url.starts_with(INTERNAL_PROTOCOL) {
            return false;
        }
        tab.is_hibernated = true;
        tab.is_suspended = false;
        tab.is_loading = false;
        tab.is_audible = false;
        tab.media_paused = false;
        tab.memory_kb = 0;
        tab.cpu_percent = 0.0;
        self.remove_tab_webview(tab_id);
        let _ = limiter::trim_process_memory(&self.tracked_pids);
        self.layout_webviews(window);
        self.emit_tabs_now();
        true
    }

    pub fn wake_tab(&mut self, tab_id: &str, window: &Window) -> bool {
        let Some(idx) = self.tabs.iter().position(|t| t.id == tab_id) else {
            return false;
        };
        self.tabs[idx].is_hibernated = false;
        self.tabs[idx].is_suspended = false;
        self.tabs[idx].last_active_at = now_millis();
        let url = self.tabs[idx].url.clone();
        if !url.starts_with(INTERNAL_PROTOCOL) {
            self.ensure_tab_webview(tab_id, &url, window);
        }
        self.layout_webviews(window);
        self.emit_tabs_now();
        true
    }

    fn move_tab_to_workspace_container(
        &mut self,
        tab_id: &str,
        ws_id: &str,
        window: &Window,
    ) -> bool {
        let Some(target_ws) = self.workspaces.iter().find(|w| w.id == ws_id).cloned() else {
            return false;
        };
        let Some(idx) = self.tabs.iter().position(|t| t.id == tab_id) else {
            return false;
        };
        let old_ws_id = self.tabs[idx].workspace_id.clone();
        let old_private = self.tabs[idx].is_private;
        let url = self.tabs[idx].url.clone();
        let was_hibernated = self.tabs[idx].is_hibernated;

        self.tabs[idx].workspace_id = target_ws.id.clone();
        self.tabs[idx].is_private = target_ws.is_private;
        self.tabs[idx].group_id = None;

        if old_ws_id != target_ws.id {
            self.remove_tab_webview(tab_id);
            if old_private && !target_ws.is_private {
                self.wipe_private_context_if_empty();
            }
            if !was_hibernated && !url.starts_with(INTERNAL_PROTOCOL) {
                self.ensure_tab_webview(tab_id, &url, window);
            }
        }

        self.layout_webviews(window);
        self.emit_tabs_now();
        self.persist_session();
        true
    }

    // --- Event Callbacks from WebView2 ---
    pub fn on_tab_title_changed(&mut self, tab_id: &str, title: String, window: &Window) {
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
            tab.title = title.clone();
            if !tab.is_private {
                self.storage.record_history_title_update(
                    &tab.url,
                    &title,
                    if tab.favicon.is_empty() {
                        None
                    } else {
                        Some(tab.favicon.clone())
                    },
                    Some(tab.workspace_id.clone()),
                );
            }
            if self.active_tab_id.as_deref() == Some(tab_id) {
                self.sync_window_title(window);
            }
            self.emit_tabs_throttled();
        }
    }

    pub fn on_tab_navigated(&mut self, tab_id: &str, url: String) {
        self.password_form_tabs.remove(tab_id);
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
            tab.url = url.clone();
            if !tab.is_private {
                self.storage.record_history(
                    &url,
                    &tab.title,
                    if tab.favicon.is_empty() {
                        None
                    } else {
                        Some(tab.favicon.clone())
                    },
                    Some(tab.workspace_id.clone()),
                );
            }
            self.emit_tabs_now();
            if self.active_tab_id.as_deref() == Some(tab_id) {
                self.emit_autofill_state_for_active_tab(false);
            }
            self.persist_session();
        }
    }

    fn build_autofill_state_payload(&mut self, tab_id: Option<&str>) -> Value {
        self.vault.check_auto_lock(now_millis());
        let status = self.vault.status();
        let target_tab = tab_id
            .or(self.active_tab_id.as_deref())
            .and_then(|id| self.tabs.iter().find(|t| t.id == id))
            .cloned();

        let Some(tab) = target_tab else {
            return json!({
                "tabId": Value::Null,
                "origin": Value::Null,
                "hasForm": false,
                "locked": !status.unlocked,
                "initialized": status.initialized,
                "hasAnyEntries": status.entry_count > 0,
                "entries": [],
                "autoFilled": false,
                "showPicker": false,
            });
        };

        let origin = extract_origin_strict(&tab.url);
        let has_form = self.password_form_tabs.contains(&tab.id);
        let entries = if status.unlocked && !tab.is_private {
            if let Some(ref orig) = origin {
                self.vault.list(Some(orig))
            } else {
                Vec::new()
            }
        } else {
            Vec::new()
        };

        json!({
            "tabId": tab.id,
            "origin": origin,
            "hasForm": has_form,
            "locked": !status.unlocked,
            "initialized": status.initialized,
            "hasAnyEntries": status.entry_count > 0,
            "entries": entries,
            "autoFilled": false,
            "showPicker": false,
        })
    }

    pub fn emit_autofill_state_for_active_tab(&mut self, auto_fill_if_single: bool) {
        let Some(active_id) = self.active_tab_id.clone() else {
            return;
        };
        let mut payload = self.build_autofill_state_payload(Some(&active_id));
        if auto_fill_if_single && self.password_form_tabs.contains(&active_id) {
            if let Some(tab) = self.tabs.iter().find(|t| t.id == active_id).cloned() {
                if !tab.is_private && self.vault.is_unlocked() {
                    if let Some(orig) = extract_origin_strict(&tab.url) {
                        let matches = self.vault.list(Some(&orig));
                        if matches.len() == 1 {
                            if let (Some(entry), Some(wv)) =
                                (self.vault.get(&matches[0].id), self.tab_webviews.get(&active_id))
                            {
                                webview2_hooks::fill_credentials_in_tab(
                                    wv,
                                    &entry.username,
                                    &entry.password,
                                );
                                if let Some(obj) = payload.as_object_mut() {
                                    obj.insert("autoFilled".into(), json!(true));
                                }
                            }
                        }
                    }
                }
            }
        }
        self.emit("event:vault-autofill-state", payload);
    }

    pub fn on_password_form_detected(&mut self, tab_id: String, origin: String, focused: bool) {
        let Some(tab) = self.tabs.iter().find(|t| t.id == tab_id).cloned() else {
            return;
        };
        let Some(tab_origin) = extract_origin_strict(&tab.url) else {
            return;
        };
        if tab_origin != origin && !aether_vault::origins_match(&origin, &tab_origin) {
            return;
        }
        self.password_form_tabs.insert(tab_id.clone());
        self.vault.check_auto_lock(now_millis());
        let status = self.vault.status();

        let (entries, auto_filled) = if status.unlocked && !tab.is_private {
            let list = self.vault.list(Some(&origin));
            let mut filled = false;
            if !focused && list.len() == 1 {
                if let (Some(entry), Some(wv)) =
                    (self.vault.get(&list[0].id), self.tab_webviews.get(&tab_id))
                {
                    webview2_hooks::fill_credentials_in_tab(wv, &entry.username, &entry.password);
                    filled = true;
                }
            }
            (list, filled)
        } else {
            (Vec::new(), false)
        };

        if self.active_tab_id.as_deref() == Some(tab_id.as_str()) {
            let show_picker = should_auto_show_autofill_picker(
                focused,
                tab.is_private,
                status.unlocked,
                entries.len(),
            );
            self.emit(
                "event:vault-autofill-state",
                json!({
                    "tabId": tab_id,
                    "origin": origin,
                    "hasForm": true,
                    "locked": !status.unlocked,
                    "initialized": status.initialized,
                    "hasAnyEntries": status.entry_count > 0,
                    "entries": entries,
                    "autoFilled": auto_filled,
                    "showPicker": show_picker,
                }),
            );
        }
    }

    pub fn on_password_form_submitted(
        &mut self,
        tab_id: String,
        origin: String,
        title: String,
        username: String,
        password: String,
    ) {
        if password.is_empty() {
            return;
        }
        let Some(tab) = self.tabs.iter().find(|t| t.id == tab_id).cloned() else {
            return;
        };
        if tab.is_private {
            return;
        }
        let Some(tab_origin) = extract_origin_strict(&tab.url) else {
            return;
        };
        if tab_origin != origin && !aether_vault::origins_match(&origin, &tab_origin) {
            return;
        }

        self.vault.check_auto_lock(now_millis());
        let status = self.vault.status();

        let (mode, existing_id) = if status.unlocked {
            let existing: Vec<(String, String, String)> = self
                .vault
                .list(Some(&origin))
                .into_iter()
                .filter_map(|sum| {
                    self.vault
                        .get(&sum.id)
                        .map(|e| (e.id, e.username, e.password))
                })
                .collect();
            let Some((m, ex_id)) = classify_password_prompt(&existing, &username, &password) else {
                return;
            };
            (m, ex_id)
        } else {
            ("save".to_string(), None)
        };

        let clean_title = if !title.trim().is_empty() {
            title.trim().to_string()
        } else if !tab.title.trim().is_empty() {
            tab.title.clone()
        } else {
            origin.clone()
        };
        let pass_len = password.chars().count();
        let prompt_id = Uuid::new_v4().to_string();

        self.pending_password_prompt = Some(PendingPasswordPrompt {
            id: prompt_id.clone(),
            origin: origin.clone(),
            title: clean_title.clone(),
            username: username.clone(),
            password,
        });

        self.emit(
            "event:vault-password-prompt",
            json!({
                "id": prompt_id,
                "tabId": tab_id,
                "origin": origin,
                "title": clean_title,
                "username": username,
                "passwordLength": pass_len,
                "mode": mode,
                "existingId": existing_id,
                "vaultInitialized": status.initialized,
                "vaultUnlocked": status.unlocked,
            }),
        );
    }

    pub fn on_tab_loading_changed(&mut self, tab_id: &str, loading: bool) {
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
            tab.is_loading = loading;
            self.emit_tabs_now();
        }
    }

    pub fn on_tab_history_changed(
        &mut self,
        tab_id: &str,
        can_go_back: bool,
        can_go_forward: bool,
    ) {
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
            if tab.can_go_back != can_go_back || tab.can_go_forward != can_go_forward {
                tab.can_go_back = can_go_back;
                tab.can_go_forward = can_go_forward;
                self.emit_tabs_throttled();
            }
        }
    }

    pub fn on_tab_favicon_changed(&mut self, tab_id: &str, favicon: String) {
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
            if tab.favicon != favicon {
                tab.favicon = favicon;
                self.emit_tabs_throttled();
            }
        }
    }

    pub fn on_tab_audible_changed(&mut self, tab_id: &str, is_audible: bool) {
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
            if tab.is_audible != is_audible {
                tab.is_audible = is_audible;
                if is_audible {
                    tab.media_paused = false;
                }
                self.emit_tabs_now();
            }
        }
    }

    fn enter_borderless_fullscreen(&mut self, window: &Window) {
        if window.fullscreen().is_none() {
            self.was_maximized_before_fs = window.is_maximized();
            if self.was_maximized_before_fs {
                window.set_maximized(false);
            }
            window.set_fullscreen(Some(Fullscreen::Borderless(None)));
        }
    }

    fn exit_borderless_fullscreen(&mut self, window: &Window) {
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

    pub fn on_download_updated(&mut self, item: DownloadItem, tab_id: &str, is_private: bool) {
        let is_terminal = item.state == "completed"
            || item.state == "interrupted"
            || item.state == "cancelled";
        let origin_is_private = self
            .tabs
            .iter()
            .find(|t| t.id == tab_id)
            .map(|t| t.is_private)
            .unwrap_or(is_private);

        if item.state == "completed" && !item.save_path.is_empty() {
            limiter::write_motw(Path::new(&item.save_path), &item.url);
        }

        if let Some(existing) = self.downloads.iter_mut().find(|d| d.id == item.id) {
            *existing = item.clone();
        } else {
            self.downloads.insert(0, item.clone());
        }
        if !origin_is_private && (is_terminal || item.received_bytes == 0) {
            self.storage.upsert_download(item);
        }
        if is_terminal {
            self.downloads_dirty = false;
            self.last_downloads_emit = Instant::now();
            self.emit("event:downloads-updated", json!(self.downloads));
        } else {
            self.emit_downloads_throttled();
        }
    }

    pub fn on_save_image_finished(
        &mut self,
        ipc_id: String,
        tab_id: String,
        img_url: String,
        result: Result<(PathBuf, u64), String>,
    ) {
        let is_private = self
            .tabs
            .iter()
            .find(|t| t.id == tab_id)
            .map(|t| t.is_private)
            .unwrap_or(false);

        match result {
            Ok((saved_path, size)) => {
                let path_str = saved_path.to_string_lossy().to_string();
                let filename = saved_path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("image.png")
                    .to_string();
                let sha = webview2_hooks::compute_file_sha256(&saved_path);
                let now = now_millis();
                if !is_private {
                    let item = DownloadItem {
                        id: Uuid::new_v4().to_string(),
                        filename,
                        url: img_url,
                        save_path: path_str.clone(),
                        mime_type: "image/*".into(),
                        total_bytes: size,
                        received_bytes: size,
                        speed_bytes_per_sec: 0,
                        state: "completed".into(),
                        started_at: now,
                        completed_at: Some(now),
                        sha256: sha,
                        is_dangerous: false,
                        danger_reason: None,
                    };
                    self.on_download_updated(item, &tab_id, is_private);
                }
                if !ipc_id.is_empty() {
                    let _ = self.proxy.send_event(UserEvent::ResolveIpc {
                        id: ipc_id,
                        ok: true,
                        payload: json!({ "ok": true, "path": path_str }),
                    });
                }
            }
            Err(err) => {
                if !ipc_id.is_empty() {
                    let _ = self.proxy.send_event(UserEvent::ResolveIpc {
                        id: ipc_id,
                        ok: true,
                        payload: json!({ "ok": false, "error": err }),
                    });
                }
            }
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

    pub fn on_selection_toolbar_action(
        &mut self,
        tab_id: String,
        action: String,
        text: String,
        window: &Window,
    ) {
        let trimmed: String = text.trim().chars().take(MAX_SELECTION_TEXT_LEN).collect();
        if trimmed.is_empty() {
            return;
        }
        let is_private = self
            .tabs
            .iter()
            .find(|t| t.id == tab_id)
            .map(|t| t.is_private)
            .unwrap_or(false);

        match action.as_str() {
            "copy" => {
                webview2_hooks::write_text_to_clipboard(&trimmed);
            }
            "search" => {
                if self.last_selection_open.elapsed() < SELECTION_OPEN_COOLDOWN {
                    return;
                }
                self.last_selection_open = Instant::now();
                let settings = self.storage.settings();
                let encoded: String =
                    url::form_urlencoded::byte_serialize(trimmed.as_bytes()).collect();
                let search_url = resolve_omnibox_input_with_custom(
                    &trimmed,
                    &settings.default_search_engine_id,
                    &settings.custom_search_engines,
                );
                let safe_url =
                    if search_url.starts_with("http://") || search_url.starts_with("https://") {
                        search_url
                    } else {
                        format!("https://duckduckgo.com/?q={encoded}")
                    };
                self.create_tab(
                    Some(safe_url),
                    None,
                    None,
                    true,
                    false,
                    Some(is_private),
                    Some(tab_id),
                    window,
                );
            }
            "open" => {
                if self.last_selection_open.elapsed() < SELECTION_OPEN_COOLDOWN {
                    return;
                }
                let lower = trimmed.to_ascii_lowercase();
                if lower.starts_with("aether:")
                    || lower.starts_with("file:")
                    || lower.starts_with("javascript:")
                    || lower.starts_with("vbscript:")
                    || lower.starts_with("data:")
                {
                    return;
                }
                let candidate = if lower.starts_with("http://") || lower.starts_with("https://") {
                    trimmed
                } else if !trimmed.chars().any(char::is_whitespace) && trimmed.contains('.') {
                    format!("https://{trimmed}")
                } else {
                    return;
                };
                if let Some(safe) = self.sanitize_and_validate_url(candidate) {
                    if safe.starts_with("http://") || safe.starts_with("https://") {
                        self.last_selection_open = Instant::now();
                        self.create_tab(
                            Some(safe),
                            None,
                            None,
                            true,
                            false,
                            Some(is_private),
                            Some(tab_id),
                            window,
                        );
                    }
                }
            }
            "translate" => {
                let target_lang = self.storage.settings().language;
                let proxy = self.proxy.clone();
                std::thread::spawn(move || {
                    let translated =
                        translator::translate_single_scoped(&trimmed, &target_lang, is_private)
                            .unwrap_or(trimmed);
                    let _ = proxy.send_event(UserEvent::SelectionTranslationReady {
                        tab_id,
                        translated,
                    });
                });
            }
            _ => {}
        }
    }

    pub fn on_selection_translation_ready(&self, tab_id: &str, translated: &str) {
        if let Some(wv) = self.tab_webviews.get(tab_id) {
            webview2_hooks::show_selection_translation(wv, translated);
        }
    }

    pub fn on_native_context_action(
        &mut self,
        tab_id: String,
        action: String,
        payload: String,
        window: &Window,
    ) {
        match action.as_str() {
            "open-link-tab" => {
                if !payload.is_empty() {
                    self.open_new_tab_from_link(payload, &tab_id, window);
                }
            }
            "copy-link" => {
                if !payload.is_empty() {
                    webview2_hooks::write_text_to_clipboard(&payload);
                }
            }
            "open-link-split" => {
                if !payload.is_empty() {
                    let new_tab = self.create_tab(
                        Some(payload),
                        None,
                        None,
                        false,
                        false,
                        None,
                        Some(tab_id),
                        window,
                    );
                    let left = self.active_tab_id.clone();
                    self.split_view = SplitViewState {
                        enabled: left.is_some(),
                        left_tab_id: left,
                        right_tab_id: Some(new_tab.id),
                        active_pane: "right".into(),
                        ratio: self.split_view.ratio,
                    };
                    self.layout_webviews(window);
                    self.emit("event:split-view-updated", json!(self.split_view));
                }
            }
            "open-link-private" => {
                if !payload.is_empty() {
                    self.create_tab(
                        Some(payload),
                        Some("ws-private".into()),
                        None,
                        true,
                        false,
                        Some(true),
                        None,
                        window,
                    );
                }
            }
            "save-reading-list" => {
                if !payload.is_empty() {
                    self.storage
                        .add_reading_list_item(payload.clone(), payload, None);
                }
            }
            "search-selection" => {
                if !payload.is_empty() {
                    self.on_selection_toolbar_action(tab_id, "search".into(), payload, window);
                }
            }
            "translate-selection" => {
                self.on_selection_toolbar_action(tab_id, "translate".into(), payload, window);
            }
            "translate-page" => {
                let target_lang = self.storage.settings().language;
                if let Some(wv) = self.tab_webviews.get(&tab_id) {
                    webview2_hooks::extract_translatable_nodes_async(
                        wv,
                        tab_id,
                        target_lang,
                        String::new(),
                        self.proxy.clone(),
                    );
                }
            }
            "pip" => {
                if let Some(wv) = self.tab_webviews.get(&tab_id) {
                    webview2_hooks::control_tab_media(wv, "pip");
                }
            }
            "save-pdf" => {
                let dl_dir = self.resolve_download_dir();
                if let Some(wv) = self.tab_webviews.get(&tab_id) {
                    webview2_hooks::print_to_pdf_async(
                        wv,
                        dl_dir,
                        String::new(),
                        self.proxy.clone(),
                    );
                }
            }
            "screenshot" => {
                if let Some(wv) = self.tab_webviews.get(&tab_id) {
                    webview2_hooks::capture_screenshot_async(
                        wv,
                        String::new(),
                        self.proxy.clone(),
                    );
                }
            }
            "view-source" => {
                if let Some(tab) = self.tabs.iter().find(|t| t.id == tab_id).cloned() {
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
            "inspect" => {
                if let Some(wv) = self.tab_webviews.get(&tab_id) {
                    webview2_hooks::open_devtools(wv);
                }
            }
            _ => {}
        }
    }

    pub fn on_status_bar_text(&self, text: String) {
        self.emit("event:status-bar-text", json!({ "text": text }));
    }

    pub fn on_translate_dom_extracted(
        &mut self,
        tab_id: String,
        target_lang: String,
        ipc_id: String,
        texts: Vec<String>,
    ) {
        // Intercept AI Assistant DOM text extractions cleanly
        if ipc_id.starts_with(AI_EXTRACT_PREFIX) {
            if let Some(job) = self.pending_ai_jobs.remove(&ipc_id) {
                let page_text: String = texts.join("\n").chars().take(12_000).collect();
                let _ = self.proxy.send_event(UserEvent::AiPageContextReady {
                    ipc_id: job.ipc_id,
                    messages: job.messages,
                    page_title: job.page_title,
                    page_url: job.page_url,
                    page_text,
                    summarize_lang: job.summarize_lang,
                });
            }
            return;
        }

        let is_private = self
            .tabs
            .iter()
            .find(|t| t.id == tab_id)
            .map(|t| t.is_private)
            .unwrap_or(false);
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let res = translator::translate_batch_scoped(texts, &target_lang, is_private);
            let _ = proxy.send_event(UserEvent::TranslateBatchReady {
                tab_id,
                target_lang,
                ipc_id,
                translated: res,
            });
        });
    }

    pub fn on_ai_page_context_ready(
        &self,
        ipc_id: String,
        mut messages: Vec<(String, String)>,
        page_title: String,
        page_url: String,
        page_text: String,
        summarize_lang: Option<String>,
    ) {
        let settings = self.storage.settings();
        let provider = settings.ai_provider;
        let endpoint = settings.ai_endpoint;
        let model = settings.ai_model;
        let api_key = settings.ai_api_key;
        let proxy = self.proxy.clone();

        let excerpt: String = page_text.chars().take(12_000).collect();
        if let Some(lang) = summarize_lang {
            let prompt = format!(
                "Summarize the following webpage clearly in language '{lang}' with concise bullet points.\n\nTitle: {page_title}\nURL: {page_url}\n\nContent:\n{excerpt}"
            );
            messages = vec![
                (
                    "system".into(),
                    "You are Aether Browser's privacy-first reading assistant. Be concise and accurate."
                        .into(),
                ),
                ("user".into(), prompt),
            ];
        } else if !excerpt.trim().is_empty() {
            messages.insert(
                0,
                (
                    "system".into(),
                    format!(
                        "Context of the user's currently open tab:\nTitle: {page_title}\nURL: {page_url}\n\n{excerpt}"
                    ),
                ),
            );
        }

        std::thread::spawn(move || {
            let payload =
                match translator::ai_chat_sync(&provider, &endpoint, &model, &api_key, &messages) {
                    Ok(reply) => json!({
                        "ok": true,
                        "message": reply,
                        "provider": provider,
                        "model": model,
                    }),
                    Err(err) => json!({
                        "ok": false,
                        "message": "",
                        "error": err,
                        "provider": provider,
                        "model": model,
                    }),
                };
            let _ = proxy.send_event(UserEvent::ResolveIpc {
                id: ipc_id,
                ok: true,
                payload,
            });
        });
    }

    pub fn on_translate_batch_ready(
        &self,
        tab_id: String,
        target_lang: String,
        ipc_id: String,
        translated: Result<Vec<String>, String>,
    ) {
        match translated {
            Ok(items) => {
                let count = items.len();
                if let Some(wv) = self.tab_webviews.get(&tab_id) {
                    webview2_hooks::apply_translated_nodes(wv, &items);
                }
                self.emit(
                    "event:translate-state",
                    json!({
                        "tabId": tab_id,
                        "translated": true,
                        "targetLang": target_lang,
                        "count": count,
                    }),
                );
                let _ = self.proxy.send_event(UserEvent::ResolveIpc {
                    id: ipc_id,
                    ok: true,
                    payload: json!({ "ok": true, "count": count, "targetLang": target_lang }),
                });
            }
            Err(err) => {
                let _ = self.proxy.send_event(UserEvent::ResolveIpc {
                    id: ipc_id,
                    ok: true,
                    payload: json!({ "ok": false, "error": err }),
                });
            }
        }
    }

    pub fn on_find_result(&self, tab_id: String, active_match_ordinal: u32, matches: u32) {
        self.emit(
            "event:find-in-page-result",
            json!({
                "tabId": tab_id,
                "activeMatchOrdinal": active_match_ordinal,
                "matches": matches,
                "finalUpdate": true,
            }),
        );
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

        // Deferred / async IPC operations
        match msg.channel.as_str() {
            "tab:capture-screenshot" | "tab:screenshot" | "screenshot:capture" => {
                let (id, mode) = if let Some(obj) = msg.args.first().and_then(|v| v.as_object()) {
                    (
                        obj.get("tabId")
                            .and_then(|v| v.as_str())
                            .map(String::from)
                            .or_else(|| self.active_tab_id.clone())
                            .unwrap_or_default(),
                        obj.get("mode")
                            .and_then(|v| v.as_str())
                            .unwrap_or("visible")
                            .to_string(),
                    )
                } else {
                    (
                        msg.args
                            .first()
                            .and_then(|v| v.as_str())
                            .map(String::from)
                            .or_else(|| self.active_tab_id.clone())
                            .unwrap_or_default(),
                        msg.args
                            .get(1)
                            .and_then(|v| v.as_str())
                            .unwrap_or("visible")
                            .to_string(),
                    )
                };
                if let Some(wv) = self.tab_webviews.get(&id) {
                    if mode == "full" {
                        let proxy = self.proxy.clone();
                        let ipc_id = msg.id;
                        webview2_hooks::capture_fullpage_screenshot_cdp(wv, move |bytes_opt| {
                            let payload = match bytes_opt {
                                Some(bytes) if !bytes.is_empty() => {
                                    let dir = dirs::picture_dir()
                                        .or_else(dirs::download_dir)
                                        .unwrap_or_else(|| PathBuf::from("."))
                                        .join("AetherBrowser");
                                    let _ = std::fs::create_dir_all(&dir);
                                    let file_path = dir.join(format!(
                                        "aether-fullpage-{}.png",
                                        now_millis()
                                    ));
                                    let _ = std::fs::write(&file_path, &bytes);
                                    let data_url = format!(
                                        "data:image/png;base64,{}",
                                        base64::engine::general_purpose::STANDARD.encode(&bytes)
                                    );
                                    json!({
                                        "ok": true,
                                        "savedPath": file_path.to_string_lossy().to_string(),
                                        "dataUrl": data_url,
                                        "mode": "full",
                                    })
                                }
                                _ => Value::Null,
                            };
                            let _ = proxy.send_event(UserEvent::ResolveIpc {
                                id: ipc_id,
                                ok: true,
                                payload,
                            });
                        });
                    } else {
                        webview2_hooks::capture_screenshot_async(wv, msg.id, self.proxy.clone());
                    }
                    return Some(IpcReply::Deferred);
                }
                return Some(IpcReply::Immediate(msg.id, true, Value::Null));
            }
            "tab:get-reader-content" | "tab:reader-mode" => {
                let id = msg
                    .args
                    .first()
                    .and_then(|v| v.as_str())
                    .map(String::from)
                    .or_else(|| self.active_tab_id.clone())
                    .unwrap_or_default();
                let url = self
                    .tabs
                    .iter()
                    .find(|t| t.id == id)
                    .map(|t| t.url.clone())
                    .unwrap_or_default();
                if let Some(wv) = self.tab_webviews.get(&id) {
                    webview2_hooks::extract_reader_content_async(
                        wv,
                        id,
                        url,
                        msg.id,
                        self.proxy.clone(),
                    );
                    return Some(IpcReply::Deferred);
                }
                return Some(IpcReply::Immediate(msg.id, true, Value::Null));
            }
            "tab:save-pdf" | "tab:print-to-pdf" => {
                let id = msg
                    .args
                    .first()
                    .and_then(|v| v.as_str())
                    .map(String::from)
                    .or_else(|| self.active_tab_id.clone())
                    .unwrap_or_default();
                let dl_dir = self.resolve_download_dir();
                if let Some(wv) = self.tab_webviews.get(&id) {
                    webview2_hooks::print_to_pdf_async(wv, dl_dir, msg.id, self.proxy.clone());
                    return Some(IpcReply::Deferred);
                }
                return Some(IpcReply::Immediate(
                    msg.id,
                    true,
                    json!({ "ok": false, "path": Value::Null }),
                ));
            }
            "tab:translate-in-place" => {
                let (id, target_lang) =
                    if let Some(obj) = msg.args.first().and_then(|v| v.as_object()) {
                        (
                            obj.get("tabId")
                                .and_then(|v| v.as_str())
                                .map(String::from)
                                .or_else(|| self.active_tab_id.clone())
                                .unwrap_or_default(),
                            obj.get("targetLang")
                                .and_then(|v| v.as_str())
                                .unwrap_or("tr")
                                .to_string(),
                        )
                    } else {
                        (
                            msg.args
                                .first()
                                .and_then(|v| v.as_str())
                                .map(String::from)
                                .or_else(|| self.active_tab_id.clone())
                                .unwrap_or_default(),
                            msg.args
                                .get(1)
                                .and_then(|v| v.as_str())
                                .unwrap_or("tr")
                                .to_string(),
                        )
                    };
                if let Some(wv) = self.tab_webviews.get(&id) {
                    webview2_hooks::extract_translatable_nodes_async(
                        wv,
                        id,
                        target_lang,
                        msg.id,
                        self.proxy.clone(),
                    );
                    return Some(IpcReply::Deferred);
                }
                return Some(IpcReply::Immediate(
                    msg.id,
                    true,
                    json!({ "ok": false, "count": 0 }),
                ));
            }
            "translate:text" => {
                let (text, target_lang) =
                    if let Some(obj) = msg.args.first().and_then(|v| v.as_object()) {
                        (
                            obj.get("text")
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .to_string(),
                            obj.get("targetLang")
                                .and_then(|v| v.as_str())
                                .unwrap_or("tr")
                                .to_string(),
                        )
                    } else {
                        (
                            msg.args
                                .first()
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .to_string(),
                            msg.args
                                .get(1)
                                .and_then(|v| v.as_str())
                                .unwrap_or("tr")
                                .to_string(),
                        )
                    };
                let is_private = self
                    .active_tab_id
                    .as_deref()
                    .and_then(|id| self.tabs.iter().find(|t| t.id == id))
                    .map(|t| t.is_private)
                    .unwrap_or(false);
                let proxy = self.proxy.clone();
                let ipc_id = msg.id;
                std::thread::spawn(move || {
                    let payload =
                        match translator::translate_single_scoped(&text, &target_lang, is_private) {
                            Ok(translated) => json!({ "ok": true, "translatedText": translated }),
                            Err(e) => json!({ "ok": false, "error": e, "translatedText": text }),
                        };
                    let _ = proxy.send_event(UserEvent::ResolveIpc {
                        id: ipc_id,
                        ok: true,
                        payload,
                    });
                });
                return Some(IpcReply::Deferred);
            }
            "tab:context-action" => {
                let obj = msg.args.first().cloned().unwrap_or(json!({}));
                let action = obj.get("action").and_then(|v| v.as_str()).unwrap_or("");
                if action == "save-image" {
                    let tab_id = obj
                        .get("tabId")
                        .and_then(|v| v.as_str())
                        .map(String::from)
                        .or_else(|| self.active_tab_id.clone())
                        .unwrap_or_default();
                    let img_url = obj
                        .get("payload")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    if img_url.is_empty() {
                        return Some(IpcReply::Immediate(
                            msg.id,
                            true,
                            json!({ "ok": false }),
                        ));
                    }
                    let dl_dir = self.resolve_download_dir();
                    let proxy = self.proxy.clone();
                    let ipc_id = msg.id;
                    std::thread::spawn(move || {
                        let result = translator::download_image_to_dir(&img_url, &dl_dir);
                        let _ = proxy.send_event(UserEvent::SaveImageFinished {
                            ipc_id,
                            tab_id,
                            url: img_url,
                            result,
                        });
                    });
                    return Some(IpcReply::Deferred);
                }
            }
            "shield:update-filter-lists" => {
                let filters_dir = self.storage.data_dir().join("filters");
                let proxy = self.proxy.clone();
                let ipc_id = msg.id;
                std::thread::spawn(move || {
                    let res = aether_shield::update_filter_lists_sync(&filters_dir);
                    let _ = proxy.send_event(UserEvent::FilterListsUpdated {
                        rules: res.extra_rules,
                        statuses: res.statuses,
                        any_changed: res.any_changed,
                        ipc_id: Some(ipc_id),
                    });
                });
                return Some(IpcReply::Deferred);
            }
            "importer:detect" => {
                let proxy = self.proxy.clone();
                let ipc_id = msg.id;
                std::thread::spawn(move || {
                    let detected = importer::detect_browsers();
                    let _ = proxy.send_event(UserEvent::ResolveIpc {
                        id: ipc_id,
                        ok: true,
                        payload: json!(detected),
                    });
                });
                return Some(IpcReply::Deferred);
            }
            "ai:chat" => {
                let obj = msg.args.first().cloned().unwrap_or(json!({}));
                let messages: Vec<(String, String)> = obj
                    .get("messages")
                    .and_then(|v| v.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|m| {
                                let role = m.get("role")?.as_str()?.to_string();
                                let content = m.get("content")?.as_str()?.to_string();
                                Some((role, content))
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                let include_ctx = obj
                    .get("includePageContext")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let tab_id = obj
                    .get("tabId")
                    .and_then(|v| v.as_str())
                    .map(String::from)
                    .or_else(|| self.active_tab_id.clone())
                    .unwrap_or_default();
                let (page_title, page_url) = self
                    .tabs
                    .iter()
                    .find(|t| t.id == tab_id)
                    .map(|t| (t.title.clone(), t.url.clone()))
                    .unwrap_or_default();

                if include_ctx {
                    if let Some(wv) = self.tab_webviews.get(&tab_id) {
                        let token = format!("{AI_EXTRACT_PREFIX}{}", msg.id);
                        self.pending_ai_jobs.insert(
                            token.clone(),
                            PendingAiJob {
                                ipc_id: msg.id,
                                messages,
                                page_title,
                                page_url,
                                summarize_lang: None,
                            },
                        );
                        webview2_hooks::extract_translatable_nodes_async(
                            wv,
                            tab_id,
                            String::new(),
                            token,
                            self.proxy.clone(),
                        );
                        return Some(IpcReply::Deferred);
                    }
                }

                self.on_ai_page_context_ready(
                    msg.id,
                    messages,
                    page_title,
                    page_url,
                    String::new(),
                    None,
                );
                return Some(IpcReply::Deferred);
            }
            "ai:summarize-tab" => {
                let obj = msg.args.first().cloned().unwrap_or(json!({}));
                let tab_id = obj
                    .get("tabId")
                    .and_then(|v| v.as_str())
                    .map(String::from)
                    .or_else(|| self.active_tab_id.clone())
                    .unwrap_or_default();
                let lang = obj
                    .get("language")
                    .and_then(|v| v.as_str())
                    .map(String::from)
                    .unwrap_or_else(|| self.storage.settings().language);
                let (page_title, page_url) = self
                    .tabs
                    .iter()
                    .find(|t| t.id == tab_id)
                    .map(|t| (t.title.clone(), t.url.clone()))
                    .unwrap_or_default();

                if let Some(wv) = self.tab_webviews.get(&tab_id) {
                    let token = format!("{AI_EXTRACT_PREFIX}{}", msg.id);
                    self.pending_ai_jobs.insert(
                        token.clone(),
                        PendingAiJob {
                            ipc_id: msg.id,
                            messages: Vec::new(),
                            page_title,
                            page_url,
                            summarize_lang: Some(lang.clone()),
                        },
                    );
                    webview2_hooks::extract_translatable_nodes_async(
                        wv,
                        tab_id,
                        lang,
                        token,
                        self.proxy.clone(),
                    );
                    return Some(IpcReply::Deferred);
                }

                return Some(IpcReply::Immediate(
                    msg.id,
                    true,
                    json!({
                        "ok": false,
                        "message": "",
                        "error": "No active web page to summarize",
                    }),
                ));
            }
            _ => {}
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
        let arg_str = |idx: usize| -> String {
            args.get(idx)
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string()
        };

        match channel {
            // Bootstrap & Window
            "app:get-snapshot" => {
                let mut val = json!(self.snapshot(window));
                if let Some(obj) = val.as_object_mut() {
                    obj.insert("uncleanShutdown".into(), json!(self.unclean_shutdown));
                }
                Ok(val)
            }
            "window:start-drag" => {
                let _ = window.drag_window();
                Ok(Value::Null)
            }
            "window:minimize" => {
                window.set_minimized(true);
                Ok(Value::Null)
            }
            "window:maximize-toggle" | "window:maximize" => {
                let was_maximized = window.is_maximized();
                window.set_maximized(!was_maximized);
                if was_maximized {
                    clamp_window_to_monitor(window, true);
                }
                self.layout_webviews(window);
                let st = self.window_state(window);
                self.emit("event:window-state-updated", json!(st));
                Ok(json!(st))
            }
            "window:close" => {
                let _ = self.proxy.send_event(UserEvent::RequestExit);
                Ok(Value::Null)
            }
            "window:fullscreen-toggle" | "window:toggle-fullscreen" => {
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
                Ok(json!(st))
            }
            "window:set-insets" => {
                if let Some(v) = args.first() {
                    if let Ok(insets) = serde_json::from_value::<ChromeLayoutInsets>(v.clone()) {
                        self.insets = insets;
                        self.layout_webviews(window);
                    }
                }
                Ok(Value::Null)
            }
            "window:set-overlay-visible" => {
                let next_visible = args.first().and_then(|v| v.as_bool()).unwrap_or(false);
                if self.overlay_visible != next_visible {
                    self.overlay_visible = next_visible;
                    self.layout_webviews(window);
                    if !next_visible {
                        self.focus_active_tab();
                    }
                }
                Ok(Value::Null)
            }
            "window:set-overlay-cutouts" => {
                let payload = args.first().cloned().unwrap_or(json!({}));
                let rects: Vec<webview2_hooks::OverlayCutoutRect> = payload
                    .get("rects")
                    .and_then(|v| serde_json::from_value(v.clone()).ok())
                    .unwrap_or_default();
                let interactive = payload
                    .get("interactive")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let was_interactive = self.overlay_interactive;
                self.overlay_cutouts = rects;
                self.overlay_interactive = interactive;
                self.apply_cutouts_to_visible(window);
                if interactive && !was_interactive {
                    let _ = self.proxy.send_event(UserEvent::FocusChromeUi);
                }
                Ok(Value::Null)
            }

            // Tabs
            "tab:create" => {
                let opts = args.first().cloned().unwrap_or(json!({}));
                let url = opts.get("url").and_then(|v| v.as_str()).map(String::from);
                let ws_id = opts
                    .get("workspaceId")
                    .and_then(|v| v.as_str())
                    .map(String::from);
                let grp_id = opts
                    .get("groupId")
                    .and_then(|v| v.as_str())
                    .map(String::from);
                let activate = opts
                    .get("activate")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);
                let is_pinned = opts
                    .get("isPinned")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let is_private = opts.get("isPrivate").and_then(|v| v.as_bool());
                let parent_tab_id = opts
                    .get("parentTabId")
                    .and_then(|v| v.as_str())
                    .map(String::from);
                Ok(json!(self.create_tab(
                    url,
                    ws_id,
                    grp_id,
                    activate,
                    is_pinned,
                    is_private,
                    parent_tab_id,
                    window
                )))
            }
            "tab:close" => {
                self.close_tab(&arg_str(0), window);
                Ok(Value::Null)
            }
            "tabs:close-to-right" => {
                let id = if let Some(obj) = args.first().and_then(|v| v.as_object()) {
                    obj.get("tabId")
                        .and_then(|v| v.as_str())
                        .map(String::from)
                        .or_else(|| self.active_tab_id.clone())
                        .unwrap_or_default()
                } else {
                    let s = arg_str(0);
                    if s.is_empty() {
                        self.active_tab_id.clone().unwrap_or_default()
                    } else {
                        s
                    }
                };
                let closed = self.close_tabs_to_right(&id, window);
                Ok(json!({ "ok": true, "closedCount": closed }))
            }
            "tab:activate" => {
                self.activate_tab(&arg_str(0), window);
                Ok(Value::Null)
            }
            "tab:reopen-closed" => {
                if let Some(entry) = self.closed_tabs.first().cloned() {
                    self.closed_tabs.remove(0);
                    let tab = self.create_tab(
                        Some(entry.url),
                        Some(entry.workspace_id),
                        entry.group_id,
                        true,
                        entry.is_pinned,
                        Some(false),
                        None,
                        window,
                    );
                    Ok(json!(tab))
                } else {
                    Ok(Value::Null)
                }
            }
            "tab:duplicate" => {
                let id = arg_str(0);
                if let Some(src) = self.tabs.iter().find(|t| t.id == id).cloned() {
                    Ok(json!(self.create_tab(
                        Some(src.url),
                        Some(src.workspace_id),
                        src.group_id,
                        true,
                        false,
                        Some(src.is_private),
                        Some(src.id),
                        window
                    )))
                } else {
                    Ok(Value::Null)
                }
            }
            "tab:pin-toggle" => {
                let id = arg_str(0);
                let updated = self.tabs.iter_mut().find(|t| t.id == id).map(|t| {
                    t.is_pinned = !t.is_pinned;
                    t.clone()
                });
                self.emit_tabs_now();
                self.persist_session();
                Ok(json!(updated))
            }
            "tab:mute-toggle" => {
                let id = arg_str(0);
                let mut muted = false;
                let updated = self.tabs.iter_mut().find(|t| t.id == id).map(|t| {
                    t.is_muted = !t.is_muted;
                    muted = t.is_muted;
                    t.clone()
                });
                if let Some(wv) = self.tab_webviews.get(&id) {
                    webview2_hooks::set_webview_muted(wv, muted);
                }
                self.emit_tabs_now();
                Ok(json!(updated))
            }
            "tab:reorder" | "tabs:reorder" => {
                let from_id = arg_str(0);
                if let Some(from_idx) = self.tabs.iter().position(|t| t.id == from_id) {
                    let target_idx = if let Some(to_id) = args.get(1).and_then(|v| v.as_str()) {
                        self.tabs.iter().position(|t| t.id == to_id)
                    } else {
                        args.get(1).and_then(|v| v.as_u64()).map(|n| n as usize)
                    };
                    if let Some(to_idx) = target_idx {
                        let item = self.tabs.remove(from_idx);
                        let clamped = to_idx.min(self.tabs.len());
                        self.tabs.insert(clamped, item);
                        self.emit_tabs_now();
                        self.persist_session();
                    }
                }
                Ok(Value::Null)
            }
            "tabs:get-closed" => Ok(json!(self.closed_tabs)),
            "tab:pip" => {
                let id = args
                    .first()
                    .and_then(|v| v.as_str())
                    .map(String::from)
                    .or_else(|| self.active_tab_id.clone())
                    .unwrap_or_default();
                if let Some(wv) = self.tab_webviews.get(&id) {
                    webview2_hooks::control_tab_media(wv, "pip");
                    Ok(json!({ "ok": true }))
                } else {
                    Ok(json!({ "ok": false }))
                }
            }
            "tab:translate-restore" => {
                let id = if let Some(obj) = args.first().and_then(|v| v.as_object()) {
                    obj.get("tabId")
                        .and_then(|v| v.as_str())
                        .map(String::from)
                        .or_else(|| self.active_tab_id.clone())
                        .unwrap_or_default()
                } else {
                    args.first()
                        .and_then(|v| v.as_str())
                        .map(String::from)
                        .or_else(|| self.active_tab_id.clone())
                        .unwrap_or_default()
                };
                if let Some(wv) = self.tab_webviews.get(&id) {
                    webview2_hooks::restore_translated_nodes(wv);
                }
                self.emit(
                    "event:translate-state",
                    json!({
                        "tabId": id,
                        "translated": false,
                        "targetLang": "",
                        "count": 0,
                    }),
                );
                Ok(json!({ "ok": true }))
            }
            "tab:context-action" => {
                let obj = args.first().cloned().unwrap_or(json!({}));
                let tab_id = obj
                    .get("tabId")
                    .and_then(|v| v.as_str())
                    .map(String::from)
                    .or_else(|| self.active_tab_id.clone())
                    .unwrap_or_default();
                let action = obj.get("action").and_then(|v| v.as_str()).unwrap_or("");
                let payload = obj
                    .get("payload")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();

                match action {
                    "copy" => {
                        if let Some(wv) = self.tab_webviews.get(&tab_id) {
                            let _ = wv.evaluate_script("document.execCommand('copy')");
                        }
                        if !payload.is_empty() {
                            webview2_hooks::write_text_to_clipboard(&payload);
                        }
                    }
                    "cut" => {
                        if let Some(wv) = self.tab_webviews.get(&tab_id) {
                            let _ = wv.evaluate_script("document.execCommand('cut')");
                        }
                    }
                    "paste" => {
                        if let Some(wv) = self.tab_webviews.get(&tab_id) {
                            let _ = wv.evaluate_script("document.execCommand('paste')");
                        }
                    }
                    "select-all" => {
                        if let Some(wv) = self.tab_webviews.get(&tab_id) {
                            let _ = wv.evaluate_script("document.execCommand('selectAll')");
                        }
                    }
                    "copy-text" => {
                        webview2_hooks::write_text_to_clipboard(&payload);
                    }
                    "inspect" => {
                        if let Some(wv) = self.tab_webviews.get(&tab_id) {
                            webview2_hooks::open_devtools(wv);
                        }
                    }
                    "open-link-tab" => {
                        if !payload.is_empty() {
                            self.open_new_tab_from_link(payload, &tab_id, window);
                        }
                    }
                    "open-link-private" => {
                        if !payload.is_empty() {
                            self.create_tab(
                                Some(payload),
                                Some("ws-private".into()),
                                None,
                                true,
                                false,
                                Some(true),
                                None,
                                window,
                            );
                        }
                    }
                    "open-link-split" => {
                        if !payload.is_empty() {
                            let new_tab = self.create_tab(
                                Some(payload),
                                None,
                                None,
                                false,
                                false,
                                None,
                                Some(tab_id),
                                window,
                            );
                            let left = self.active_tab_id.clone();
                            self.split_view = SplitViewState {
                                enabled: left.is_some(),
                                left_tab_id: left,
                                right_tab_id: Some(new_tab.id),
                                active_pane: "right".into(),
                                ratio: self.split_view.ratio,
                            };
                            self.layout_webviews(window);
                            self.emit("event:split-view-updated", json!(self.split_view));
                        }
                    }
                    "search-selection" if !payload.is_empty() => {
                        self.on_selection_toolbar_action(tab_id, "search".into(), payload, window);
                    }
                    _ => {}
                }
                Ok(json!({ "ok": true }))
            }
            "tab:translate" => {
                let (id, target_lang) =
                    if let Some(obj) = args.first().and_then(|v| v.as_object()) {
                        (
                            obj.get("tabId")
                                .and_then(|v| v.as_str())
                                .map(String::from)
                                .or_else(|| self.active_tab_id.clone())
                                .unwrap_or_default(),
                            obj.get("targetLang")
                                .and_then(|v| v.as_str())
                                .unwrap_or("tr")
                                .to_string(),
                        )
                    } else {
                        (
                            arg_str(0),
                            args.get(1)
                                .and_then(|v| v.as_str())
                                .unwrap_or("tr")
                                .to_string(),
                        )
                    };
                if let Some(tab) = self.tabs.iter().find(|t| t.id == id).cloned() {
                    if !tab.url.starts_with(INTERNAL_PROTOCOL) {
                        let encoded: String =
                            url::form_urlencoded::byte_serialize(tab.url.as_bytes()).collect();
                        let translate_url = format!(
                            "https://translate.google.com/translate?sl=auto&tl={target_lang}&u={encoded}"
                        );
                        self.navigate(&id, &translate_url, window);
                        return Ok(json!(true));
                    }
                }
                Ok(json!(false))
            }
            "tab:navigate" => {
                self.navigate(&arg_str(0), &arg_str(1), window);
                Ok(Value::Null)
            }
            "tab:go-back" => {
                let id = arg_str(0);
                if let Some(wv) = self.tab_webviews.get(&id) {
                    webview2_hooks::go_back(wv);
                }
                if !self.overlay_visible && self.active_tab_id.as_deref() == Some(id.as_str()) {
                    self.focus_active_tab();
                }
                Ok(Value::Null)
            }
            "tab:go-forward" => {
                let id = arg_str(0);
                if let Some(wv) = self.tab_webviews.get(&id) {
                    webview2_hooks::go_forward(wv);
                }
                if !self.overlay_visible && self.active_tab_id.as_deref() == Some(id.as_str()) {
                    self.focus_active_tab();
                }
                Ok(Value::Null)
            }
            "tab:reload" => {
                let id = arg_str(0);
                let ignore_cache = args.get(1).and_then(|v| v.as_bool()).unwrap_or(false);
                if let Some(wv) = self.tab_webviews.get(&id) {
                    webview2_hooks::reload(wv, ignore_cache);
                } else {
                    self.wake_tab(&id, window);
                }
                if !self.overlay_visible && self.active_tab_id.as_deref() == Some(id.as_str()) {
                    self.focus_active_tab();
                }
                Ok(Value::Null)
            }
            "tab:stop" => {
                if let Some(wv) = self.tab_webviews.get(&arg_str(0)) {
                    webview2_hooks::stop(wv);
                }
                Ok(Value::Null)
            }
            "tab:set-zoom" => {
                let id = arg_str(0);
                let factor = args
                    .get(1)
                    .and_then(|v| v.as_f64())
                    .unwrap_or(1.0)
                    .clamp(0.25, 3.0);
                if let Some(t) = self.tabs.iter_mut().find(|t| t.id == id) {
                    t.zoom_factor = factor;
                }
                if let Some(wv) = self.tab_webviews.get(&id) {
                    webview2_hooks::set_zoom_factor(wv, factor);
                }
                self.emit_tabs_now();
                self.persist_session();
                Ok(json!(factor))
            }
            "tab:hibernate" => Ok(json!(self.hibernate_tab(&arg_str(0), window))),
            "tab:wake" => Ok(json!(self.wake_tab(&arg_str(0), window))),
            "tab:hibernate-inactive" => {
                let ids = self.hibernation.find_all_inactive_tabs(
                    &self.tabs,
                    self.active_tab_id.as_deref(),
                    &self.split_view,
                );
                let mut count = 0usize;
                for id in ids {
                    if self.hibernate_tab(&id, window) {
                        count += 1;
                    }
                }
                Ok(json!(count))
            }
            "tab:find-in-page" => {
                let id = arg_str(0);
                let text = arg_str(1);
                let opts = args.get(2).cloned().unwrap_or(json!({}));
                let forward = opts
                    .get("forward")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);
                let match_case = opts
                    .get("matchCase")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let find_next = opts
                    .get("findNext")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                if let Some(wv) = self.tab_webviews.get(&id) {
                    webview2_hooks::find_in_page(
                        wv,
                        id,
                        &text,
                        forward,
                        match_case,
                        find_next,
                        self.proxy.clone(),
                    );
                }
                Ok(Value::Null)
            }
            "tab:stop-find" => {
                if let Some(wv) = self.tab_webviews.get(&arg_str(0)) {
                    webview2_hooks::stop_find(wv);
                }
                Ok(Value::Null)
            }
            "tab:toggle-devtools" => {
                if let Some(wv) = self.tab_webviews.get(&arg_str(0)) {
                    webview2_hooks::open_devtools(wv);
                }
                Ok(Value::Null)
            }
            "tab:print" => {
                if let Some(wv) = self.tab_webviews.get(&arg_str(0)) {
                    let _ = wv.evaluate_script("window.print()");
                }
                Ok(Value::Null)
            }
            "tab:view-source" => {
                let id = arg_str(0);
                if let Some(tab) = self.tabs.iter().find(|t| t.id == id).cloned() {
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
                Ok(Value::Null)
            }
            "tab:set-group" => {
                let id = arg_str(0);
                let grp = args.get(1).and_then(|v| v.as_str()).map(String::from);
                if let Some(t) = self.tabs.iter_mut().find(|t| t.id == id) {
                    t.group_id = grp;
                    self.emit_tabs_now();
                    self.persist_session();
                }
                Ok(Value::Null)
            }
            "tab:move-to-workspace" | "tab:reopen-in-workspace" => {
                let (id, ws_id) = if let Some(obj) = args.first().and_then(|v| v.as_object()) {
                    (
                        obj.get("tabId")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string(),
                        obj.get("workspaceId")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string(),
                    )
                } else {
                    (arg_str(0), arg_str(1))
                };
                self.move_tab_to_workspace_container(&id, &ws_id, window);
                Ok(Value::Null)
            }

            // Tab Groups
            "group:create" => {
                let grp = TabGroup {
                    id: Uuid::new_v4().to_string(),
                    name: arg_str(0),
                    color: arg_str(1),
                    collapsed: false,
                    workspace_id: args
                        .get(2)
                        .and_then(|v| v.as_str())
                        .map(String::from)
                        .unwrap_or_else(|| self.active_workspace_id.clone()),
                };
                self.tab_groups.push(grp.clone());
                self.storage.save_tab_groups(self.tab_groups.clone());
                self.emit("event:groups-updated", json!(self.tab_groups));
                Ok(json!(grp))
            }
            "group:update" => {
                let id = arg_str(0);
                let patch = args.get(1).cloned().unwrap_or(json!({}));
                let updated = self.tab_groups.iter_mut().find(|g| g.id == id).map(|g| {
                    if let Some(n) = patch.get("name").and_then(|v| v.as_str()) {
                        g.name = n.into();
                    }
                    if let Some(c) = patch.get("color").and_then(|v| v.as_str()) {
                        g.color = c.into();
                    }
                    if let Some(col) = patch.get("collapsed").and_then(|v| v.as_bool()) {
                        g.collapsed = col;
                    }
                    g.clone()
                });
                self.storage.save_tab_groups(self.tab_groups.clone());
                self.emit("event:groups-updated", json!(self.tab_groups));
                Ok(json!(updated))
            }
            "group:delete" => {
                let id = arg_str(0);
                self.tab_groups.retain(|g| g.id != id);
                for t in &mut self.tabs {
                    if t.group_id.as_deref() == Some(id.as_str()) {
                        t.group_id = None;
                    }
                }
                self.storage.save_tab_groups(self.tab_groups.clone());
                self.emit("event:groups-updated", json!(self.tab_groups));
                self.emit_tabs_now();
                Ok(Value::Null)
            }

            // Workspaces / Multi-Account Containers
            "workspace:create" => {
                let id = format!("ws-{}", &Uuid::new_v4().to_string()[..8]);
                let is_private = args.get(3).and_then(|v| v.as_bool()).unwrap_or(false);
                let strict_isolation = if is_private {
                    false
                } else {
                    args.get(4).and_then(|v| v.as_bool()).unwrap_or(false)
                };
                let ws = Workspace {
                    id: id.clone(),
                    name: arg_str(0),
                    icon: arg_str(1),
                    color: arg_str(2),
                    partition: if is_private {
                        format!("private:{id}")
                    } else {
                        format!("persist:{id}")
                    },
                    is_private,
                    strict_isolation,
                };
                self.workspaces.push(ws.clone());
                self.storage.save_workspaces(self.workspaces.clone());
                self.emit(
                    "event:workspaces-updated",
                    json!({ "workspaces": self.workspaces, "activeWorkspaceId": self.active_workspace_id }),
                );
                Ok(json!(ws))
            }
            "workspace:update" => {
                let (id, patch) = if let Some(obj) = args.first().and_then(|v| v.as_object()) {
                    let wid = obj
                        .get("id")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    (wid, Value::Object(obj.clone()))
                } else {
                    (arg_str(0), args.get(1).cloned().unwrap_or(json!({})))
                };
                let updated = self.workspaces.iter_mut().find(|w| w.id == id).map(|w| {
                    if let Some(n) = patch.get("name").and_then(|v| v.as_str()) {
                        if !n.trim().is_empty() {
                            w.name = n.trim().to_string();
                        }
                    }
                    if let Some(i) = patch.get("icon").and_then(|v| v.as_str()) {
                        if !i.trim().is_empty() {
                            w.icon = i.trim().to_string();
                        }
                    }
                    if let Some(c) = patch.get("color").and_then(|v| v.as_str()) {
                        if !c.trim().is_empty() {
                            w.color = c.trim().to_string();
                        }
                    }
                    if !w.is_private {
                        if let Some(strict) = patch.get("strictIsolation").and_then(|v| v.as_bool()) {
                            w.strict_isolation = strict;
                        }
                    }
                    w.clone()
                });
                if updated.is_some() {
                    self.storage.save_workspaces(self.workspaces.clone());
                    self.emit(
                        "event:workspaces-updated",
                        json!({ "workspaces": self.workspaces, "activeWorkspaceId": self.active_workspace_id }),
                    );
                    self.persist_session();
                }
                Ok(json!(updated))
            }
            "workspace:switch" => {
                let ws_id = arg_str(0);
                if self.workspaces.iter().any(|w| w.id == ws_id) {
                    self.active_workspace_id = ws_id.clone();
                    if let Some(tab_id) = self
                        .tabs
                        .iter()
                        .find(|t| t.workspace_id == ws_id)
                        .map(|t| t.id.clone())
                    {
                        self.activate_tab(&tab_id, window);
                    } else {
                        self.create_tab(None, Some(ws_id), None, true, false, None, None, window);
                    }
                    self.emit(
                        "event:workspaces-updated",
                        json!({ "workspaces": self.workspaces, "activeWorkspaceId": self.active_workspace_id }),
                    );
                }
                Ok(Value::Null)
            }
            "workspace:delete" => {
                let ws_id = arg_str(0);
                if self.workspaces.len() > 1 {
                    let removed_partition = self
                        .workspaces
                        .iter()
                        .find(|w| w.id == ws_id)
                        .map(|w| w.partition.clone());

                    let doomed_ids: Vec<String> = self
                        .tabs
                        .iter()
                        .filter(|t| t.workspace_id == ws_id)
                        .map(|t| t.id.clone())
                        .collect();
                    let active_doomed = self
                        .active_tab_id
                        .as_ref()
                        .map(|a| doomed_ids.contains(a))
                        .unwrap_or(false);

                    for tid in &doomed_ids {
                        self.remove_tab_webview(tid);
                    }
                    if self.split_view.enabled
                        && (self
                            .split_view
                            .left_tab_id
                            .as_ref()
                            .map(|id| doomed_ids.contains(id))
                            .unwrap_or(false)
                            || self
                                .split_view
                                .right_tab_id
                                .as_ref()
                                .map(|id| doomed_ids.contains(id))
                                .unwrap_or(false))
                    {
                        self.split_view.enabled = false;
                        self.split_view.left_tab_id = None;
                        self.split_view.right_tab_id = None;
                        self.emit("event:split-view-updated", json!(self.split_view));
                    }

                    self.workspaces.retain(|w| w.id != ws_id);
                    self.tabs.retain(|t| t.workspace_id != ws_id);
                    self.tab_groups.retain(|g| g.workspace_id != ws_id);
                    if let Some(part) = removed_partition {
                        self.workspace_contexts.remove(&part);
                    }
                    self.wipe_private_context_if_empty();
                    self.storage.save_workspaces(self.workspaces.clone());
                    self.storage.save_tab_groups(self.tab_groups.clone());

                    if self.active_workspace_id == ws_id {
                        self.active_workspace_id = self.workspaces[0].id.clone();
                    }
                    if active_doomed {
                        if let Some(next_id) = self
                            .tabs
                            .iter()
                            .find(|t| t.workspace_id == self.active_workspace_id)
                            .or_else(|| self.tabs.first())
                            .map(|t| t.id.clone())
                        {
                            self.activate_tab(&next_id, window);
                        } else {
                            self.create_tab(
                                None,
                                Some(self.active_workspace_id.clone()),
                                None,
                                true,
                                false,
                                None,
                                None,
                                window,
                            );
                        }
                    } else {
                        self.layout_webviews(window);
                        self.emit_tabs_now();
                        self.persist_session();
                    }

                    self.emit("event:groups-updated", json!(self.tab_groups));
                    self.emit(
                        "event:workspaces-updated",
                        json!({ "workspaces": self.workspaces, "activeWorkspaceId": self.active_workspace_id }),
                    );
                }
                Ok(Value::Null)
            }

            // Split View
            "split:enable" => {
                let left = args
                    .first()
                    .and_then(|v| v.as_str())
                    .map(String::from)
                    .or_else(|| self.active_tab_id.clone());
                let right = args
                    .get(1)
                    .and_then(|v| v.as_str())
                    .map(String::from)
                    .or_else(|| {
                        self.tabs
                            .iter()
                            .find(|t| Some(t.id.as_str()) != left.as_deref())
                            .map(|t| t.id.clone())
                    });
                let right = match right {
                    Some(r) => Some(r),
                    None => Some(
                        self.create_tab(None, None, None, false, false, None, None, window)
                            .id,
                    ),
                };
                self.split_view = SplitViewState {
                    enabled: left.is_some() && right.is_some(),
                    left_tab_id: left,
                    right_tab_id: right,
                    active_pane: "left".into(),
                    ratio: self.split_view.ratio,
                };
                self.layout_webviews(window);
                self.emit("event:split-view-updated", json!(self.split_view));
                Ok(json!(self.split_view))
            }
            "split:disable" => {
                self.split_view.enabled = false;
                self.split_view.left_tab_id = None;
                self.split_view.right_tab_id = None;
                self.layout_webviews(window);
                self.emit("event:split-view-updated", json!(self.split_view));
                Ok(json!(self.split_view))
            }
            "split:set-ratio" => {
                let r = args.first().and_then(|v| v.as_f64()).unwrap_or(0.5);
                self.split_view.ratio = r.clamp(0.2, 0.8);
                self.layout_webviews(window);
                self.emit("event:split-view-updated", json!(self.split_view));
                Ok(json!(self.split_view))
            }
            "split:swap" => {
                std::mem::swap(
                    &mut self.split_view.left_tab_id,
                    &mut self.split_view.right_tab_id,
                );
                self.layout_webviews(window);
                self.emit("event:split-view-updated", json!(self.split_view));
                Ok(json!(self.split_view))
            }
            "split:set-active-pane" => {
                let pane = arg_str(0);
                self.split_view.active_pane = if pane == "right" { "right" } else { "left" }.into();
                self.emit("event:split-view-updated", json!(self.split_view));
                Ok(json!(self.split_view))
            }

            // Omnibox
            "omnibox:suggest" => {
                let q = arg_str(0);
                let settings = self.storage.settings();
                let bookmarks = self.storage.list_bookmarks();
                let history = self.storage.all_history();
                let active_ws = self
                    .workspaces
                    .iter()
                    .find(|w| w.id == self.active_workspace_id);
                let active_is_private = self
                    .active_tab_id
                    .as_deref()
                    .and_then(|id| self.tabs.iter().find(|t| t.id == id))
                    .map(|t| t.is_private)
                    .unwrap_or_else(|| active_ws.map(|w| w.is_private).unwrap_or(false));
                let isolated_workspace_ids: HashSet<String> = self
                    .workspaces
                    .iter()
                    .filter(|w| w.strict_isolation || w.is_private)
                    .map(|w| w.id.clone())
                    .collect();
                let ws_ctx = OmniboxWorkspaceContext {
                    active_workspace_id: Some(self.active_workspace_id.as_str()),
                    strict_isolation: active_ws
                        .map(|w| w.strict_isolation || w.is_private)
                        .unwrap_or(false),
                    isolated_workspace_ids,
                };
                let out = build_omnibox_suggestions_with_workspace(
                    &q,
                    &settings.default_search_engine_id,
                    &settings.custom_search_engines,
                    &self.tabs,
                    &bookmarks,
                    history,
                    !active_is_private,
                    &ws_ctx,
                );
                Ok(json!(out))
            }

            // Bookmarks
            "bookmarks:list" => Ok(json!(self.storage.list_bookmarks())),
            "bookmarks:add" => {
                let obj = args.first().cloned().unwrap_or(json!({}));
                let title = obj
                    .get("title")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let url = obj
                    .get("url")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let folder = obj
                    .get("folder")
                    .and_then(|v| v.as_str())
                    .unwrap_or("Bookmarks Bar")
                    .to_string();
                let favicon = obj
                    .get("favicon")
                    .and_then(|v| v.as_str())
                    .map(String::from);
                Ok(json!(self.storage.add_bookmark(title, url, folder, favicon)))
            }
            "bookmarks:remove" => Ok(json!(self.storage.remove_bookmark(&arg_str(0)))),
            "bookmarks:update" => {
                let id = arg_str(0);
                let patch = args.get(1).cloned().unwrap_or(json!({}));
                Ok(json!(self.storage.update_bookmark(
                    &id,
                    patch.get("title").and_then(|v| v.as_str()).map(String::from),
                    patch.get("url").and_then(|v| v.as_str()).map(String::from),
                    patch
                        .get("folder")
                        .and_then(|v| v.as_str())
                        .map(String::from),
                )))
            }
            "bookmarks:is-bookmarked" => Ok(json!(self.storage.is_bookmarked(&arg_str(0)))),
            "bookmarks:export-html" => Ok(json!(self.storage.export_bookmarks_html())),
            "bookmarks:import-html" => Ok(json!(self.storage.import_bookmarks_html(&arg_str(0)))),

            // History
            "history:query" => {
                let q = arg_str(0);
                let limit = args.get(1).and_then(|v| v.as_u64()).unwrap_or(100) as usize;
                let requested_ws = args
                    .get(2)
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && *s != "all");
                let active_ws = self
                    .workspaces
                    .iter()
                    .find(|w| w.id == self.active_workspace_id);
                if active_ws.map(|w| w.is_private).unwrap_or(false) {
                    return Ok(json!(Vec::<HistoryEntry>::new()));
                }
                let isolated_workspace_ids: HashSet<String> = self
                    .workspaces
                    .iter()
                    .filter(|w| w.strict_isolation || w.is_private)
                    .map(|w| w.id.clone())
                    .collect();
                let effective_ws = if active_ws.map(|w| w.strict_isolation).unwrap_or(false) {
                    Some(self.active_workspace_id.as_str())
                } else if let Some(req) = requested_ws {
                    if isolated_workspace_ids.contains(req) && req != self.active_workspace_id {
                        None
                    } else {
                        Some(req)
                    }
                } else {
                    None
                };
                Ok(json!(self.storage.query_history_for_workspace(
                    &q,
                    limit,
                    effective_ws,
                    &isolated_workspace_ids,
                )))
            }
            "history:delete" => Ok(json!(self.storage.delete_history(&arg_str(0)))),
            "history:clear" => {
                let range = args.first().and_then(|v| v.as_str()).unwrap_or("all");
                let workspace_id = args
                    .get(1)
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && *s != "all");
                self.storage.clear_history_for_workspace(range, workspace_id);
                Ok(Value::Null)
            }

            // Downloads (Safe Win32 ShellExecuteW + SHOpenFolderAndSelectItems)
            "downloads:list" => Ok(json!(self.downloads)),
            "downloads:pause" => {
                let id = arg_str(0);
                let ok = webview2_hooks::pause_download(&id);
                if ok {
                    if let Some(d) = self.downloads.iter_mut().find(|d| d.id == id) {
                        d.state = "paused".into();
                        d.speed_bytes_per_sec = 0;
                    }
                    self.emit("event:downloads-updated", json!(self.downloads));
                }
                Ok(json!(ok))
            }
            "downloads:resume" => {
                let id = arg_str(0);
                let ok = webview2_hooks::resume_download(&id);
                if ok {
                    if let Some(d) = self.downloads.iter_mut().find(|d| d.id == id) {
                        d.state = "progressing".into();
                    }
                    self.emit("event:downloads-updated", json!(self.downloads));
                }
                Ok(json!(ok))
            }
            "downloads:cancel" => {
                let id = arg_str(0);
                let ok = webview2_hooks::cancel_download(&id);
                if ok {
                    if let Some(d) = self.downloads.iter_mut().find(|d| d.id == id) {
                        d.state = "cancelled".into();
                        d.speed_bytes_per_sec = 0;
                    }
                    self.emit("event:downloads-updated", json!(self.downloads));
                }
                Ok(json!(ok))
            }
            "downloads:open" => {
                let id = arg_str(0);
                if let Some(d) = self.downloads.iter().find(|d| d.id == id) {
                    Ok(json!(
                        limiter::open_file_safely(Path::new(&d.save_path)).is_ok()
                    ))
                } else {
                    Ok(json!(false))
                }
            }
            "downloads:show-in-folder" => {
                let id = arg_str(0);
                if let Some(d) = self.downloads.iter().find(|d| d.id == id) {
                    Ok(json!(
                        limiter::reveal_in_explorer(Path::new(&d.save_path)).is_ok()
                    ))
                } else {
                    Ok(json!(false))
                }
            }
            "downloads:clear-completed" => {
                self.downloads
                    .retain(|d| d.state == "progressing" || d.state == "paused");
                self.storage.clear_completed_downloads();
                self.emit("event:downloads-updated", json!(self.downloads));
                Ok(Value::Null)
            }

            // Settings, Eco Performance & Opera GX+ Resource Limiters
            "settings:get" => Ok(json!(self.storage.settings())),
            "settings:update" => {
                let prev = self.storage.settings();
                let mut current = serde_json::to_value(&prev).unwrap_or(json!({}));
                merge_json_object_patch(&mut current, args.first(), "BrowserSettings")?;
                let mut next = serde_json::from_value::<BrowserSettings>(current)
                    .map_err(|e| format!("Invalid BrowserSettings payload: {e}"))?;
                next.resource_limiter = next.resource_limiter.clamped();
                self.hibernation.update_policy(next.eco.clone());
                self.block_heavy_media
                    .store(next.eco.block_heavy_media, Ordering::Relaxed);
                if let Ok(mut sh) = self.shield.lock() {
                    sh.update_config(next.shield.clone());
                }
                self.refresh_all_tab_shields();
                self.cpu_limiter.set_limit(
                    next.resource_limiter.cpu_limit_enabled,
                    next.resource_limiter.cpu_limit_percent,
                );
                self.apply_network_limiter_all(&next.resource_limiter);
                self.apply_memory_target_all();
                if next.user_agent_preset != prev.user_agent_preset {
                    for wv in self.tab_webviews.values() {
                        webview2_hooks::apply_user_agent_preset(wv, &next.user_agent_preset);
                    }
                }
                let saved = self.storage.update_settings(next);
                self.sync_download_settings();
                self.emit("event:settings-updated", json!(saved));
                Ok(json!(saved))
            }
            "perf:get-metrics" => {
                self.request_background_metrics(window);
                Ok(json!(self.latest_metrics))
            }
            "perf:set-eco-mode" => {
                let mode: EcoMode = args
                    .first()
                    .and_then(|v| serde_json::from_value(v.clone()).ok())
                    .unwrap_or(EcoMode::Eco);
                let policy = self.hibernation.set_eco_mode(mode);
                self.block_heavy_media
                    .store(policy.block_heavy_media, Ordering::Relaxed);
                let mut s = self.storage.settings();
                s.eco = policy.clone();
                let saved = self.storage.update_settings(s);
                self.emit("event:settings-updated", json!(saved));
                self.apply_memory_target_all();
                self.layout_webviews(window);
                self.sweep_delayed_suspends();
                Ok(json!(policy))
            }
            "perf:update-eco-policy" => {
                let mut cur = serde_json::to_value(self.hibernation.policy()).unwrap_or(json!({}));
                merge_json_object_patch(&mut cur, args.first(), "EcoPolicy")?;
                let next = serde_json::from_value::<EcoPolicy>(cur)
                    .map_err(|e| format!("Invalid EcoPolicy payload: {e}"))?;
                let policy = self.hibernation.update_policy(next);
                self.block_heavy_media
                    .store(policy.block_heavy_media, Ordering::Relaxed);
                let mut s = self.storage.settings();
                s.eco = policy.clone();
                let saved = self.storage.update_settings(s);
                self.emit("event:settings-updated", json!(saved));
                self.apply_memory_target_all();
                Ok(json!(policy))
            }
            "perf:update-limiter" => {
                let current_lim = self.storage.settings().resource_limiter;
                let next = parse_limiter_update(&current_lim, args.first())?;
                self.cpu_limiter
                    .set_limit(next.cpu_limit_enabled, next.cpu_limit_percent);
                self.apply_network_limiter_all(&next);
                if next.ram_limit_enabled && self.latest_metrics.total_memory_mb > next.ram_limit_mb
                {
                    self.enforce_ram_limit(
                        self.latest_metrics.total_memory_mb,
                        next.ram_limit_mb,
                        next.ram_hard_limit,
                        window,
                    );
                }
                let mut s = self.storage.settings();
                s.resource_limiter = next.clone();
                let saved = self.storage.update_settings(s);
                self.emit("event:settings-updated", json!(saved));
                Ok(json!(next))
            }
            "perf:trim-memory" => {
                let visible = self.visible_tab_ids();
                for (tid, wv) in &self.tab_webviews {
                    if !visible.contains(tid) {
                        let _ = webview2_hooks::set_memory_usage_target_low(wv, true);
                        let entry = self
                            .tab_visual_state
                            .entry(tid.clone())
                            .or_insert(WebViewVisualState {
                                visible: false,
                                low_memory: true,
                            });
                        entry.low_memory = true;
                    }
                }
                let trimmed_count = limiter::trim_process_memory(&self.tracked_pids);
                self.request_background_metrics(window);
                Ok(json!({
                    "ok": true,
                    "trimmedProcesses": trimmed_count,
                    "freedMB": (trimmed_count as u64) * 14,
                }))
            }
            "perf:kill-tab" => Ok(json!(self.kill_tab_process(&arg_str(0), window))),

            // Security, Shield & Real Permissions
            "security:get-shield-config" => {
                let cfg = self
                    .shield
                    .lock()
                    .map(|s| s.config().clone())
                    .unwrap_or_default();
                Ok(json!(cfg))
            }
            "security:update-shield-config" => {
                let current_cfg = self
                    .shield
                    .lock()
                    .map(|s| s.config().clone())
                    .map_err(|_| "Shield lock poisoned".to_string())?;
                let next = parse_shield_config_update(&current_cfg, args.first())?;
                let applied = self
                    .shield
                    .lock()
                    .map(|mut s| s.update_config(next.clone()))
                    .unwrap_or(next);
                self.refresh_all_tab_shields();
                let mut settings = self.storage.settings();
                settings.shield = applied.clone();
                let saved = self.storage.update_settings(settings);
                self.emit("event:settings-updated", json!(saved));
                Ok(json!(applied))
            }
            "security:set-site-override" => {
                let host = arg_str(0);
                let override_arg = args.get(1);
                let applied_cfg = if let Ok(mut sh) = self.shield.lock() {
                    if override_arg.is_none() || override_arg == Some(&Value::Null) {
                        sh.remove_site_override(&host);
                    } else if let Some(val) = override_arg {
                        let base = sh
                            .config()
                            .site_overrides
                            .get(&host)
                            .cloned()
                            .unwrap_or_else(|| SiteShieldOverride::for_host(&host));
                        let mut merged = serde_json::to_value(base).unwrap_or(json!({}));
                        if let (Some(dst), Some(src)) = (merged.as_object_mut(), val.as_object()) {
                            for (k, v) in src {
                                dst.insert(k.clone(), v.clone());
                            }
                            dst.insert("host".into(), json!(host));
                        }
                        if let Ok(ov) = serde_json::from_value::<SiteShieldOverride>(merged) {
                            sh.set_site_override(ov);
                        }
                    }
                    sh.config().clone()
                } else {
                    self.storage.settings().shield
                };
                self.refresh_all_tab_shields();
                let mut settings = self.storage.settings();
                settings.shield = applied_cfg.clone();
                let saved = self.storage.update_settings(settings);
                self.emit("event:settings-updated", json!(saved));
                Ok(json!(applied_cfg))
            }
            "security:toggle-whitelist" => {
                let origin = arg_str(0);
                let (added, cfg) = if let Ok(mut sh) = self.shield.lock() {
                    let added = sh.toggle_whitelist(&origin);
                    (added, sh.config().clone())
                } else {
                    (false, self.storage.settings().shield)
                };
                self.refresh_all_tab_shields();
                let mut settings = self.storage.settings();
                settings.shield = cfg;
                let saved = self.storage.update_settings(settings);
                self.emit("event:settings-updated", json!(saved));
                Ok(json!(added))
            }
            "security:get-shield-stats" => {
                let stats = self.shield.lock().map(|s| s.stats()).unwrap_or_default();
                Ok(json!(stats))
            }
            "shield:get-filter-lists" => {
                let (total_rules, lists) = self
                    .shield
                    .lock()
                    .map(|s| s.filter_lists_status())
                    .unwrap_or_else(|_| (0, Vec::new()));
                Ok(json!({ "totalRules": total_rules, "lists": lists }))
            }
            "security:reset-shield-stats" => {
                if let Ok(mut sh) = self.shield.lock() {
                    sh.reset_stats();
                }
                self.emit_shield_stats_now();
                Ok(Value::Null)
            }
            "security:get-site-info" => {
                let url = arg_str(0);
                let tab_id = args.get(1).and_then(|v| v.as_str());
                Ok(json!(self.site_security_with_permissions(&url, tab_id)))
            }
            "security:get-permissions" => {
                let origin = args.first().and_then(|v| v.as_str());
                let list: Vec<SitePermissionRecord> = self
                    .storage
                    .list_permissions(origin)
                    .into_iter()
                    .map(|p| SitePermissionRecord {
                        origin: p.origin,
                        permission: p.permission,
                        decision: p.setting,
                        updated_at: p.updated_at,
                    })
                    .collect();
                Ok(json!(list))
            }
            "security:set-permission" => {
                let origin = arg_str(0);
                let permission = arg_str(1);
                let decision = arg_str(2);
                if !origin.is_empty() && !permission.is_empty() && !decision.is_empty() {
                    self.storage
                        .set_permission(origin.clone(), permission.clone(), decision.clone());
                    if let Ok(mut map) = self.permissions_map.lock() {
                        map.insert((origin, permission), decision);
                    }
                }
                Ok(Value::Null)
            }
            "security:clear-permissions" => {
                let origin = args.first().and_then(|v| v.as_str());
                self.storage.clear_permissions(origin);
                if let Ok(mut map) = self.permissions_map.lock() {
                    match origin {
                        Some(orig) if !orig.is_empty() => map.retain(|(o, _), _| o != orig),
                        _ => map.clear(),
                    }
                }
                Ok(Value::Null)
            }
            "security:clear-browsing-data" | "privacy:clear-browsing-data" => {
                let opts = args
                    .first()
                    .and_then(|v| serde_json::from_value::<ClearBrowsingDataOptions>(v.clone()).ok())
                    .unwrap_or_default();

                if opts.history {
                    self.storage.clear_history_since(opts.range_ms);
                }
                if opts.closed_tabs {
                    self.closed_tabs.clear();
                }
                if opts.downloads {
                    self.downloads
                        .retain(|d| d.state == "progressing" || d.state == "paused");
                    self.storage.clear_completed_downloads();
                    self.emit("event:downloads-updated", json!(self.downloads));
                }
                if opts.cookies || opts.cache || opts.local_storage {
                    let mut cleared_partitions: HashSet<String> = HashSet::new();
                    for tab in &self.tabs {
                        let Some(wv) = self.tab_webviews.get(&tab.id) else {
                            continue;
                        };
                        let part = if tab.is_private {
                            "private:ephemeral".to_string()
                        } else {
                            self.workspace_partition(&tab.workspace_id)
                        };
                        if cleared_partitions.insert(part) {
                            webview2_hooks::clear_webview2_browsing_data_granular(
                                wv,
                                opts.cookies,
                                opts.cache,
                                opts.local_storage,
                                opts.range_ms,
                            );
                        }
                    }
                }
                Ok(json!(true))
            }
            "security:panic-burn" => {
                self.vault.lock();
                self.storage.clear_history_since(None);
                self.closed_tabs.clear();
                self.downloads.clear();
                self.storage.save_downloads(Vec::new());

                let mut cleared_partitions: HashSet<String> = HashSet::new();
                for tab in &self.tabs {
                    let Some(wv) = self.tab_webviews.get(&tab.id) else {
                        continue;
                    };
                    let part = self.workspace_partition(&tab.workspace_id);
                    if cleared_partitions.insert(part) {
                        webview2_hooks::clear_webview2_browsing_data(wv);
                    }
                }

                let priv_ids: Vec<String> = self
                    .tabs
                    .iter()
                    .filter(|t| t.is_private)
                    .map(|t| t.id.clone())
                    .collect();
                for pid in &priv_ids {
                    self.remove_tab_webview(pid);
                }
                self.tabs.retain(|t| !t.is_private);
                self.wipe_private_context_if_empty();

                if self.tabs.is_empty() {
                    self.active_workspace_id = self
                        .workspaces
                        .iter()
                        .find(|w| !w.is_private)
                        .map(|w| w.id.clone())
                        .unwrap_or_else(|| "ws-default".into());
                    self.create_tab(
                        None,
                        Some(self.active_workspace_id.clone()),
                        None,
                        true,
                        false,
                        Some(false),
                        None,
                        window,
                    );
                } else if self
                    .active_tab_id
                    .as_ref()
                    .map(|id| priv_ids.contains(id))
                    .unwrap_or(true)
                {
                    let next = self.tabs[0].id.clone();
                    self.activate_tab(&next, window);
                } else {
                    self.layout_webviews(window);
                    self.emit_tabs_now();
                }
                self.emit("event:downloads-updated", json!(self.downloads));
                Ok(json!({ "ok": true }))
            }

            // Reading List
            "reading-list:list" => Ok(json!(self.storage.list_reading_list())),
            "reading-list:add" => {
                let obj = args.first().cloned().unwrap_or(json!({}));
                let url = obj
                    .get("url")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let title = obj
                    .get("title")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let favicon = obj
                    .get("favicon")
                    .and_then(|v| v.as_str())
                    .map(String::from);
                Ok(json!(
                    self.storage.add_reading_list_item(url, title, favicon)
                ))
            }
            "reading-list:toggle-read" => {
                Ok(json!(self.storage.toggle_reading_list_item(&arg_str(0))))
            }
            "reading-list:delete" => Ok(json!(self.storage.delete_reading_list_item(&arg_str(0)))),

            // Quick Notes
            "notes:get" => Ok(json!(self.storage.get_notes())),
            "notes:save" => {
                self.storage.save_notes(arg_str(0));
                Ok(json!(true))
            }

            // Site Boosts (Full SiteBoostConfig persistence + live CSS compilation)
            "tab:apply-boost" => {
                let (id, css) = if let Some(obj) = args.first().and_then(|v| v.as_object()) {
                    (
                        obj.get("tabId")
                            .and_then(|v| v.as_str())
                            .map(String::from)
                            .or_else(|| self.active_tab_id.clone())
                            .unwrap_or_default(),
                        obj.get("css")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string(),
                    )
                } else {
                    (arg_str(0), arg_str(1))
                };
                if let Some(wv) = self.tab_webviews.get(&id) {
                    webview2_hooks::apply_site_boost_css(wv, &css);
                }
                if let Some(tab) = self.tabs.iter().find(|t| t.id == id) {
                    if let Ok(parsed) = url::Url::parse(&tab.url) {
                        let origin = parsed.origin().ascii_serialization();
                        if let Ok(mut map) = self.boost_css_map.lock() {
                            if css.trim().is_empty() {
                                map.remove(&origin);
                            } else {
                                map.insert(origin, css);
                            }
                        }
                    }
                }
                Ok(json!(true))
            }
            "boosts:list" => Ok(json!(self.storage.list_boost_configs())),
            "boosts:save" => {
                let (origin, config_val) =
                    if let Some(obj) = args.first().and_then(|v| v.as_object()) {
                        (
                            obj.get("origin")
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .to_string(),
                            obj.get("config").cloned().unwrap_or(json!({})),
                        )
                    } else {
                        (arg_str(0), args.get(1).cloned().unwrap_or(json!({})))
                    };
                if !origin.is_empty() {
                    let cfg = parse_site_boost_payload(&origin, &config_val)?;
                    let effective_css = cfg
                        .css
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty() && cfg.enabled)
                        .map(String::from)
                        .unwrap_or_else(|| compile_boost_css(&cfg, Some(&config_val)));

                    if let Ok(mut map) = self.boost_css_map.lock() {
                        if effective_css.trim().is_empty() {
                            map.remove(&origin);
                        } else {
                            map.insert(origin.clone(), effective_css.clone());
                        }
                    }
                    for tab in &self.tabs {
                        if let Ok(parsed) = url::Url::parse(&tab.url) {
                            if parsed.origin().ascii_serialization() == origin {
                                if let Some(wv) = self.tab_webviews.get(&tab.id) {
                                    webview2_hooks::apply_site_boost_css(wv, &effective_css);
                                }
                            }
                        }
                    }
                    let all = self.storage.save_boost_config(origin, cfg);
                    Ok(json!(all))
                } else {
                    Ok(json!(self.storage.list_boost_configs()))
                }
            }
            "boosts:delete" => {
                let origin = arg_str(0);
                if let Ok(mut map) = self.boost_css_map.lock() {
                    map.remove(&origin);
                }
                for tab in &self.tabs {
                    if let Ok(parsed) = url::Url::parse(&tab.url) {
                        if parsed.origin().ascii_serialization() == origin {
                            if let Some(wv) = self.tab_webviews.get(&tab.id) {
                                webview2_hooks::apply_site_boost_css(wv, "");
                            }
                        }
                    }
                }
                Ok(json!(self.storage.delete_boost(&origin)))
            }

            // Copy Clean Tracking-Free URL
            "tab:copy-clean-url" => {
                let id = if let Some(obj) = args.first().and_then(|v| v.as_object()) {
                    obj.get("tabId")
                        .and_then(|v| v.as_str())
                        .map(String::from)
                        .or_else(|| self.active_tab_id.clone())
                } else {
                    args.first()
                        .and_then(|v| v.as_str())
                        .filter(|s| !s.is_empty())
                        .map(String::from)
                        .or_else(|| self.active_tab_id.clone())
                };
                let raw_url = id
                    .as_deref()
                    .and_then(|tid| self.tabs.iter().find(|t| t.id == tid))
                    .map(|t| t.url.clone())
                    .unwrap_or_default();
                let clean = self
                    .shield
                    .lock()
                    .map(|mut s| {
                        let (url, stripped) = s.sanitize_url_with_count(&raw_url);
                        if stripped > 0 {
                            self.shield_stats_dirty = true;
                        }
                        url
                    })
                    .unwrap_or(raw_url);
                let ok = if !clean.is_empty() {
                    webview2_hooks::write_text_to_clipboard(&clean)
                } else {
                    false
                };
                Ok(json!({ "ok": ok, "url": clean }))
            }

            // Named Session Snapshots & Crash Recovery
            "sessions:list" => Ok(json!(self.storage.list_session_snapshots())),
            "sessions:save" => {
                let name = arg_str(0);
                let saved_tabs: Vec<SavedTab> = self
                    .tabs
                    .iter()
                    .filter(|t| !t.is_private && !t.url.starts_with(INTERNAL_PROTOCOL))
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
                    .collect();
                Ok(json!(self.storage.save_session_snapshot(name, saved_tabs)))
            }
            "sessions:restore" => {
                let id = arg_str(0);
                if let Some(snap) = self.storage.get_session_snapshot(&id) {
                    let ws_id = self.active_workspace_id.clone();
                    let mut first_new_id: Option<String> = None;
                    for (idx, st) in snap.tabs.into_iter().enumerate() {
                        let new_id = Uuid::new_v4().to_string();
                        if idx == 0 {
                            first_new_id = Some(new_id.clone());
                        }
                        let is_first = idx == 0;
                        let hibernated = !is_first && !st.url.starts_with(INTERNAL_PROTOCOL);
                        self.tabs.push(Tab {
                            id: new_id.clone(),
                            url: st.url.clone(),
                            title: st.title,
                            favicon: st.favicon,
                            is_loading: false,
                            can_go_back: false,
                            can_go_forward: false,
                            is_pinned: st.is_pinned,
                            is_muted: st.is_muted,
                            is_audible: false,
                            is_hibernated: hibernated,
                            group_id: None,
                            workspace_id: ws_id.clone(),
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
                    if let Some(first_id) = first_new_id {
                        self.activate_tab(&first_id, window);
                    } else {
                        self.emit_tabs_now();
                    }
                    Ok(json!(true))
                } else {
                    Ok(json!(false))
                }
            }
            "sessions:delete" => Ok(json!(self.storage.delete_session_snapshot(&arg_str(0)))),
            "session:restore-crash" => {
                self.unclean_shutdown = false;
                let mut restored = 0usize;
                let existing_urls: HashSet<String> =
                    self.tabs.iter().map(|t| t.url.clone()).collect();
                let to_restore = std::mem::take(&mut self.crash_session_tabs);
                for st in to_restore {
                    if st.url.starts_with(INTERNAL_PROTOCOL) || existing_urls.contains(&st.url) {
                        continue;
                    }
                    self.tabs.push(Tab {
                        id: Uuid::new_v4().to_string(),
                        url: st.url,
                        title: st.title,
                        favicon: st.favicon,
                        is_loading: false,
                        can_go_back: false,
                        can_go_forward: false,
                        is_pinned: st.is_pinned,
                        is_muted: st.is_muted,
                        is_audible: false,
                        is_hibernated: true,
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
                    restored += 1;
                }
                if restored > 0 {
                    self.emit_tabs_now();
                    self.persist_session();
                }
                Ok(json!({ "ok": true, "restoredCount": restored }))
            }

            // Browser Data Importer
            "importer:run" => {
                let browser_id = if let Some(obj) = args.first().and_then(|v| v.as_object()) {
                    obj.get("browserId")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string()
                } else {
                    arg_str(0)
                };
                let items = importer::import_bookmarks_from_browser(&browser_id)?;
                let (bookmarks_imported, skipped_duplicates) =
                    self.storage.import_bookmarks_batch(items);
                Ok(json!(ImportResult {
                    browser_id,
                    bookmarks_imported,
                    skipped_duplicates,
                }))
            }

            // Global Media & PiP Hub
            "media:list" => {
                let sessions: Vec<Value> = self
                    .tabs
                    .iter()
                    .filter(|t| t.is_audible || t.is_muted || t.media_paused)
                    .map(|t| {
                        json!({
                            "tabId": t.id,
                            "title": t.title,
                            "url": t.url,
                            "favicon": t.favicon,
                            "isAudible": t.is_audible,
                            "isMuted": t.is_muted,
                            "isPaused": t.media_paused,
                            "workspaceId": t.workspace_id,
                        })
                    })
                    .collect();
                Ok(json!(sessions))
            }
            "media:control" => {
                let (tab_id, action) = if let Some(obj) = args.first().and_then(|v| v.as_object()) {
                    (
                        obj.get("tabId")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string(),
                        obj.get("action")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string(),
                    )
                } else {
                    (arg_str(0), arg_str(1))
                };
                let ok = match action.as_str() {
                    "mute" | "unmute" => {
                        let muted = action == "mute";
                        if let Some(t) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
                            t.is_muted = muted;
                        }
                        if let Some(wv) = self.tab_webviews.get(&tab_id) {
                            webview2_hooks::set_webview_muted(wv, muted);
                            self.emit_tabs_now();
                            true
                        } else {
                            false
                        }
                    }
                    "pip" | "play" | "pause" | "toggle" => {
                        if let Some(wv) = self.tab_webviews.get(&tab_id) {
                            webview2_hooks::control_tab_media(wv, &action);
                            if action != "pip" {
                                if let Some(t) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
                                    t.media_paused = match action.as_str() {
                                        "play" => false,
                                        "pause" => true,
                                        _ => !t.media_paused,
                                    };
                                }
                                self.emit_tabs_now();
                            }
                            true
                        } else {
                            false
                        }
                    }
                    _ => false,
                };
                Ok(json!({ "ok": ok }))
            }

            "security:get-audit" => {
                let cfg = self
                    .shield
                    .lock()
                    .map(|s| s.config().clone())
                    .unwrap_or_default();
                self.vault.check_auto_lock(now_millis());
                Ok(json!(SecurityAuditSummary {
                    csp_enforced: true,
                    sandbox_enabled: true,
                    context_isolation: true,
                    node_integration_disabled: true,
                    https_only: cfg.https_only,
                    anti_fingerprint: cfg.anti_fingerprint,
                    shield_enabled: cfg.enabled,
                    vault_status: self.vault.status(),
                }))
            }

            // Password Vault Pro
            "vault:get-status" => {
                self.vault.check_auto_lock(now_millis());
                Ok(json!(self.vault.status()))
            }
            "vault:setup" => {
                let res = self.vault.setup(&arg_str(0))?;
                if res {
                    self.emit_autofill_state_for_active_tab(true);
                }
                Ok(json!(res))
            }
            "vault:unlock" => {
                let res = self.vault.unlock(&arg_str(0))?;
                if res {
                    self.emit_autofill_state_for_active_tab(true);
                }
                Ok(json!(res))
            }
            "vault:lock" => {
                self.vault.lock();
                self.emit_autofill_state_for_active_tab(false);
                Ok(Value::Null)
            }
            "vault:list" => {
                self.vault.check_auto_lock(now_millis());
                self.vault.touch(now_millis());
                let origin = args.first().and_then(|v| v.as_str());
                Ok(json!(self.vault.list(origin)))
            }
            "vault:get" => {
                self.vault.check_auto_lock(now_millis());
                self.vault.touch(now_millis());
                Ok(json!(self.vault.get(&arg_str(0))))
            }
            "vault:save" | "vault:update" => {
                let obj = args.first().cloned().unwrap_or(json!({}));
                let now = now_millis();
                let entry = VaultEntry {
                    id: obj
                        .get("id")
                        .and_then(|v| v.as_str())
                        .filter(|s| !s.is_empty())
                        .map(String::from)
                        .unwrap_or_else(|| Uuid::new_v4().to_string()),
                    title: obj
                        .get("title")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .into(),
                    origin: obj
                        .get("origin")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .into(),
                    username: obj
                        .get("username")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .into(),
                    password: obj
                        .get("password")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .into(),
                    notes: obj.get("notes").and_then(|v| v.as_str()).map(String::from),
                    created_at: now,
                    updated_at: now,
                    last_used_at: None,
                    totp_secret: obj
                        .get("totpSecret")
                        .and_then(|v| v.as_str())
                        .filter(|s| !s.trim().is_empty())
                        .map(String::from),
                    password_updated_at: obj
                        .get("passwordUpdatedAt")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(now),
                };
                let saved = self.vault.save(entry)?;
                self.emit_autofill_state_for_active_tab(false);
                Ok(json!(saved))
            }
            "vault:delete" => {
                let res = self.vault.delete(&arg_str(0))?;
                self.emit_autofill_state_for_active_tab(false);
                Ok(json!(res))
            }
            "vault:commit-prompt" => {
                self.vault.check_auto_lock(now_millis());
                if !self.vault.is_unlocked() {
                    return Err("Password vault is locked".to_string());
                }
                let prompt_id = arg_str(0);
                let Some(prompt) = self.pending_password_prompt.take() else {
                    return Ok(json!({ "ok": false, "action": "missing" }));
                };
                if !prompt_id.is_empty() && prompt.id != prompt_id {
                    self.pending_password_prompt = Some(prompt);
                    return Ok(json!({ "ok": false, "action": "mismatch" }));
                }
                let final_username = args
                    .get(1)
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .map(String::from)
                    .unwrap_or_else(|| prompt.username.clone());
                let final_title = args
                    .get(2)
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(String::from)
                    .unwrap_or_else(|| prompt.title.clone());

                let existing_pairs: Vec<(String, String, String)> = self
                    .vault
                    .list(Some(&prompt.origin))
                    .into_iter()
                    .filter_map(|s| self.vault.get(&s.id).map(|e| (e.id, e.username, e.password)))
                    .collect();

                let classification =
                    classify_password_prompt(&existing_pairs, &final_username, &prompt.password);

                let Some((action, target_existing_id)) = classification else {
                    self.emit("event:vault-password-prompt", Value::Null);
                    return Ok(json!({ "ok": true, "action": "unchanged" }));
                };

                let now = now_millis();
                let entry = if action == "update" {
                    if let Some(ex) = target_existing_id
                        .as_deref()
                        .and_then(|id| self.vault.get(id))
                    {
                        VaultEntry {
                            id: ex.id,
                            title: if final_title.is_empty() {
                                ex.title
                            } else {
                                final_title
                            },
                            origin: ex.origin,
                            username: if final_username.is_empty() {
                                ex.username
                            } else {
                                final_username
                            },
                            password: prompt.password.clone(),
                            notes: ex.notes,
                            created_at: ex.created_at,
                            updated_at: now,
                            last_used_at: ex.last_used_at,
                            totp_secret: ex.totp_secret,
                            password_updated_at: now,
                        }
                    } else {
                        VaultEntry {
                            id: Uuid::new_v4().to_string(),
                            title: final_title,
                            origin: prompt.origin.clone(),
                            username: final_username,
                            password: prompt.password.clone(),
                            notes: None,
                            created_at: now,
                            updated_at: now,
                            last_used_at: None,
                            totp_secret: None,
                            password_updated_at: now,
                        }
                    }
                } else {
                    VaultEntry {
                        id: Uuid::new_v4().to_string(),
                        title: final_title,
                        origin: prompt.origin.clone(),
                        username: final_username,
                        password: prompt.password.clone(),
                        notes: None,
                        created_at: now,
                        updated_at: now,
                        last_used_at: None,
                        totp_secret: None,
                        password_updated_at: now,
                    }
                };

                let saved = self.vault.save(entry)?;
                self.emit("event:vault-password-prompt", Value::Null);
                self.emit_autofill_state_for_active_tab(false);
                Ok(json!({
                    "ok": true,
                    "action": if action == "update" { "updated" } else { "saved" },
                    "entry": saved,
                }))
            }
            "vault:dismiss-prompt" => {
                self.pending_password_prompt = None;
                self.emit("event:vault-password-prompt", Value::Null);
                Ok(Value::Null)
            }
            "vault:fill-tab" => {
                self.vault.check_auto_lock(now_millis());
                self.vault.touch(now_millis());
                if !self.vault.is_unlocked() {
                    return Ok(json!({ "ok": false }));
                }
                let tab_id = arg_str(0);
                let target_tab_id = if tab_id.is_empty() {
                    self.active_tab_id.clone().unwrap_or_default()
                } else {
                    tab_id
                };
                let entry_id = arg_str(1);
                let Some(tab) = self.tabs.iter().find(|t| t.id == target_tab_id).cloned() else {
                    return Ok(json!({ "ok": false }));
                };
                if tab.is_private {
                    return Ok(json!({ "ok": false }));
                }
                let Some(tab_origin) = extract_origin_strict(&tab.url) else {
                    return Ok(json!({ "ok": false }));
                };
                let Some(entry) = self.vault.get(&entry_id) else {
                    return Ok(json!({ "ok": false }));
                };
                if !aether_vault::origins_match(&entry.origin, &tab_origin) {
                    return Ok(json!({ "ok": false }));
                }
                if let Some(wv) = self.tab_webviews.get(&target_tab_id) {
                    webview2_hooks::fill_credentials_in_tab(wv, &entry.username, &entry.password);
                    return Ok(json!({ "ok": true }));
                }
                Ok(json!({ "ok": false }))
            }
            "vault:autofill-state" => {
                let tab_id = args
                    .first()
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty());
                Ok(self.build_autofill_state_payload(tab_id))
            }
            "vault:totp" => {
                self.vault.check_auto_lock(now_millis());
                self.vault.touch(now_millis());
                let id = arg_str(0);
                let now_secs = now_millis() / 1000;
                match self.vault.entry_totp(&id, now_secs) {
                    Ok(code) => Ok(json!(code)),
                    Err(_) => Ok(Value::Null),
                }
            }
            "vault:health" => {
                self.vault.check_auto_lock(now_millis());
                self.vault.touch(now_millis());
                let report = self.vault.analyze_health();
                let totp_enabled = report
                    .total_entries
                    .saturating_sub(report.missing_totp_count);
                let mut val = json!(report);
                if let Some(obj) = val.as_object_mut() {
                    obj.insert("totpEnabledCount".into(), json!(totp_enabled));
                }
                Ok(val)
            }
            "vault:generate-password" => {
                let len = args.first().and_then(|v| v.as_u64()).unwrap_or(20) as usize;
                let opts = args.get(1).cloned().unwrap_or(json!({}));
                let symbols = opts
                    .get("symbols")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);
                let numbers = opts
                    .get("numbers")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);
                let upper = opts
                    .get("uppercase")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);
                let lower = opts
                    .get("lowercase")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);
                Ok(json!(
                    self.vault
                        .generate_password(len, upper, lower, numbers, symbols)
                ))
            }

            _ => Ok(Value::Null),
        }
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

pub fn parse_site_boost_payload(origin: &str, config_val: &Value) -> Result<SiteBoostConfig, String> {
    if !config_val.is_object() {
        return Err("Invalid SiteBoostConfig payload: expected JSON object".to_string());
    }
    let mut cfg = serde_json::from_value::<SiteBoostConfig>(config_val.clone())
        .map_err(|e| format!("Invalid SiteBoostConfig payload: {e}"))?;
    if cfg.host.is_empty() {
        cfg.host = origin.to_string();
    }
    cfg.normalize_legacy_css(config_val.get("customCss").is_some());
    Ok(cfg)
}

pub fn parse_limiter_update(
    current: &ResourceLimiterConfig,
    patch: Option<&Value>,
) -> Result<ResourceLimiterConfig, String> {
    let mut cur = serde_json::to_value(current).unwrap_or(json!({}));
    merge_json_object_patch(&mut cur, patch, "ResourceLimiterConfig")?;
    serde_json::from_value::<ResourceLimiterConfig>(cur)
        .map(|c| c.clamped())
        .map_err(|e| format!("Invalid ResourceLimiterConfig payload: {e}"))
}

pub fn parse_shield_config_update(
    current: &ShieldConfig,
    patch: Option<&Value>,
) -> Result<ShieldConfig, String> {
    let mut cur = serde_json::to_value(current).unwrap_or(json!({}));
    merge_json_object_patch(&mut cur, patch, "ShieldConfig")?;
    serde_json::from_value::<ShieldConfig>(cur)
        .map_err(|e| format!("Invalid ShieldConfig payload: {e}"))
}

/// Updates `last_active_at` on the outgoing active tab before switching to `incoming_tab_id`.
pub fn stamp_outgoing_active_tab(
    tabs: &mut [Tab],
    outgoing_tab_id: Option<&str>,
    incoming_tab_id: &str,
    now: u64,
) {
    if let Some(prev_id) = outgoing_tab_id {
        if prev_id != incoming_tab_id {
            if let Some(prev_tab) = tabs.iter_mut().find(|t| t.id == prev_id) {
                prev_tab.last_active_at = now;
            }
        }
    }
}

/// Removes all non-pinned tabs to the right of `anchor_tab_id` within the same workspace.
pub fn close_tabs_to_right_in_list(tabs: &mut Vec<Tab>, anchor_tab_id: &str) -> Vec<Tab> {
    let Some(anchor_idx) = tabs.iter().position(|t| t.id == anchor_tab_id) else {
        return Vec::new();
    };
    let anchor_ws = tabs[anchor_idx].workspace_id.clone();
    let mut removed = Vec::new();
    let mut i = anchor_idx + 1;
    while i < tabs.len() {
        if tabs[i].workspace_id == anchor_ws && !tabs[i].is_pinned {
            removed.push(tabs.remove(i));
        } else {
            i += 1;
        }
    }
    removed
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

    let max_w = (((mon_w as f64) * 0.94).round() as u32)
        .clamp(effective_min_w, mon_w);
    let max_h = (((work_h as f64) * 0.92).round() as u32)
        .clamp(effective_min_h, work_h);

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
    use super::{
        classify_password_prompt, close_tabs_to_right_in_list, compile_boost_css,
        compute_clamped_window_rect, extract_origin_strict, parse_limiter_update,
        parse_shield_config_update, parse_site_boost_payload, should_auto_show_autofill_picker,
        stamp_outgoing_active_tab,
    };
    use aether_core::models::{ResourceLimiterConfig, ShieldConfig, Tab};
    use serde_json::json;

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
        let existing = vec![
            ("id-1".to_string(), "ali@example.com".to_string(), "OldPass!1".to_string()),
        ];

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

        // Switching to the already-active tab must not overwrite with a redundant change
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
}
