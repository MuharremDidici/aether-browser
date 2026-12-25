//! Split View & WebView host slot container (`SplitViewContainer`).
//!
//! Renders either the single-pane `WebViewHostSlot` viewport or a 2–4 pane cross-workspace
//! split grid computed via [`aether_shell_native::compute_split_bounds_n`] without any
//! Win32 `SetWindowRgn` GDI cutouts.

use crate::state::{WebViewHostSlot, WebViewPaneSlot};
use crate::theme::ResolvedGpuiTheme;
use crate::views::{AetherGpuiShell, pill_button};
use aether_core::models::SplitLayoutPreset;
use gpui::{Context, FontWeight, IntoElement, div, prelude::*, px};

/// Renders the `SplitViewContainer` and displays live `WebViewHostSlot` docking geometry.
pub fn render_split_view_container(
    shell: &AetherGpuiShell,
    host_slot: &WebViewHostSlot,
    cx: &mut Context<AetherGpuiShell>,
) -> impl IntoElement {
    let theme = &shell.resolved_theme;
    let state = &shell.state;

    if !state.split_view.enabled {
        let pane = host_slot.split_panes.first().cloned();
        let active_tab = state.active_tab();
        let active_ws = state.active_workspace();
        let tab_title = active_tab
            .map(|t| state.locked_spaces.redact_tab(t).title)
            .unwrap_or_else(|| "New Tab".to_string());
        let tab_url = active_tab
            .map(|t| state.locked_spaces.redact_tab(t).url)
            .unwrap_or_else(|| "aether://newtab".to_string());
        let ws_name = active_ws
            .map_or("Personal", |w| w.name.as_str())
            .to_string();
        let ws_color = active_ws
            .map(|w| theme.container_color(&w.color))
            .unwrap_or(theme.accent);
        let rect = pane
            .as_ref()
            .map(|p| p.rect)
            .unwrap_or(host_slot.primary_rect);

        return div()
            .id("aether-single-webview-slot")
            .flex()
            .flex_col()
            .flex_1()
            .h_full()
            .min_w_0()
            .p_3()
            .gap_3()
            .bg(theme.bg)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .px_3()
                    .py_2()
                    .rounded(px(theme.layout.radius_md))
                    .bg(theme.surface)
                    .border_1()
                    .border_color(theme.border)
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(div().size(px(10.0)).rounded_full().bg(ws_color))
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text)
                                    .child(tab_title),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.text_muted)
                                    .child(format!("Space: {ws_name} | {tab_url}")),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1()
                            .child(pill_button(
                                "slot-open-glance",
                                "Glance Peek",
                                state.glance.is_open,
                                theme,
                                cx.listener(|this, _, _, cx| {
                                    let src = this
                                        .state
                                        .active_tab_id
                                        .clone()
                                        .unwrap_or_else(|| "tab-1".into());
                                    this.state.glance.open(src, "https://docs.rs/gpui");
                                    cx.notify();
                                }),
                            ))
                            .child(pill_button(
                                "slot-open-split-4",
                                "2x2 Split",
                                false,
                                theme,
                                cx.listener(|this, _, _, cx| {
                                    this.toggle_split_view(SplitLayoutPreset::Grid4);
                                    cx.notify();
                                }),
                            )),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .rounded(px(theme.layout.radius_lg))
                    .bg(theme.surface)
                    .border_1()
                    .border_color(theme.border_strong)
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.text)
                            .child("WebViewHostSlot (DX11 Native Surface)"),
                    )
                    .child(div().text_xs().text_color(theme.text_secondary).child(
                        format!(
                            "Rect: x={} y={} w={} h={} @ {:.2}x | GDI Cutouts: {} | Container: {}",
                            rect.x,
                            rect.y,
                            rect.width,
                            rect.height,
                            rect.scale_factor,
                            host_slot.uses_gdi_cutouts,
                            host_slot.container_id.as_str(),
                        ),
                    )),
            )
            .into_any_element();
    }

    let panes = host_slot.split_panes.clone();
    let active_layout = state.split_view.layout;
    let restricted = state
        .split_view
        .contains_restricted_workspace(&state.workspaces);

    div()
        .id("aether-split-container")
        .flex()
        .flex_col()
        .flex_1()
        .h_full()
        .min_w_0()
        .p_2()
        .gap_2()
        .bg(theme.bg)
        .child(render_split_toolbar(active_layout, restricted, theme, cx))
        .child(render_split_panes_grid(active_layout, &panes, shell, cx))
        .into_any_element()
}

