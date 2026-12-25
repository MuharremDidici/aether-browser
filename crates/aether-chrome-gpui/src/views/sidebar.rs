//! Vertical Spaces v2 sidebar (`VerticalSidebarView`).
//!
//! Includes:
//! - Workspace rail (unless hidden by `mod.json` `hide-workspace-rail`)
//! - Global Essentials 4-column tile grid
//! - Workspace Pinned section
//! - Nested & Live Folders (indented up to 4 levels, live feed item preview)
//! - Today ephemeral tabs
//! - Unified `3px` container color rail
//! - `0px` auto-hide compact toggle & collapse rail button

use crate::state::{GpuiTab, TabStripScope};
use crate::theme::ResolvedGpuiTheme;
use crate::views::{AetherGpuiShell, pill_button};
use aether_shell_native::layout::{VERTICAL_RAIL_COLLAPSED_WIDTH, VERTICAL_RAIL_MAX_WIDTH};
use gpui::{Context, FontWeight, IntoElement, div, prelude::*, px};

/// Renders the Spaces v2 vertical sidebar.
pub fn render_vertical_sidebar(
    shell: &AetherGpuiShell,
    cx: &mut Context<AetherGpuiShell>,
) -> impl IntoElement {
    let theme = &shell.resolved_theme;
    let state = &shell.state;
    let rail_w = if state.vertical_collapsed {
        VERTICAL_RAIL_COLLAPSED_WIDTH
    } else {
        theme.layout.sidebar_width.clamp(180.0, VERTICAL_RAIL_MAX_WIDTH)
    };
    let is_unified = matches!(state.tab_strip_scope, TabStripScope::Unified);

    let essentials: Vec<GpuiTab> = state.essentials_tabs().into_iter().cloned().collect();
    let pinned: Vec<GpuiTab> = state.pinned_tabs().into_iter().cloned().collect();
    let today: Vec<GpuiTab> = state.today_tabs().into_iter().cloned().collect();
    let folders: Vec<_> = state
        .visible_folders_with_depth()
        .into_iter()
        .map(|(f, d)| (f.clone(), d))
        .collect();

    div()
        .id("aether-vertical-sidebar")
        .flex()
        .flex_col()
        .h_full()
        .w(px(rail_w))
        .flex_none()
        .p_2()
        .gap_2()
        .bg(theme.surface)
        .border_r_1()
        .border_color(theme.border)
        .overflow_hidden()
        .when(!theme.layout.hide_workspace_rail, |el| {
            el.child(render_workspace_rail(shell, cx))
        })
        .when(!essentials.is_empty() && !state.vertical_collapsed, |el| {
            el.child(render_essentials_grid(
                &essentials,
                state.active_tab_id.as_deref(),
                theme,
                cx,
            ))
        })
        .when(!pinned.is_empty(), |el| {
            el.child(render_tab_section(
                "Workspace Pinned",
                &pinned,
                is_unified,
                shell,
                cx,
            ))
        })
        .when(!folders.is_empty() && !state.vertical_collapsed, |el| {
            el.child(render_folders_section(&folders, shell, cx))
        })
        .child(render_tab_section("Today", &today, is_unified, shell, cx))
        .child(
            div()
                .mt_auto()
                .pt_2()
                .border_t_1()
                .border_color(theme.border)
                .flex()
                .flex_row()
                .items_center()
                .when(state.vertical_collapsed, |el| el.justify_center())
                .when(!state.vertical_collapsed, |el| el.justify_between())
                .gap_1()
                .when(!state.vertical_collapsed, |el| {
                    el.child(pill_button(
                        "sidebar-0px-toggle",
                        "0px Hide (Alt+S)",
                        state.compact_auto_hide.sidebar_auto_hide,
                        theme,
                        cx.listener(|this, _, _, cx| {
                            this.state.toggle_compact_auto_hide();
                            cx.notify();
                        }),
                    ))
                })
                .child(pill_button(
                    "sidebar-collapse-toggle",
                    if state.vertical_collapsed { ">" } else { "<" },
                    state.vertical_collapsed,
                    theme,
                    cx.listener(|this, _, _, cx| {
                        this.state.vertical_collapsed = !this.state.vertical_collapsed;
                        cx.notify();
                    }),
                )),
        )
}

fn render_workspace_rail(
    shell: &AetherGpuiShell,
    cx: &mut Context<AetherGpuiShell>,
) -> impl IntoElement {
    let theme = &shell.resolved_theme;
    let state = &shell.state;
    let workspaces = state.workspaces.clone();

    div()
        .flex()
        .flex_row()
        .flex_wrap()
        .gap_1()
        .pb_1()
        .border_b_1()
        .border_color(theme.border)
        .children(workspaces.into_iter().map(|ws| {
            let ws_id = ws.id.clone();
            let active = state.active_workspace_id == ws.id;
            let locked = state.locked_spaces.is_locked(&ws.id);
            let color = theme.container_color(&ws.color);
            let label = if locked {
                format!("{} (Lock)", ws.name)
            } else {
                ws.name.clone()
            };

            div()
                .id(format!("ws-pill-{}", ws.id))
                .flex()
                .flex_row()
                .items_center()
                .gap_1()
                .px_2()
                .py_1()
                .rounded(px(theme.layout.radius_sm))
                .bg(if active { theme.elevated } else { theme.input })
                .border_1()
                .border_color(if active { color } else { theme.border })
                .cursor_pointer()
                .hover(|s| s.bg(theme.hover))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.state.select_workspace(&ws_id);
                    cx.notify();
                }))
                .child(div().size(px(7.0)).rounded_full().bg(color))
                .when(!state.vertical_collapsed, |el| {
                    el.child(
                        div()
                            .text_xs()
                            .font_weight(if active {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(if active {
                                theme.text
                            } else {
                                theme.text_secondary
                            })
                            .child(label),
                    )
                })
        }))
}

