//! Multi-window lifecycle manager, Win32 frameless border/Snap-Layouts subclassing,
//! native window drag (`ReleaseCapture + WM_NCLBUTTONDOWN`), Z-order redock, and crash recovery.

use crate::app_runtime::AppRuntime;
use crate::browser::{self, BrowserEngine, DetachedLiveTab, DetachedWindowPayload};
use crate::compositor;
use crate::events::UserEvent;
use crate::instance_bootstrap;
use crate::webview2_hooks::{self, AetherWebView, ChromeWebViewSpec};
use crate::window_subclass;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tao::dpi::LogicalSize;
use tao::event_loop::{EventLoopProxy, EventLoopWindowTarget};
use tao::window::{Window, WindowBuilder, WindowId};

pub struct BrowserWindow {
    pub window: Window,
    pub chrome_webview: Rc<AetherWebView>,
    pub engine: BrowserEngine,
    pub last_chrome_phys: (u32, u32),
    pub was_minimized: bool,
    pub initial_shown: bool,
}

#[derive(Debug, Clone)]
pub struct SingleTabDragState {
    pub window_id: WindowId,
    pub tab_id: String,
    pub started_at: Instant,
    pub entered_sizemove: bool,
}

pub struct WindowManagerState {
    pub runtime: Arc<AppRuntime>,
    pub proxy: EventLoopProxy<UserEvent>,
    pub windows: HashMap<WindowId, BrowserWindow>,
    pub window_z_order: Vec<WindowId>,
    pub focused_window_id: Option<WindowId>,
    pub closing_windows: HashSet<WindowId>,
    pub active_drop_preview_window: Option<WindowId>,
    pub active_single_tab_drag: Option<SingleTabDragState>,
    pub ipc_owners: HashMap<String, (WindowId, Instant)>,
    pub startup_urls: Vec<String>,
    pub exit_armed: bool,
}

#[allow(unused_imports)]
pub use crate::compositor::{apply_dwm_window_theme, apply_window_mica_policy};
pub use window_subclass::{register_active_window_manager, start_native_window_drag};

pub(crate) fn resolve_initial_window_theme(
    settings: &aether_core::models::BrowserSettings,
    detached_live: Option<&DetachedLiveTab>,
) -> String {
    if let Some(live) = detached_live {
        if live.tab.is_private {
            return "dark".into();
        }
        browser::resolve_effective_theme_for_workspace(
            &live.workspaces,
            settings,
            &live.tab.workspace_id,
        )
    } else {
        aether_core::models::effective_global_theme(settings)
    }
}

pub fn resolve_ipc_in_chrome(
    chrome_webview: &AetherWebView,
    id: &str,
    ok: bool,
    payload: &serde_json::Value,
) {
    let json_str = webview2_hooks::format_ipc_response_json(id, ok, payload);
    let _ = webview2_hooks::post_chrome_json(chrome_webview, &json_str);
}

pub fn emit_to_chrome(chrome_webview: &AetherWebView, channel: &str, payload: &serde_json::Value) {
    let _ = webview2_hooks::post_chrome_event(chrome_webview, channel, payload);
}

/// Resolves the legacy isolated WebView2 UserDataFolder (`persist:chrome`); retained for
/// storage path boundary tests after unifying `chrome_webview` onto `direct_env`.
#[allow(dead_code)]
pub(crate) fn chrome_profile_dir(data_dir: &std::path::Path) -> std::path::PathBuf {
    browser::partition_profile_dir(data_dir, "persist:chrome")
}

/// Returns `true` only when an incoming Chrome WebView2 IPC request originates from an allowed
/// embedded Aether Chrome UI URI.
pub(crate) fn should_dispatch_chrome_ipc(uri: &str) -> bool {
    crate::assets::is_allowed_chrome_uri(uri)
}

const UNSAFE_CHROME_UI_EXTERNAL_FLAG_KEYS: &[&str] = &[
    "--no-sandbox",
    "--disable-web-security",
    "--remote-debugging-port",
    "--remote-debugging-pipe",
    "--user-data-dir",
    "--proxy-server",
    "--proxy-pac-url",
    "--proxy-bypass-list",
    "--disable-quic",
    "--disable-site-isolation-trials",
    "--allow-running-insecure-content",
    "--ignore-certificate-errors",
    "--load-extension",
    "--disable-extensions-except",
    "--disable-gpu-sandbox",
];

fn sanitize_chrome_ui_feature_token(
    token: &str,
    flag_name: &str,
    blocked_feature: &str,
) -> Option<String> {
    let prefix = format!("{flag_name}=");
    let raw_list = token.get(prefix.len()..)?;
    let filtered: Vec<&str> = raw_list
        .split(',')
        .map(str::trim)
        .filter(|feat| !feat.is_empty() && !feat.eq_ignore_ascii_case(blocked_feature))
        .collect();
    if filtered.is_empty() {
        None
    } else {
        Some(format!("{prefix}{}", filtered.join(",")))
    }
}

fn sanitize_chrome_ui_external_args(external_args: Option<&str>) -> Option<String> {
    let raw = external_args?.trim();
    if raw.is_empty() {
        return None;
    }
    let mut kept = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    let push_if_safe = |token: String, out: &mut Vec<String>| {
        if token.is_empty() {
            return;
        }
        let key = token
            .split_once('=')
            .map(|(k, _)| k)
            .unwrap_or(&token)
            .to_ascii_lowercase();
        if UNSAFE_CHROME_UI_EXTERNAL_FLAG_KEYS.contains(&key.as_str()) {
            return;
        }
        if key == "--enable-features" {
            if let Some(cleaned) = sanitize_chrome_ui_feature_token(
                &token,
                "--enable-features",
                "StrictOriginIsolation",
            ) {
                out.push(cleaned);
            }
            return;
        }
        if key == "--disable-features" {
            if let Some(cleaned) = sanitize_chrome_ui_feature_token(
                &token,
                "--disable-features",
                "CalculateNativeWinOcclusion",
            ) {
                out.push(cleaned);
            }
            return;
        }
        out.push(token);
    };
    for ch in raw.chars() {
        match ch {
            '"' => {
                in_quotes = !in_quotes;
                current.push(ch);
            }
            c if c.is_whitespace() && !in_quotes => {
                if !current.is_empty() {
                    push_if_safe(std::mem::take(&mut current), &mut kept);
                }
            }
            c => current.push(c),
        }
    }
    if !current.is_empty() {
        push_if_safe(current, &mut kept);
    }
    if kept.is_empty() {
        None
    } else {
        Some(kept.join(" "))
    }
}

