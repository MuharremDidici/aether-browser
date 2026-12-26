//! Chrome UI layout, bounds synchronization, and window chrome IPC dispatch.

use super::{BrowserEngine, DetachedWindowPayload, WebViewVisualState};
use crate::events::UserEvent;
use crate::webview2_hooks;
use aether_core::layout::compute_single_bounds;
use aether_core::models::{ChromeLayoutInsets, SidebarStageRect, WindowState, INTERNAL_PROTOCOL};
use aether_shell_native::compute_split_bounds_n;
use aether_shell_native::layout::SPLIT_DIVIDER_WIDTH;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::HashMap;
use std::time::{Duration, Instant};
use tao::dpi::PhysicalSize;
use tao::window::{Window, WindowId};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ChromeLayoutCache {
    pub last_chrome_phys_size: Option<(u32, u32)>,
    pub last_chrome_visible: Option<bool>,
    pub chrome_bottom_asserted: bool,
    pub last_fullscreen: bool,
}

thread_local! {
    static CHROME_LAYOUT_CACHE: RefCell<HashMap<Option<WindowId>, ChromeLayoutCache>> =
        RefCell::new(HashMap::new());
    static TAB_LOGICAL_BOUNDS: RefCell<HashMap<String, aether_core::layout::Rect>> =
        RefCell::new(HashMap::new());
    static LAST_TOP_TAB: RefCell<HashMap<Option<WindowId>, String>> =
        RefCell::new(HashMap::new());
}

pub(super) fn reset_chrome_layout_cache(window_id: Option<WindowId>) {
    CHROME_LAYOUT_CACHE.with(|map| map.borrow_mut().remove(&window_id));
    LAST_TOP_TAB.with(|map| map.borrow_mut().remove(&window_id));
}

pub(super) fn set_tab_logical_bounds(tab_id: &str, rect: aether_core::layout::Rect) {
    TAB_LOGICAL_BOUNDS.with(|map| map.borrow_mut().insert(tab_id.to_string(), rect));
}

pub(super) fn get_tab_logical_bounds(tab_id: &str) -> Option<aether_core::layout::Rect> {
    TAB_LOGICAL_BOUNDS.with(|map| map.borrow().get(tab_id).copied())
}

pub(super) fn remove_tab_logical_bounds(tab_id: &str) {
    TAB_LOGICAL_BOUNDS.with(|map| map.borrow_mut().remove(tab_id));
}

/// Translates a tab-viewport CSS-pixel autofill anchor rect into Chrome window coordinates,
/// clamping cleanly inside `tab_rect` across vertical rails, horizontal bars, and split panes.
pub(crate) fn translate_inline_anchor_to_chrome(
    page_rect: webview2_hooks::ipc_bridge::InlineAutofillAnchorRect,
    tab_rect: aether_core::layout::Rect,
) -> webview2_hooks::ipc_bridge::InlineAutofillAnchorRect {
    let min_x = tab_rect.x as f64;
    let min_y = tab_rect.y as f64;
    let max_x = (tab_rect.x + tab_rect.width.max(0)) as f64;
    let max_y = (tab_rect.y + tab_rect.height.max(0)) as f64;
    let x = (min_x + page_rect.x).clamp(min_x, max_x);
    let top = (min_y + page_rect.top).clamp(min_y, max_y);
    let y = (min_y + page_rect.y).clamp(top, max_y);
    webview2_hooks::ipc_bridge::InlineAutofillAnchorRect {
        x,
        top,
        y,
        width: page_rect.width.max(0.0).min((max_x - x).max(0.0)),
        height: page_rect.height.max(0.0).min((max_y - top).max(0.0)),
    }
}

/// Returns `true` when fullscreen tab video/content has no chrome overlay or cutout holes,
/// allowing `chrome_webview` to be hidden + marked LOW memory so Windows 11 DWM can promote
/// the active tab surface to zero-copy Independent Flip / Hardware MPO scanout.
pub(crate) fn should_hide_chrome_for_fullscreen_mpo(
    is_fullscreen: bool,
    overlay_visible: bool,
    cutout_count: usize,
) -> bool {
    is_fullscreen && !overlay_visible && cutout_count == 0
}

/// Returns `true` when hiding a tab WebView must invoke `set_visible(false)`.
/// Unknown state (`None` — e.g. newly created or reparented tabs not yet recorded)
/// MUST always force-hide so background WebViews can never linger behind split panes.
pub(crate) fn should_force_hide_webview(prev: Option<WebViewVisualState>) -> bool {
    prev.map(|s| s.visible).unwrap_or(true)
}

