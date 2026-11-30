use crate::events::UserEvent;
use crate::translator;
use crate::webview2_hooks;
use aether_core::hibernation::HibernationEngine;
use aether_core::layout::{compute_single_bounds, compute_split_bounds};
use aether_core::models::{
    now_millis, BrowserSettings, BrowserSnapshot, ChromeLayoutInsets, ClosedTabEntry, DownloadItem,
    EcoMode, EcoPolicy, SavedTab, SecurityAuditSummary, SessionData, ShieldConfig, SplitViewState,
    Tab, TabGroup, VaultEntry, WindowState, Workspace, INTERNAL_NEW_TAB_URL, INTERNAL_PROTOCOL,
};
use aether_core::omnibox::{build_omnibox_suggestions, resolve_omnibox_input_with_custom};
use aether_core::storage::StorageManager;
use aether_core::telemetry::TelemetryCollector;
use aether_shield::{FilterListStatus, ShieldEngine};
use aether_vault::PasswordVault;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tao::event_loop::EventLoopProxy;
use tao::window::{Fullscreen, Window};
use uuid::Uuid;
use wry::dpi::{LogicalPosition, LogicalSize, PhysicalPosition, PhysicalSize};
use wry::{Rect, WebContext, WebView, WebViewBuilder};

const COALESCE_WINDOW: Duration = Duration::from_millis(250);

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

pub struct BrowserEngine {
    pub storage: StorageManager,
    pub hibernation: HibernationEngine,
    pub telemetry: TelemetryCollector,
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
    pub html_fullscreen: bool,
    pub f11_fullscreen: bool,
    was_maximized_before_fs: bool,
    pub downloads: Vec<DownloadItem>,

    tab_webviews: HashMap<String, WebView>,
    boost_css_map: Arc<Mutex<HashMap<String, String>>>,
    normal_web_context: WebContext,
    private_web_context: WebContext,
    private_profile_dir: PathBuf,
    proxy: EventLoopProxy<UserEvent>,

    // Coalescing state for high-frequency events (prevents IPC floods on ad-heavy pages)
    last_shield_emit: Instant,
    shield_stats_dirty: bool,
    last_blocked_emit: Instant,
    last_tabs_emit: Instant,
    tabs_dirty: bool,
}

