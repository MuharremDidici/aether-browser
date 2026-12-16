//! Zero-WebView2-chrome native Direct2D / DirectWrite / DirectComposition browser window.
//!
//! Activated when `--native-shell` is passed on the CLI or `settings.shell_engine == "native-d2d"`.
//! Renders the entire browser chrome (tab strip, navigation buttons, Omnibox with Shield/Tunnel/HTTPS
//! badges, Win32 caption buttons, and native New Tab Page canvas) via `NativeD2dShellRenderer`,
//! mounting an `AetherWebView` ONLY when a tab navigates to an external `http(s)://` URL.

use crate::app_runtime::AppRuntime;
use crate::compositor;
use crate::events::UserEvent;
use crate::instance_bootstrap;
use crate::webview2_hooks::{self, AetherWebView, TabWebViewSpec};
use aether_core::models::INTERNAL_NEW_TAB_URL;
use aether_core::omnibox::resolve_omnibox_input_with_custom;
use aether_shell_native::d2d_backend::{
    is_internal_new_tab_url, tab_close_button_rect, NativeD2dShellRenderer, NativeShellAction,
    NativeShellFrameState, NativeShellTabItem, TunnelStatus as NativeTunnelStatus,
};
use aether_shell_native::{
    BackdropMaterial, ChromeStyle, CompositorBackend, DwmWindowPolicy, HitTestResult,
    InteractiveKind, ResizeEdge, ShellLayout, ShellThemeTokens, ThemeModifiers, ThemePreset,
    Win32DwmCompositor, WindowGeometryFlags,
};
use aether_tunnel::{TunnelConnectionState, TunnelMode};
use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use tao::dpi::{LogicalSize, PhysicalSize};
use tao::event::{ElementState, MouseButton, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopProxy, EventLoopWindowTarget};
use tao::keyboard::{Key, ModifiersState};
use tao::window::{CursorIcon, Window, WindowBuilder, WindowId};
use uuid::Uuid;

pub struct NativeShellWindow {
    pub window: Window,
    pub runtime: Arc<AppRuntime>,
    pub proxy: EventLoopProxy<UserEvent>,
    pub frame_state: NativeShellFrameState,
    renderer: NativeD2dShellRenderer,
    dwm_compositor: Win32DwmCompositor,
    tab_webviews: HashMap<String, AetherWebView>,
    last_cursor_phys: (i32, i32),
    modifiers: ModifiersState,
    shutdown_done: bool,
}

impl NativeShellWindow {
    pub fn create(
        target: &EventLoopWindowTarget<UserEvent>,
        runtime: Arc<AppRuntime>,
        proxy: EventLoopProxy<UserEvent>,
        startup_urls: Vec<String>,
    ) -> Result<Self, String> {
        let settings = runtime
            .storage
            .lock()
            .map(|s| s.settings())
            .unwrap_or_default();
        let mica_active = compositor::should_enable_mica_backdrop(settings.mica_backdrop);

        let mut wb = WindowBuilder::new()
            .with_title("Aether Browser")
            .with_decorations(false)
            .with_visible(false)
            .with_transparent(mica_active)
            .with_inner_size(LogicalSize::new(1320.0, 840.0))
            .with_min_inner_size(LogicalSize::new(520.0, 420.0));
        if let Some(icon) = instance_bootstrap::load_window_icon() {
            wb = wb.with_window_icon(Some(icon));
        }

        let window = wb
            .build(target)
            .map_err(|e| format!("Failed to create NativeShellWindow: {e}"))?;
        let scale = window.scale_factor().max(0.5);
        let phys = window.inner_size();
        let logical = phys.to_logical::<f32>(scale);
        let raw_hwnd = window_raw_hwnd(&window);

        let preset = ThemePreset::from_name(&settings.theme);
        let modifiers = ThemeModifiers {
            high_contrast: settings.high_contrast,
            eco_reduced_motion: settings.eco.reduce_motion,
            ..Default::default()
        };
        let policy = DwmWindowPolicy::derive(
            preset,
            modifiers,
            WindowGeometryFlags {
                is_maximized: window.is_maximized(),
                is_fullscreen: window.fullscreen().is_some(),
                preferred_backdrop: Some(if mica_active {
                    BackdropMaterial::Mica
                } else {
                    BackdropMaterial::Solid
                }),
            },
        );

        let mut dwm_compositor = Win32DwmCompositor::new();
        if raw_hwnd != 0 {
            dwm_compositor.apply_policy(raw_hwnd, policy);
            if mica_active {
                let _ = dwm_compositor.extend_sheet_of_glass(raw_hwnd);
            }
        }

        let renderer = NativeD2dShellRenderer::new_for_hwnd(
            raw_hwnd,
            phys.width.max(1),
            phys.height.max(1),
            scale as f32,
        )
        .map_err(|e| format!("Failed to initialize Direct2D shell renderer: {e}"))?;

        let mut frame_state = NativeShellFrameState {
            theme: ShellThemeTokens::resolve(preset, modifiers),
            ..Default::default()
        };
        frame_state.layout_config.viewport_width = logical.width.max(1.0);
        frame_state.layout_config.viewport_height = logical.height.max(1.0);
        frame_state.layout_config.dpi_scale = scale as f32;
        frame_state.layout_config.chrome_style = ChromeStyle::from_setting(&settings.chrome_style);
        frame_state.layout_config.compact_mode = settings.compact_mode;
        frame_state.layout_config.bookmarks_bar_visible = settings.show_bookmarks_bar;
        frame_state.layout_config.is_maximized = window.is_maximized();
        frame_state.security.shield_enabled = settings.shield.enabled;
        if let Some(ref tunnel) = runtime.tunnel {
            frame_state.security.tunnel_status = map_tunnel_status(&tunnel.status());
        }
        frame_state.sync_from_active_tab();

        let mut shell = Self {
            window,
            runtime,
            proxy,
            frame_state,
            renderer,
            dwm_compositor,
            tab_webviews: HashMap::new(),
            last_cursor_phys: (0, 0),
            modifiers: ModifiersState::empty(),
            shutdown_done: false,
        };

        shell.window.set_visible(true);
        shell.render();

        if !startup_urls.is_empty() {
            shell.open_startup_urls(&startup_urls);
        }

        Ok(shell)
    }