/// Splits `pane_ids` into panes assigned layout bounds and any overflow panes that must be hidden.
pub(crate) fn split_visible_and_overflow_ids(
    pane_ids: &[String],
    max_panes: usize,
) -> (&[String], &[String]) {
    pane_ids.split_at(pane_ids.len().min(max_panes))
}

/// Converts a logical rect to physical pixels using edge rounding so adjacent split panes
/// and divider tracks share exact integer pixel boundaries across 100%/125%/150% DPI.
pub(crate) fn logical_rect_to_phys_bounds(
    rect: aether_core::layout::Rect,
    scale: f64,
) -> (i32, i32, i32, i32) {
    let px = (rect.x as f64 * scale).round() as i32;
    let py = (rect.y as f64 * scale).round() as i32;
    let right_px = (rect.x.saturating_add(rect.width) as f64 * scale).round() as i32;
    let bottom_px = (rect.y.saturating_add(rect.height) as f64 * scale).round() as i32;
    let pw = right_px.saturating_sub(px).max(1);
    let ph = bottom_px.saturating_sub(py).max(1);
    (px, py, pw, ph)
}

/// Minimum interval between `event:window-state-updated` emissions during live resize drags
/// (maximize/fullscreen/focus state transitions bypass throttling immediately).
pub(crate) const WINDOW_STATE_RESIZE_THROTTLE: Duration = Duration::from_millis(100);

pub(crate) fn should_emit_window_state_now(
    prev_flags: Option<(bool, bool, bool)>,
    next: &WindowState,
    last_emit: Option<Instant>,
    now: Instant,
) -> bool {
    let next_flags = (next.is_maximized, next.is_full_screen, next.is_focused);
    if prev_flags != Some(next_flags) {
        return true;
    }
    match last_emit {
        None => true,
        Some(ts) => now.saturating_duration_since(ts) >= WINDOW_STATE_RESIZE_THROTTLE,
    }
}

impl BrowserEngine {
    pub fn window_state(&self, window: &Window) -> WindowState {
        let size = window.inner_size();
        WindowState {
            is_maximized: window.is_maximized(),
            is_full_screen: self.f11_fullscreen
                || self.html_fullscreen
                || window.fullscreen().is_some(),
            is_focused: window.is_focused(),
            width: size.width,
            height: size.height,
        }
    }

    /// Evaluates whether a `WindowEvent::Resized` state update should be emitted immediately or
    /// coalesced for a trailing flush, preventing 60–144 Hz IPC floods while dragging borders.
    pub fn take_throttled_window_state_for_resize(
        &mut self,
        window: &Window,
    ) -> Option<WindowState> {
        let next = self.window_state(window);
        let now = Instant::now();
        if should_emit_window_state_now(
            self.chrome.last_window_state_flags,
            &next,
            self.chrome.last_window_state_emit,
            now,
        ) {
            self.chrome.last_window_state_emit = Some(now);
            self.chrome.last_window_state_flags =
                Some((next.is_maximized, next.is_full_screen, next.is_focused));
            self.chrome.pending_window_state = None;
            Some(next)
        } else {
            self.chrome.pending_window_state = Some(next);
            self.mark_coalesced_dirty();
            None
        }
    }

    /// Records an immediate window-state emission (focus/DPI/fullscreen change) and clears any pending resize state.
    pub fn record_immediate_window_state_emit(&mut self, st: &WindowState) {
        self.chrome.last_window_state_emit = Some(Instant::now());
        self.chrome.last_window_state_flags =
            Some((st.is_maximized, st.is_full_screen, st.is_focused));
        self.chrome.pending_window_state = None;
    }

    pub fn sync_window_title(&self, window: &Window) {
        let title = self
            .tab_state
            .active_tab_id
            .as_deref()
            .and_then(|id| self.tabs.iter().find(|t| t.id == id))
            .map(|tab| format_window_title(&tab.url, &tab.title, tab.is_private))
            .unwrap_or_else(|| "Aether Browser".to_string());
        window.set_title(&title);
    }

    pub(super) fn visible_tab_ids(&self) -> Vec<String> {
        let mut visible_ids = Vec::new();
        if self.is_split_view_visible() {
            visible_ids = self.split_pane_tab_ids();
        } else if let Some(ref active) = self.tab_state.active_tab_id {
            visible_ids.push(active.clone());
        }
        visible_ids
    }

    pub fn notify_tabs_position_changed(&self) {
        for id in self.visible_tab_ids() {
            if let Some(wv) = self.tab_state.tab_webviews.get(&id) {
                webview2_hooks::notify_parent_position_changed(wv);
            }
        }
        if self.sidebar.open && !self.html_fullscreen && !self.f11_fullscreen {
            if let Some(ref swv) = self.sidebar.webview {
                webview2_hooks::notify_parent_position_changed(swv);
            }
        }
    }

