use super::{arg_str, clamp_window_to_monitor, BrowserEngine, WebViewVisualState};
use crate::events::UserEvent;
use crate::webview2_hooks;
use aether_core::layout::{compute_single_bounds, compute_split_bounds};
use aether_core::models::{
    ChromeLayoutInsets, SplitViewState, Tab, WindowState, Workspace, INTERNAL_PROTOCOL,
};
use serde_json::{json, Value};
use tao::window::{Fullscreen, Window};
use wry::dpi::{LogicalPosition, LogicalSize, PhysicalPosition, PhysicalSize};
use wry::Rect;

/// Resolves `(left_workspace_id, left_is_private, fallback_right_tab_id)` for `split:enable`,
/// keeping split pairs scoped to the same workspace and privacy container.
pub fn resolve_split_fallback_right(
    tabs: &[Tab],
    workspaces: &[Workspace],
    left_id: Option<&str>,
    active_workspace_id: &str,
) -> (String, bool, Option<String>) {
    let (left_ws, left_private) = left_id
        .and_then(|lid| tabs.iter().find(|t| t.id == lid))
        .map(|t| (t.workspace_id.clone(), t.is_private))
        .unwrap_or_else(|| {
            let priv_ws = workspaces
                .iter()
                .find(|w| w.id == active_workspace_id)
                .map(|w| w.is_private)
                .unwrap_or(false);
            (active_workspace_id.to_string(), priv_ws)
        });
    let right = tabs
        .iter()
        .find(|t| {
            Some(t.id.as_str()) != left_id
                && t.workspace_id == left_ws
                && t.is_private == left_private
        })
        .map(|t| t.id.clone());
    (left_ws, left_private, right)
}

impl BrowserEngine {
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

    pub fn notify_tabs_position_changed(&self) {
        for wv in self.tab_webviews.values() {
            webview2_hooks::notify_parent_position_changed(wv);
        }
    }

    pub fn notify_visible_webviews_moved(&self) {
        for tid in self.visible_tab_ids() {
            if let Some(wv) = self.tab_webviews.get(&tid) {
                webview2_hooks::notify_parent_position_changed(wv);
            }
        }
    }

