//! Multi-window lifecycle manager, Win32 frameless border/Snap-Layouts subclassing,
//! native window drag (`ReleaseCapture + WM_NCLBUTTONDOWN`), Z-order redock, and crash recovery.

use crate::app_runtime::AppRuntime;
use crate::browser::{self, BrowserEngine, DetachedLiveTab, DetachedWindowPayload};
use crate::events::UserEvent;
use crate::instance_bootstrap;
use crate::webview2_hooks;
use crate::window_subclass;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tao::dpi::LogicalSize;
use tao::event_loop::{EventLoopProxy, EventLoopWindowTarget};
use tao::window::{Window, WindowBuilder, WindowId};
use wry::{WebContext, WebView, WebViewBuilder, WebViewBuilderExtWindows};

pub struct BrowserWindow {
    pub window: Window,
    pub chrome_webview: Rc<WebView>,
    pub engine: BrowserEngine,
    pub last_chrome_phys: (u32, u32),
    pub was_minimized: bool,
    pub initial_shown: bool,
}

pub struct WindowManagerState {
    pub runtime: Arc<AppRuntime>,
    pub proxy: EventLoopProxy<UserEvent>,
    pub chrome_web_context: WebContext,
    pub windows: HashMap<WindowId, BrowserWindow>,
    pub window_z_order: Vec<WindowId>,
    pub focused_window_id: Option<WindowId>,
    pub closing_windows: HashSet<WindowId>,
    pub active_drop_preview_window: Option<WindowId>,
    pub active_single_tab_drag: Option<(WindowId, String)>,
    pub ipc_owners: HashMap<String, (WindowId, Instant)>,
    pub startup_urls: Vec<String>,
    pub exit_armed: bool,
}

pub use window_subclass::{register_active_window_manager, start_native_window_drag};

#[cfg(target_os = "windows")]
fn theme_background_brush(theme: &str) -> isize {
    use std::sync::OnceLock;
    use windows::Win32::Foundation::COLORREF;
    use windows::Win32::Graphics::Gdi::CreateSolidBrush;

    static DARK_BRUSH: OnceLock<isize> = OnceLock::new();
    static LIGHT_BRUSH: OnceLock<isize> = OnceLock::new();
    static PAPER_BRUSH: OnceLock<isize> = OnceLock::new();

    if theme.trim().eq_ignore_ascii_case("paper") {
        *PAPER_BRUSH.get_or_init(|| unsafe { CreateSolidBrush(COLORREF(0x00E0_EDF3)).0 as isize })
    } else if webview2_hooks::map_theme_to_color_scheme_name(theme) == "light" {
        *LIGHT_BRUSH.get_or_init(|| unsafe { CreateSolidBrush(COLORREF(0x00F5_EFEC)).0 as isize })
    } else {
        *DARK_BRUSH.get_or_init(|| unsafe { CreateSolidBrush(COLORREF(0x0016_100E)).0 as isize })
    }
}

#[cfg(target_os = "windows")]
fn apply_dwm_window_theme_inner(window: &Window, theme: &str, include_backdrop: bool) {
    use core::ffi::c_void;
    use tao::platform::windows::WindowExtWindows;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Dwm::{
        DwmSetWindowAttribute, DWMSBT_MAINWINDOW, DWMWINDOWATTRIBUTE,
        DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
        DWMWCP_ROUND,
    };
    use windows::Win32::Graphics::Gdi::InvalidateRect;
    use windows::Win32::UI::WindowsAndMessaging::{
        IsWindowVisible, SetClassLongPtrW, GCLP_HBRBACKGROUND,
    };

    let hwnd = HWND(window.hwnd() as *mut _);
    if hwnd.is_invalid() {
        return;
    }
    let use_dark: i32 = if webview2_hooks::map_theme_to_color_scheme_name(theme) != "light" {
        1
    } else {
        0
    };
    let corner = DWMWCP_ROUND;
    let backdrop = DWMSBT_MAINWINDOW.0;
    let brush = theme_background_brush(theme);
    unsafe {
        if brush != 0 {
            SetClassLongPtrW(hwnd, GCLP_HBRBACKGROUND, brush);
            if IsWindowVisible(hwnd).as_bool() {
                let _ = InvalidateRect(Some(hwnd), None, true);
            }
        }
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&use_dark as *const i32).cast::<c_void>(),
            std::mem::size_of::<i32>() as u32,
        );
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWINDOWATTRIBUTE(DWMWA_WINDOW_CORNER_PREFERENCE.0),
            std::ptr::from_ref(&corner).cast::<c_void>(),
            std::mem::size_of_val(&corner) as u32,
        );
        if include_backdrop {
            // Safe on Windows 10 (returns E_INVALIDARG and is ignored); enables Mica on Windows 11.
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_SYSTEMBACKDROP_TYPE,
                (&backdrop as *const i32).cast::<c_void>(),
                std::mem::size_of::<i32>() as u32,
            );
        }
    }
}