    pub fn notify_visible_webviews_moved(&self) {
        if let Some(ref wv) = self.chrome.chrome_webview {
            webview2_hooks::notify_parent_position_changed(wv);
        }
        self.notify_tabs_position_changed();
    }

    pub fn layout_webviews(&mut self, window: &Window) {
        self.layout_webviews_with_metrics(window, window.inner_size(), window.scale_factor());
    }

    pub fn layout_webviews_with_metrics(
        &mut self,
        window: &Window,
        phys_size: PhysicalSize<u32>,
        scale: f64,
    ) {
        let eff_scale = if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            1.0
        };
        let is_fullscreen = self.html_fullscreen || self.f11_fullscreen;
        let (phys_w, phys_h) = if is_fullscreen {
            crate::window_subclass::get_fullscreen_monitor_size(window)
                .map(|(mw, mh)| (mw.max(1), mh.max(1)))
                .unwrap_or((phys_size.width.max(1), phys_size.height.max(1)))
        } else {
            (phys_size.width.max(1), phys_size.height.max(1))
        };
        let hide_chrome_for_mpo = should_hide_chrome_for_fullscreen_mpo(
            is_fullscreen,
            self.overlay_visible,
            self.chrome.overlay_cutouts.len(),
        );
        if let Some(ref wv) = self.chrome.chrome_webview {
            let mut cache = CHROME_LAYOUT_CACHE.with(|map| {
                map.borrow()
                    .get(&self.window_id)
                    .copied()
                    .unwrap_or_default()
            });
            if cache.last_fullscreen != is_fullscreen {
                cache.last_fullscreen = is_fullscreen;
                cache.chrome_bottom_asserted = false;
            }
            if hide_chrome_for_mpo {
                if cache.last_chrome_visible != Some(false) {
                    #[cfg(target_os = "windows")]
                    let _ = wv.set_visible(false);
                    let _ = webview2_hooks::set_memory_usage_target_low(wv, true);
                    cache.last_chrome_visible = Some(false);
                    cache.chrome_bottom_asserted = false;
                }
            } else {
                if cache.last_chrome_visible != Some(true) {
                    #[cfg(target_os = "windows")]
                    let _ = wv.set_visible(true);
                    let _ = webview2_hooks::set_memory_usage_target_low(wv, false);
                    cache.last_chrome_visible = Some(true);
                    cache.chrome_bottom_asserted = false;
                }
                if cache.last_chrome_phys_size != Some((phys_w, phys_h)) {
                    webview2_hooks::sync_webview_to_client_rect(wv, phys_w, phys_h);
                    cache.last_chrome_phys_size = Some((phys_w, phys_h));
                }
                // Cutout layering keeps chrome_webview at HWND_BOTTOM beneath visible tab WebViews.
                // Re-assert bottom ordering on visibility/fullscreen transitions rather than every resize frame.
                if !cache.chrome_bottom_asserted {
                    webview2_hooks::send_webview_to_bottom(wv);
                    cache.chrome_bottom_asserted = true;
                }
            }
            CHROME_LAYOUT_CACHE.with(|map| map.borrow_mut().insert(self.window_id, cache));
        }

        let visible_ids = self.visible_tab_ids();
        let all_tab_ids: Vec<String> = self.tab_state.tab_webviews.keys().cloned().collect();
        let low_mem_bg = self.hibernation_lock().policy().memory_usage_target_low;

        let active_ws_locked = self
            .tab_state
            .workspaces
            .iter()
            .find(|w| w.id == self.tab_state.active_workspace_id)
            .is_some_and(|w| w.locked_by_biometric);
        if self.overlay_visible || active_ws_locked {
            for id in &all_tab_ids {
                self.hide_tab_webview(id, false);
            }
            self.hide_sidebar_webview();
            self.hide_glance_webview();
            return;
        }

        if is_fullscreen {
            self.hide_sidebar_webview();
            self.hide_glance_webview();
            for id in &all_tab_ids {
                if Some(id) != self.tab_state.active_tab_id.as_ref() {
                    self.hide_tab_webview(id, false);
                }
            }
            if let Some(active_id) = self.tab_state.active_tab_id.clone() {
                self.show_tab_at_phys(
                    &active_id,
                    0,
                    0,
                    phys_w as i32,
                    phys_h as i32,
                    eff_scale,
                    true,
                );
            }
            return;
        }

        let is_maximized = window.is_maximized();
        let effective_corner_radius = if is_maximized {
            0
        } else {
            self.chrome.viewport_corner_radius
        };

        for id in &all_tab_ids {
            if !visible_ids.contains(id) {
                self.hide_tab_webview(id, low_mem_bg);
            }
        }