    pub fn layout_webviews(&mut self, window: &Window) {
        let phys = window.inner_size();
        if window.is_minimized() || phys.width == 0 || phys.height == 0 {
            return;
        }
        let size = phys.to_logical::<i32>(window.scale_factor());

        let visible_ids: Vec<String> = if self.overlay_visible {
            Vec::new()
        } else {
            self.visible_tab_ids()
        };

        let low_bg_target = self.hibernation.policy().memory_usage_target_low;

        for (id, wv) in &self.tab_webviews {
            let tab_info = self.tabs.iter().find(|t| &t.id == id);
            let is_internal = tab_info
                .map(|t| t.url.starts_with(INTERNAL_PROTOCOL))
                .unwrap_or(true);
            let is_audible = tab_info.map(|t| t.is_audible).unwrap_or(false);
            if !visible_ids.contains(id) || is_internal {
                let prev = self.tab_visual_state.get(id).copied();
                if prev.map(|s| s.visible) != Some(false) {
                    let _ = wv.set_visible(false);
                }
                let want_low =
                    low_bg_target && !self.overlay_visible && !is_internal && !is_audible;
                let next_low = if want_low && prev.map(|s| s.low_memory) != Some(true) {
                    let _ = webview2_hooks::set_memory_usage_target_low(wv, true);
                    true
                } else if !want_low && prev.map(|s| s.low_memory) == Some(true) {
                    let _ = webview2_hooks::set_memory_usage_target_low(wv, false);
                    false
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
                            self.pending_suspend_tabs.remove(&active_id);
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
                            webview2_hooks::notify_parent_position_changed(wv);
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
                6,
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
        if rect.width <= 0 || rect.height <= 0 {
            return;
        }
        let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) else {
            return;
        };
        if tab.is_hibernated || tab.url.starts_with(INTERNAL_PROTOCOL) {
            return;
        }
        if let Some(wv) = self.tab_webviews.get(tab_id) {
            self.pending_suspend_tabs.remove(tab_id);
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
            webview2_hooks::notify_parent_position_changed(wv);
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
                6,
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

    pub fn on_tab_webview_focused(&mut self, tab_id: String, window: &Window) {
        if self.overlay_interactive {
            self.overlay_interactive = false;
            self.overlay_cutouts.clear();
            self.apply_cutouts_to_visible(window);
            self.emit("event:dismiss-overlays", Value::Null);
        }
        if self.split_view.enabled {
            let next_pane = if self.split_view.left_tab_id.as_deref() == Some(tab_id.as_str()) {
                Some("left")
            } else if self.split_view.right_tab_id.as_deref() == Some(tab_id.as_str()) {
                Some("right")
            } else {
                None
            };
            if let Some(pane) = next_pane {
                let changed = self.split_view.active_pane != pane
                    || self.active_tab_id.as_deref() != Some(tab_id.as_str());
                if changed {
                    let now = aether_core::models::now_millis();
                    super::stamp_outgoing_active_tab(
                        &mut self.tabs,
                        self.active_tab_id.as_deref(),
                        &tab_id,
                        now,
                    );
                    self.split_view.active_pane = pane.into();
                    self.active_tab_id = Some(tab_id.clone());
                    if let Some(t) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
                        t.last_active_at = now;
                    }
                    self.sync_window_title(window);
                    self.emit("event:split-view-updated", json!(self.split_view));
                    self.emit_tabs_now();
                    self.emit_autofill_state_for_active_tab(false);
                }
            }
        }
    }

    /// Handles global native shortcuts intercepted via `add_AcceleratorKeyPressed`.
    pub fn handle_shortcut(&mut self, shortcut_id: &str, window: &Window) {
        match shortcut_id {
            "window.new" => {
                let _ = self.spawn_new_browser_window(&super::DetachedWindowPayload::default(), window);
            }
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
                        | "tools.screenshot"
                        | "tools.readerMode"
                        | "view.readerMode"
                ) {
                    self.exit_html_fullscreen_if_active(window);
                    self.focus_chrome_ui();
                }
                self.emit("event:shortcut-triggered", json!(shortcut_id));
            }
        }
    }

    pub(super) fn handle_ipc_layout_chrome(
        &mut self,
        channel: &str,
        args: &[Value],
        window: &Window,
    ) -> Option<Result<Value, String>> {
        let res = match channel {
            "window:new" => {
                let opts = args.first().and_then(|v| v.as_object());
                let payload = super::DetachedWindowPayload {
                    url: opts
                        .and_then(|o| o.get("url"))
                        .and_then(|v| v.as_str())
                        .map(String::from),
                    is_private: opts.and_then(|o| o.get("isPrivate")).and_then(|v| v.as_bool()),
                    workspace_id: opts
                        .and_then(|o| o.get("workspaceId"))
                        .and_then(|v| v.as_str())
                        .map(String::from),
                    ..Default::default()
                };
                self.spawn_new_browser_window(&payload, window)
                    .map(|ok| json!({ "ok": ok }))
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
                if window.is_minimized()
                    || window.inner_size().width == 0
                    || window.inner_size().height == 0
                {
                    return Some(Ok(Value::Null));
                }
                let Some(v) = args.first() else {
                    return Some(Err("Invalid ChromeLayoutInsets payload: missing insets".into()));
                };
                let insets = match serde_json::from_value::<ChromeLayoutInsets>(v.clone()) {
                    Ok(i) => i,
                    Err(e) => return Some(Err(format!("Invalid ChromeLayoutInsets payload: {e}"))),
                };
                self.insets = insets;
                self.layout_webviews(window);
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

            // Split View
            "split:enable" => {
                let left = args
                    .first()
                    .and_then(|v| v.as_str())
                    .map(String::from)
                    .or_else(|| self.active_tab_id.clone());
                let (left_ws, left_private, fallback_right) = resolve_split_fallback_right(
                    &self.tabs,
                    &self.workspaces,
                    left.as_deref(),
                    &self.active_workspace_id,
                );
                let right = args
                    .get(1)
                    .and_then(|v| v.as_str())
                    .map(String::from)
                    .or(fallback_right);
                let right = match right {
                    Some(r) => Some(r),
                    None => Some(
                        self.create_tab(
                            None,
                            Some(left_ws),
                            None,
                            false,
                            false,
                            Some(left_private),
                            None,
                            window,
                        )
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
                let pane = arg_str(args, 0);
                let normalized = if pane == "right" { "right" } else { "left" };
                self.split_view.active_pane = normalized.into();
                let target_tab_id = if normalized == "right" {
                    self.split_view.right_tab_id.clone()
                } else {
                    self.split_view.left_tab_id.clone()
                };
                if let Some(tid) = target_tab_id {
                    let now = aether_core::models::now_millis();
                    super::stamp_outgoing_active_tab(
                        &mut self.tabs,
                        self.active_tab_id.as_deref(),
                        &tid,
                        now,
                    );
                    self.active_tab_id = Some(tid.clone());
                    if let Some(t) = self.tabs.iter_mut().find(|t| t.id == tid) {
                        t.last_active_at = now;
                    }
                    self.sync_window_title(window);
                    self.emit_tabs_now();
                    self.emit_autofill_state_for_active_tab(false);
                    if !self.overlay_visible {
                        self.focus_active_tab();
                    }
                }
                self.emit("event:split-view-updated", json!(self.split_view));
                Ok(json!(self.split_view))
            }
            _ => return None,
        };
        Some(res)
    }
}
