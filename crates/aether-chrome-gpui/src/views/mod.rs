//! Root GPUI view (`AetherGpuiShell`) and shared UI primitives.

pub mod checkpoint_modal;
pub mod command_palette;
pub mod extensions;
pub mod glance;
pub mod horizontal_strip;
pub mod locked_space;
pub mod omnibox;
pub mod sidebar;
pub mod split_view;
pub mod titlebar;

use crate::state::GpuiShellState;
use crate::theme::{GpuiThemeEngine, GpuiThemeId, ResolvedGpuiTheme};
use aether_core::models::{
    AetherModManifest, AiPosture, SplitLayoutPreset, SplitPaneSlot, StudioPaletteConfig,
};
use aether_pilot::{ActionKind, CheckpointAuthority, CheckpointGrant};
use aether_shell_native::ChromeStyle;
use gpui::{
    ClickEvent, Context, FocusHandle, Focusable, FontWeight, IntoElement, KeyDownEvent,
    MouseButton, Window, div, prelude::*, px,
};
use std::time::{SystemTime, UNIX_EPOCH};

/// Root GPUI shell entity implementing [`gpui::Render`] and [`gpui::Focusable`].
pub struct AetherGpuiShell {
    pub theme_engine: GpuiThemeEngine,
    pub theme_id: GpuiThemeId,
    pub high_contrast: bool,
    pub eco_reduced_motion: bool,
    pub studio_palette: StudioPaletteConfig,
    pub mods: Vec<AetherModManifest>,
    pub resolved_theme: ResolvedGpuiTheme,
    pub state: GpuiShellState,
    pub checkpoint_authority: CheckpointAuthority,
    pub focus_handle: FocusHandle,
}

impl AetherGpuiShell {
    /// Creates a new [`AetherGpuiShell`] view entity.
    pub fn new(cx: &mut Context<Self>) -> Self {
        let theme_engine = GpuiThemeEngine::new(false);
        let theme_id = GpuiThemeId::Dark;
        let studio_palette = StudioPaletteConfig::default();
        let mods = Vec::new();
        let resolved_theme =
            theme_engine.resolve(theme_id, false, false, Some(&studio_palette), &mods);

        Self {
            theme_engine,
            theme_id,
            high_contrast: false,
            eco_reduced_motion: false,
            studio_palette,
            mods,
            resolved_theme,
            state: GpuiShellState::demo_default(),
            checkpoint_authority: CheckpointAuthority::new_ephemeral(),
            focus_handle: cx.focus_handle(),
        }
    }

    /// Re-resolves [`Self::resolved_theme`] after theme, Studio OKLCH, or mod updates.
    pub fn refresh_theme(&mut self) {
        self.resolved_theme = self.theme_engine.resolve(
            self.theme_id,
            self.high_contrast,
            self.eco_reduced_motion,
            Some(&self.studio_palette),
            &self.mods,
        );
    }

    /// Cycles through all 8 [`GpuiThemeId`] presets.
    pub fn cycle_theme(&mut self) {
        let idx = GpuiThemeId::ALL
            .iter()
            .position(|&t| t == self.theme_id)
            .unwrap_or(0);
        self.theme_id = GpuiThemeId::ALL[(idx + 1) % GpuiThemeId::ALL.len()];
        self.refresh_theme();
    }

    /// Cycles `ChromeStyle` (`Island` -> `Spatial` -> `Classic`).
    pub fn cycle_chrome_style(&mut self) {
        self.state.chrome_style = match self.state.chrome_style {
            ChromeStyle::Island => {
                self.state.vertical_tabs = true;
                ChromeStyle::Spatial
            }
            ChromeStyle::Spatial => {
                self.state.vertical_tabs = false;
                ChromeStyle::Classic
            }
            ChromeStyle::Classic => {
                self.state.vertical_tabs = false;
                ChromeStyle::Island
            }
        };
    }

    /// Cycles to the next Workspace / Space.
    pub fn cycle_workspace(&mut self) {
        if self.state.workspaces.is_empty() {
            return;
        }
        let idx = self
            .state
            .workspaces
            .iter()
            .position(|w| w.id == self.state.active_workspace_id)
            .unwrap_or(0);
        let next_id = self.state.workspaces[(idx + 1) % self.state.workspaces.len()]
            .id
            .clone();
        self.state.select_workspace(&next_id);
    }