        let logical_w = (phys_w as f64 / eff_scale).round() as i32;
        let logical_h = (phys_h as f64 / eff_scale).round() as i32;
        let (eff_insets, sidebar_rect) =
            self.effective_insets_and_sidebar_bounds(logical_w, logical_h);

        if self.is_split_view_visible() {
            let bounds_n = compute_split_bounds_n(
                logical_w,
                logical_h,
                eff_insets,
                self.tab_state.split_view.layout,
                self.tab_state.split_view.ratio,
                self.tab_state.split_view.secondary_ratio,
                self.tab_state.split_view.cross_ratio,
                SPLIT_DIVIDER_WIDTH as i32,
                self.is_ui_rtl(),
            );
            let pane_ids = self.split_pane_tab_ids();
            let (shown_pane_ids, overflow_pane_ids) =
                split_visible_and_overflow_ids(&pane_ids, bounds_n.panes.len());
            for overflow_id in overflow_pane_ids {
                self.hide_tab_webview(overflow_id, low_mem_bg);
            }
            for (tab_id, rect) in shown_pane_ids.iter().zip(bounds_n.panes.iter()) {
                self.show_tab_at_logical(tab_id, *rect, eff_scale, is_maximized);
            }
        } else if let Some(active_id) = self.tab_state.active_tab_id.clone() {
            let bounds = compute_single_bounds(logical_w, logical_h, eff_insets);
            self.show_tab_at_logical(&active_id, bounds, eff_scale, is_maximized);
        }

