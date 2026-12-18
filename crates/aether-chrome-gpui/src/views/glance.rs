//! Glance / Peek ephemeral overlay bar (`GlanceBarView`).
//!
//! Supports `0ms` expand-to-tab handoff and Open-in-Split actions.

use crate::state::WebViewHostSlot;
use crate::views::{AetherGpuiShell, pill_button};
use gpui::{Context, FontWeight, IntoElement, MouseButton, div, prelude::*, px};

/// Renders the Glance peek overlay when `state.glance.is_open` is `true`.
pub fn render_glance_bar(
    shell: &AetherGpuiShell,
    host_slot: &WebViewHostSlot,
    cx: &mut Context<AetherGpuiShell>,
) -> impl IntoElement {
    let theme = &shell.resolved_theme;
    let glance = &shell.state.glance;
    let rect = host_slot.glance_rect.unwrap_or(host_slot.primary_rect);

    div()
        .id("aether-glance-backdrop")
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .bg(theme.bg.alpha(0.55))
        .occlude()
        .on_click(cx.listener(|this, _, _, cx| {
            this.state.glance.close();
            cx.notify();
        }))
        .child(
            div()
                .id("aether-glance-card")
                .w(px(680.0))
                .h(px(420.0))
                .flex()
                .flex_col()
                .rounded(px(theme.layout.radius_lg))
                .bg(theme.elevated)
                .border_1()
                .border_color(theme.border_strong)
                .shadow_lg()
                .occlude()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .px_3()
                        .py_2()
                        .border_b_1()
                        .border_color(theme.border)
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .px_1()
                                        .rounded(px(4.0))
                                        .bg(theme.accent)
                                        .text_xs()
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(theme.accent_fg)
                                        .child("GLANCE"),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(theme.text)
                                        .child(glance.url.clone()),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap_1()
                                .child(pill_button(
                                    "glance-expand",
                                    "Expand to Tab",
                                    true,
                                    theme,
                                    cx.listener(|this, _, _, cx| {
                                        this.state.expand_glance_to_tab();
                                        cx.notify();
                                    }),
                                ))
                                .child(pill_button(
                                    "glance-split",
                                    "Open in Split",
                                    false,
                                    theme,
                                    cx.listener(|this, _, _, cx| {
                                        this.state.open_glance_in_split();
                                        cx.notify();
                                    }),
                                ))
                                .child(pill_button(
                                    "glance-close",
                                    "Close",
                                    false,
                                    theme,
                                    cx.listener(|this, _, _, cx| {
                                        this.state.glance.close();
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
                        .gap_1()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.text)
                                .child(glance.title.clone()),
                        )
                        .child(div().text_xs().text_color(theme.text_muted).child(format!(
                            "Glance WebViewHostSlot: ({}, {}) {}x{}",
                            rect.x, rect.y, rect.width, rect.height
                        ))),
                ),
        )
}