    /// Toggles split view on/off with the given [`SplitLayoutPreset`].
    pub fn toggle_split_view(&mut self, preset: SplitLayoutPreset) {
        if self.state.split_view.enabled {
            self.state.split_view.enabled = false;
            return;
        }
        self.set_split_layout(preset);
    }

    /// Activates split view with `preset` and populates cross-workspace non-private panes.
    pub fn set_split_layout(&mut self, preset: SplitLayoutPreset) {
        self.state.split_view.enabled = true;
        self.state.split_view.layout = preset;
        let needed = preset.pane_count();
        let non_private: Vec<_> = self
            .state
            .tabs
            .iter()
            .filter(|t| !t.is_private && !t.strict_isolation)
            .collect();
        self.state.split_view.panes = (0..needed)
            .map(|idx| {
                if let Some(tab) = non_private.get(idx) {
                    SplitPaneSlot {
                        tab_id: Some(tab.id.clone()),
                        workspace_id: Some(tab.workspace_id.clone()),
                    }
                } else {
                    SplitPaneSlot::default()
                }
            })
            .collect();
        self.state.split_view.active_pane_index = 0;
    }

    /// Toggles an extension toolbar item's enabled state.
    pub fn toggle_extension_enabled(&mut self, ext_id: &str) {
        if let Some(ext) = self.state.extensions.iter_mut().find(|e| e.id == ext_id) {
            ext.enabled = !ext.enabled;
        }
    }

    /// Opens a demo Tier-3 Pilot checkpoint prompt for HITL verification.
    pub fn open_demo_checkpoint(&mut self) {
        self.state.checkpoint_modal.request(
            self.state
                .active_tab_id
                .clone()
                .unwrap_or_else(|| "tab-1".into()),
            ActionKind::FormSubmit,
            "https://checkout.example.com",
            "Confirm order submission ($24.00) on checkout button [e14]",
            [0xAB; 32],
        );
    }

    /// Approves the active checkpoint modal, producing a signed [`CheckpointGrant`] stamped with wall-clock time.
    pub fn approve_active_checkpoint(&mut self) -> CheckpointGrant {
        let now_unix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        self.state
            .checkpoint_modal
            .approve(&self.checkpoint_authority, now_unix, 120)
    }

    /// Toggles Aether Shield tracker/ad blocking in the GPUI shell state.
    pub fn toggle_shield(&mut self) {
        self.state.omnibox.shield_enabled = !self.state.omnibox.shield_enabled;
    }

    /// Cycles active network tunnel route mode and syncs the active Space.
    pub fn cycle_route_mode(&mut self) {
        const ROUTES: [&str; 5] = ["direct", "doh3", "dpi-ech", "tor", "wireguard"];
        let idx = ROUTES
            .iter()
            .position(|r| r.eq_ignore_ascii_case(&self.state.omnibox.route_mode))
            .unwrap_or(0);
        let next = ROUTES[(idx + 1) % ROUTES.len()].to_string();
        self.state.omnibox.route_mode = next.clone();
        if let Some(ws) = self
            .state
            .workspaces
            .iter_mut()
            .find(|w| w.id == self.state.active_workspace_id)
        {
            ws.route_mode = next;
        }
    }

    /// Toggles AI posture between Assist and Pilot while preserving Pure mode untouched.
    pub fn toggle_ai_assist_pilot(&mut self) {
        self.state.ai_posture = match self.state.ai_posture {
            AiPosture::Pure => AiPosture::Pure,
            AiPosture::Assist => AiPosture::Pilot,
            AiPosture::Pilot => AiPosture::Assist,
        };
    }