        if let Some(sb_rect) = sidebar_rect {
            if let Some(ref swv) = self.sidebar.webview {
                let px = (sb_rect.x as f64 * eff_scale).round() as i32;
                let py = (sb_rect.y as f64 * eff_scale).round() as i32;
                let pw = (sb_rect.width as f64 * eff_scale).round().max(1.0) as i32;
                let ph = (sb_rect.height as f64 * eff_scale).round().max(1.0) as i32;
                let cutouts = super::focus_cutouts::effective_cutouts_for_mode(
                    false,
                    &self.chrome.overlay_cutouts,
                );
                webview2_hooks::set_tab_webview_bounds_and_cutouts_sync(
                    swv,
                    px,
                    py,
                    pw,
                    ph,
                    eff_scale,
                    cutouts,
                    false,
                    effective_corner_radius,
                );
                webview2_hooks::cutouts::bring_webview_to_top(swv);
                #[cfg(target_os = "windows")]
                let _ = swv.set_visible(true);
            }
        } else {
            self.hide_sidebar_webview();
        }
        self.layout_glance_webview(logical_w, logical_h, eff_scale);
    }

    fn hide_tab_webview(&mut self, id: &str, low_mem_bg: bool) {
        if let Some(wv) = self.tab_state.tab_webviews.get(id) {
            let prev_opt = self.tab_state.tab_visual_state.get(id).copied();
            if should_force_hide_webview(prev_opt) {
                let _ = wv.set_visible(false);
            }
            let prev = prev_opt.unwrap_or_default();
            let next_low = if low_mem_bg && !prev.low_memory {
                webview2_hooks::set_memory_usage_target_low(wv, true);
                true
            } else {
                prev.low_memory
            };
            self.tab_state.tab_visual_state.insert(
                id.to_string(),
                WebViewVisualState {
                    visible: false,
                    low_memory: next_low,
                },
            );
        }
    }

    fn show_tab_at_logical(
        &mut self,
        tab_id: &str,
        rect: aether_core::layout::Rect,
        scale: f64,
        is_maximized: bool,
    ) {
        if rect.width <= 0 || rect.height <= 0 {
            self.hide_tab_webview(tab_id, false);
            return;
        }
        set_tab_logical_bounds(tab_id, rect);
        let (px, py, pw, ph) = logical_rect_to_phys_bounds(rect, scale);
        self.show_tab_at_phys(tab_id, px, py, pw, ph, scale, is_maximized);
    }

    #[allow(clippy::too_many_arguments)]
    fn show_tab_at_phys(
        &mut self,
        tab_id: &str,
        px: i32,
        py: i32,
        pw: i32,
        ph: i32,
        scale: f64,
        is_maximized: bool,
    ) {
        let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) else {
            return;
        };
        if tab.is_hibernated || tab.url.starts_with(INTERNAL_PROTOCOL) {
            self.hide_tab_webview(tab_id, false);
            return;
        }
        if let Some(wv) = self.tab_state.tab_webviews.get(tab_id) {
            self.tab_state.pending_suspend_tabs.remove(tab_id);
            if tab.is_suspended {
                webview2_hooks::resume_webview(wv);
                tab.is_suspended = false;
            }
            let prev = self
                .tab_state
                .tab_visual_state
                .get(tab_id)
                .copied()
                .unwrap_or_default();
            if prev.low_memory {
                webview2_hooks::set_memory_usage_target_low(wv, false);
            }
            let is_fullscreen = self.html_fullscreen || self.f11_fullscreen;
            let effective_radius = if is_fullscreen || is_maximized {
                0
            } else {
                self.chrome.viewport_corner_radius
            };
            let cutouts = super::focus_cutouts::effective_cutouts_for_mode(
                self.html_fullscreen,
                &self.chrome.overlay_cutouts,
            );
            webview2_hooks::set_tab_webview_bounds_and_cutouts_sync(
                wv,
                px,
                py,
                pw,
                ph,
                scale,
                cutouts,
                false,
                effective_radius,
            );
            // Keep visible tab WebViews explicitly above the bottom chrome_webview in both
            // fullscreen and normal/cutout modes, caching the last top tab per window to avoid
            // redundant Z-order churn on every resize frame.
            let changed_top = LAST_TOP_TAB.with(|map| {
                let mut map = map.borrow_mut();
                if map.get(&self.window_id).map(String::as_str) == Some(tab_id) {
                    false
                } else {
                    map.insert(self.window_id, tab_id.to_string());
                    true
                }
            });
            if !prev.visible || is_fullscreen || changed_top {
                webview2_hooks::cutouts::bring_webview_to_top(wv);
            }
            if !prev.visible {
                let _ = wv.set_visible(true);
            }
            self.tab_state.tab_visual_state.insert(
                tab_id.to_string(),
                WebViewVisualState {
                    visible: true,
                    low_memory: false,
                },
            );
        }
    }

    pub(super) fn handle_ipc_layout_chrome(
        &mut self,
        channel: &str,
        args: &[Value],
        window: &Window,
    ) -> Option<Result<Value, String>> {
        if let Some(res) = self.handle_split_ipc(channel, args, window) {
            return Some(res);
        }
        Some(match channel {
            "chrome:ready" => {
                if !window.is_visible() {
                    window.set_visible(true);
                    crate::compositor::flush_initial_window_paint(window);
                    self.on_window_focused();
                }
                Ok(json!(true))
            }
            "window:new" => {
                let first = args.first();
                let requested_ws = first
                    .and_then(|v| v.get("workspaceId"))
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|ws| {
                        !ws.is_empty() && self.tab_state.workspaces.iter().any(|w| w.id == *ws)
                    })
                    .map(String::from)
                    .unwrap_or_else(|| self.tab_state.active_workspace_id.clone());
                let ws_is_private = self
                    .tab_state
                    .workspaces
                    .iter()
                    .find(|w| w.id == requested_ws)
                    .map(|w| w.is_private)
                    .unwrap_or(false);
                let is_priv = if ws_is_private {
                    true
                } else {
                    first
                        .and_then(|v| v.get("isPrivate").or(Some(v)))
                        .and_then(|v| v.as_bool())
                        .unwrap_or_else(|| {
                            self.tab_state
                                .active_tab_id
                                .as_deref()
                                .and_then(|id| self.tabs.iter().find(|t| t.id == id))
                                .filter(|t| t.workspace_id == requested_ws)
                                .map(|t| t.is_private)
                                .unwrap_or(false)
                        })
                };
                let requested_url = first
                    .and_then(|v| v.get("url"))
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .and_then(|raw| self.sanitize_and_validate_url(raw.to_string()));
                let payload = DetachedWindowPayload {
                    url: requested_url,
                    workspace_id: Some(requested_ws),
                    is_private: Some(is_priv),
                    ..Default::default()
                };
                let _ = self.proxy.send_event(UserEvent::CreateWindow {
                    payload,
                    source_window_id: self.window_id,
                });
                Ok(json!({ "ok": true }))
            }
            "window:start-drag" => {
                if let Some(window_id) = self.window_id {
                    let requested_tab = args
                        .first()
                        .and_then(|v| v.as_str())
                        .map(str::trim)
                        .filter(|id| !id.is_empty() && self.tabs.iter().any(|t| t.id == *id))
                        .map(String::from);
                    let drag_tab_id = if self.tabs.len() == 1 {
                        requested_tab.or_else(|| self.tab_state.active_tab_id.clone())
                    } else {
                        None
                    };
                    let _ = self.proxy.send_event(UserEvent::StartWindowDrag {
                        window_id,
                        tab_id: drag_tab_id,
                    });
                }
                Ok(json!(true))
            }
            "shortcuts:set-recording" => {
                let recording = args.first().and_then(|v| v.as_bool()).unwrap_or(false);
                webview2_hooks::set_shortcut_recording(recording);
                Ok(Value::Null)
            }
            "window:minimize" => {
                window.set_minimized(true);
                Ok(Value::Null)
            }
            "window:maximize-toggle" => {
                if self.f11_fullscreen || self.html_fullscreen {
                    self.toggle_fullscreen(window);
                    Ok(json!(self.window_state(window)))
                } else {
                    let was_max = window.is_maximized();
                    window.set_maximized(!was_max);
                    let mut st = self.window_state(window);
                    st.is_maximized = !was_max;
                    self.emit("event:window-state-updated", json!(st));
                    if !self.overlay_visible && !self.overlay_interactive {
                        self.focus_active_tab();
                    }
                    Ok(json!(st))
                }
            }
            "window:close" => {
                if let Some(window_id) = self.window_id {
                    let _ = self.proxy.send_event(UserEvent::RequestExit(window_id));
                }
                Ok(Value::Null)
            }
            "window:fullscreen-toggle" => {
                self.toggle_fullscreen(window);
                Ok(json!(self.window_state(window)))
            }
            "window:set-insets" => {
                if let Some(arg) = args.first() {
                    if let Ok(insets) = serde_json::from_value::<ChromeLayoutInsets>(arg.clone()) {
                        let clamped = clamp_chrome_insets(insets);
                        let next_radius = arg
                            .get("cornerRadius")
                            .and_then(|v| v.as_i64())
                            .unwrap_or(0)
                            .clamp(0, 24) as i32;
                        let max_btn_rect =
                            crate::window_subclass::parse_max_button_rect(arg.get("maxButtonRect"));
                        crate::window_subclass::set_window_max_button_rect(window, max_btn_rect);
                        if self.insets != clamped
                            || self.chrome.viewport_corner_radius != next_radius
                        {
                            self.insets = clamped;
                            self.chrome.viewport_corner_radius = next_radius;
                            self.layout_webviews(window);
                        }
                    }
                }
                Ok(Value::Null)
            }
            "window:set-overlay-visible" => {
                let next_visible = args.first().and_then(|v| v.as_bool()).unwrap_or(false);
                if self.overlay_visible != next_visible {
                    self.overlay_visible = next_visible;
                    self.layout_webviews(window);
                    if next_visible {
                        self.focus_chrome_ui();
                    } else {
                        self.focus_active_tab();
                    }
                }
                Ok(Value::Null)
            }
            "window:set-overlay-cutouts" => {
                let payload = args.first().cloned().unwrap_or(json!({}));
                let (rects, interactive, preserve_chrome_focus) =
                    parse_overlay_cutouts_payload(&payload);
                let was_interactive = self.overlay_interactive;
                let was_empty = self.chrome.overlay_cutouts.is_empty();
                let now_empty = rects.is_empty();
                self.chrome.overlay_cutouts = rects;
                self.overlay_interactive = interactive;
                if (self.html_fullscreen || self.f11_fullscreen) && was_empty != now_empty {
                    // Transitioning between 0 and >0 cutouts in fullscreen toggles chrome_webview
                    // visibility/memory target for Hardware MPO scanout.
                    self.layout_webviews(window);
                } else {
                    self.apply_cutouts_to_visible(window);
                }
                if interactive && !was_interactive && !self.html_fullscreen && !self.f11_fullscreen
                {
                    self.focus_chrome_ui();
                } else if should_restore_tab_focus_after_cutout(
                    interactive,
                    was_interactive,
                    self.overlay_visible,
                    preserve_chrome_focus,
                ) {
                    self.focus_active_tab();
                }
                Ok(Value::Null)
            }
            _ => return None,
        })
    }
}

