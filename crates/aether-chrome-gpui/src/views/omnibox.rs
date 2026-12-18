//! Interactive Omnibox view (`OmniboxView`) with URL/Search classification and status pills.

use crate::state::OmniboxInputKind;
use crate::views::AetherGpuiShell;
use aether_core::models::AiPosture;
use gpui::{Context, FontWeight, IntoElement, MouseButton, div, prelude::*, px};

/// Renders the Omnibox capsule with classification pill, security lock, Shield counter,
/// Tunnel route pill, and (when non-Pure) AI posture pill.
pub fn render_omnibox(
    shell: &AetherGpuiShell,
    cx: &mut Context<AetherGpuiShell>,
) -> impl IntoElement {
    let theme = &shell.resolved_theme;
    let state = &shell.state;
    let omnibox = &state.omnibox;
    let classification = omnibox.current_classification();

    let kind_color = match classification.kind {
        OmniboxInputKind::Url => theme.accent,
        OmniboxInputKind::InternalPage => theme.info_fg,
        OmniboxInputKind::LocalhostOrIp => theme.warning_fg,
        OmniboxInputKind::Bang => theme.success_fg,
        OmniboxInputKind::Search | OmniboxInputKind::Empty => theme.text_muted,
    };

    let display_text = if omnibox.focused {
        if omnibox.input.is_empty() {
            "|".to_string()
        } else {
            format!("{}|", omnibox.input)
        }
    } else if omnibox.input.is_empty() {
        "Search or enter address (Ctrl+L)".to_string()
    } else {
        omnibox.input.clone()
    };

    let route_badge = match omnibox.route_mode.to_ascii_lowercase().as_str() {
        "tor" => "Tor",
        "dpi-ech" | "dpiech" => "DPI+ECH",
        "doh3" => "DoH3",
        "wireguard" => "WG",
        _ => "Direct",
    };

    div()
        .id("aether-omnibox")
        .relative()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .w_full()
        .max_w(px(560.0))
        .h(px(26.0))
        .px_2()
        .gap_2()
        .rounded(px(theme.layout.radius_md))
        .bg(theme.input)
        .border_1()
        .border_color(if omnibox.focused {
            theme.accent
        } else {
            theme.border_strong
        })
        .cursor_pointer()
        .occlude()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(cx.listener(|this, _, window, cx| {
            this.state.omnibox.focused = true;
            this.state.command_palette.is_open = false;
            window.focus(&this.focus_handle, cx);
            cx.notify();
        }))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .px_1()
                        .rounded(px(4.0))
                        .bg(theme.elevated)
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(kind_color)
                        .child(classification.pill_label),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(if omnibox.is_https {
                            theme.success_fg
                        } else {
                            theme.text_muted
                        })
                        .child(if omnibox.is_https { "HTTPS" } else { "HTTP" }),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .text_color(if omnibox.input.is_empty() && !omnibox.focused {
                            theme.text_muted
                        } else {
                            theme.text
                        })
                        .child(display_text),
                ),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_1()
                .flex_none()
                .child(
                    div()
                        .id("omnibox-shield-pill")
                        .px_1()
                        .rounded(px(4.0))
                        .bg(theme.elevated)
                        .text_xs()
                        .text_color(if omnibox.shield_enabled {
                            theme.success_fg
                        } else {
                            theme.text_muted
                        })
                        .cursor_pointer()
                        .hover(|s| s.bg(theme.hover))
                        .occlude()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(|this, _, _, cx| {
                            cx.stop_propagation();
                            this.toggle_shield();
                            cx.notify();
                        }))
                        .child(if omnibox.shield_enabled {
                            format!("Shield {}", omnibox.shield_blocked_count)
                        } else {
                            "Shield Off".to_string()
                        }),
                )
                .child(
                    div()
                        .id("omnibox-route-pill")
                        .px_1()
                        .rounded(px(4.0))
                        .bg(theme.elevated)
                        .text_xs()
                        .text_color(theme.text_secondary)
                        .cursor_pointer()
                        .hover(|s| s.bg(theme.hover))
                        .occlude()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(|this, _, _, cx| {
                            cx.stop_propagation();
                            this.cycle_route_mode();
                            cx.notify();
                        }))
                        .child(route_badge),
                )
                .when(!matches!(state.ai_posture, AiPosture::Pure), |el| {
                    el.child(
                        div()
                            .id("omnibox-ai-pill")
                            .px_1()
                            .rounded(px(4.0))
                            .bg(theme.elevated)
                            .text_xs()
                            .text_color(theme.info_fg)
                            .cursor_pointer()
                            .hover(|s| s.bg(theme.hover))
                            .occlude()
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                this.toggle_ai_assist_pilot();
                                cx.notify();
                            }))
                            .child(match state.ai_posture {
                                AiPosture::Pure => "",
                                AiPosture::Assist => "Assist",
                                AiPosture::Pilot => "Pilot",
                            }),
                    )
                }),
        )
}