    /// Executes an item selected from the Command Palette.
    pub fn execute_palette_item(&mut self, item_id: &str) {
        self.state.command_palette.is_open = false;
        if let Some(tab_id) = item_id.strip_prefix("tab:") {
            self.state.select_tab(tab_id);
        } else if let Some(ws_id) = item_id.strip_prefix("space:") {
            self.state.select_workspace(ws_id);
        } else if item_id == "action:toggle-compact" {
            self.state.toggle_compact_auto_hide();
        } else if item_id == "action:toggle-strip-scope" {
            self.state.toggle_tab_strip_scope();
        } else if item_id == "action:split-grid4" {
            self.toggle_split_view(SplitLayoutPreset::Grid4);
        } else if item_id == "action:cycle-theme" {
            self.cycle_theme();
        } else if item_id == "action:cycle-chrome-style" {
            self.cycle_chrome_style();
        } else if item_id == "action:cycle-route" {
            self.cycle_route_mode();
        } else if item_id == "pilot:work-canvas" {
            self.state.open_new_tab("aether://work");
        }
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let ks = &event.keystroke;
        let ctrl_or_cmd = ks.modifiers.control || ks.modifiers.platform;

        if ks.key == "escape" {
            self.state.command_palette.is_open = false;
            self.state.glance.close();
            self.state.checkpoint_modal.deny();
            self.state.omnibox.focused = false;
            cx.notify();
            return;
        }

        if ks.modifiers.alt && ks.key.eq_ignore_ascii_case("s") {
            self.state.toggle_compact_auto_hide();
            cx.notify();
            return;
        }

        if ctrl_or_cmd && ks.key.eq_ignore_ascii_case("k") {
            self.state.command_palette.is_open = !self.state.command_palette.is_open;
            self.state.omnibox.focused = false;
            cx.notify();
            return;
        }

        if ctrl_or_cmd && ks.key.eq_ignore_ascii_case("l") {
            self.state.omnibox.focused = true;
            self.state.command_palette.is_open = false;
            cx.notify();
            return;
        }

        if ctrl_or_cmd && ks.key.eq_ignore_ascii_case("t") {
            self.state.open_new_tab("aether://newtab");
            cx.notify();
            return;
        }

        if ks.modifiers.alt
            && let Ok(digit) = ks.key.parse::<usize>()
            && (1..=9).contains(&digit)
            && let Some(ws) = self.state.workspaces.get(digit - 1)
        {
            let id = ws.id.clone();
            self.state.select_workspace(&id);
            cx.notify();
            return;
        }

        if self.state.command_palette.is_open {
            self.handle_palette_key(ks);
            cx.notify();
        } else if self.state.omnibox.focused {
            self.handle_omnibox_key(ks);
            cx.notify();
        }
    }

    fn handle_omnibox_key(&mut self, ks: &gpui::Keystroke) {
        if ks.key == "backspace" {
            self.state.omnibox.input.pop();
        } else if ks.key == "enter" {
            let url = self.state.omnibox.input.clone();
            self.state.open_new_tab(&url);
            self.state.omnibox.focused = false;
        } else if !ks.modifiers.control && !ks.modifiers.alt && !ks.modifiers.platform {
            if let Some(ch) = ks.key_char.as_deref() {
                self.state.omnibox.input.push_str(ch);
            } else if ks.key.len() == 1 {
                self.state.omnibox.input.push_str(&ks.key);
            }
        }
    }

    fn handle_palette_key(&mut self, ks: &gpui::Keystroke) {
        if ks.key == "backspace" {
            self.state.command_palette.query.pop();
            self.state.command_palette.selected_index = 0;
        } else if ks.key == "down" {
            let count = self.state.command_palette.matching_items(&self.state).len();
            if count > 0 {
                let current = self.state.command_palette.selected_index.min(count - 1);
                self.state.command_palette.selected_index = (current + 1) % count;
            }
        } else if ks.key == "up" {
            let count = self.state.command_palette.matching_items(&self.state).len();
            if count > 0 {
                let current = self.state.command_palette.selected_index.min(count - 1);
                self.state.command_palette.selected_index = (current + count - 1) % count;
            }
        } else if ks.key == "enter" {
            let items = self.state.command_palette.matching_items(&self.state);
            if !items.is_empty() {
                let idx = self
                    .state
                    .command_palette
                    .selected_index
                    .min(items.len() - 1);
                let id = items[idx].id.clone();
                self.execute_palette_item(&id);
            }
        } else if !ks.modifiers.control && !ks.modifiers.alt && !ks.modifiers.platform {
            if let Some(ch) = ks.key_char.as_deref() {
                self.state.command_palette.query.push_str(ch);
                self.state.command_palette.selected_index = 0;
            } else if ks.key.len() == 1 {
                self.state.command_palette.query.push_str(&ks.key);
                self.state.command_palette.selected_index = 0;
            }
        }
    }
}

impl Focusable for AetherGpuiShell {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for AetherGpuiShell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let viewport = window.viewport_size();
        let vw: f32 = viewport.width.into();
        let vh: f32 = viewport.height.into();
        if vw > 0.0 && vh > 0.0 {
            self.state.viewport_width = vw;
            self.state.viewport_height = vh;
        }
        self.state.dpi_scale = window.scale_factor();
        self.state.is_maximized = window.is_maximized();
        self.state.is_fullscreen = window.is_fullscreen();