pub(crate) fn clamp_sidebar_stage_rect(rect: SidebarStageRect) -> Option<SidebarStageRect> {
    if rect.width <= 0 || rect.height <= 0 {
        return None;
    }
    Some(SidebarStageRect {
        x: rect.x.clamp(0, 16_384),
        y: rect.y.clamp(0, 16_384),
        width: rect.width.clamp(1, 16_384),
        height: rect.height.clamp(1, 16_384),
    })
}

pub(crate) fn clamp_chrome_insets(insets: ChromeLayoutInsets) -> ChromeLayoutInsets {
    ChromeLayoutInsets {
        top: insets.top.clamp(0, 400),
        left: insets.left.clamp(0, 500),
        right: insets.right.clamp(0, 900),
        bottom: insets.bottom.clamp(0, 400),
        sidebar_stage_rect: insets.sidebar_stage_rect.and_then(clamp_sidebar_stage_rect),
        glance_stage_rect: insets.glance_stage_rect.and_then(clamp_sidebar_stage_rect),
    }
}

pub(crate) fn format_window_title(url: &str, title: &str, is_private: bool) -> String {
    let is_internal_or_blank =
        url.starts_with(INTERNAL_PROTOCOL) || title.trim().is_empty() || title == "New Tab";
    match (is_internal_or_blank, is_private) {
        (true, true) => "Aether Browser (Private)".to_string(),
        (true, false) => "Aether Browser".to_string(),
        (false, true) => format!("{title} — Aether (Private)"),
        (false, false) => format!("{title} — Aether"),
    }
}