impl BrowserEngine {
    pub fn new(proxy: EventLoopProxy<UserEvent>) -> Self {
        let data_dir = StorageManager::default_data_dir();
        let storage = StorageManager::new(data_dir.clone());
        let settings = storage.settings();
        let hibernation = HibernationEngine::new(settings.eco.clone());
        let telemetry = TelemetryCollector::new();
        let filters_dir = data_dir.join("filters");
        let mut shield_engine = ShieldEngine::new(settings.shield.clone());
        let cached_rules = shield_engine.load_cached_lists(&filters_dir);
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
                    if !res.extra_rules.is_empty() {
                        let _ = bg_proxy.send_event(UserEvent::FilterListsUpdated {
                            rules: res.extra_rules,
                            statuses: res.statuses,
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
        let past = Instant::now() - Duration::from_secs(1);

        let normal_profile_dir = data_dir.join("WebView2Profile");
        let _ = std::fs::create_dir_all(&normal_profile_dir);
        let normal_web_context = WebContext::new(Some(normal_profile_dir));

        let private_profile_dir =
            std::env::temp_dir().join(format!("AetherBrowserPrivate-{}", Uuid::new_v4()));
        let _ = std::fs::create_dir_all(&private_profile_dir);
        let private_web_context = WebContext::new(Some(private_profile_dir.clone()));

        let mut initial_boost_css = HashMap::new();
        for (origin, cfg) in storage.list_boosts() {
            if let Some(css) = cfg.get("css").and_then(|v| v.as_str()) {
                if !css.trim().is_empty() {
                    initial_boost_css.insert(origin, css.to_string());
                }
            }
        }
        let boost_css_map = Arc::new(Mutex::new(initial_boost_css));

        Self {
            storage,
            hibernation,
            telemetry,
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
            html_fullscreen: false,
            f11_fullscreen: false,
            was_maximized_before_fs: false,
            downloads: Vec::new(),
            tab_webviews: HashMap::new(),
            boost_css_map,
            normal_web_context,
            private_web_context,
            private_profile_dir,
            proxy,
            last_shield_emit: past,
            shield_stats_dirty: false,
            last_blocked_emit: past,
            last_tabs_emit: past,
            tabs_dirty: false,
        }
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
                    self.active_workspace_id = saved.active_workspace_id;
                    for st in saved.tabs {
                        let is_private = self
                            .workspaces
                            .iter()
                            .find(|w| w.id == st.workspace_id)
                            .map(|w| w.is_private)
                            .unwrap_or(false);
                        let is_active = saved.active_tab_id.as_deref() == Some(st.id.as_str());
                        let hibernated = !is_active && !st.url.starts_with(INTERNAL_PROTOCOL);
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
                            is_private,
                            zoom_factor: st.zoom_factor,
                            scroll_y: st.scroll_y,
                            blocked_count: Some(0),
                        });
                    }
                    if let Some(active_id) = saved
                        .active_tab_id
                        .or_else(|| self.tabs.first().map(|t| t.id.clone()))
                    {
                        self.activate_tab(&active_id, window);
                    }
                    return;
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

    pub fn snapshot(&self, window: &Window) -> BrowserSnapshot {
        let shield_stats = self.shield.lock().map(|s| s.stats()).unwrap_or_default();
        let active_site_security = self
            .active_tab_id
            .as_deref()
            .and_then(|id| self.tabs.iter().find(|t| t.id == id))
            .map(|tab| {
                self.shield
                    .lock()
                    .map(|s| s.site_security_info(&tab.url, Some(&tab.id)))
                    .unwrap_or_else(|_| aether_core::models::SiteSecurityInfo::from_url(&tab.url))
            });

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
                if tab.url.starts_with(INTERNAL_PROTOCOL) || tab.title.trim().is_empty() || tab.title == "New Tab" {
                    "Aether Browser".to_string()
                } else {
                    format!("{} — Aether", tab.title)
                }
            })
            .unwrap_or_else(|| "Aether Browser".to_string());
        window.set_title(&title);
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
        }
    }

    pub fn on_shield_stats_changed(&mut self) {
        if self.last_shield_emit.elapsed() >= COALESCE_WINDOW {
            self.emit_shield_stats_now();
        } else {
            self.shield_stats_dirty = true;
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

    pub fn on_filter_lists_updated(
        &mut self,
        rules: Vec<String>,
        statuses: Vec<FilterListStatus>,
        ipc_id: Option<String>,
    ) {
        let (total_rules, lists) = if let Ok(mut guard) = self.shield.lock() {
            guard.apply_downloaded_rules(rules, statuses);
            guard.filter_lists_status()
        } else {
            (0, Vec::new())
        };
        self.emit_shield_stats_now();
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
    }

    pub fn collect_and_emit_metrics(&mut self, window: &Window) {
        if window.is_minimized() {
            return;
        }
        let hibernated = self.tabs.iter().filter(|t| t.is_hibernated).count();
        let active = self.tabs.len().saturating_sub(hibernated);
        let blocked = self
            .shield
            .lock()
            .map(|s| s.stats().total_blocked)
            .unwrap_or(0);
        let (mem_saved, cpu_saved) = self.hibernation.estimate_savings(hibernated, blocked);
        let metrics = self.telemetry.collect(
            self.hibernation.policy().mode,
            active,
            hibernated,
            mem_saved,
            cpu_saved,
        );
        self.emit("event:metrics-updated", json!(metrics));
    }

    pub fn sweep_idle_tabs(&mut self, window: &Window) {
        let to_hibernate = self.hibernation.find_tabs_to_hibernate(
            &self.tabs,
            self.active_tab_id.as_deref(),
            &self.split_view,
            now_millis(),
        );
        for id in to_hibernate {
            self.hibernate_tab(&id, window);
        }
    }

    fn resolve_download_dir(&self) -> PathBuf {
        let configured = self.storage.settings().download_directory;
        if !configured.trim().is_empty() {
            return PathBuf::from(configured);
        }
        dirs::download_dir().unwrap_or_else(|| PathBuf::from("."))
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

        let is_private = self
            .tabs
            .iter()
            .find(|t| t.id == tab_id)
            .map(|t| t.is_private)
            .unwrap_or(false);
        let web_ctx = if is_private {
            &mut self.private_web_context
        } else {
            &mut self.normal_web_context
        };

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
                self.shield.clone(),
                self.boost_css_map.clone(),
                self.resolve_download_dir(),
                self.proxy.clone(),
            );
            let ua_preset = self.storage.settings().user_agent_preset;
            if ua_preset != "default" {
                webview2_hooks::apply_user_agent_preset(&wv, &ua_preset);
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

    pub fn layout_webviews(&mut self, window: &Window) {
        let size = window.inner_size().to_logical::<i32>(window.scale_factor());

        let mut visible_ids: Vec<String> = Vec::new();
        if !self.overlay_visible {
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
        }

        let throttle_bg = self.hibernation.policy().throttle_background_tabs;

        // Hide & TrySuspend() non-visible background WebViews (0% CPU / 0% GPU!)
        for (id, wv) in &self.tab_webviews {
            let is_internal = self
                .tabs
                .iter()
                .find(|t| &t.id == id)
                .map(|t| t.url.starts_with(INTERNAL_PROTOCOL))
                .unwrap_or(true);
            if !visible_ids.contains(id) || is_internal {
                let _ = wv.set_visible(false);
                if throttle_bg && !self.overlay_visible {
                    webview2_hooks::suspend_webview(wv);
                }
            }
        }

        if self.overlay_visible {
            return;
        }

        // True pixel-exact fullscreen matching the exact Win32 client rect (never overflows bottom controls!)
        if self.html_fullscreen || window.fullscreen().is_some() {
            if let Some(ref active_id) = self.active_tab_id.clone() {
                if let Some(tab) = self.tabs.iter().find(|t| &t.id == active_id) {
                    if !tab.is_hibernated && !tab.url.starts_with(INTERNAL_PROTOCOL) {
                        if let Some(wv) = self.tab_webviews.get(active_id) {
                            let phys = window.inner_size();
                            webview2_hooks::resume_webview(wv);
                            let _ = wv.set_bounds(Rect {
                                position: PhysicalPosition::new(0, 0).into(),
                                size: PhysicalSize::new(phys.width.max(1), phys.height.max(1))
                                    .into(),
                            });
                            let _ = wv.set_visible(true);
                        }
                    }
                }
            }
            return;
        }

        if self.split_view.enabled {
            let split = compute_split_bounds(
                size.width,
                size.height,
                self.insets,
                self.split_view.ratio,
                4,
            );
            if let Some(ref left_id) = self.split_view.left_tab_id {
                self.show_tab_at(left_id, split.left);
            }
            if let Some(ref right_id) = self.split_view.right_tab_id {
                self.show_tab_at(right_id, split.right);
            }
        } else if let Some(ref active_id) = self.active_tab_id.clone() {
            let rect = compute_single_bounds(size.width, size.height, self.insets);
            self.show_tab_at(active_id, rect);
        }
    }

    fn show_tab_at(&self, tab_id: &str, rect: aether_core::layout::Rect) {
        let Some(tab) = self.tabs.iter().find(|t| t.id == tab_id) else {
            return;
        };
        if tab.is_hibernated || tab.url.starts_with(INTERNAL_PROTOCOL) {
            return;
        }
        if let Some(wv) = self.tab_webviews.get(tab_id) {
            webview2_hooks::resume_webview(wv);
            let _ = wv.set_bounds(Rect {
                position: LogicalPosition::new(rect.x, rect.y).into(),
                size: LogicalSize::new(rect.width.max(1), rect.height.max(1)).into(),
            });
            let _ = wv.set_visible(true);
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
        let resolved_url = url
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
        };

        let id = tab.id.clone();
        self.tabs.push(tab.clone());
        if !resolved_url.starts_with(INTERNAL_PROTOCOL) {
            self.ensure_tab_webview(&id, &resolved_url, window);
        }
        if activate {
            self.exit_html_fullscreen_if_active(window);
            self.active_tab_id = Some(id.clone());
            self.active_workspace_id = ws_id;
        }
        self.layout_webviews(window);
        self.sync_window_title(window);
        self.emit_tabs_now();
        self.persist_session();

        // Bulletproof focus handoff: when activating a new tab page, hand OS focus
        // straight to Chrome UI and trigger omnibox focus so the user can type immediately!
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
            .map(|t| (Some(t.workspace_id.clone()), t.group_id.clone(), Some(t.is_private)))
            .unwrap_or((None, None, None));
        self.create_tab(Some(url), ws_id, grp_id, true, false, is_priv, window);
    }

    pub fn activate_tab(&mut self, tab_id: &str, window: &Window) {
        let Some(idx) = self.tabs.iter().position(|t| t.id == tab_id) else {
            return;
        };
        if self.active_tab_id.as_deref() != Some(tab_id) {
            self.exit_html_fullscreen_if_active(window);
        }
        self.active_tab_id = Some(tab_id.to_string());
        self.active_workspace_id = self.tabs[idx].workspace_id.clone();
        self.tabs[idx].last_active_at = now_millis();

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
        self.tab_webviews.remove(tab_id);

        if !removed.is_private && !removed.url.starts_with(INTERNAL_PROTOCOL) {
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
                    window,
                );
                return;
            }
        }

        self.layout_webviews(window);
        self.emit_tabs_now();
        self.persist_session();
    }

    pub fn navigate(&mut self, tab_id: &str, raw_input: &str, window: &Window) {
        let settings = self.storage.settings();
        let target = if raw_input.starts_with("view-source:") {
            raw_input.to_string()
        } else {
            resolve_omnibox_input_with_custom(
                raw_input,
                &settings.default_search_engine_id,
                &settings.custom_search_engines,
            )
        };
        let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) else {
            return;
        };
        tab.url = target.clone();
        tab.is_hibernated = false;
        tab.last_active_at = now_millis();

        if target.starts_with(INTERNAL_PROTOCOL) {
            tab.title = "New Tab".into();
            tab.is_loading = false;
            self.tab_webviews.remove(tab_id);
        } else if let Some(wv) = self.tab_webviews.get(tab_id) {
            let _ = wv.load_url(&target);
        } else {
            self.ensure_tab_webview(tab_id, &target, window);
        }

        self.layout_webviews(window);
        self.sync_window_title(window);
        self.emit_tabs_now();
        self.persist_session();

        // Transfer OS keyboard focus to the web page when navigating the active tab to http(s)://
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

        self.tab_webviews.remove(tab_id);
        tab.is_hibernated = true;
        tab.is_loading = false;
        tab.is_audible = false;
        tab.memory_kb = 0;
        tab.cpu_percent = 0.0;
        self.layout_webviews(window);
        self.emit_tabs_now();
        true
    }

    pub fn wake_tab(&mut self, tab_id: &str, window: &Window) -> bool {
        let Some(idx) = self.tabs.iter().position(|t| t.id == tab_id) else {
            return false;
        };
        self.tabs[idx].is_hibernated = false;
        self.tabs[idx].last_active_at = now_millis();
        let url = self.tabs[idx].url.clone();
        if !url.starts_with(INTERNAL_PROTOCOL) {
            self.ensure_tab_webview(tab_id, &url, window);
        }
        self.layout_webviews(window);
        self.emit_tabs_now();
        true
    }

    // --- Event Callbacks from WebView2 ---
    pub fn on_tab_title_changed(&mut self, tab_id: &str, title: String, window: &Window) {
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
            tab.title = title.clone();
            if !tab.is_private {
                self.storage.record_history(
                    &tab.url,
                    &title,
                    if tab.favicon.is_empty() { None } else { Some(tab.favicon.clone()) },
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
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
            tab.url = url.clone();
            if !tab.is_private {
                self.storage.record_history(
                    &url,
                    &tab.title,
                    if tab.favicon.is_empty() { None } else { Some(tab.favicon.clone()) },
                    Some(tab.workspace_id.clone()),
                );
            }
            self.emit_tabs_now();
            self.persist_session();
        }
    }

    pub fn on_tab_loading_changed(&mut self, tab_id: &str, loading: bool) {
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
            tab.is_loading = loading;
            self.emit_tabs_now();
        }
    }

    pub fn on_tab_history_changed(&mut self, tab_id: &str, can_go_back: bool, can_go_forward: bool) {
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
                self.emit_tabs_now();
            }
        }
    }

    fn enter_borderless_fullscreen(&mut self, window: &Window) {
        if window.fullscreen().is_none() {
            self.was_maximized_before_fs = window.is_maximized();
            if self.was_maximized_before_fs {
                // Clear WS_MAXIMIZE before entering borderless fullscreen so Win32
                // expands the client rect to full monitor height (e.g. 1080px, not 1040px work area)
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

    pub fn on_html_fullscreen_changed(&mut self, _tab_id: &str, is_fullscreen: bool, window: &Window) {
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

    pub fn on_download_updated(&mut self, item: DownloadItem) {
        if let Some(existing) = self.downloads.iter_mut().find(|d| d.id == item.id) {
            *existing = item;
        } else {
            self.downloads.insert(0, item);
        }
        self.emit("event:downloads-updated", json!(self.downloads));
    }

    pub fn on_overlay_backdrop_ready(&mut self, data_url: Option<String>, window: &Window) {
        if self.overlay_visible {
            self.emit("event:overlay-backdrop", json!({ "dataUrl": data_url }));
            self.layout_webviews(window);
        }
    }

    pub fn on_selection_toolbar_action(
        &mut self,
        tab_id: String,
        action: String,
        text: String,
        window: &Window,
    ) {
        match action.as_str() {
            "copy" => {
                webview2_hooks::write_text_to_clipboard(&text);
            }
            "search" | "open" => {
                self.create_tab(Some(text), None, None, true, false, None, window);
            }
            "translate" => {
                let target_lang = self.storage.settings().language;
                let proxy = self.proxy.clone();
                std::thread::spawn(move || {
                    let translated = translator::translate_single(&text, &target_lang)
                        .unwrap_or_else(|_| text);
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
            "open-link-split" => {
                if !payload.is_empty() {
                    let new_tab =
                        self.create_tab(Some(payload), None, None, false, false, None, window);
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
                    self.create_tab(Some(payload), None, None, true, false, None, window);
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
                    webview2_hooks::toggle_pip(wv);
                }
            }
            "save-pdf" => {
                let dl_dir = self.resolve_download_dir();
                if let Some(wv) = self.tab_webviews.get(&tab_id) {
                    webview2_hooks::print_to_pdf_async(wv, dl_dir, String::new(), self.proxy.clone());
                }
            }
            "screenshot" => {
                if let Some(wv) = self.tab_webviews.get(&tab_id) {
                    webview2_hooks::capture_screenshot_async(wv, String::new(), self.proxy.clone());
                }
            }
            _ => {}
        }
    }

    pub fn on_status_bar_text(&self, text: String) {
        self.emit("event:status-bar-text", json!({ "text": text }));
    }

    pub fn on_translate_dom_extracted(
        &self,
        tab_id: String,
        target_lang: String,
        ipc_id: String,
        texts: Vec<String>,
    ) {
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let res = translator::translate_batch(texts, &target_lang);
            let _ = proxy.send_event(UserEvent::TranslateBatchReady {
                tab_id,
                target_lang,
                ipc_id,
                translated: res,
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
    /// Executes native OS/WebView2 actions immediately and forwards to Chrome UI for UI-level actions.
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
                    if !tab.url.starts_with(INTERNAL_PROTOCOL) && !tab.url.starts_with("view-source:") {
                        let vs = format!("view-source:{}", tab.url);
                        self.create_tab(
                            Some(vs),
                            Some(tab.workspace_id),
                            tab.group_id,
                            true,
                            false,
                            Some(tab.is_private),
                            window,
                        );
                    }
                }
            }
            _ => {
                // Shortcuts requiring keyboard input inside Chrome UI must move native WebView2 focus first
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
                ) {
                    self.exit_html_fullscreen_if_active(window);
                    self.focus_chrome_ui();
                }
                self.emit("event:shortcut-triggered", json!(shortcut_id));
            }
        }
    }

    pub fn cleanup_private_profile(&mut self) {
        self.tab_webviews.clear();
        let _ = std::fs::remove_dir_all(&self.private_profile_dir);
    }

    pub fn persist_session(&mut self) {
        let session = SessionData {
            version: 2,
            saved_at: now_millis(),
            active_workspace_id: self.active_workspace_id.clone(),
            active_tab_id: self.active_tab_id.clone(),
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
        };
        self.storage.save_session(session);
    }

    // --- JSON-RPC IPC Dispatcher ---
    pub fn handle_ipc_raw(&mut self, raw: &str, window: &Window) -> Option<IpcReply> {
        let msg: IpcMessage = serde_json::from_str(raw).ok()?;

        // Async COM operations resolve the IPC promise directly from their completion handler
        match msg.channel.as_str() {
            "tab:capture-screenshot" | "tab:screenshot" => {
                let id = msg
                    .args
                    .first()
                    .and_then(|v| v.as_str())
                    .map(String::from)
                    .or_else(|| self.active_tab_id.clone())
                    .unwrap_or_default();
                if let Some(wv) = self.tab_webviews.get(&id) {
                    webview2_hooks::capture_screenshot_async(wv, msg.id, self.proxy.clone());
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
                let proxy = self.proxy.clone();
                let ipc_id = msg.id;
                std::thread::spawn(move || {
                    let payload = match translator::translate_single(&text, &target_lang) {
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
            "shield:update-filter-lists" => {
                let filters_dir = self.storage.data_dir().join("filters");
                let proxy = self.proxy.clone();
                let ipc_id = msg.id;
                std::thread::spawn(move || {
                    let res = aether_shield::update_filter_lists_sync(&filters_dir);
                    let _ = proxy.send_event(UserEvent::FilterListsUpdated {
                        rules: res.extra_rules,
                        statuses: res.statuses,
                        ipc_id: Some(ipc_id),
                    });
                });
                return Some(IpcReply::Deferred);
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
            "app:get-snapshot" => Ok(json!(self.snapshot(window))),
            "window:start-drag" => {
                let _ = window.drag_window();
                Ok(Value::Null)
            }
            "window:minimize" => {
                window.set_minimized(true);
                Ok(Value::Null)
            }
            "window:maximize-toggle" | "window:maximize" => {
                window.set_maximized(!window.is_maximized());
                let st = self.window_state(window);
                self.emit("event:window-state-updated", json!(st));
                Ok(json!(st))
            }
            "window:close" => {
                self.persist_session();
                self.cleanup_private_profile();
                std::process::exit(0);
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
                self.overlay_visible = next_visible;
                if next_visible {
                    // Capture an instant JPEG backdrop frame of the active web tab BEFORE hiding it
                    // so Chrome UI menus/popovers NEVER show a blank white screen!
                    let active_wv = self
                        .active_tab_id
                        .as_deref()
                        .and_then(|id| {
                            let is_web = self
                                .tabs
                                .iter()
                                .find(|t| t.id == id)
                                .map(|t| !t.url.starts_with(INTERNAL_PROTOCOL) && !t.is_hibernated)
                                .unwrap_or(false);
                            if is_web {
                                self.tab_webviews.get(id)
                            } else {
                                None
                            }
                        });
                    if let Some(wv) = active_wv {
                        webview2_hooks::capture_overlay_backdrop_async(wv, self.proxy.clone());
                    } else {
                        self.layout_webviews(window);
                    }
                } else {
                    self.layout_webviews(window);
                    self.emit("event:overlay-backdrop", json!({ "dataUrl": Value::Null }));
                    self.focus_active_tab();
                }
                Ok(Value::Null)
            }

            // Tabs
            "tab:create" => {
                let opts = args.first().cloned().unwrap_or(json!({}));
                let url = opts.get("url").and_then(|v| v.as_str()).map(String::from);
                let ws_id = opts.get("workspaceId").and_then(|v| v.as_str()).map(String::from);
                let grp_id = opts.get("groupId").and_then(|v| v.as_str()).map(String::from);
                let activate = opts.get("activate").and_then(|v| v.as_bool()).unwrap_or(true);
                let is_pinned = opts.get("isPinned").and_then(|v| v.as_bool()).unwrap_or(false);
                let is_private = opts.get("isPrivate").and_then(|v| v.as_bool());
                Ok(json!(self.create_tab(
                    url, ws_id, grp_id, activate, is_pinned, is_private, window
                )))
            }
            "tab:close" => {
                self.close_tab(&arg_str(0), window);
                Ok(Value::Null)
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
                    webview2_hooks::toggle_pip(wv);
                    Ok(json!(true))
                } else {
                    Ok(json!(false))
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
                Ok(json!(true))
            }
            "tab:context-action" => {
                let obj = args.first().cloned().unwrap_or(json!({}));
                let tab_id = obj
                    .get("tabId")
                    .and_then(|v| v.as_str())
                    .map(String::from)
                    .or_else(|| self.active_tab_id.clone())
                    .unwrap_or_default();
                let action = obj
                    .get("action")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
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
                    "search-selection" => {
                        if !payload.is_empty() {
                            self.create_tab(Some(payload), None, None, true, false, None, window);
                        }
                    }
                    "save-image" => {
                        if !payload.is_empty() {
                            let dl_dir = self.resolve_download_dir();
                            let proxy = self.proxy.clone();
                            let img_url = payload.clone();
                            std::thread::spawn(move || {
                                if let Ok((saved_path, size)) =
                                    translator::download_image_to_dir(&img_url, &dl_dir)
                                {
                                    let filename = saved_path
                                        .file_name()
                                        .and_then(|n| n.to_str())
                                        .unwrap_or("image.png")
                                        .to_string();
                                    let sha = webview2_hooks::compute_file_sha256(&saved_path);
                                    let now = now_millis();
                                    let item = DownloadItem {
                                        id: Uuid::new_v4().to_string(),
                                        filename,
                                        url: img_url,
                                        save_path: saved_path.to_string_lossy().to_string(),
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
                                    let _ = proxy.send_event(UserEvent::DownloadUpdated(item));
                                }
                            });
                        }
                    }
                    _ => {}
                }
                Ok(json!(true))
            }
            "tab:translate" => {
                let (id, target_lang) = if let Some(obj) = args.first().and_then(|v| v.as_object()) {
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
                let forward = opts.get("forward").and_then(|v| v.as_bool()).unwrap_or(true);
                let match_case = opts.get("matchCase").and_then(|v| v.as_bool()).unwrap_or(false);
                let find_next = opts.get("findNext").and_then(|v| v.as_bool()).unwrap_or(false);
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
                    if !tab.url.starts_with(INTERNAL_PROTOCOL) && !tab.url.starts_with("view-source:") {
                        let vs = format!("view-source:{}", tab.url);
                        self.create_tab(
                            Some(vs),
                            Some(tab.workspace_id),
                            tab.group_id,
                            true,
                            false,
                            Some(tab.is_private),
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
            "tab:move-to-workspace" => {
                let id = arg_str(0);
                let ws_id = arg_str(1);
                if let Some(t) = self.tabs.iter_mut().find(|t| t.id == id) {
                    t.workspace_id = ws_id;
                    t.group_id = None;
                    self.emit_tabs_now();
                    self.persist_session();
                }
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

            // Workspaces
            "workspace:create" => {
                let id = format!("ws-{}", &Uuid::new_v4().to_string()[..8]);
                let is_private = args.get(3).and_then(|v| v.as_bool()).unwrap_or(false);
                let ws = Workspace {
                    id: id.clone(),
                    name: arg_str(0),
                    icon: arg_str(1),
                    color: arg_str(2),
                    partition: if is_private {
                        format!("aether-private-{id}")
                    } else {
                        format!("persist:{id}")
                    },
                    is_private,
                };
                self.workspaces.push(ws.clone());
                self.storage.save_workspaces(self.workspaces.clone());
                self.emit(
                    "event:workspaces-updated",
                    json!({ "workspaces": self.workspaces, "activeWorkspaceId": self.active_workspace_id }),
                );
                Ok(json!(ws))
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
                        self.create_tab(None, Some(ws_id), None, true, false, None, window);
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
                    self.workspaces.retain(|w| w.id != ws_id);
                    self.tabs.retain(|t| t.workspace_id != ws_id);
                    self.storage.save_workspaces(self.workspaces.clone());
                    if self.active_workspace_id == ws_id {
                        self.active_workspace_id = self.workspaces[0].id.clone();
                    }
                    self.emit(
                        "event:workspaces-updated",
                        json!({ "workspaces": self.workspaces, "activeWorkspaceId": self.active_workspace_id }),
                    );
                    self.emit_tabs_now();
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
                        self.create_tab(None, None, None, false, false, None, window)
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
                std::mem::swap(&mut self.split_view.left_tab_id, &mut self.split_view.right_tab_id);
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
                let history = self.storage.query_history(&q, 6);
                let out = build_omnibox_suggestions(
                    &q,
                    &settings.default_search_engine_id,
                    &self.tabs,
                    &bookmarks,
                    &history,
                );
                Ok(json!(out))
            }

            // Bookmarks
            "bookmarks:list" => Ok(json!(self.storage.list_bookmarks())),
            "bookmarks:add" => {
                let obj = args.first().cloned().unwrap_or(json!({}));
                let title = obj.get("title").and_then(|v| v.as_str()).unwrap_or("").to_string();
                let url = obj.get("url").and_then(|v| v.as_str()).unwrap_or("").to_string();
                let folder = obj
                    .get("folder")
                    .and_then(|v| v.as_str())
                    .unwrap_or("Bookmarks Bar")
                    .to_string();
                let favicon = obj.get("favicon").and_then(|v| v.as_str()).map(String::from);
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
                    patch.get("folder").and_then(|v| v.as_str()).map(String::from),
                )))
            }
            "bookmarks:is-bookmarked" => Ok(json!(self.storage.is_bookmarked(&arg_str(0)))),
            "bookmarks:export-html" => Ok(json!(self.storage.export_bookmarks_html())),
            "bookmarks:import-html" => Ok(json!(self.storage.import_bookmarks_html(&arg_str(0)))),

            // History
            "history:query" => {
                let q = arg_str(0);
                let limit = args.get(1).and_then(|v| v.as_u64()).unwrap_or(100) as usize;
                Ok(json!(self.storage.query_history(&q, limit)))
            }
            "history:delete" => Ok(json!(self.storage.delete_history(&arg_str(0)))),
            "history:clear" => {
                let range = args.first().and_then(|v| v.as_str()).unwrap_or("all");
                self.storage.clear_history(range);
                Ok(Value::Null)
            }

            // Downloads (Full native WebView2 integration)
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
                    let ok = std::process::Command::new("cmd")
                        .args(["/C", "start", "", &d.save_path])
                        .spawn()
                        .is_ok();
                    Ok(json!(ok))
                } else {
                    Ok(json!(false))
                }
            }
            "downloads:show-in-folder" => {
                let id = arg_str(0);
                if let Some(d) = self.downloads.iter().find(|d| d.id == id) {
                    let ok = std::process::Command::new("explorer")
                        .arg(format!("/select,{}", d.save_path))
                        .spawn()
                        .is_ok();
                    Ok(json!(ok))
                } else {
                    Ok(json!(false))
                }
            }
            "downloads:clear-completed" => {
                self.downloads
                    .retain(|d| d.state == "progressing" || d.state == "paused");
                self.emit("event:downloads-updated", json!(self.downloads));
                Ok(Value::Null)
            }

            // Settings & Eco Performance
            "settings:get" => Ok(json!(self.storage.settings())),
            "settings:update" => {
                let mut current =
                    serde_json::to_value(self.storage.settings()).unwrap_or(json!({}));
                if let (Some(dst), Some(src)) = (
                    current.as_object_mut(),
                    args.first().and_then(|v| v.as_object()),
                ) {
                    for (k, v) in src {
                        dst.insert(k.clone(), v.clone());
                    }
                }
                if let Ok(next) = serde_json::from_value::<BrowserSettings>(current) {
                    self.hibernation.update_policy(next.eco.clone());
                    if let Ok(mut sh) = self.shield.lock() {
                        sh.update_config(next.shield.clone());
                    }
                    if next.user_agent_preset != "default" {
                        for wv in self.tab_webviews.values() {
                            webview2_hooks::apply_user_agent_preset(wv, &next.user_agent_preset);
                        }
                    }
                    let saved = self.storage.update_settings(next);
                    self.emit("event:settings-updated", json!(saved));
                    Ok(json!(saved))
                } else {
                    Ok(json!(self.storage.settings()))
                }
            }
            "perf:get-metrics" => {
                let hibernated = self.tabs.iter().filter(|t| t.is_hibernated).count();
                let active = self.tabs.len().saturating_sub(hibernated);
                let blocked = self.shield.lock().map(|s| s.stats().total_blocked).unwrap_or(0);
                let (mem_saved, cpu_saved) = self.hibernation.estimate_savings(hibernated, blocked);
                Ok(json!(self.telemetry.collect(
                    self.hibernation.policy().mode,
                    active,
                    hibernated,
                    mem_saved,
                    cpu_saved
                )))
            }
            "perf:set-eco-mode" => {
                let mode: EcoMode = args
                    .first()
                    .and_then(|v| serde_json::from_value(v.clone()).ok())
                    .unwrap_or(EcoMode::Eco);
                let policy = self.hibernation.set_eco_mode(mode);
                let mut s = self.storage.settings();
                s.eco = policy.clone();
                let saved = self.storage.update_settings(s);
                self.emit("event:settings-updated", json!(saved));
                self.layout_webviews(window);
                Ok(json!(policy))
            }
            "perf:update-eco-policy" => {
                let mut cur =
                    serde_json::to_value(self.hibernation.policy()).unwrap_or(json!({}));
                if let (Some(dst), Some(src)) = (
                    cur.as_object_mut(),
                    args.first().and_then(|v| v.as_object()),
                ) {
                    for (k, v) in src {
                        dst.insert(k.clone(), v.clone());
                    }
                }
                if let Ok(next) = serde_json::from_value::<EcoPolicy>(cur) {
                    let policy = self.hibernation.update_policy(next);
                    let mut s = self.storage.settings();
                    s.eco = policy.clone();
                    let saved = self.storage.update_settings(s);
                    self.emit("event:settings-updated", json!(saved));
                    Ok(json!(policy))
                } else {
                    Ok(json!(self.hibernation.policy()))
                }
            }

            // Security & Shield
            "security:get-shield-config" => {
                let cfg = self.shield.lock().map(|s| s.config().clone()).unwrap_or_default();
                Ok(json!(cfg))
            }
            "security:update-shield-config" => {
                let mut cur = self
                    .shield
                    .lock()
                    .ok()
                    .and_then(|s| serde_json::to_value(s.config()).ok())
                    .unwrap_or(json!({}));
                if let (Some(dst), Some(src)) = (
                    cur.as_object_mut(),
                    args.first().and_then(|v| v.as_object()),
                ) {
                    for (k, v) in src {
                        dst.insert(k.clone(), v.clone());
                    }
                }
                let next: ShieldConfig = serde_json::from_value(cur).unwrap_or_default();
                let applied = self
                    .shield
                    .lock()
                    .map(|mut s| s.update_config(next.clone()))
                    .unwrap_or(next);
                let mut settings = self.storage.settings();
                settings.shield = applied.clone();
                let saved = self.storage.update_settings(settings);
                self.emit("event:settings-updated", json!(saved));
                Ok(json!(applied))
            }
            "security:toggle-whitelist" => {
                let origin = arg_str(0);
                let mut cfg = self.shield.lock().map(|s| s.config().clone()).unwrap_or_default();
                let added = if let Some(pos) = cfg.custom_whitelist.iter().position(|x| x == &origin) {
                    cfg.custom_whitelist.remove(pos);
                    false
                } else {
                    cfg.custom_whitelist.push(origin);
                    true
                };
                if let Ok(mut sh) = self.shield.lock() {
                    sh.update_config(cfg.clone());
                }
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
                let info = self
                    .shield
                    .lock()
                    .map(|s| s.site_security_info(&url, tab_id))
                    .unwrap_or_else(|_| aether_core::models::SiteSecurityInfo::from_url(&url));
                Ok(json!(info))
            }
            "security:get-permissions" => Ok(json!(Vec::<Value>::new())),
            "security:set-permission" | "security:clear-permissions" => Ok(Value::Null),
            "security:clear-browsing-data" | "privacy:clear-browsing-data" => {
                self.storage.clear_history("all");
                self.closed_tabs.clear();
                for wv in self.tab_webviews.values() {
                    webview2_hooks::clear_webview2_browsing_data(wv);
                    break;
                }
                Ok(json!(true))
            }

            // Reading List
            "reading-list:list" => Ok(json!(self.storage.list_reading_list())),
            "reading-list:add" => {
                let obj = args.first().cloned().unwrap_or(json!({}));
                let url = obj.get("url").and_then(|v| v.as_str()).unwrap_or("").to_string();
                let title = obj.get("title").and_then(|v| v.as_str()).unwrap_or("").to_string();
                let favicon = obj.get("favicon").and_then(|v| v.as_str()).map(String::from);
                Ok(json!(self.storage.add_reading_list_item(url, title, favicon)))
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

            // Site Boosts (Arc-inspired generic live CSS injection & persistence)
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
            "boosts:list" => Ok(json!(self.storage.list_boosts())),
            "boosts:save" => {
                let (origin, config) = if let Some(obj) = args.first().and_then(|v| v.as_object()) {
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
                    if let Some(css) = config.get("css").and_then(|v| v.as_str()) {
                        if let Ok(mut map) = self.boost_css_map.lock() {
                            if css.trim().is_empty() {
                                map.remove(&origin);
                            } else {
                                map.insert(origin.clone(), css.to_string());
                            }
                        }
                        for tab in &self.tabs {
                            if let Ok(parsed) = url::Url::parse(&tab.url) {
                                if parsed.origin().ascii_serialization() == origin {
                                    if let Some(wv) = self.tab_webviews.get(&tab.id) {
                                        webview2_hooks::apply_site_boost_css(wv, css);
                                    }
                                }
                            }
                        }
                    }
                    let all = self.storage.save_boost(origin, config);
                    Ok(json!(all))
                } else {
                    Ok(json!(self.storage.list_boosts()))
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

            // Copy Clean Tracking-Free URL straight to Windows clipboard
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
                    .map(|mut s| s.sanitize_url(&raw_url))
                    .unwrap_or(raw_url);
                let ok = if !clean.is_empty() {
                    webview2_hooks::write_text_to_clipboard(&clean)
                } else {
                    false
                };
                Ok(json!({ "ok": ok, "url": clean }))
            }

            // Named Session Snapshots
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
            "security:get-audit" => {
                let cfg = self.shield.lock().map(|s| s.config().clone()).unwrap_or_default();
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

            // Password Vault
            "vault:get-status" => Ok(json!(self.vault.status())),
            "vault:setup" => Ok(json!(self.vault.setup(&arg_str(0))?)),
            "vault:unlock" => Ok(json!(self.vault.unlock(&arg_str(0))?)),
            "vault:lock" => {
                self.vault.lock();
                Ok(Value::Null)
            }
            "vault:list" => {
                let origin = args.first().and_then(|v| v.as_str());
                Ok(json!(self.vault.list(origin)))
            }
            "vault:get" => Ok(json!(self.vault.get(&arg_str(0)))),
            "vault:save" => {
                let obj = args.first().cloned().unwrap_or(json!({}));
                let now = now_millis();
                let entry = VaultEntry {
                    id: obj
                        .get("id")
                        .and_then(|v| v.as_str())
                        .filter(|s| !s.is_empty())
                        .map(String::from)
                        .unwrap_or_else(|| Uuid::new_v4().to_string()),
                    title: obj.get("title").and_then(|v| v.as_str()).unwrap_or("").into(),
                    origin: obj.get("origin").and_then(|v| v.as_str()).unwrap_or("").into(),
                    username: obj.get("username").and_then(|v| v.as_str()).unwrap_or("").into(),
                    password: obj.get("password").and_then(|v| v.as_str()).unwrap_or("").into(),
                    notes: obj.get("notes").and_then(|v| v.as_str()).map(String::from),
                    created_at: now,
                    updated_at: now,
                    last_used_at: None,
                };
                Ok(json!(self.vault.save(entry)?))
            }
            "vault:delete" => Ok(json!(self.vault.delete(&arg_str(0))?)),
            "vault:generate-password" => {
                let len = args.first().and_then(|v| v.as_u64()).unwrap_or(20) as usize;
                let opts = args.get(1).cloned().unwrap_or(json!({}));
                let symbols = opts.get("symbols").and_then(|v| v.as_bool()).unwrap_or(true);
                let numbers = opts.get("numbers").and_then(|v| v.as_bool()).unwrap_or(true);
                let upper = opts.get("uppercase").and_then(|v| v.as_bool()).unwrap_or(true);
                Ok(json!(self.vault.generate_password(len, symbols, numbers, upper)))
            }

            _ => Ok(Value::Null),
        }
    }
}