        let host_slot = self.state.compute_webview_host_slot();
        let theme = &self.resolved_theme;
        let top_visible = self.state.compact_auto_hide.top_bar_visible();
        let sidebar_visible = (matches!(self.state.chrome_style, ChromeStyle::Spatial)
            || self.state.vertical_tabs)
            && self.state.compact_auto_hide.sidebar_visible();
        let show_horizontal_strip = !matches!(self.state.chrome_style, ChromeStyle::Spatial)
            && !self.state.vertical_tabs
            && top_visible;
        let is_active_locked = self
            .state
            .locked_spaces
            .is_locked(&self.state.active_workspace_id);

        div()
            .id("aether-gpui-shell-root")
            .track_focus(&self.focus_handle(cx))
            .on_key_down(cx.listener(Self::on_key_down))
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .bg(theme.bg)
            .text_color(theme.text)
            .when(top_visible, |el| {
                el.child(titlebar::render_titlebar(self, window, cx))
            })
            .when(!top_visible, |el| {
                // 0px-compact-mode top edge reveal trigger kept clear of Windows' 8px HTTOP edge
                let reveal_h = if self.state.is_maximized { 14.0 } else { 22.0 };
                let reveal_pt = if self.state.is_maximized { 0.0 } else { 8.0 };
                el.child(
                    div()
                        .id("compact-top-reveal-strip")
                        .w_full()
                        .h(px(reveal_h))
                        .pt(px(reveal_pt))
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(theme.accent.alpha(0.35))
                        .text_xs()
                        .text_color(theme.text)
                        .cursor_pointer()
                        .occlude()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(|this, _, _, cx| {
                            cx.stop_propagation();
                            this.state.compact_auto_hide.top_bar_revealed = true;
                            this.state.compact_auto_hide.sidebar_revealed = true;
                            cx.notify();
                        }))
                        .child("Click or Alt+S to restore top bar"),
                )
            })
            .when(show_horizontal_strip, |el| {
                el.child(horizontal_strip::render_horizontal_strip(self, cx))
            })
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .when(sidebar_visible, |el| {
                        el.child(sidebar::render_vertical_sidebar(self, cx))
                    })
                    .when(
                        !sidebar_visible && self.state.compact_auto_hide.sidebar_auto_hide,
                        |el| {
                            // 6px 0px-compact-mode left edge reveal trigger
                            el.child(
                                div()
                                    .id("compact-left-reveal-strip")
                                    .w(px(6.0))
                                    .h_full()
                                    .bg(theme.accent.alpha(0.35))
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.state.compact_auto_hide.sidebar_revealed = true;
                                        this.state.compact_auto_hide.top_bar_revealed = true;
                                        cx.notify();
                                    })),
                            )
                        },
                    )
                    .child(if is_active_locked {
                        locked_space::render_locked_space(self, cx).into_any_element()
                    } else {
                        split_view::render_split_view_container(self, &host_slot, cx)
                            .into_any_element()
                    }),
            )
            .when(self.state.glance.is_open, |el| {
                el.child(glance::render_glance_bar(self, &host_slot, cx))
            })
            .when(self.state.command_palette.is_open, |el| {
                el.child(command_palette::render_command_palette(self, cx))
            })
            .when(self.state.checkpoint_modal.is_open, |el| {
                el.child(checkpoint_modal::render_checkpoint_modal(self, cx))
            })
    }
}

/// Shared compact pill button helper used across GPUI views.
pub fn pill_button(
    id: impl Into<gpui::ElementId>,
    label: &str,
    active: bool,
    theme: &ResolvedGpuiTheme,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .px_2()
        .py_1()
        .rounded(px(theme.layout.radius_sm))
        .bg(if active { theme.accent } else { theme.elevated })
        .border_1()
        .border_color(if active { theme.accent } else { theme.border })
        .text_xs()
        .font_weight(if active {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::NORMAL
        })
        .text_color(if active {
            theme.accent_fg
        } else {
            theme.text_secondary
        })
        .cursor_pointer()
        .hover(|s| {
            s.bg(if active {
                theme.accent_hover
            } else {
                theme.hover
            })
        })
        .on_click(on_click)
        .child(label.to_string())
}
