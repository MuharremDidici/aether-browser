//! Titlebar / Unified Island Bar view (`TitlebarView`).
//!
//! Renders native Windows caption drag & Min/Max/Close controls (`WindowControlArea`),
//! navigation cluster, active Space pill, embedded `OmniboxView`, `ExtensionStripView`,
//! quick mode toggles (`0px` Compact Mode, Workspace vs Unified strip, Split View,
//! Theme cycler, Command Palette), and optional `HorizontalStripView` in Classic mode.

use crate::state::{GpuiShellState, TabStripScope};
use crate::theme::{GpuiThemeId, ResolvedGpuiTheme};
use crate::views::extensions::render_extension_strip;
use crate::views::omnibox::render_omnibox;
use crate::views::{AetherGpuiShell, pill_button};
use aether_core::models::{AiPosture, SplitLayoutPreset};
use aether_shell_native::ChromeStyle;
use aether_shell_native::layout::{
    CLASSIC_COMPACT_TOOLBAR_HEIGHT, CLASSIC_TITLEBAR_HEIGHT, CLASSIC_TOOLBAR_HEIGHT,
    ISLAND_CAPTION_HEIGHT, ISLAND_COMPACT_CAPTION_HEIGHT, SPATIAL_CAPTION_HEIGHT,
    WINDOW_CONTROL_COMPACT_WIDTH, WINDOW_CONTROL_WIDTH,
};
use gpui::{Context, FontWeight, IntoElement, Window, WindowControlArea, div, prelude::*, px};

/// Renders `TitlebarView` / `UnifiedIslandBar` for the active [`ChromeStyle`].
pub fn render_titlebar(
    shell: &AetherGpuiShell,
    _window: &mut Window,
    cx: &mut Context<AetherGpuiShell>,
) -> impl IntoElement {
    let theme = &shell.resolved_theme;
    let state = &shell.state;
    let top_h = match state.chrome_style {
        ChromeStyle::Island => {
            if state.compact_mode {
                ISLAND_COMPACT_CAPTION_HEIGHT
            } else {
                ISLAND_CAPTION_HEIGHT
            }
        }
        ChromeStyle::Spatial => SPATIAL_CAPTION_HEIGHT,
        ChromeStyle::Classic => {
            if state.compact_mode {
                CLASSIC_TITLEBAR_HEIGHT + CLASSIC_COMPACT_TOOLBAR_HEIGHT
            } else {
                CLASSIC_TITLEBAR_HEIGHT + CLASSIC_TOOLBAR_HEIGHT
            }
        }
    };

    let active_ws = state.active_workspace();
    let ws_name = active_ws
        .map_or("Personal", |w| w.name.as_str())
        .to_string();
    let ws_color = active_ws
        .map(|w| theme.container_color(&w.color))
        .unwrap_or(theme.accent);
    let is_spatial = matches!(state.chrome_style, ChromeStyle::Spatial);
    let ctrl_w = if is_spatial || state.compact_mode {
        WINDOW_CONTROL_COMPACT_WIDTH
    } else {
        WINDOW_CONTROL_WIDTH
    };

    div()
        .id("aether-titlebar")
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .w_full()
        .h(px(top_h))
        .px_2()
        .gap_2()
        .bg(theme.surface)
        .border_b_1()
        .border_color(theme.border)
        .window_control_area(WindowControlArea::Drag)
        .child(render_left_cluster(state, theme, &ws_name, ws_color, cx))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .justify_center()
                .child(render_omnibox(shell, cx)),
        )
        .child(render_right_cluster(shell, ctrl_w, cx))
}

fn render_left_cluster(
    state: &GpuiShellState,
    theme: &ResolvedGpuiTheme,
    ws_name: &str,
    ws_color: gpui::Rgba,
    cx: &mut Context<AetherGpuiShell>,
) -> impl IntoElement {
    let strip_label = match state.tab_strip_scope {
        TabStripScope::Workspace => "Space",
        TabStripScope::Unified => "Unified",
    };

    div()
        .flex()
        .flex_row()
        .items_center()
        .gap_1()
        .flex_none()
        .child(pill_button(
            "nav-sidebar-toggle",
            if state.compact_auto_hide.sidebar_auto_hide {
                "0px"
            } else {
                "Rail"
            },
            state.compact_auto_hide.sidebar_auto_hide,
            theme,
            cx.listener(|this, _, _, cx| {
                this.state.toggle_compact_auto_hide();
                cx.notify();
            }),
        ))
        .child(pill_button(
            "nav-new-tab",
            "+ Tab",
            false,
            theme,
            cx.listener(|this, _, _, cx| {
                this.state.open_new_tab("aether://newtab");
                cx.notify();
            }),
        ))
        .child(
            div()
                .id("active-space-badge")
                .flex()
                .flex_row()
                .items_center()
                .gap_1()
                .px_2()
                .py_1()
                .rounded(px(theme.layout.radius_sm))
                .bg(theme.elevated)
                .border_1()
                .border_color(theme.border)
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.text)
                .cursor_pointer()
                .child(div().size(px(8.0)).rounded_full().bg(ws_color))
                .child(ws_name.to_string())
                .on_click(cx.listener(|this, _, _, cx| {
                    this.cycle_workspace();
                    cx.notify();
                })),
        )
        .child(pill_button(
            "strip-scope-toggle",
            strip_label,
            matches!(state.tab_strip_scope, TabStripScope::Unified),
            theme,
            cx.listener(|this, _, _, cx| {
                this.state.toggle_tab_strip_scope();
                cx.notify();
            }),
        ))
}

