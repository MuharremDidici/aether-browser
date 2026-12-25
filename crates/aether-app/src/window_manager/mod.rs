//! Multi-window lifecycle manager, Win32 frameless border/Snap-Layouts subclassing,
//! native window drag (`ReleaseCapture + WM_NCLBUTTONDOWN`), Z-order redock, and crash recovery.

mod boot;
mod lifecycle;
mod redock_panic;

#[cfg(test)]
mod tests;

use crate::app_runtime::AppRuntime;
use crate::browser::{self, BrowserEngine, DetachedLiveTab};
use crate::events::UserEvent;
use crate::instance_bootstrap;
use crate::webview2_hooks::{self, AetherWebView};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tao::event_loop::EventLoopProxy;
use tao::window::{Window, WindowId};

pub use crate::window_subclass::{register_active_window_manager, start_native_window_drag};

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
    pub ipc_owners: HashMap<String, (WindowId, Instant, String)>,
    pub startup_urls: Vec<String>,
    pub exit_armed: bool,
}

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

/// Resolves the legacy isolated WebView2 UserDataFolder (`persist:chrome`); used to prune
/// stale pre-unification Chrome WebView2 directories at startup.
pub(crate) fn chrome_profile_dir(data_dir: &std::path::Path) -> std::path::PathBuf {
    browser::partition_profile_dir(data_dir, "persist:chrome")
}

/// Returns `true` only when an incoming Chrome WebView2 IPC request originates from an allowed
/// embedded Aether Chrome UI URI.
pub(crate) fn should_dispatch_chrome_ipc(uri: &str) -> bool {
    crate::assets::is_allowed_chrome_uri(uri)
}

pub(super) fn window_raw_hwnd(window: &Window) -> isize {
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

impl WindowManagerState {
    pub fn new(
        runtime: Arc<AppRuntime>,
        proxy: EventLoopProxy<UserEvent>,
        startup_urls: Vec<String>,
    ) -> Self {
        crate::compositor::register_settings_storage(Arc::downgrade(&runtime.storage));
        let prune_data_dir = runtime.data_dir.clone();
        let prune_chrome_dir = chrome_profile_dir(&runtime.data_dir);
        crate::webview2_hooks::capture::spawn_bg_task(move || {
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
}