fn render_split_toolbar(
    active_layout: SplitLayoutPreset,
    restricted: bool,
    theme: &ResolvedGpuiTheme,
    cx: &mut Context<AetherGpuiShell>,
) -> impl IntoElement {
    let presets = [
        ("2-Col", SplitLayoutPreset::Cols2),
        ("2-Row", SplitLayoutPreset::Rows2),
        ("3-Col", SplitLayoutPreset::Cols3),
        ("1+2", SplitLayoutPreset::MainLeft3),
        ("2x2", SplitLayoutPreset::Grid4),
    ];

    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .px_2()
        .py_1()
        .rounded(px(theme.layout.radius_md))
        .bg(theme.surface)
        .border_1()
        .border_color(theme.border)
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_1()
                .children(presets.into_iter().map(|(label, preset)| {
                    pill_button(
                        format!("split-preset-{label}"),
                        label,
                        active_layout == preset,
                        theme,
                        cx.listener(move |this, _, _, cx| {
                            this.set_split_layout(preset);
                            cx.notify();
                        }),
                    )
                })),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .when(restricted, |el| {
                    el.child(
                        div()
                            .text_xs()
                            .text_color(theme.warning_fg)
                            .child("AI Cloud Synth Locked (Private/Strict Pane)"),
                    )
                })
                .child(pill_button(
                    "split-exit",
                    "Exit Split",
                    false,
                    theme,
                    cx.listener(|this, _, _, cx| {
                        this.state.split_view.enabled = false;
                        cx.notify();
                    }),
                )),
        )
}

fn render_split_panes_grid(
    layout: SplitLayoutPreset,
    panes: &[WebViewPaneSlot],
    shell: &AetherGpuiShell,
    cx: &mut Context<AetherGpuiShell>,
) -> impl IntoElement {
    if matches!(layout, SplitLayoutPreset::MainLeft3) && panes.len() == 3 {
        return div()
            .flex_1()
            .flex()
            .flex_row()
            .gap_2()
            .min_w_0()
            .min_h_0()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .flex()
                    .child(render_single_pane_card(&panes[0], shell, cx)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .flex()
                            .child(render_single_pane_card(&panes[1], shell, cx)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .flex()
                            .child(render_single_pane_card(&panes[2], shell, cx)),
                    ),
            )
            .into_any_element();
    }

    if matches!(layout, SplitLayoutPreset::MainTop3) && panes.len() == 3 {
        return div()
            .flex_1()
            .flex()
            .flex_col()
            .gap_2()
            .min_w_0()
            .min_h_0()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .flex()
                    .child(render_single_pane_card(&panes[0], shell, cx)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .flex()
                    .flex_row()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .flex()
                            .child(render_single_pane_card(&panes[1], shell, cx)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .flex()
                            .child(render_single_pane_card(&panes[2], shell, cx)),
                    ),
            )
            .into_any_element();
    }

    let cols = match layout {
        SplitLayoutPreset::Cols2 | SplitLayoutPreset::MainLeft3 | SplitLayoutPreset::Grid4 => 2,
        SplitLayoutPreset::Cols3 => 3,
        SplitLayoutPreset::Rows2 | SplitLayoutPreset::Rows3 | SplitLayoutPreset::MainTop3 => 1,
    };

    let mut grid = div().flex_1().grid().grid_cols(cols).gap_2();
    for pane in panes {
        grid = grid.child(render_single_pane_card(pane, shell, cx));
    }
    grid.into_any_element()
}

fn render_single_pane_card(
    pane: &WebViewPaneSlot,
    shell: &AetherGpuiShell,
    cx: &mut Context<AetherGpuiShell>,
) -> impl IntoElement {
    let theme = &shell.resolved_theme;
    let state = &shell.state;
    let pane_idx = pane.pane_index;
    let tab_title = pane
        .tab_id
        .as_ref()
        .and_then(|id| state.tabs.iter().find(|t| &t.id == id))
        .map(|t| state.locked_spaces.redact_tab(t).title)
        .unwrap_or_else(|| format!("Pane {}", pane_idx + 1));
    let ws_name = pane
        .workspace_id
        .as_ref()
        .and_then(|id| state.workspaces.iter().find(|w| &w.id == id))
        .map(|w| w.name.clone())
        .unwrap_or_else(|| "Active Space".into());
    let border_col = if pane.is_active {
        theme.accent
    } else {
        theme.border
    };

    div()
        .id(format!("split-pane-{}", pane.pane_index))
        .size_full()
        .min_w_0()
        .min_h_0()
        .flex()
        .flex_col()
        .justify_between()
        .p_3()
        .rounded(px(theme.layout.radius_md))
        .bg(theme.surface)
        .border_1()
        .border_color(border_col)
        .cursor_pointer()
        .on_click(cx.listener(move |this, _, _, cx| {
            this.state.split_view.active_pane_index = pane_idx;
            cx.notify();
        }))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.text)
                        .child(tab_title),
                )
                .child(div().text_xs().text_color(theme.text_muted).child(ws_name)),
        )
        .child(
            div()
                .text_xs()
                .text_color(theme.text_secondary)
                .child(format!(
                    "Slot #{}: ({}, {}) {}x{}",
                    pane.pane_index + 1,
                    pane.rect.x,
                    pane.rect.y,
                    pane.rect.width,
                    pane.rect.height
                )),
        )
}