    pub fn window_id(&self) -> WindowId {
        self.window.id()
    }

    pub fn render(&mut self) {
        self.dwm_compositor.begin_frame();
        let _ = self.renderer.render(&self.frame_state);
        self.dwm_compositor.end_frame();
    }

    pub fn handle_window_event(&mut self, event: WindowEvent<'_>, control_flow: &mut ControlFlow) {
        match event {
            WindowEvent::Resized(new_size) => {
                self.on_resized(new_size);
            }
            WindowEvent::ScaleFactorChanged {
                scale_factor,
                new_inner_size,
            } => {
                self.frame_state.layout_config.dpi_scale = scale_factor as f32;
                self.on_resized(*new_inner_size);
            }
            WindowEvent::Moved(_) => {
                self.notify_visible_webview_moved();
            }
            WindowEvent::Focused(focused) => {
                if !focused && self.frame_state.omnibox_focused {
                    self.frame_state.omnibox_focused = false;
                    self.frame_state.sync_from_active_tab();
                    self.render();
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                let px = position.x.round() as i32;
                let py = position.y.round() as i32;
                self.last_cursor_phys = (px, py);
                self.update_hover_at(px, py);
            }
            WindowEvent::CursorLeft { .. } => {
                if self.frame_state.hover_target.is_some()
                    || self.frame_state.hovered_tab_close_index.is_some()
                {
                    self.frame_state.hover_target = None;
                    self.frame_state.hovered_tab_close_index = None;
                    self.window.set_cursor_icon(CursorIcon::Default);
                    self.render();
                }
            }
            WindowEvent::MouseInput {
                state,
                button: MouseButton::Left,
                ..
            } => {
                self.on_left_mouse(state, control_flow);
            }
            WindowEvent::ModifiersChanged(mods) => {
                self.modifiers = mods;
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if event.state == ElementState::Pressed {
                    self.on_key_pressed(&event.logical_key, event.text);
                }
            }
            WindowEvent::ReceivedImeText(text) => {
                if self.frame_state.omnibox_focused
                    && insert_omnibox_text(&mut self.frame_state, &text)
                {
                    self.render();
                }
            }
            WindowEvent::CloseRequested | WindowEvent::Destroyed => {
                self.shutdown();
                *control_flow = ControlFlow::Exit;
            }
            _ => {}
        }
    }

    pub fn handle_user_event(&mut self, event: UserEvent, control_flow: &mut ControlFlow) {
        match event {
            UserEvent::TabTitleChanged { tab_id, title } => {
                if let Some(tab) = self.frame_state.tabs.iter_mut().find(|t| t.id == tab_id) {
                    if tab.title != title {
                        tab.title = title;
                        self.frame_state.sync_from_active_tab();
                        if self.frame_state.active_tab_id.as_deref() == Some(&tab_id) {
                            self.window.set_title(&format!(
                                "{} - Aether Browser",
                                self.frame_state.active_title
                            ));
                        }
                        self.render();
                    }
                }
            }
            UserEvent::TabNavigated { tab_id, url } => {
                if let Some(tab) = self.frame_state.tabs.iter_mut().find(|t| t.id == tab_id) {
                    if tab.url != url {
                        tab.url = url;
                        self.frame_state.sync_from_active_tab();
                        self.render();
                    }
                }
            }
            UserEvent::TabLoadingChanged { tab_id, loading } => {
                if let Some(tab) = self.frame_state.tabs.iter_mut().find(|t| t.id == tab_id) {
                    if tab.is_loading != loading {
                        tab.is_loading = loading;
                        self.frame_state.sync_from_active_tab();
                        self.render();
                    }
                }
            }
            UserEvent::TabHistoryChanged {
                tab_id,
                can_go_back,
                can_go_forward,
            } => {
                if let Some(tab) = self.frame_state.tabs.iter_mut().find(|t| t.id == tab_id) {
                    if tab.can_go_back != can_go_back || tab.can_go_forward != can_go_forward {
                        tab.can_go_back = can_go_back;
                        tab.can_go_forward = can_go_forward;
                        self.frame_state.sync_from_active_tab();
                        self.render();
                    }
                }
            }
            UserEvent::TunnelStatusChanged(status) => {
                self.runtime
                    .effective_proxy_port
                    .store(status.proxy_port, Ordering::Release);
                let next_tunnel = map_tunnel_status(&status);
                if self.frame_state.security.tunnel_status != next_tunnel {
                    self.frame_state.security.tunnel_status = next_tunnel;
                    self.render();
                }
            }
            UserEvent::ShieldStatsChanged | UserEvent::ShieldBlockedRequest { .. } => {
                let stats = self.runtime.shield.read().ok().map(|guard| guard.stats());
                if let Some(stats) = stats {
                    self.frame_state.security.shield_blocked_count = stats.total_blocked;
                    self.frame_state.security.trackers_blocked_total = stats.tracker_block_count;
                    self.frame_state.security.ads_blocked_total = stats.ad_block_count;
                    self.render();
                }
            }
            UserEvent::TabWebViewFocused(tab_id) => {
                if self.frame_state.active_tab_id.as_deref() == Some(&tab_id)
                    && self.frame_state.omnibox_focused
                {
                    self.frame_state.omnibox_focused = false;
                    self.frame_state.sync_from_active_tab();
                    self.render();
                }
            }
            UserEvent::TabWindowCloseRequested(tab_id) => {
                self.close_tab(&tab_id);
                self.render();
            }
            UserEvent::OpenNewTab {
                url,
                source_tab_id: _,
                activate,
            } => {
                let id = self.create_tab(&url, activate);
                if activate {
                    self.navigate_tab(&id, &url);
                }
                self.render();
            }
            UserEvent::ExternalLaunch { urls, focus, .. } => {
                self.open_startup_urls(&urls);
                if focus {
                    if self.window.is_minimized() {
                        self.window.set_minimized(false);
                    }
                    self.window.set_focus();
                }
            }
            UserEvent::ShortcutTriggered { shortcut_id, .. } => match shortcut_id.as_str() {
                "nav.focus-address" => self.focus_omnibox(),
                "tab.new" => {
                    self.execute_action(NativeShellAction::NewTab, control_flow);
                }
                "tab.close" => {
                    if let Some(id) = self.frame_state.active_tab_id.clone() {
                        self.execute_action(NativeShellAction::TabClose(id), control_flow);
                    }
                }
                "nav.reload" => {
                    self.execute_action(NativeShellAction::Reload, control_flow);
                }
                "nav.back" => {
                    self.execute_action(NativeShellAction::Back, control_flow);
                }
                "nav.forward" => {
                    self.execute_action(NativeShellAction::Forward, control_flow);
                }
                _ => {}
            },
            UserEvent::RequestExit(_) | UserEvent::QuitApp => {
                self.shutdown();
                *control_flow = ControlFlow::Exit;
            }
            _ => {}
        }
    }

    fn on_resized(&mut self, new_size: PhysicalSize<u32>) {
        if new_size.width == 0 || new_size.height == 0 || self.window.is_minimized() {
            return;
        }
        let scale = self.window.scale_factor().max(0.5);
        let logical = new_size.to_logical::<f32>(scale);
        self.frame_state.layout_config.viewport_width = logical.width.max(1.0);
        self.frame_state.layout_config.viewport_height = logical.height.max(1.0);
        self.frame_state.layout_config.dpi_scale = scale as f32;
        self.frame_state.layout_config.is_maximized = self.window.is_maximized();
        self.frame_state.layout_config.is_fullscreen = self.window.fullscreen().is_some();

        let _ = self
            .renderer
            .resize(new_size.width, new_size.height, scale as f32);
        self.sync_active_webview_bounds();
        self.render();
    }

    fn update_hover_at(&mut self, phys_x: i32, phys_y: i32) {
        let layout = self.frame_state.solve_layout();
        let hit = self.frame_state.hit_test(&layout, phys_x, phys_y);
        let scale = layout.dpi_scale.max(0.5);
        let lx = (phys_x as f32) / scale;
        let ly = (phys_y as f32) / scale;

        let hovered_close = match hit {
            HitTestResult::ClientInteractive(InteractiveKind::Tab(idx)) => self
                .frame_state
                .tabs
                .get(idx)
                .zip(layout.tab_rects.get(idx))
                .and_then(|(tab, rect)| tab_close_button_rect(*rect, tab.is_pinned))
                .is_some_and(|cr| cr.contains(lx, ly))
                .then_some(idx),
            _ => None,
        };

        let next_hover = Some(hit);
        if self.frame_state.hover_target != next_hover
            || self.frame_state.hovered_tab_close_index != hovered_close
        {
            self.frame_state.hover_target = next_hover;
            self.frame_state.hovered_tab_close_index = hovered_close;
            self.window.set_cursor_icon(cursor_for_hit_test(
                &self.frame_state,
                &layout,
                hit,
                lx,
                ly,
            ));
            self.render();
        }
    }

    fn on_left_mouse(&mut self, state: ElementState, control_flow: &mut ControlFlow) {
        let (px, py) = self.last_cursor_phys;
        let layout = self.frame_state.solve_layout();
        let hit = self.frame_state.hit_test(&layout, px, py);

        match state {
            ElementState::Pressed => {
                if hit == HitTestResult::CaptionDrag {
                    if self.frame_state.omnibox_focused {
                        self.frame_state.omnibox_focused = false;
                        self.frame_state.sync_from_active_tab();
                        self.render();
                    }
                    crate::window_subclass::start_native_window_drag(&self.window);
                    return;
                }
                if let HitTestResult::ResizeBorder(edge) = hit {
                    if self.frame_state.omnibox_focused {
                        self.frame_state.omnibox_focused = false;
                        self.frame_state.sync_from_active_tab();
                        self.render();
                    }
                    start_native_resize_drag(&self.window, edge);
                    return;
                }
                self.frame_state.pressed_target = Some(hit);
                if let Some(NativeShellAction::OmniboxFocus) =
                    self.frame_state.resolve_action_at(&layout, px, py)
                {
                    self.focus_omnibox();
                } else if self.frame_state.omnibox_focused {
                    self.frame_state.omnibox_focused = false;
                    self.frame_state.sync_from_active_tab();
                    self.render();
                }
            }
            ElementState::Released => {
                let was_pressed = self.frame_state.pressed_target.take();
                if was_pressed == Some(hit) {
                    if let Some(action) = self.frame_state.resolve_action_at(&layout, px, py) {
                        if !matches!(action, NativeShellAction::OmniboxFocus) {
                            self.execute_action(action, control_flow);
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn on_key_pressed(&mut self, logical_key: &Key<'static>, text: Option<&'static str>) {
        if self.modifiers.control_key() {
            match logical_key {
                Key::Character(c) if c.eq_ignore_ascii_case("l") || c.eq_ignore_ascii_case("k") => {
                    self.focus_omnibox();
                    return;
                }
                Key::Character(c) if c.eq_ignore_ascii_case("t") => {
                    let id = self.create_tab(INTERNAL_NEW_TAB_URL, true);
                    self.select_tab(&id);
                    self.focus_omnibox();
                    return;
                }
                Key::Character(c) if c.eq_ignore_ascii_case("w") => {
                    if let Some(id) = self.frame_state.active_tab_id.clone() {
                        self.close_tab(&id);
                        self.render();
                    }
                    return;
                }
                Key::Character(c) if c.eq_ignore_ascii_case("r") => {
                    if let Some(id) = self.frame_state.active_tab_id.as_deref() {
                        if let Some(wv) = self.tab_webviews.get(id) {
                            webview2_hooks::reload(wv, false);
                        }
                    }
                    return;
                }
                Key::Character(c)
                    if c.eq_ignore_ascii_case("v") && self.frame_state.omnibox_focused =>
                {
                    if let Some(clip) = webview2_hooks::read_text_from_clipboard() {
                        if insert_omnibox_text(&mut self.frame_state, &clip) {
                            self.render();
                        }
                    }
                    return;
                }
                _ => {}
            }
        }

        if !self.frame_state.omnibox_focused {
            return;
        }

        match logical_key {
            Key::Enter => {
                let raw = self.frame_state.omnibox_text.clone();
                self.frame_state.omnibox_focused = false;
                let (default_engine, custom_engines) = self
                    .runtime
                    .storage
                    .lock()
                    .map(|s| {
                        let cfg = s.settings_ref();
                        (
                            cfg.default_search_engine_id.clone(),
                            cfg.custom_search_engines.clone(),
                        )
                    })
                    .unwrap_or_else(|_| ("duckduckgo".to_string(), Vec::new()));
                let target_url =
                    resolve_omnibox_input_with_custom(&raw, &default_engine, &custom_engines);
                if let Some(active_id) = self.frame_state.active_tab_id.clone() {
                    self.navigate_tab(&active_id, &target_url);
                }
                self.render();
            }
            Key::Escape => {
                self.frame_state.omnibox_focused = false;
                self.frame_state.sync_from_active_tab();
                self.render();
            }
            Key::Backspace => {
                if omnibox_backspace(&mut self.frame_state) {
                    self.render();
                }
            }
            Key::Delete => {
                if omnibox_delete(&mut self.frame_state) {
                    self.render();
                }
            }
            Key::ArrowLeft => {
                if self.frame_state.omnibox_caret_pos > 0 {
                    self.frame_state.omnibox_caret_pos -= 1;
                    self.render();
                }
            }
            Key::ArrowRight => {
                let len = self.frame_state.omnibox_text.chars().count();
                if self.frame_state.omnibox_caret_pos < len {
                    self.frame_state.omnibox_caret_pos += 1;
                    self.render();
                }
            }
            Key::Home => {
                if self.frame_state.omnibox_caret_pos != 0 {
                    self.frame_state.omnibox_caret_pos = 0;
                    self.render();
                }
            }
            Key::End => {
                let len = self.frame_state.omnibox_text.chars().count();
                if self.frame_state.omnibox_caret_pos != len {
                    self.frame_state.omnibox_caret_pos = len;
                    self.render();
                }
            }
            Key::Space => {
                if insert_omnibox_text(&mut self.frame_state, " ") {
                    self.render();
                }
            }
            Key::Character(s) => {
                if !self.modifiers.control_key()
                    && !self.modifiers.alt_key()
                    && !self.modifiers.super_key()
                    && insert_omnibox_text(&mut self.frame_state, s)
                {
                    self.render();
                }
            }
            _ => {
                if let Some(t) = text {
                    if !self.modifiers.control_key()
                        && !self.modifiers.alt_key()
                        && !self.modifiers.super_key()
                        && insert_omnibox_text(&mut self.frame_state, t)
                    {
                        self.render();
                    }
                }
            }
        }
    }

    fn focus_omnibox(&mut self) {
        self.window.set_focus();
        self.frame_state.omnibox_focused = true;
        self.frame_state.omnibox_caret_pos = self.frame_state.omnibox_text.chars().count();
        self.render();
    }

    fn execute_action(&mut self, action: NativeShellAction, control_flow: &mut ControlFlow) {
        match action {
            NativeShellAction::WindowMinimize => {
                self.window.set_minimized(true);
            }
            NativeShellAction::WindowMaximize => {
                let next_max = !self.window.is_maximized();
                self.window.set_maximized(next_max);
                self.frame_state.layout_config.is_maximized = next_max;
                self.render();
            }
            NativeShellAction::WindowClose => {
                self.shutdown();
                *control_flow = ControlFlow::Exit;
            }
            NativeShellAction::OmniboxFocus => {
                self.focus_omnibox();
            }
            NativeShellAction::OmniboxBlur => {
                self.frame_state.omnibox_focused = false;
                self.frame_state.sync_from_active_tab();
                self.render();
            }
            NativeShellAction::NewTab => {
                let id = self.create_tab(INTERNAL_NEW_TAB_URL, true);
                self.select_tab(&id);
                self.render();
            }
            NativeShellAction::TabSelect(id) => {
                self.select_tab(&id);
                self.render();
            }
            NativeShellAction::TabClose(id) => {
                self.close_tab(&id);
                self.render();
            }
            NativeShellAction::Back => {
                if let Some(active_id) = self.frame_state.active_tab_id.as_deref() {
                    if let Some(wv) = self.tab_webviews.get(active_id) {
                        let _ = webview2_hooks::go_back(wv);
                    }
                }
            }
            NativeShellAction::Forward => {
                if let Some(active_id) = self.frame_state.active_tab_id.as_deref() {
                    if let Some(wv) = self.tab_webviews.get(active_id) {
                        let _ = webview2_hooks::go_forward(wv);
                    }
                }
            }
            NativeShellAction::Reload => {
                if let Some(active_id) = self.frame_state.active_tab_id.as_deref() {
                    if let Some(wv) = self.tab_webviews.get(active_id) {
                        webview2_hooks::reload(wv, false);
                    }
                }
            }
            NativeShellAction::StopLoading => {
                if let Some(active_id) = self.frame_state.active_tab_id.as_deref() {
                    if let Some(wv) = self.tab_webviews.get(active_id) {
                        webview2_hooks::stop(wv);
                    }
                }
            }
            NativeShellAction::Home => {
                if let Some(active_id) = self.frame_state.active_tab_id.clone() {
                    self.navigate_tab(&active_id, INTERNAL_NEW_TAB_URL);
                }
                self.render();
            }
            NativeShellAction::ActivateQuickLink(link_id) => {
                if let Some(link) = self
                    .frame_state
                    .quick_links
                    .iter()
                    .find(|l| l.id == link_id)
                    .cloned()
                {
                    if let Some(active_id) = self.frame_state.active_tab_id.clone() {
                        self.navigate_tab(&active_id, &link.url);
                    }
                    self.render();
                }
            }
            NativeShellAction::NavigateUrl(url) | NativeShellAction::OmniboxSubmit(url) => {
                if let Some(active_id) = self.frame_state.active_tab_id.clone() {
                    self.navigate_tab(&active_id, &url);
                }
                self.render();
            }
            NativeShellAction::TogglePrivate => {
                let id = format!("tab-{}", Uuid::new_v4().simple());
                let mut tab = NativeShellTabItem::new(&id, "Private Tab", INTERNAL_NEW_TAB_URL);
                tab.is_private = true;
                self.frame_state.tabs.push(tab);
                self.select_tab(&id);
                self.render();
            }
            NativeShellAction::ToggleSidebar => {
                self.frame_state.sidebar_open = !self.frame_state.sidebar_open;
                self.render();
            }
            _ => {}
        }
    }

    fn create_tab(&mut self, url: &str, activate: bool) -> String {
        let id = format!("tab-{}", Uuid::new_v4().simple());
        let title = if is_internal_new_tab_url(url) {
            "New Tab"
        } else {
            url
        };
        let mut tab = NativeShellTabItem::new(&id, title, url);
        tab.is_active = activate;
        if activate {
            for t in &mut self.frame_state.tabs {
                t.is_active = false;
            }
            self.frame_state.active_tab_id = Some(id.clone());
        }
        self.frame_state.tabs.push(tab);
        self.frame_state.sync_from_active_tab();
        id
    }

    fn select_tab(&mut self, tab_id: &str) {
        if !self.frame_state.tabs.iter().any(|t| t.id == tab_id) {
            return;
        }
        self.frame_state.active_tab_id = Some(tab_id.to_string());
        for t in &mut self.frame_state.tabs {
            t.is_active = t.id == tab_id;
        }
        self.frame_state.omnibox_focused = false;
        self.frame_state.sync_from_active_tab();
        self.sync_visible_webview_for_active_tab();
    }

    fn close_tab(&mut self, tab_id: &str) {
        let Some(idx) = self.frame_state.tabs.iter().position(|t| t.id == tab_id) else {
            return;
        };
        if let Some(wv) = self.tab_webviews.remove(tab_id) {
            webview2_hooks::cleanup_tab_hooks(tab_id);
            webview2_hooks::close_webview(&wv);
        }
        self.frame_state.tabs.remove(idx);

        if self.frame_state.tabs.is_empty() {
            let fresh_id = format!("tab-{}", Uuid::new_v4().simple());
            let mut fresh = NativeShellTabItem::new(&fresh_id, "New Tab", INTERNAL_NEW_TAB_URL);
            fresh.is_active = true;
            self.frame_state.tabs.push(fresh);
            self.frame_state.active_tab_id = Some(fresh_id);
        } else if self.frame_state.active_tab_id.as_deref() == Some(tab_id) {
            let next_idx = idx.min(self.frame_state.tabs.len() - 1);
            let next_id = self.frame_state.tabs[next_idx].id.clone();
            self.frame_state.active_tab_id = Some(next_id.clone());
            for t in &mut self.frame_state.tabs {
                t.is_active = t.id == next_id;
            }
        }
        self.frame_state.omnibox_focused = false;
        self.frame_state.sync_from_active_tab();
        self.sync_visible_webview_for_active_tab();
    }

    fn open_startup_urls(&mut self, urls: &[String]) {
        let valid: Vec<&String> = urls
            .iter()
            .filter(|u| is_external_http_url(u) || is_internal_new_tab_url(u))
            .collect();
        if valid.is_empty() {
            return;
        }
        let first_url = valid[0].clone();
        if self.frame_state.tabs.len() == 1 && self.frame_state.active_tab_is_ntp {
            if let Some(first_id) = self.frame_state.active_tab_id.clone() {
                self.navigate_tab(&first_id, &first_url);
            }
        } else {
            let id = self.create_tab(&first_url, true);
            self.navigate_tab(&id, &first_url);
        }
        for url in valid.into_iter().skip(1) {
            let id = self.create_tab(url, false);
            if is_external_http_url(url) {
                if let Some(t) = self.frame_state.tabs.iter_mut().find(|t| t.id == id) {
                    t.url = url.clone();
                }
            }
        }
        self.render();
    }

    fn navigate_tab(&mut self, tab_id: &str, raw_url: &str) {
        let url = raw_url.trim().to_string();
        if is_internal_new_tab_url(&url) {
            if let Some(tab) = self.frame_state.tabs.iter_mut().find(|t| t.id == tab_id) {
                tab.url = INTERNAL_NEW_TAB_URL.to_string();
                tab.title = "New Tab".to_string();
                tab.is_loading = false;
            }
            if let Some(wv) = self.tab_webviews.get(tab_id) {
                let _ = wv.set_visible(false);
            }
            self.frame_state.sync_from_active_tab();
            self.sync_visible_webview_for_active_tab();
            return;
        }

        if !is_external_http_url(&url) {
            return;
        }

        let allowed = self
            .runtime
            .shield
            .read()
            .map(|sh| sh.is_url_allowed(&url))
            .unwrap_or(true);
        if !allowed {
            return;
        }

        let is_private = self
            .frame_state
            .tabs
            .iter()
            .find(|t| t.id == tab_id)
            .is_some_and(|t| t.is_private);
        if let Some(tab) = self.frame_state.tabs.iter_mut().find(|t| t.id == tab_id) {
            tab.url = url.clone();
            tab.title = url_display_title(&url);
            tab.is_loading = true;
        }
        self.frame_state.sync_from_active_tab();

        if self.frame_state.active_tab_id.as_deref() == Some(tab_id) {
            self.ensure_and_navigate_tab_webview(tab_id, &url, is_private);
            self.sync_visible_webview_for_active_tab();
        }
    }

    fn ensure_and_navigate_tab_webview(&mut self, tab_id: &str, url: &str, is_private: bool) {
        if let Some(wv) = self.tab_webviews.get(tab_id) {
            let _ = wv.load_url(url);
            return;
        }

        let bounds = self.compute_content_phys_bounds();
        let raw_hwnd = window_raw_hwnd(&self.window);
        let proxy_port = self.runtime.effective_proxy_port.load(Ordering::Acquire);
        let use_tunneled = proxy_port > 0
            && self
                .runtime
                .tunnel
                .as_ref()
                .is_some_and(|t| t.status().mode != TunnelMode::Off);

        let mut spec = TabWebViewSpec::new(tab_id, "ws-default");
        spec.is_private = is_private;
        spec.use_tunneled_env = use_tunneled;
        spec.proxy_port = proxy_port;
        spec.bounds = bounds;
        spec.visible = true;
        spec.initial_url = Some(url.to_string());

        let env_mgr = self.runtime.get_or_init_tab_env_manager(raw_hwnd, None);
        let created = {
            let mut mgr = env_mgr.lock().unwrap_or_else(|e| e.into_inner());
            #[cfg(target_os = "windows")]
            {
                let parent = windows::Win32::Foundation::HWND(raw_hwnd as *mut _);
                mgr.take_or_create_tab_webview(parent, spec)
            }
            #[cfg(not(target_os = "windows"))]
            {
                mgr.take_or_create_tab_webview(raw_hwnd, spec)
            }
        };

        match created {
            Ok(awv) => {
                webview2_hooks::attach_tab_hooks(
                    &awv,
                    tab_id.to_string(),
                    self.window.id(),
                    "ws-default".to_string(),
                    is_private,
                    None,
                    None,
                    self.runtime.shield.clone(),
                    self.runtime.boost_css_map.clone(),
                    self.runtime.download_settings.clone(),
                    self.runtime.block_heavy_media.clone(),
                    self.runtime.shortcut_map.clone(),
                    self.runtime.locale_strings.clone(),
                    self.runtime.proxy_auth_credentials(),
                    proxy_port,
                    self.proxy.clone(),
                );
                attach_native_shell_webview_events(&awv, tab_id, &self.proxy);
                self.tab_webviews.insert(tab_id.to_string(), awv);
            }
            Err(err) => {
                eprintln!("[aether] NativeShellWindow failed to create AetherWebView: {err}");
            }
        }
    }

    fn sync_visible_webview_for_active_tab(&mut self) {
        let active_id = self.frame_state.active_tab_id.clone();
        let active_url = active_id
            .as_deref()
            .and_then(|id| self.frame_state.tabs.iter().find(|t| t.id == id))
            .map(|t| (t.url.clone(), t.is_private));
        let bounds = self.compute_content_phys_bounds();

        for (tid, wv) in &self.tab_webviews {
            let should_show =
                active_id.as_deref() == Some(tid.as_str()) && !self.frame_state.active_tab_is_ntp;
            #[cfg(target_os = "windows")]
            {
                if should_show {
                    let _ = wv.set_bounds(bounds.0, bounds.1, bounds.2, bounds.3);
                    let _ = wv.set_visible(true);
                } else {
                    let _ = wv.set_visible(false);
                }
            }
            #[cfg(not(target_os = "windows"))]
            {
                let _ = (wv, should_show, bounds);
            }
        }

        if let (Some(aid), Some((url, is_priv))) = (active_id, active_url) {
            if is_external_http_url(&url) && !self.tab_webviews.contains_key(&aid) {
                self.ensure_and_navigate_tab_webview(&aid, &url, is_priv);
            }
        }
    }

    fn sync_active_webview_bounds(&self) {
        let Some(active_id) = self.frame_state.active_tab_id.as_deref() else {
            return;
        };
        if self.frame_state.active_tab_is_ntp {
            return;
        }
        if let Some(wv) = self.tab_webviews.get(active_id) {
            let (x, y, w, h) = self.compute_content_phys_bounds();
            #[cfg(target_os = "windows")]
            {
                let _ = wv.set_bounds(x, y, w, h);
            }
            #[cfg(not(target_os = "windows"))]
            {
                let _ = (wv, x, y, w, h);
            }
        }
    }

    fn notify_visible_webview_moved(&self) {
        let Some(active_id) = self.frame_state.active_tab_id.as_deref() else {
            return;
        };
        if let Some(wv) = self.tab_webviews.get(active_id) {
            webview2_hooks::notify_parent_position_changed(wv);
        }
    }

    fn compute_content_phys_bounds(&self) -> (i32, i32, i32, i32) {
        let layout = self.frame_state.solve_layout();
        let rect = layout.compute_single_bounds();
        let scale = layout.dpi_scale.max(0.5);
        (
            (rect.x as f32 * scale).round() as i32,
            (rect.y as f32 * scale).round() as i32,
            ((rect.width as f32 * scale).round() as i32).max(1),
            ((rect.height as f32 * scale).round() as i32).max(1),
        )
    }

    pub fn shutdown(&mut self) {
        if self.shutdown_done {
            return;
        }
        self.shutdown_done = true;
        for (tab_id, wv) in self.tab_webviews.drain() {
            webview2_hooks::cleanup_tab_hooks(&tab_id);
            webview2_hooks::close_webview(&wv);
        }
        if let Ok(mut st) = self.runtime.storage.lock() {
            st.mark_session_clean_exit();
        }
        if let Some(ref tunnel) = self.runtime.tunnel {
            tunnel.shutdown();
        }
    }
}

impl Drop for NativeShellWindow {
    fn drop(&mut self) {
        self.shutdown();
    }
}

pub(crate) fn is_external_http_url(raw: &str) -> bool {
    let trimmed = raw.trim();
    url::Url::parse(trimmed)
        .map(|u| matches!(u.scheme(), "http" | "https") && u.host_str().is_some())
        .unwrap_or(false)
}

fn url_display_title(raw: &str) -> String {
    url::Url::parse(raw)
        .ok()
        .and_then(|u| u.host_str().map(String::from))
        .unwrap_or_else(|| raw.to_string())
}

pub(crate) fn map_tunnel_status(status: &aether_tunnel::TunnelStatus) -> NativeTunnelStatus {
    match (status.mode, status.state) {
        (TunnelMode::Off, _) => NativeTunnelStatus::Disconnected,
        (TunnelMode::Tor, TunnelConnectionState::Connecting) => NativeTunnelStatus::Connecting,
        (TunnelMode::Tor, TunnelConnectionState::Connected) => NativeTunnelStatus::ConnectedTor,
        (_, TunnelConnectionState::Connecting) => NativeTunnelStatus::Connecting,
        (_, TunnelConnectionState::Connected) => NativeTunnelStatus::ConnectedQuic,
        (_, TunnelConnectionState::Off | TunnelConnectionState::Error) => {
            NativeTunnelStatus::Disconnected
        }
    }
}

pub(crate) fn insert_omnibox_text(state: &mut NativeShellFrameState, text: &str) -> bool {
    let filtered: String = text.chars().filter(|c| !c.is_control()).collect();
    if filtered.is_empty() {
        return false;
    }
    let char_count = state.omnibox_text.chars().count();
    let caret = state.omnibox_caret_pos.min(char_count);
    let byte_idx = state
        .omnibox_text
        .char_indices()
        .nth(caret)
        .map(|(i, _)| i)
        .unwrap_or(state.omnibox_text.len());
    state.omnibox_text.insert_str(byte_idx, &filtered);
    state.omnibox_caret_pos = caret + filtered.chars().count();
    true
}

pub(crate) fn omnibox_backspace(state: &mut NativeShellFrameState) -> bool {
    if state.omnibox_caret_pos == 0 || state.omnibox_text.is_empty() {
        return false;
    }
    let char_count = state.omnibox_text.chars().count();
    let target_char = state.omnibox_caret_pos.min(char_count) - 1;
    let Some((start_b, ch)) = state.omnibox_text.char_indices().nth(target_char) else {
        return false;
    };
    state
        .omnibox_text
        .replace_range(start_b..start_b + ch.len_utf8(), "");
    state.omnibox_caret_pos = target_char;
    true
}

pub(crate) fn omnibox_delete(state: &mut NativeShellFrameState) -> bool {
    let char_count = state.omnibox_text.chars().count();
    if state.omnibox_caret_pos >= char_count {
        return false;
    }
    let Some((start_b, ch)) = state
        .omnibox_text
        .char_indices()
        .nth(state.omnibox_caret_pos)
    else {
        return false;
    };
    state
        .omnibox_text
        .replace_range(start_b..start_b + ch.len_utf8(), "");
    true
}

fn cursor_for_hit_test(
    state: &NativeShellFrameState,
    layout: &ShellLayout,
    hit: HitTestResult,
    lx: f32,
    ly: f32,
) -> CursorIcon {
    match hit {
        HitTestResult::ResizeBorder(ResizeEdge::TopLeft | ResizeEdge::BottomRight) => {
            CursorIcon::NwseResize
        }
        HitTestResult::ResizeBorder(ResizeEdge::TopRight | ResizeEdge::BottomLeft) => {
            CursorIcon::NeswResize
        }
        HitTestResult::ResizeBorder(ResizeEdge::Left | ResizeEdge::Right) => CursorIcon::EwResize,
        HitTestResult::ResizeBorder(ResizeEdge::Top | ResizeEdge::Bottom) => CursorIcon::NsResize,
        HitTestResult::ClientInteractive(InteractiveKind::Omnibox) => CursorIcon::Text,
        HitTestResult::ClientInteractive(_)
        | HitTestResult::MinimizeButton
        | HitTestResult::MaximizeButton
        | HitTestResult::CloseButton => CursorIcon::Hand,
        HitTestResult::ClientContent if state.active_tab_is_ntp => {
            let ntp = aether_shell_native::compute_ntp_geometry(layout, state.quick_links.len());
            if ntp.search_box.contains(lx, ly) {
                CursorIcon::Text
            } else if ntp.quick_link_tiles.iter().any(|t| t.contains(lx, ly)) {
                CursorIcon::Hand
            } else {
                CursorIcon::Default
            }
        }
        _ => CursorIcon::Default,
    }
}

#[cfg(target_os = "windows")]
fn window_raw_hwnd(window: &Window) -> isize {
    use tao::platform::windows::WindowExtWindows;
    window.hwnd()
}

#[cfg(not(target_os = "windows"))]
fn window_raw_hwnd(_window: &Window) -> isize {
    0
}

#[cfg(target_os = "windows")]
fn start_native_resize_drag(window: &Window, edge: ResizeEdge) {
    use tao::platform::windows::WindowExtWindows;
    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture;
    use windows::Win32::UI::WindowsAndMessaging::{SendMessageW, WM_NCLBUTTONDOWN};
    let hwnd = HWND(window.hwnd() as *mut _);
    if hwnd.is_invalid() {
        return;
    }
    unsafe {
        let _ = ReleaseCapture();
        let _ = SendMessageW(
            hwnd,
            WM_NCLBUTTONDOWN,
            Some(WPARAM(edge.to_win32_ht() as usize)),
            Some(LPARAM(0)),
        );
    }
}

#[cfg(not(target_os = "windows"))]
fn start_native_resize_drag(_window: &Window, _edge: ResizeEdge) {}

#[cfg(target_os = "windows")]
fn attach_native_shell_webview_events(
    awv: &AetherWebView,
    tab_id: &str,
    proxy: &EventLoopProxy<UserEvent>,
) {
    use webview2_com::{
        take_pwstr, DocumentTitleChangedEventHandler, NavigationCompletedEventHandler,
        NavigationStartingEventHandler,
    };
    use windows::core::PWSTR;

    let core = awv.core_webview2();
    unsafe {
        let tid_title = tab_id.to_string();
        let proxy_title = proxy.clone();
        let title_handler = DocumentTitleChangedEventHandler::create(Box::new(move |sender, _| {
            if let Some(sender) = sender {
                let mut raw = PWSTR::null();
                if sender.DocumentTitle(&mut raw).is_ok() {
                    let title = take_pwstr(raw);
                    let _ = proxy_title.send_event(UserEvent::TabTitleChanged {
                        tab_id: tid_title.clone(),
                        title,
                    });
                }
            }
            Ok(())
        }));
        let mut tok_title = 0i64;
        let _ = core.add_DocumentTitleChanged(&title_handler, &mut tok_title);

        let tid_start = tab_id.to_string();
        let proxy_start = proxy.clone();
        let start_handler = NavigationStartingEventHandler::create(Box::new(move |_, _| {
            let _ = proxy_start.send_event(UserEvent::TabLoadingChanged {
                tab_id: tid_start.clone(),
                loading: true,
            });
            Ok(())
        }));
        let mut tok_start = 0i64;
        let _ = core.add_NavigationStarting(&start_handler, &mut tok_start);

        let tid_done = tab_id.to_string();
        let proxy_done = proxy.clone();
        let done_handler = NavigationCompletedEventHandler::create(Box::new(move |_, _| {
            let _ = proxy_done.send_event(UserEvent::TabLoadingChanged {
                tab_id: tid_done.clone(),
                loading: false,
            });
            Ok(())
        }));
        let mut tok_done = 0i64;
        let _ = core.add_NavigationCompleted(&done_handler, &mut tok_done);
    }
}

#[cfg(not(target_os = "windows"))]
fn attach_native_shell_webview_events(
    _awv: &AetherWebView,
    _tab_id: &str,
    _proxy: &EventLoopProxy<UserEvent>,
) {
}

#[cfg(test)]
mod tests {
    use super::{
        insert_omnibox_text, is_external_http_url, map_tunnel_status, omnibox_backspace,
        omnibox_delete,
    };
    use aether_shell_native::d2d_backend::{
        NativeShellAction, NativeShellFrameState, TunnelStatus as NativeTunnelStatus,
    };
    use aether_tunnel::{TunnelConnectionState, TunnelMode, TunnelStatus};

    #[test]
    fn omnibox_editing_and_hit_test_actions_work_deterministically() {
        let mut state = NativeShellFrameState::default();
        assert!(state.active_tab_is_ntp);

        assert!(insert_omnibox_text(&mut state, "rust-lang.org"));
        assert_eq!(state.omnibox_text, "rust-lang.org");
        assert_eq!(state.omnibox_caret_pos, 13);

        // Control chars are stripped
        assert!(!insert_omnibox_text(&mut state, "\n\r\0"));

        // Backspace & delete
        state.omnibox_caret_pos = 4;
        assert!(omnibox_backspace(&mut state));
        assert_eq!(state.omnibox_text, "rus-lang.org");
        assert_eq!(state.omnibox_caret_pos, 3);
        assert!(omnibox_delete(&mut state));
        assert_eq!(state.omnibox_text, "ruslang.org");

        // Hit-test resolves close button & quick links cleanly
        let layout = state.solve_layout();
        let close = layout.window_controls.close;
        let cx = ((close.x + close.width * 0.5) * layout.dpi_scale).round() as i32;
        let cy = ((close.y + close.height * 0.5) * layout.dpi_scale).round() as i32;
        assert_eq!(
            state.resolve_action_at(&layout, cx, cy),
            Some(NativeShellAction::WindowClose)
        );
    }

    #[test]
    fn external_http_url_filter_and_tunnel_badge_mapping_work() {
        assert!(is_external_http_url("https://example.com/path"));
        assert!(is_external_http_url("http://127.0.0.1:8080"));
        assert!(!is_external_http_url("aether://newtab"));
        assert!(!is_external_http_url("javascript:alert(1)"));
        assert!(!is_external_http_url("file:///C:/Windows/win.ini"));

        let mk = |mode, conn| TunnelStatus {
            mode,
            state: conn,
            proxy_port: 0,
            tor_bootstrap_percent: 0,
            tor_status_text: String::new(),
            active_connections: 0,
            bytes_proxied: 0,
            doh_provider: String::new(),
            last_error: None,
            doh_enabled: false,
            doh_custom_url: String::new(),
            doh_queries_total: 0,
            doh_cache_hits: 0,
            doh_last_latency_ms: None,
            blocked_leaks: 0,
            tor_circuit_generation: 0,
            tor_engine: String::new(),
            dpi_active: false,
            tor_exit_country: String::new(),
            custom_proxy_display: String::new(),
        };
        assert_eq!(
            map_tunnel_status(&mk(TunnelMode::Off, TunnelConnectionState::Off)),
            NativeTunnelStatus::Disconnected
        );
        assert_eq!(
            map_tunnel_status(&mk(TunnelMode::Tor, TunnelConnectionState::Connecting)),
            NativeTunnelStatus::Connecting
        );
        assert_eq!(
            map_tunnel_status(&mk(TunnelMode::Tor, TunnelConnectionState::Connected)),
            NativeTunnelStatus::ConnectedTor
        );
        assert_eq!(
            map_tunnel_status(&mk(TunnelMode::FastDpi, TunnelConnectionState::Connected)),
            NativeTunnelStatus::ConnectedQuic
        );
    }
}