pub(crate) fn parse_overlay_cutouts_payload(
    payload: &Value,
) -> (Vec<webview2_hooks::OverlayCutoutRect>, bool, bool) {
    let rects: Vec<webview2_hooks::OverlayCutoutRect> = payload
        .get("rects")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default();
    let interactive = payload
        .get("interactive")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let preserve_chrome_focus = payload
        .get("preserveChromeFocus")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    (rects, interactive, preserve_chrome_focus)
}

pub(crate) fn should_restore_tab_focus_after_cutout(
    interactive: bool,
    was_interactive: bool,
    overlay_visible: bool,
    preserve_chrome_focus: bool,
) -> bool {
    !interactive && was_interactive && !overlay_visible && !preserve_chrome_focus
}

#[cfg(test)]
mod tests {
    use super::{
        clamp_chrome_insets, format_window_title, parse_overlay_cutouts_payload,
        should_restore_tab_focus_after_cutout,
    };
    use aether_core::models::{ChromeLayoutInsets, SidebarStageRect};
    use serde_json::json;

    #[test]
    fn clamp_chrome_insets_preserves_valid_sidebar_stage_rect() {
        let valid = ChromeLayoutInsets {
            top: 40,
            left: 60,
            right: 708,
            bottom: 8,
            sidebar_stage_rect: Some(SidebarStageRect {
                x: 600,
                y: 84,
                width: 635,
                height: 700,
            }),
            glance_stage_rect: Some(SidebarStageRect {
                x: 120,
                y: 60,
                width: 960,
                height: 640,
            }),
        };
        let clamped = clamp_chrome_insets(valid);
        assert_eq!(clamped.right, 708);
        assert_eq!(clamped.sidebar_stage_rect, valid.sidebar_stage_rect);
        assert_eq!(clamped.glance_stage_rect, valid.glance_stage_rect);

        let invalid = ChromeLayoutInsets {
            top: 40,
            left: 0,
            right: 1200,
            bottom: 0,
            sidebar_stage_rect: Some(SidebarStageRect {
                x: -10,
                y: 50,
                width: 0,
                height: 200,
            }),
            glance_stage_rect: Some(SidebarStageRect {
                x: -20,
                y: -15,
                width: 25_000,
                height: 0,
            }),
        };
        let clamped_invalid = clamp_chrome_insets(invalid);
        assert_eq!(clamped_invalid.right, 900);
        assert_eq!(clamped_invalid.sidebar_stage_rect, None);
        assert_eq!(clamped_invalid.glance_stage_rect, None);

        let oversized = ChromeLayoutInsets {
            glance_stage_rect: Some(SidebarStageRect {
                x: -10,
                y: 50_000,
                width: 20_000,
                height: 25_000,
            }),
            ..ChromeLayoutInsets::default()
        };
        assert_eq!(
            clamp_chrome_insets(oversized).glance_stage_rect,
            Some(SidebarStageRect {
                x: 0,
                y: 16_384,
                width: 16_384,
                height: 16_384,
            })
        );
    }

    #[test]
    fn window_title_distinguishes_private_windows() {
        assert_eq!(
            format_window_title("aether://newtab", "New Tab", false),
            "Aether Browser"
        );
        assert_eq!(
            format_window_title("aether://newtab", "New Tab", true),
            "Aether Browser (Private)"
        );
        assert_eq!(
            format_window_title("https://kick.com", "Kick", false),
            "Kick — Aether"
        );
        assert_eq!(
            format_window_title("https://kick.com", "Kick", true),
            "Kick — Aether (Private)"
        );
    }

    #[test]
    fn overlay_cutouts_preserve_chrome_focus_prevents_typing_focus_steal() {
        let payload = json!({
            "rects": [{ "x": 10, "y": 40, "width": 300, "height": 120 }],
            "interactive": false,
            "preserveChromeFocus": true
        });
        let (rects, interactive, preserve) = parse_overlay_cutouts_payload(&payload);
        assert_eq!(rects.len(), 1);
        assert!(!interactive);
        assert!(preserve);
        assert!(!should_restore_tab_focus_after_cutout(
            interactive,
            true,
            false,
            preserve
        ));

        let default_payload = json!({ "rects": [], "interactive": false });
        let (_, interactive2, preserve2) = parse_overlay_cutouts_payload(&default_payload);
        assert!(!preserve2);
        assert!(should_restore_tab_focus_after_cutout(
            interactive2,
            true,
            false,
            preserve2
        ));
        assert!(!should_restore_tab_focus_after_cutout(
            interactive2,
            true,
            true,
            preserve2
        ));
    }