/// Builds minimal, isolated WebView2 launch args for the Chrome UI (`aether-chrome://`):
/// no loopback proxy, no `--disable-quic`, no `StrictOriginIsolation`, native occlusion kept
/// intact, and Edge background bloat (`msSmartScreenProtection`, `msWebOOUI`, Privacy Sandbox)
/// disabled on the offline `connect-src 'none'` Chrome UI environment.
#[allow(dead_code)]
pub(crate) fn build_chrome_ui_args(hardware_accel: bool, external_args: Option<&str>) -> String {
    let mut args = vec![
        "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection,InterestFeedContentSuggestions,Topics,Fledge,PrivacySandboxAdsAPIsOverride,AttributionReporting,BrowsingTopics,InterestGroupStorage,AdInterestGroupAPI,FencedFrames",
        "--enable-features=RemoveRedirectionBitmap",
    ];
    if !hardware_accel {
        args.push("--disable-gpu");
        args.push("--disable-gpu-compositing");
    }
    let base = args.join(" ");
    let sanitized_ext = sanitize_chrome_ui_external_args(external_args);
    webview2_hooks::theme_eco::merge_mandatory_webview2_args(&base, sanitized_ext.as_deref())
}

fn resolve_boot_accent_hex(accent_id: &str, custom_accent_hex: &str) -> String {
    let custom = custom_accent_hex.trim();
    if (accent_id.eq_ignore_ascii_case("custom") || !custom.is_empty())
        && custom.starts_with('#')
        && (custom.len() == 4 || custom.len() == 7)
        && custom[1..].bytes().all(|b| b.is_ascii_hexdigit())
    {
        return custom.to_ascii_lowercase();
    }
    match accent_id.trim().to_ascii_lowercase().as_str() {
        "cobalt" => "#5b8def",
        "indigo" => "#6366f1",
        "emerald" => "#10b981",
        "cyan" => "#06b6d4",
        "violet" => "#8b5cf6",
        "rose" => "#f43f5e",
        "amber" => "#f59e0b",
        "sky" => "#0ea5e9",
        "teal" => "#14b8a6",
        _ => "#5b8def",
    }
    .to_string()
}

/// Builds a tiny, CSP-safe `AddScriptToExecuteOnDocumentCreated` boot script injected into
/// `chrome_webview` before `Navigate("aether-chrome://localhost/index.html")` so first paint
/// applies `data-theme`, `html.aether-mica`, and `window.__AETHER_BOOT__` with zero white flash.
pub(crate) fn build_chrome_boot_script(
    theme: &str,
    settings: &aether_core::models::BrowserSettings,
    mica_active: bool,
) -> String {
    let clean_theme = if theme.trim().is_empty() {
        "dark"
    } else {
        theme.trim()
    };
    let accent_color = resolve_boot_accent_hex(&settings.accent_id, &settings.custom_accent_hex);
    let eco_mode = serde_json::to_value(settings.eco.mode)
        .ok()
        .and_then(|v| v.as_str().map(String::from))
        .unwrap_or_else(|| "eco".to_string());
    let chrome_style = if (settings.tab_layout == "horizontal"
        && settings.chrome_style == "spatial")
        || settings.chrome_style.trim().is_empty()
    {
        "island"
    } else {
        settings.chrome_style.trim()
    };
    let boot_json = serde_json::json!({
        "theme": clean_theme,
        "accentColor": accent_color,
        "micaBackdrop": mica_active,
        "eco": { "mode": eco_mode },
        "chromeStyle": chrome_style,
    })
    .to_string();
    format!(
        "(()=>{{try{{const r=document.documentElement;const b={boot_json};window.__AETHER_BOOT__=b;r.setAttribute('data-theme',b.theme);if(b.micaBackdrop){{r.classList.add('aether-mica');r.setAttribute('data-mica-backdrop','true');}}const t=b.theme;const dk=t==='dark'||t==='midnight'||t==='nord'||t==='rose-pine'||t==='forest'||(t==='system'&&window.matchMedia&&window.matchMedia('(prefers-color-scheme:dark)').matches);if(dk)r.classList.add('dark');if(t!=='dark'&&t!=='light'&&t!=='system')r.classList.add('theme-'+t);if(b.eco&&b.eco.mode==='ultra-eco')r.classList.add('eco-reduced-motion','aether-eco');r.style.setProperty('--aether-accent',b.accentColor);}}catch(_){{}}}})();"
    )
}

fn window_raw_hwnd(window: &Window) -> isize {
    #[cfg(target_os = "windows")]
    {
        use tao::platform::windows::WindowExtWindows;
        window.hwnd()
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = window;
        0
    }
}