#[cfg(target_os = "windows")]
pub fn apply_dwm_window_theme(window: &Window, theme: &str) {
    apply_dwm_window_theme_inner(window, theme, true);
}

#[cfg(target_os = "windows")]
fn flush_initial_window_paint(window: &Window) {
    use tao::platform::windows::WindowExtWindows;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Gdi::UpdateWindow;

    let hwnd = HWND(window.hwnd() as *mut _);
    if !hwnd.is_invalid() {
        unsafe {
            let _ = UpdateWindow(hwnd);
        }
    }
}

#[cfg(target_os = "windows")]
fn apply_dwm_system_backdrop(window: &Window) {
    use core::ffi::c_void;
    use tao::platform::windows::WindowExtWindows;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Dwm::{
        DwmSetWindowAttribute, DWMSBT_MAINWINDOW, DWMWA_SYSTEMBACKDROP_TYPE,
    };

    let hwnd = HWND(window.hwnd() as *mut _);
    if hwnd.is_invalid() {
        return;
    }
    let backdrop = DWMSBT_MAINWINDOW.0;
    unsafe {
        // Safe on Windows 10 (returns E_INVALIDARG and is ignored); enables Mica on Windows 11.
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_SYSTEMBACKDROP_TYPE,
            (&backdrop as *const i32).cast::<c_void>(),
            std::mem::size_of::<i32>() as u32,
        );
    }
}

#[cfg(not(target_os = "windows"))]
fn apply_dwm_window_theme_inner(_window: &Window, _theme: &str, _include_backdrop: bool) {}

#[cfg(not(target_os = "windows"))]
pub fn apply_dwm_window_theme(_window: &Window, _theme: &str) {}

#[cfg(not(target_os = "windows"))]
fn flush_initial_window_paint(_window: &Window) {}

#[cfg(not(target_os = "windows"))]
fn apply_dwm_system_backdrop(_window: &Window) {}

pub fn resolve_ipc_in_chrome(
    chrome_webview: &WebView,
    id: &str,
    ok: bool,
    payload: &serde_json::Value,
) {
    let json_str = webview2_hooks::format_ipc_response_json(id, ok, payload);
    let _ = webview2_hooks::post_chrome_json(chrome_webview, &json_str);
}

pub fn emit_to_chrome(chrome_webview: &WebView, channel: &str, payload: &serde_json::Value) {
    let _ = webview2_hooks::post_chrome_event(chrome_webview, channel, payload);
}