    #[test]
    fn fullscreen_mpo_hides_chrome_only_without_overlay_or_cutouts() {
        use super::should_hide_chrome_for_fullscreen_mpo;

        assert!(should_hide_chrome_for_fullscreen_mpo(true, false, 0));
        assert!(!should_hide_chrome_for_fullscreen_mpo(false, false, 0));
        assert!(!should_hide_chrome_for_fullscreen_mpo(true, true, 0));
        assert!(!should_hide_chrome_for_fullscreen_mpo(true, false, 1));
        assert!(!should_hide_chrome_for_fullscreen_mpo(true, true, 2));
        assert!(!should_hide_chrome_for_fullscreen_mpo(false, true, 0));
        assert!(!should_hide_chrome_for_fullscreen_mpo(false, false, 3));
        assert!(!should_hide_chrome_for_fullscreen_mpo(false, true, 1));
    }

    #[test]
    fn chrome_layout_cache_resets_cleanly_per_window() {
        use super::{reset_chrome_layout_cache, ChromeLayoutCache, CHROME_LAYOUT_CACHE};

        let key = None;
        let sample = ChromeLayoutCache {
            last_chrome_phys_size: Some((1920, 1080)),
            last_chrome_visible: Some(false),
            chrome_bottom_asserted: true,
            last_fullscreen: true,
        };
        CHROME_LAYOUT_CACHE.with(|map| map.borrow_mut().insert(key, sample));
        assert_eq!(
            CHROME_LAYOUT_CACHE.with(|map| map.borrow().get(&key).copied()),
            Some(sample)
        );
        reset_chrome_layout_cache(key);
        assert_eq!(
            CHROME_LAYOUT_CACHE.with(|map| map.borrow().get(&key).copied()),
            None
        );
    }

    #[test]
    fn unknown_visual_state_forces_hide_to_prevent_split_bleed() {
        use super::{
            should_force_hide_webview, split_visible_and_overflow_ids, WebViewVisualState,
        };

        assert!(should_force_hide_webview(None));
        assert!(should_force_hide_webview(Some(WebViewVisualState {
            visible: true,
            low_memory: false,
        })));
        assert!(!should_force_hide_webview(Some(WebViewVisualState {
            visible: false,
            low_memory: false,
        })));
        assert!(!should_force_hide_webview(Some(WebViewVisualState {
            visible: false,
            low_memory: true,
        })));

        let pane_ids = vec!["left".to_string(), "right".to_string(), "extra".to_string()];
        let (shown, overflow) = split_visible_and_overflow_ids(&pane_ids, 2);
        assert_eq!(shown, &["left".to_string(), "right".to_string()]);
        assert_eq!(overflow, &["extra".to_string()]);

        let (shown_all, overflow_empty) = split_visible_and_overflow_ids(&pane_ids[..2], 2);
        assert_eq!(shown_all, &["left".to_string(), "right".to_string()]);
        assert!(overflow_empty.is_empty());
    }

    #[test]
    fn split_edge_rounding_aligns_panes_and_divider_across_dpi_scales() {
        use super::logical_rect_to_phys_bounds;
        use aether_core::models::{ChromeLayoutInsets, SplitLayoutPreset};
        use aether_shell_native::compute_split_bounds_n;
        use aether_shell_native::layout::SPLIT_DIVIDER_WIDTH;

        let insets = ChromeLayoutInsets {
            top: 80,
            left: 241,
            right: 0,
            bottom: 0,
            sidebar_stage_rect: None,
            glance_stage_rect: None,
        };
        let bounds = compute_split_bounds_n(
            1240,
            800,
            insets,
            SplitLayoutPreset::Cols2,
            0.5,
            0.66,
            0.5,
            SPLIT_DIVIDER_WIDTH as i32,
            false,
        );
        for scale in [1.0, 1.25, 1.5] {
            let (p0x, _, p0w, _) = logical_rect_to_phys_bounds(bounds.panes[0], scale);
            let (d0x, _, d0w, _) = logical_rect_to_phys_bounds(bounds.dividers[0], scale);
            let (p1x, _, p1w, _) = logical_rect_to_phys_bounds(bounds.panes[1], scale);
            assert_eq!(p0x + p0w, d0x, "left pane must meet divider at {scale}x");
            assert_eq!(d0x + d0w, p1x, "divider must meet right pane at {scale}x");
            assert!(p1w > 0 && d0w >= SPLIT_DIVIDER_WIDTH as i32);
        }
    }
}