fn build_chrome_webview_for_window(
    window: &Window,
    window_id: WindowId,
    runtime: &Arc<AppRuntime>,
    proxy: EventLoopProxy<UserEvent>,
    mica_active: bool,
    initial_theme: &str,
) -> Result<AetherWebView, String> {
    let initial_phys = window.inner_size();
    let boot_script = runtime
        .storage
        .lock()
        .map(|s| build_chrome_boot_script(initial_theme, s.settings_ref(), mica_active))
        .unwrap_or_else(|_| {
            build_chrome_boot_script(
                initial_theme,
                &aether_core::models::BrowserSettings::default(),
                mica_active,
            )
        });
    let ipc_proxy = proxy.clone();
    let spec = ChromeWebViewSpec {
        bounds: (
            0,
            0,
            initial_phys.width.max(1) as i32,
            initial_phys.height.max(1) as i32,
        ),
        visible: true,
        z_order_bottom: true,
        transparent_background: mica_active,
        devtools_enabled: cfg!(debug_assertions),
        disable_reputation_checking: true,
        initial_url: "aether-chrome://localhost/index.html".to_string(),
        boot_script: Some(boot_script),
        expose_window_ipc: true,
        ipc_handler: Some(Arc::new(move |_source, raw| {
            let _ = ipc_proxy.send_event(UserEvent::IpcRequest {
                window_id,
                raw: raw.to_string(),
            });
        })),
        ipc_origin_verifier: Some(Arc::new(|uri| {
            let ok = should_dispatch_chrome_ipc(uri);
            if !ok {
                eprintln!("[aether] dropped IPC message from untrusted URI: {uri}");
            }
            ok
        })),
        protocol_handler: Some(Arc::new(crate::assets::handle_aether_protocol)),
    };

    let raw_hwnd = window_raw_hwnd(window);
    let env_mgr = runtime.get_or_init_tab_env_manager(raw_hwnd, None);
    let chrome_webview = {
        let mut mgr = env_mgr.lock().unwrap_or_else(|e| e.into_inner());
        #[cfg(target_os = "windows")]
        {
            let parent = windows::Win32::Foundation::HWND(raw_hwnd as *mut _);
            mgr.create_chrome_webview(parent, spec)
        }
        #[cfg(not(target_os = "windows"))]
        {
            mgr.create_chrome_webview(raw_hwnd, spec)
        }
    }
    .map_err(|e| format!("Failed to create Chrome WebView2: {e}"))?;

    webview2_hooks::sync_webview_to_client_rect(
        &chrome_webview,
        initial_phys.width.max(1),
        initial_phys.height.max(1),
    );
    webview2_hooks::attach_chrome_webview_hooks(
        &chrome_webview,
        window_id,
        runtime.shortcut_map.clone(),
        proxy,
    );
    Ok(chrome_webview)
}