fn render_essentials_grid(
    essentials: &[GpuiTab],
    active_tab_id: Option<&str>,
    theme: &ResolvedGpuiTheme,
    cx: &mut Context<AetherGpuiShell>,
) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.text_muted)
                .child("ESSENTIALS"),
        )
        .child(
            div()
                .grid()
                .grid_cols(4)
                .gap_1()
                .children(essentials.iter().map(|tab| {
                    let tab_id = tab.id.clone();
                    let active = active_tab_id == Some(tab.id.as_str());
                    let color = theme.container_color(&tab.container_color);
                    div()
                        .id(format!("ess-{}", tab.id))
                        .h(px(36.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(theme.layout.radius_sm))
                        .bg(if active { theme.elevated } else { theme.input })
                        .border_1()
                        .border_color(if active { color } else { theme.border })
                        .cursor_pointer()
                        .hover(|s| s.bg(theme.hover))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.state.select_tab(&tab_id);
                            cx.notify();
                        }))
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::BOLD)
                                .text_color(color)
                                .child(tab.favicon_label.clone()),
                        )
                })),
        )
}

fn render_folders_section(
    folders: &[(crate::state::GpuiTabFolder, usize)],
    shell: &AetherGpuiShell,
    cx: &mut Context<AetherGpuiShell>,
) -> impl IntoElement {
    let theme = &shell.resolved_theme;
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.text_muted)
                .child("FOLDERS & LIVE FEEDS"),
        )
        .children(folders.iter().map(|(folder, depth)| {
            let folder_id = folder.id.clone();
            let indent_px = (*depth as f32) * 12.0;
            let badge = if folder.is_live { "LIVE" } else { "DIR" };
            let live_count = folder.live_items.len();

            div()
                .id(format!("folder-{}", folder.id))
                .flex()
                .flex_col()
                .pl(px(indent_px))
                .gap_1()
                .child(
                    div()
                        .id(format!("folder-toggle-{}", folder.id))
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .px_2()
                        .py_1()
                        .rounded(px(theme.layout.radius_sm))
                        .bg(theme.input)
                        .border_1()
                        .border_color(theme.border)
                        .cursor_pointer()
                        .hover(|s| s.bg(theme.hover))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(f) =
                                this.state.folders.iter_mut().find(|f| f.id == folder_id)
                            {
                                f.collapsed = !f.collapsed;
                            }
                            cx.notify();
                        }))
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.text_secondary)
                                .truncate()
                                .child(format!(
                                    "{} {}",
                                    if folder.collapsed { "+" } else { "-" },
                                    folder.name
                                )),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(if folder.is_live {
                                    theme.success_fg
                                } else {
                                    theme.text_muted
                                })
                                .child(if folder.is_live {
                                    format!("{badge} {live_count}")
                                } else {
                                    badge.to_string()
                                }),
                        ),
                )
                .when(!folder.collapsed && !folder.live_items.is_empty(), |el| {
                    el.children(folder.live_items.iter().map(|item| {
                        let item_url = item.url.clone();
                        div()
                            .id(format!("live-item-{}", item.id))
                            .ml_3()
                            .px_2()
                            .py_1()
                            .rounded(px(theme.layout.radius_sm))
                            .text_xs()
                            .text_color(theme.text_secondary)
                            .cursor_pointer()
                            .hover(|s| s.bg(theme.hover).text_color(theme.text))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.state.open_new_tab(&item_url);
                                cx.notify();
                            }))
                            .child(item.title.clone())
                    }))
                })
        }))
}

fn render_tab_section(
    heading: &str,
    tabs: &[GpuiTab],
    is_unified: bool,
    shell: &AetherGpuiShell,
    cx: &mut Context<AetherGpuiShell>,
) -> impl IntoElement {
    let theme = &shell.resolved_theme;
    let state = &shell.state;

    div()
        .flex()
        .flex_col()
        .gap_1()
        .when(!state.vertical_collapsed, |el| {
            el.child(
                div()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.text_muted)
                    .child(heading.to_uppercase()),
            )
        })
        .children(tabs.iter().map(|tab| {
            let tab_id = tab.id.clone();
            let is_active = state.active_tab_id.as_deref() == Some(tab.id.as_str());
            let redacted = state.locked_spaces.redact_tab(tab);
            let container_color = theme.container_color(&tab.container_color);

            div()
                .id(format!("vtab-{}", tab.id))
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .h(px(theme.layout.tab_height - 4.0))
                .px_2()
                .rounded(px(theme.layout.radius_sm))
                .bg(if is_active {
                    theme.elevated
                } else {
                    theme.input
                })
                .border_1()
                .border_color(if is_active {
                    theme.border_strong
                } else {
                    theme.border
                })
                .cursor_pointer()
                .hover(|s| s.bg(theme.hover))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.state.select_tab(&tab_id);
                    cx.notify();
                }))
                .child(
                    // Unified 3px container color rail (always rendered cleanly for container identity)
                    div()
                        .w(px(if is_unified || is_active { 3.0 } else { 2.0 }))
                        .h(px(18.0))
                        .rounded_full()
                        .bg(container_color)
                        .flex_none(),
                )
                .when(!state.vertical_collapsed, |el| {
                    el.child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .font_weight(if is_active {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(if is_active {
                                theme.text
                            } else {
                                theme.text_secondary
                            })
                            .child(redacted.title),
                    )
                })
        }))
}