fn render_right_cluster(
    shell: &AetherGpuiShell,
    ctrl_w: f32,
    cx: &mut Context<AetherGpuiShell>,
) -> impl IntoElement {
    let theme = &shell.resolved_theme;
    let state = &shell.state;
    let split_active = state.split_view.enabled;
    let theme_label = match shell.theme_id {
        GpuiThemeId::Light => "Light",
        GpuiThemeId::Dark => "Dark",
        GpuiThemeId::Paper => "Paper",
        GpuiThemeId::Midnight => "Midnight",
        GpuiThemeId::Nord => "Nord",
        GpuiThemeId::RosePine => "Rose",
        GpuiThemeId::Forest => "Forest",
        GpuiThemeId::Private => "Private",
    };

    div()
        .flex()
        .flex_row()
        .items_center()
        .gap_1()
        .flex_none()
        .child(render_extension_strip(shell, cx))
        .child(pill_button(
            "chrome-style-cycle",
            match state.chrome_style {
                ChromeStyle::Island => "Island",
                ChromeStyle::Spatial => "Spatial",
                ChromeStyle::Classic => "Classic",
            },
            false,
            theme,
            cx.listener(|this, _, _, cx| {
                this.cycle_chrome_style();
                cx.notify();
            }),
        ))
        .child(pill_button(
            "split-view-toggle",
            if split_active { "Split On" } else { "Split" },
            split_active,
            theme,
            cx.listener(|this, _, _, cx| {
                this.toggle_split_view(SplitLayoutPreset::Cols2);
                cx.notify();
            }),
        ))
        .child(pill_button(
            "theme-cycle",
            theme_label,
            matches!(shell.theme_id, GpuiThemeId::Private),
            theme,
            cx.listener(|this, _, _, cx| {
                this.cycle_theme();
                cx.notify();
            }),
        ))
        .child(pill_button(
            "cmd-palette-btn",
            "Cmd",
            state.command_palette.is_open,
            theme,
            cx.listener(|this, _, _, cx| {
                this.state.command_palette.is_open = !this.state.command_palette.is_open;
                cx.notify();
            }),
        ))
        .when(!matches!(state.ai_posture, AiPosture::Pure), |el| {
            el.child(pill_button(
                "pilot-checkpoint-demo",
                "Pilot",
                state.checkpoint_modal.is_open,
                theme,
                cx.listener(|this, _, _, cx| {
                    this.open_demo_checkpoint();
                    cx.notify();
                }),
            ))
        })
        .child(render_window_controls(theme, ctrl_w, cx))
}

fn render_window_controls(
    theme: &ResolvedGpuiTheme,
    ctrl_w: f32,
    cx: &mut Context<AetherGpuiShell>,
) -> impl IntoElement {
    div()
        .flex()
        .flex_row()
        .items_center()
        .ml_1()
        .child(
            div()
                .id("win-ctrl-min")
                .w(px(ctrl_w))
                .h(px(28.0))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(theme.layout.radius_sm))
                .text_xs()
                .text_color(theme.text_secondary)
                .hover(|s| s.bg(theme.hover).text_color(theme.text))
                .window_control_area(WindowControlArea::Min)
                .on_click(cx.listener(|_, _, window, _| {
                    window.minimize_window();
                }))
                .child("—"),
        )
        .child(
            div()
                .id("win-ctrl-max")
                .w(px(ctrl_w))
                .h(px(28.0))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(theme.layout.radius_sm))
                .text_xs()
                .text_color(theme.text_secondary)
                .hover(|s| s.bg(theme.hover).text_color(theme.text))
                .window_control_area(WindowControlArea::Max)
                .on_click(cx.listener(|this, _, window, cx| {
                    window.zoom_window();
                    this.state.is_maximized = !this.state.is_maximized;
                    cx.notify();
                }))
                .child("□"),
        )
        .child(
            div()
                .id("win-ctrl-close")
                .w(px(ctrl_w))
                .h(px(28.0))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(theme.layout.radius_sm))
                .text_xs()
                .text_color(theme.text_secondary)
                .hover(|s| s.bg(theme.danger_fg).text_color(theme.accent_fg))
                .window_control_area(WindowControlArea::Close)
                .on_click(cx.listener(|_, _, _, cx| {
                    cx.quit();
                }))
                .child("×"),
        )
}