fn build_chrome_webview_for_window(
    window: &Window,
    window_id: WindowId,
    chrome_web_context: &mut WebContext,
    runtime: &Arc<AppRuntime>,
    proxy: EventLoopProxy<UserEvent>,
) -> Result<WebView, String> {
    let initial_phys = window.inner_size();
    let ipc_proxy = proxy.clone();
    let mut builder = WebViewBuilder::with_web_context(chrome_web_context)
        .with_url("aether-chrome://localhost/index.html")
        .with_bounds(wry::Rect {
            position: wry::dpi::PhysicalPosition::new(0i32, 0i32).into(),
            size: wry::dpi::PhysicalSize::new(
                initial_phys.width.max(1),
                initial_phys.height.max(1),
            )
            .into(),
        });

    if !runtime.external_webview2_args && !runtime.tab_args.is_empty() {
        builder = builder.with_additional_browser_args(&runtime.tab_args);
    }

    let chrome_webview = builder
        .with_custom_protocol("aether-chrome".into(), move |_wv_id, request| {
            crate::assets::handle_aether_protocol(&request.uri().to_string())
        })
        .with_ipc_handler(move |req| {
            let _ = ipc_proxy.send_event(UserEvent::IpcRequest {
                window_id,
                raw: req.body().to_string(),
            });
        })
        .build_as_child(window)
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
    pub fn new(runtime: Arc<AppRuntime>, proxy: EventLoopProxy<UserEvent>, startup_urls: Vec<String>) -> Self {
        let chrome_dir = browser::partition_profile_dir(&runtime.data_dir, "persist:personal");
        let _ = std::fs::create_dir_all(&chrome_dir);
        let prune_data_dir = runtime.data_dir.clone();
        let prune_chrome_dir = chrome_dir.clone();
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
            chrome_web_context: WebContext::new(Some(chrome_dir)),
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
        let mut wb = WindowBuilder::new()
            .with_title("Aether Browser")
            .with_decorations(false)
            .with_visible(false)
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
                return None;
            }
        };

        if let Some(p) = payload {
            let scale = window.scale_factor();
            let logical_w = p
                .width
                .map(|w| if p.size_is_logical { w as f64 } else { w as f64 / scale });
            let logical_h = p
                .height
                .map(|h| if p.size_is_logical { h as f64 } else { h as f64 / scale });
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

        let initial_theme = self
            .runtime
            .storage
            .lock()
            .map(|s| s.settings_ref().theme.clone())
            .unwrap_or_else(|_| "dark".into());
        apply_dwm_window_theme_inner(&window, &initial_theme, false);
        window_subclass::install_frameless_subclasses(&window);
        window.set_visible(true);
        flush_initial_window_paint(&window);
        apply_dwm_system_backdrop(&window);
        let initially_visible = window.is_visible();

        let window_id = window.id();
        let chrome_wv = match build_chrome_webview_for_window(
            &window,
            window_id,
            &mut self.chrome_web_context,
            &self.runtime,
            self.proxy.clone(),
        ) {
            Ok(wv) => Rc::new(wv),
            Err(err) => {
                if !is_secondary {
                    instance_bootstrap::show_fatal_error("Aether Browser Startup Error", &err);
                }
                return None;
            }
        };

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

        Some(window_id)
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

    pub fn rebuild_chrome_webview_on_crash(&mut self, window_id: WindowId) {
        let Some(bw) = self.windows.get_mut(&window_id) else {
            return;
        };
        if let Ok(new_wv) = build_chrome_webview_for_window(
            &bw.window,
            window_id,
            &mut self.chrome_web_context,
            &self.runtime,
            self.proxy.clone(),
        ) {
            let rc = Rc::new(new_wv);
            window_subclass::subclass_tab_webview_child(&rc, &bw.window);
            webview2_hooks::send_webview_to_bottom(&rc);
            bw.chrome_webview = Rc::clone(&rc);
            bw.engine.set_chrome_webview(rc);
            bw.engine.layout_webviews(&bw.window);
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
            promoted.engine.save_multi_window_session_from(&survivor_refs);
        }
    }

    pub fn close_browser_window(&mut self, window_id: WindowId) {
        if !self.closing_windows.insert(window_id) {
            return;
        }
        self.promote_primary_if_needed(window_id);
        let Some(mut bw) = self.windows.remove(&window_id) else {
            self.closing_windows.remove(&window_id);
            return;
        };
        self.ipc_owners.retain(|_, (wid, _)| *wid != window_id);
        self.window_z_order.retain(|&id| id != window_id);
        if self.focused_window_id == Some(window_id) {
            self.focused_window_id = self
                .window_z_order
                .last()
                .copied()
                .or_else(|| self.windows.keys().next().copied());
        }
        let is_last_window = self.windows.is_empty();
        if is_last_window {
            self.exit_armed = true;
            bw.engine.shutdown_cleanly();
        } else {
            let any_other_private = self.windows.values().any(|w| w.engine.has_private_tabs());
            bw.engine.shutdown_window_only(any_other_private);
        }
        drop(bw);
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
            self.windows.get(&exclude_wid).map(|bw| bw.window.hwnd()).unwrap_or(0)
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
            candidates.iter().find(|(_, h)| *h == top_hwnd).map(|(w, _)| *w)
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
            target_bw.engine.adopt_redocked_live_tab(live, ratio, &target_bw.window);
            target_bw.window.set_focus();
            target_bw.engine.on_window_focused();
        }
        let should_close_source = self
            .windows
            .get(&source_wid)
            .map(|bw| bw.engine.tabs.is_empty())
            .unwrap_or(false);
        if should_close_source {
            self.close_browser_window(source_wid);
        }
    }
}