impl WindowManagerState {
    pub fn new(
        runtime: Arc<AppRuntime>,
        proxy: EventLoopProxy<UserEvent>,
        startup_urls: Vec<String>,
    ) -> Self {
        let prune_data_dir = runtime.data_dir.clone();
        let prune_chrome_dir = chrome_profile_dir(&runtime.data_dir);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(3));
            let _ = instance_bootstrap::prune_stale_chrome_webview_dirs_for(
                &prune_data_dir,
                &prune_chrome_dir,
            );
        });
        Self {
            runtime,
            proxy,
            windows: HashMap::new(),
            window_z_order: Vec::new(),
            focused_window_id: None,
            closing_windows: HashSet::new(),
            active_drop_preview_window: None,
            active_single_tab_drag: None,
            ipc_owners: HashMap::new(),
            startup_urls,
            exit_armed: false,
        }
    }

    pub fn create_browser_window(
        &mut self,
        target: &EventLoopWindowTarget<UserEvent>,
        is_secondary: bool,
        payload: Option<&DetachedWindowPayload>,
        detached_live: Option<DetachedLiveTab>,
    ) -> Option<WindowId> {
        self.create_browser_window_with_fallback(target, is_secondary, payload, detached_live)
            .ok()
    }

    pub fn create_browser_window_with_fallback(
        &mut self,
        target: &EventLoopWindowTarget<UserEvent>,
        is_secondary: bool,
        payload: Option<&DetachedWindowPayload>,
        detached_live: Option<DetachedLiveTab>,
    ) -> Result<WindowId, Option<Box<DetachedLiveTab>>> {
        let is_private_window = payload.and_then(|p| p.is_private) == Some(true)
            || detached_live.as_ref().is_some_and(|l| l.tab.is_private);
        let initial_title = if is_private_window {
            "Aether Browser (Private)"
        } else {
            "Aether Browser"
        };
        let (mica_requested, initial_theme, global_launcher_enabled) = if is_private_window {
            let (mica, launcher) = self
                .runtime
                .storage
                .lock()
                .map(|s| {
                    let cfg = s.settings_ref();
                    (cfg.mica_backdrop, cfg.global_launcher_enabled)
                })
                .unwrap_or((false, true));
            (mica, "dark".into(), launcher)
        } else {
            self.runtime
                .storage
                .lock()
                .map(|s| {
                    let cfg = s.settings_ref();
                    (
                        cfg.mica_backdrop,
                        resolve_initial_window_theme(cfg, detached_live.as_ref()),
                        cfg.global_launcher_enabled,
                    )
                })
                .unwrap_or_else(|_| (false, "dark".into(), true))
        };
        let mica_active = compositor::should_enable_mica_backdrop(mica_requested);

        let mut wb = WindowBuilder::new()
            .with_title(initial_title)
            .with_decorations(false)
            .with_visible(false)
            .with_transparent(mica_active)
            .with_inner_size(LogicalSize::new(1320.0, 840.0))
            .with_min_inner_size(LogicalSize::new(520.0, 420.0));
        if let Some(icon) = instance_bootstrap::load_window_icon() {
            wb = wb.with_window_icon(Some(icon));
        }
        let window = match wb.build(target) {
            Ok(w) => w,
            Err(e) => {
                if !is_secondary {
                    instance_bootstrap::show_fatal_error(
                        "Aether Browser Startup Error",
                        &format!("Failed to create main window: {e}"),
                    );
                }
                return Err(detached_live.map(Box::new));
            }
        };

        if let Some(p) = payload {
            let scale = window.scale_factor();
            let logical_w = p.width.map(|w| {
                if p.size_is_logical {
                    w as f64
                } else {
                    w as f64 / scale
                }
            });
            let logical_h = p.height.map(|h| {
                if p.size_is_logical {
                    h as f64
                } else {
                    h as f64 / scale
                }
            });
            if let (Some(sx), Some(sy)) = (p.screen_x, p.screen_y) {
                browser::position_window_at_point(&window, sx, sy, logical_w, logical_h);
            } else {
                if let (Some(w), Some(h)) = (logical_w, logical_h) {
                    window.set_inner_size(LogicalSize::new(w.max(400.0), h.max(300.0)));
                }
                browser::clamp_window_to_monitor(&window);
            }
        } else {
            browser::clamp_window_to_monitor(&window);
        }

        if mica_active {
            compositor::apply_hwnd_mica_pre_webview(&window, &initial_theme, true);
        } else {
            compositor::apply_dwm_window_theme_inner(&window, &initial_theme, false);
        }
        window_subclass::install_frameless_subclasses(&window);
        window_subclass::sync_global_launcher_hotkey(&window, global_launcher_enabled);
        window.set_visible(true);
        compositor::flush_initial_window_paint(&window);
        if !mica_active {
            compositor::apply_dwm_system_backdrop(&window);
        }
        let initially_visible = window.is_visible();

        let window_id = window.id();
        let chrome_wv = match build_chrome_webview_for_window(
            &window,
            window_id,
            &self.runtime,
            self.proxy.clone(),
            mica_active,
            &initial_theme,
        ) {
            Ok(wv) => Rc::new(wv),
            Err(err) => {
                if !is_secondary {
                    instance_bootstrap::show_fatal_error("Aether Browser Startup Error", &err);
                }
                return Err(detached_live.map(Box::new));
            }
        };
        if mica_active {
            let _ =
                compositor::apply_window_mica_policy(&window, &*chrome_wv, &initial_theme, true);
        }
        window_subclass::subclass_tab_webview_child(&chrome_wv, &window);
        webview2_hooks::send_webview_to_bottom(&chrome_wv);

        let mut engine = BrowserEngine::new_with_runtime(
            self.runtime.clone(),
            self.proxy.clone(),
            is_secondary,
            Some(window_id),
        );
        engine.set_chrome_webview(Rc::clone(&chrome_wv));
        engine.refresh_chrome_process_pids(&chrome_wv);

        if let Some(live) = detached_live {
            engine.adopt_detached_live_tab(live, &window);
        } else if let Some(p) = payload {
            engine.init_detached_window_tab(p, &window);
        }
        engine.on_window_focused();

        let phys = window.inner_size();
        self.window_z_order.push(window_id);
        self.focused_window_id = Some(window_id);
        self.windows.insert(
            window_id,
            BrowserWindow {
                window,
                chrome_webview: chrome_wv,
                engine,
                last_chrome_phys: (phys.width, phys.height),
                was_minimized: false,
                initial_shown: initially_visible,
            },
        );
        if !initially_visible {
            let fallback_proxy = self.proxy.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(50));
                let _ = fallback_proxy.send_event(UserEvent::ShowWindowFallback(window_id));
            });
        }

        Ok(window_id)
    }

    pub fn reveal_window_if_hidden(&mut self, window_id: WindowId) {
        if let Some(bw) = self.windows.get_mut(&window_id) {
            if !bw.initial_shown {
                bw.initial_shown = true;
                if !bw.window.is_visible() {
                    bw.window.set_visible(true);
                    bw.engine.on_window_focused();
                }
            }
        }
    }

    pub fn clear_single_tab_drag(&mut self) {
        if self.active_single_tab_drag.take().is_some() || self.active_drop_preview_window.is_some()
        {
            self.update_drop_preview(None);
        }
    }

    pub fn clear_single_tab_drag_for_window(&mut self, window_id: WindowId) {
        if self
            .active_single_tab_drag
            .as_ref()
            .is_some_and(|d| d.window_id == window_id)
        {
            self.clear_single_tab_drag();
        }
    }

    pub fn mark_single_tab_drag_entered_sizemove(&mut self, window_id: WindowId) {
        if let Some(drag) = self.active_single_tab_drag.as_mut() {
            if drag.window_id == window_id {
                drag.entered_sizemove = true;
            }
        }
    }

    pub fn take_valid_single_tab_drag(&mut self, max_age: Duration) -> Option<SingleTabDragState> {
        let drag = self.active_single_tab_drag.take()?;
        if !drag.entered_sizemove && drag.started_at.elapsed() > max_age {
            self.update_drop_preview(None);
            return None;
        }
        Some(drag)
    }

    pub fn take_single_tab_drag_for_window(
        &mut self,
        window_id: WindowId,
        max_age: Duration,
    ) -> Option<SingleTabDragState> {
        if !self
            .active_single_tab_drag
            .as_ref()
            .is_some_and(|d| d.window_id == window_id)
        {
            return None;
        }
        self.take_valid_single_tab_drag(max_age)
    }

    pub fn rebuild_chrome_webview_on_crash(&mut self, window_id: WindowId) {
        let Some(bw) = self.windows.get_mut(&window_id) else {
            return;
        };
        let (mica_requested, initial_theme) = if bw.engine.is_private_window_context() {
            let mica = self
                .runtime
                .storage
                .lock()
                .map(|s| s.settings_ref().mica_backdrop)
                .unwrap_or(false);
            (mica, "dark".to_string())
        } else {
            self.runtime
                .storage
                .lock()
                .map(|s| {
                    let cfg = s.settings_ref();
                    (
                        cfg.mica_backdrop,
                        aether_core::models::effective_global_theme(cfg),
                    )
                })
                .unwrap_or_else(|_| (false, "dark".to_string()))
        };
        let mica_active = compositor::should_enable_mica_backdrop(mica_requested);

        bw.chrome_webview.close();
        if self.runtime.has_tab_env_manager() {
            let env_mgr = self
                .runtime
                .get_or_init_tab_env_manager(window_raw_hwnd(&bw.window), None);
            let mut mgr = env_mgr.lock().unwrap_or_else(|e| e.into_inner());
            let _ = mgr.invalidate_direct_env_if_exited();
        }

        let mut rebuilt = build_chrome_webview_for_window(
            &bw.window,
            window_id,
            &self.runtime,
            self.proxy.clone(),
            mica_active,
            &initial_theme,
        );
        if rebuilt.is_err() && self.runtime.has_tab_env_manager() {
            // BrowserProcessExited (kind == 0) may have killed the shared direct_env before its
            // async exit notification arrived; invalidate direct_env and retry once cleanly.
            let env_mgr = self
                .runtime
                .get_or_init_tab_env_manager(window_raw_hwnd(&bw.window), None);
            {
                let mut mgr = env_mgr.lock().unwrap_or_else(|e| e.into_inner());
                mgr.invalidate_direct_env();
            }
            rebuilt = build_chrome_webview_for_window(
                &bw.window,
                window_id,
                &self.runtime,
                self.proxy.clone(),
                mica_active,
                &initial_theme,
            );
        }

        match rebuilt {
            Ok(new_wv) => {
                let rc = Rc::new(new_wv);
                if mica_active {
                    let _ = compositor::apply_window_mica_policy(
                        &bw.window,
                        &*rc,
                        &initial_theme,
                        true,
                    );
                }
                window_subclass::subclass_tab_webview_child(&rc, &bw.window);
                webview2_hooks::send_webview_to_bottom(&rc);
                bw.chrome_webview = Rc::clone(&rc);
                bw.engine.set_chrome_webview(Rc::clone(&rc));
                bw.engine.refresh_chrome_process_pids(&*rc);
                bw.engine.layout_webviews(&bw.window);
            }
            Err(err) => {
                eprintln!(
                    "[aether] failed to rebuild crashed chrome webview ({err}); closing window"
                );
                self.close_browser_window(window_id);
                if self.windows.is_empty() {
                    self.exit_armed = true;
                }
            }
        }
    }

    pub fn promote_primary_if_needed(&mut self, closing_wid: WindowId) {
        let was_primary = self
            .windows
            .get(&closing_wid)
            .map(|bw| !bw.engine.is_secondary_window)
            .unwrap_or(false);
        if !was_primary {
            return;
        }
        let closing_tabs = self
            .windows
            .get(&closing_wid)
            .map(|bw| bw.engine.tabs.clone())
            .unwrap_or_default();

        // Pick surviving window with the most tabs so a 1-tab detached window isn't preferred over a full one.
        let promote_id = self
            .windows
            .iter()
            .filter(|(&wid, _)| wid != closing_wid)
            .max_by_key(|(_, bw)| bw.engine.tabs.len())
            .map(|(&wid, _)| wid);

        let Some(target_wid) = promote_id else {
            return;
        };
        if let Some(bw) = self.windows.get_mut(&target_wid) {
            bw.engine.is_secondary_window = false;
            bw.engine.merge_closed_tabs_from(&closing_tabs);
        }
        let survivor_refs: Vec<&BrowserEngine> = self
            .windows
            .iter()
            .filter(|(&wid, _)| wid != closing_wid)
            .map(|(_, bw)| &bw.engine)
            .collect();
        if let Some(promoted) = self.windows.get(&target_wid) {
            promoted
                .engine
                .save_multi_window_session_from(&survivor_refs);
        }
    }

    pub fn close_browser_window(&mut self, window_id: WindowId) {
        self.close_browser_window_inner(window_id, false);
    }

    pub fn quit_all_windows(&mut self) {
        if !self.windows.is_empty() {
            let primary_wid = self
                .windows
                .iter()
                .find(|(_, bw)| !bw.engine.is_secondary_window)
                .map(|(&wid, _)| wid)
                .or_else(|| self.windows.keys().next().copied());
            if let Some(pwid) = primary_wid {
                let all_engines: Vec<&BrowserEngine> =
                    self.windows.values().map(|bw| &bw.engine).collect();
                if let Some(primary) = self.windows.get(&pwid) {
                    primary
                        .engine
                        .save_multi_window_session_for_quit(&all_engines);
                }
            }
        }
        let wids: Vec<WindowId> = self.windows.keys().copied().collect();
        for wid in wids {
            self.close_browser_window_inner(wid, true);
        }
    }

    fn close_browser_window_inner(&mut self, window_id: WindowId, is_app_quit: bool) {
        if !self.closing_windows.insert(window_id) {
            return;
        }
        if !is_app_quit {
            self.promote_primary_if_needed(window_id);
        }
        let Some(mut bw) = self.windows.remove(&window_id) else {
            self.closing_windows.remove(&window_id);
            return;
        };
        self.ipc_owners.retain(|_, (wid, _)| *wid != window_id);
        self.window_z_order.retain(|&id| id != window_id);
        if self.active_drop_preview_window == Some(window_id) {
            self.active_drop_preview_window = None;
        }
        if self
            .active_single_tab_drag
            .as_ref()
            .is_some_and(|d| d.window_id == window_id)
        {
            self.clear_single_tab_drag();
        }
        if self.focused_window_id == Some(window_id) {
            self.focused_window_id = self
                .window_z_order
                .last()
                .copied()
                .or_else(|| self.windows.keys().next().copied());
        }
        let is_last_window = self.windows.is_empty();
        #[cfg(target_os = "windows")]
        let chrome_browser_pid = if is_last_window {
            use crate::webview2_hooks::AsWebViewRef;
            bw.chrome_webview
                .wv_core()
                .and_then(|core| {
                    let mut pid = 0u32;
                    unsafe { core.BrowserProcessId(&mut pid).ok().map(|_| pid) }
                })
                .unwrap_or(0)
        } else {
            0
        };
        if is_last_window {
            self.exit_armed = true;
            // Hide the closing window immediately so close feels instant while WebView2
            // finishes flushing cookies and SQLite WALs in the background (~300ms).
            bw.window.set_visible(false);
            webview2_hooks::cancel_all_downloads();
            // Release chrome_webview's controller before shutdown_cleanly() so
            // live_direct_controllers drops to 0 and shutdown_all_and_wait waits for flush/exit.
            bw.chrome_webview.close();
            if is_app_quit {
                bw.engine.shutdown_cleanly_for_quit();
            } else {
                bw.engine.shutdown_cleanly();
            }
        } else {
            let any_other_private = self.windows.values().any(|w| w.engine.has_private_tabs());
            if is_app_quit {
                bw.engine.shutdown_window_only_for_quit(any_other_private);
            } else {
                bw.engine.shutdown_window_only(any_other_private);
            }
        }
        window_subclass::clear_window_subclass_state(&bw.window);
        webview2_hooks::invalidate_webview_region_cache(&bw.chrome_webview);
        let _ = self
            .runtime
            .telemetry_tx
            .send(browser::TelemetryJob::RemoveWindow(window_id));
        drop(bw);
        if is_app_quit || is_last_window {
            window_subclass::unregister_global_launcher_hotkey();
        } else {
            let launcher_enabled = self
                .runtime
                .storage
                .lock()
                .map(|s| s.settings_ref().global_launcher_enabled)
                .unwrap_or(false);
            if launcher_enabled {
                if let Some(remaining) = self.windows.values().next() {
                    window_subclass::sync_global_launcher_hotkey(&remaining.window, true);
                }
            }
        }
        #[cfg(target_os = "windows")]
        if is_last_window && chrome_browser_pid != 0 {
            let _ = webview2_hooks::env_manager::wait_for_browser_pid_exit(
                chrome_browser_pid,
                std::time::Duration::from_millis(1000),
            );
        }
    }

    pub fn execute_panic_burn(&mut self, origin_window_id: WindowId, ipc_id: &str) {
        let vault_status = {
            let mut vault = self.runtime.vault.lock().unwrap_or_else(|e| e.into_inner());
            vault.lock();
            vault.status()
        };
        let vault_status_json = serde_json::json!(vault_status);

        webview2_hooks::security_cert::clear_all_temp_cert_bypasses();
        webview2_hooks::cancel_all_downloads();
        {
            let mut storage = self
                .runtime
                .storage
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            storage.clear_history_since(None);
            storage.save_downloads(Vec::new());
            storage.clear_permissions(None);
            let boost_origins: Vec<String> = storage.list_boost_configs().into_keys().collect();
            for origin in boost_origins {
                storage.delete_boost(&origin);
            }
        }
        if let Ok(mut map) = self.runtime.permissions_map.lock() {
            map.clear();
        }
        if let Ok(mut zooms) = self.runtime.origin_zooms.lock() {
            zooms.clear();
        }
        let _ = aether_core::storage::write_json_atomic(
            &self.runtime.data_dir.join("zoom-levels.json"),
            &HashMap::<String, f64>::new(),
        );
        if let Ok(mut boosts) = self.runtime.boost_css_map.lock() {
            boosts.clear();
        }

        let mut all_cleared: HashSet<String> = HashSet::new();
        let mut all_mounted: HashSet<String> = HashSet::new();
        for bw in self.windows.values_mut() {
            let cleared = bw
                .engine
                .panic_burn_window_phase1(&bw.window, &vault_status_json);
            all_cleared.extend(cleared);
            all_mounted.extend(bw.engine.mounted_workspace_partitions());
        }

        let mut unmounted_set: HashSet<String> = HashSet::new();
        for bw in self.windows.values_mut() {
            let list = bw
                .engine
                .queue_panic_burn_for_unmounted(&all_cleared, &all_mounted);
            unmounted_set.extend(list);
        }
        let unmounted: Vec<String> = unmounted_set.into_iter().collect();
        browser::spawn_unmounted_partition_wipes(&self.runtime.data_dir, &unmounted);

        for bw in self.windows.values_mut() {
            bw.engine.panic_burn_window_phase2(&bw.window);
        }

        let primary_wid = self
            .windows
            .iter()
            .find(|(_, bw)| !bw.engine.is_secondary_window)
            .map(|(&wid, _)| wid)
            .or_else(|| self.windows.keys().next().copied());
        if let Some(pwid) = primary_wid {
            let all_engines: Vec<&BrowserEngine> =
                self.windows.values().map(|bw| &bw.engine).collect();
            if let Some(primary) = self.windows.get(&pwid) {
                primary
                    .engine
                    .save_multi_window_session_for_quit(&all_engines);
            }
        }

        if let Some(bw) = self.windows.get(&origin_window_id) {
            resolve_ipc_in_chrome(
                &bw.chrome_webview,
                ipc_id,
                true,
                &serde_json::json!({ "ok": true }),
            );
        }
    }

    pub fn find_redock_target_window(
        &self,
        exclude_wid: WindowId,
        screen_x: i32,
        screen_y: i32,
    ) -> Option<(WindowId, f64)> {
        #[cfg(target_os = "windows")]
        let exclude_hwnd = {
            use tao::platform::windows::WindowExtWindows;
            self.windows
                .get(&exclude_wid)
                .map(|bw| bw.window.hwnd())
                .unwrap_or(0)
        };
        #[cfg(not(target_os = "windows"))]
        let exclude_hwnd = 0isize;

        #[cfg(target_os = "windows")]
        let candidates: Vec<(WindowId, isize)> = {
            use tao::platform::windows::WindowExtWindows;
            self.windows
                .iter()
                .filter(|(&wid, bw)| wid != exclude_wid && !bw.window.is_minimized())
                .map(|(&wid, bw)| (wid, bw.window.hwnd()))
                .collect()
        };
        #[cfg(not(target_os = "windows"))]
        let candidates: Vec<(WindowId, isize)> = Vec::new();

        let hwnds: Vec<isize> = candidates.iter().map(|(_, h)| *h).collect();
        let target_wid = if let Some(top_hwnd) =
            browser::find_topmost_window_at_point(screen_x, screen_y, exclude_hwnd, &hwnds)
        {
            candidates
                .iter()
                .find(|(_, h)| *h == top_hwnd)
                .map(|(w, _)| *w)
        } else {
            None
        }?;

        let bw = self.windows.get(&target_wid)?;
        let (cx, cy, cw, ch) = browser::get_window_client_screen_rect(&bw.window)?;
        let ratio = browser::compute_redock_drop_ratio(
            screen_x,
            screen_y,
            cx,
            cy,
            cw,
            ch,
            bw.window.scale_factor(),
            bw.engine.insets.left as f64,
        )?;
        Some((target_wid, ratio))
    }

    pub fn update_drop_preview(&mut self, next_target: Option<(WindowId, f64)>) {
        let next_wid = next_target.map(|(wid, _)| wid);
        if let Some(prev_wid) = self.active_drop_preview_window {
            if Some(prev_wid) != next_wid {
                if let Some(prev_bw) = self.windows.get(&prev_wid) {
                    emit_to_chrome(
                        &prev_bw.chrome_webview,
                        "event:tab-drop-preview",
                        &serde_json::json!({ "active": false }),
                    );
                }
            }
        }
        if let Some((wid, ratio)) = next_target {
            if let Some(bw) = self.windows.get(&wid) {
                emit_to_chrome(
                    &bw.chrome_webview,
                    "event:tab-drop-preview",
                    &serde_json::json!({ "active": true, "ratio": ratio }),
                );
                self.active_drop_preview_window = Some(wid);
            }
        } else {
            self.active_drop_preview_window = None;
        }
    }

    pub fn complete_single_tab_drop(&mut self, source_wid: WindowId, tab_id: &str) {
        self.update_drop_preview(None);
        let Some((cx, cy)) = browser::get_cursor_screen_pos() else {
            return;
        };
        let Some((target_wid, ratio)) = self.find_redock_target_window(source_wid, cx, cy) else {
            return;
        };
        let Some(live) = self
            .windows
            .get_mut(&source_wid)
            .and_then(|bw| bw.engine.extract_single_tab_for_redock(tab_id, &bw.window))
        else {
            return;
        };
        if let Some(target_bw) = self.windows.get_mut(&target_wid) {
            target_bw
                .engine
                .adopt_redocked_live_tab(live, ratio, &target_bw.window);
            target_bw.window.set_focus();
            target_bw.engine.on_window_focused();
        } else {
            if let Some(source_bw) = self.windows.get_mut(&source_wid) {
                source_bw
                    .engine
                    .adopt_detached_live_tab(live, &source_bw.window);
            }
            return;
        }
        let should_close_source = self
            .windows
            .get(&source_wid)
            .map(|bw| bw.engine.tabs.is_empty())
            .unwrap_or(false);
        if should_close_source {
            self.close_browser_window(source_wid);
        } else if let Some(source_bw) = self.windows.get_mut(&source_wid) {
            source_bw
                .engine
                .refresh_after_tab_extracted(&source_bw.window);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::resolve_initial_window_theme;
    use crate::browser::DetachedLiveTab;
    use aether_core::models::{
        default_workspaces, BrowserSettings, ChromeLayoutInsets, Tab, Workspace,
    };

    #[test]
    fn initial_window_theme_prefers_detached_workspace_override_then_global() {
        let settings = BrowserSettings {
            theme: "dark".into(),
            theme_schedule_enabled: false,
            ..Default::default()
        };

        assert_eq!(resolve_initial_window_theme(&settings, None), "dark");

        let base_ws = default_workspaces().into_iter().next().unwrap();
        let ws = Workspace {
            id: "ws-work".into(),
            theme_override: Some("paper".into()),
            ..base_ws
        };
        let live = DetachedLiveTab {
            tab: Tab {
                id: "t1".into(),
                url: "https://example.com".into(),
                title: "Example".into(),
                favicon: String::new(),
                is_loading: false,
                can_go_back: false,
                can_go_forward: false,
                is_pinned: false,
                is_muted: false,
                is_audible: false,
                is_hibernated: false,
                is_suspended: false,
                group_id: None,
                workspace_id: "ws-work".into(),
                memory_kb: 0,
                cpu_percent: 0.0,
                last_active_at: 0,
                is_private: false,
                zoom_factor: 1.0,
                scroll_y: None,
                blocked_count: Some(0),
                parent_tab_id: None,
                island_id: None,
                media_paused: false,
                is_pip: false,
                thumbnail_url: None,
                pin_tier: "none".into(),
                essential_container_id: None,
                folder_id: None,
                last_touched_at: 0,
            },
            webview: None,
            certificate: None,
            media_state: None,
            has_password_form: false,
            workspaces: vec![ws],
            insets: ChromeLayoutInsets::default(),
            private_profile_dir: None,
            private_profile_hold: None,
        };
        assert_eq!(
            resolve_initial_window_theme(&settings, Some(&live)),
            "paper"
        );

        let mut private_live = live;
        private_live.tab.is_private = true;
        assert_eq!(
            resolve_initial_window_theme(&settings, Some(&private_live)),
            "dark"
        );
    }

    #[test]
    fn chrome_profile_dir_is_isolated_from_personal_and_workspace_profiles() {
        let root = std::path::PathBuf::from("aether-test-data");
        let chrome = super::chrome_profile_dir(&root);
        let personal = crate::browser::partition_profile_dir(&root, "persist:personal");
        let ws_default = crate::browser::partition_profile_dir(&root, "persist:ws-default");
        let ws_work = crate::browser::partition_profile_dir(&root, "persist:ws-work");

        assert_ne!(chrome, personal);
        assert_ne!(chrome, ws_default);
        assert_ne!(chrome, ws_work);
        assert_eq!(chrome, root.join("Profiles").join("persist_chrome"));
    }

    #[test]
    fn chrome_ipc_uri_guard_allows_chrome_and_drops_untrusted_uris() {
        assert!(super::should_dispatch_chrome_ipc(
            "aether-chrome://localhost/index.html"
        ));
        assert!(super::should_dispatch_chrome_ipc(
            "https://aether-chrome.localhost/index.html"
        ));
        assert!(super::should_dispatch_chrome_ipc(
            "http://aether-chrome.localhost/settings"
        ));
        assert!(super::should_dispatch_chrome_ipc(
            "aether://localhost/index.html"
        ));
        assert!(super::should_dispatch_chrome_ipc(
            "https://aether.localhost/index.html"
        ));

        assert!(!super::should_dispatch_chrome_ipc("https://evil.com/"));
        assert!(!super::should_dispatch_chrome_ipc(
            "https://aether-chrome.localhost.evil.com/index.html"
        ));
        assert!(!super::should_dispatch_chrome_ipc(
            "http://localhost/index.html"
        ));
        assert!(!super::should_dispatch_chrome_ipc(
            "file:///C:/Windows/win.ini"
        ));
        assert!(!super::should_dispatch_chrome_ipc("javascript:alert(1)"));
        assert!(!super::should_dispatch_chrome_ipc("about:blank"));
        assert!(!super::should_dispatch_chrome_ipc(""));
    }

    #[test]
    fn chrome_ui_args_stay_lean_and_strip_proxy_quic_and_unsafe_external_flags() {
        let accel_on = super::build_chrome_ui_args(true, None);
        assert!(accel_on.contains("--enable-features=RemoveRedirectionBitmap"));
        assert!(accel_on.contains("--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection"));
        assert!(!accel_on.contains("--proxy-server"));
        assert!(!accel_on.contains("--disable-quic"));
        assert!(!accel_on.contains("StrictOriginIsolation"));
        assert!(!accel_on.contains("CalculateNativeWinOcclusion"));
        assert!(!accel_on.contains("--disable-gpu"));

        let accel_off = super::build_chrome_ui_args(false, None);
        assert!(accel_off.contains("--disable-gpu"));
        assert!(accel_off.contains("--disable-gpu-compositing"));

        let merged = super::build_chrome_ui_args(
            true,
            Some("--proxy-server=http://127.0.0.1:9999 --disable-quic --no-sandbox --disable-web-security --remote-debugging-port=9222 --enable-features=StrictOriginIsolation --disable-features=CalculateNativeWinOcclusion,SomeSafeFeature --lang=en-US"),
        );
        assert!(merged.contains("--enable-features=RemoveRedirectionBitmap"));
        assert!(merged.contains("--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection"));
        assert!(merged.contains("--lang=en-US"));
        assert!(!merged.contains("--proxy-server"));
        assert!(!merged.contains("--disable-quic"));
        assert!(!merged.contains("--no-sandbox"));
        assert!(!merged.contains("--disable-web-security"));
        assert!(!merged.contains("--remote-debugging-port"));
        assert!(!merged.contains("StrictOriginIsolation"));
        assert!(!merged.contains("CalculateNativeWinOcclusion"));
    }

    #[test]
    fn chrome_boot_script_sets_theme_mica_and_boot_payload() {
        let mut settings = BrowserSettings {
            theme: "nord".into(),
            accent_id: "emerald".into(),
            chrome_style: "spatial".into(),
            tab_layout: "horizontal".into(),
            ..Default::default()
        };
        settings.eco.mode = aether_core::models::EcoMode::UltraEco;

        let script = super::build_chrome_boot_script("nord", &settings, true);
        assert!(script.contains("window.__AETHER_BOOT__="));
        assert!(script.contains("\"theme\":\"nord\""));
        assert!(script.contains("\"accentColor\":\"#10b981\""));
        assert!(script.contains("\"micaBackdrop\":true"));
        assert!(script.contains("\"mode\":\"ultra-eco\""));
        // Normalized when tabLayout is horizontal + chromeStyle is spatial
        assert!(script.contains("\"chromeStyle\":\"island\""));
        assert!(script.contains("setAttribute('data-theme',b.theme)"));
        assert!(script.contains("classList.add('aether-mica')"));
        assert!(script.contains("eco-reduced-motion"));
    }

    #[test]
    fn resolve_boot_accent_hex_defaults_to_cobalt_and_keeps_indigo_explicit() {
        assert_eq!(super::resolve_boot_accent_hex("cobalt", ""), "#5b8def");
        assert_eq!(super::resolve_boot_accent_hex("COBALT", ""), "#5b8def");
        assert_eq!(super::resolve_boot_accent_hex("", ""), "#5b8def");
        assert_eq!(super::resolve_boot_accent_hex("unknown", ""), "#5b8def");
        assert_eq!(super::resolve_boot_accent_hex("indigo", ""), "#6366f1");
        assert_eq!(
            super::resolve_boot_accent_hex("custom", "#AABBCC"),
            "#aabbcc"
        );

        let settings = BrowserSettings {
            theme: "dark".into(),
            accent_id: "cobalt".into(),
            ..Default::default()
        };
        let script = super::build_chrome_boot_script("dark", &settings, false);
        assert!(script.contains("\"accentColor\":\"#5b8def\""));
    }
}
