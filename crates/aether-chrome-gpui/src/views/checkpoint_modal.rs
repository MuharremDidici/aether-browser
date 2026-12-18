//! Privileged HITL Tier-3 Checkpoint confirmation modal (`CheckpointModalView`).
//!
//! Renders inside the privileged outer GPUI shell (never inside untrusted page DOM)
//! and issues single-use HMAC-SHA256 [`aether_pilot::CheckpointGrant`] tokens bound to
//! `dom_node_hash` to block TOCTOU swaps.

use crate::views::{AetherGpuiShell, pill_button};
use gpui::{Context, FontWeight, IntoElement, MouseButton, div, prelude::*, px};

/// Renders the HITL Checkpoint modal when `state.checkpoint_modal.is_open` is `true`.
pub fn render_checkpoint_modal(
    shell: &AetherGpuiShell,
    cx: &mut Context<AetherGpuiShell>,
) -> impl IntoElement {
    let theme = &shell.resolved_theme;
    let modal = &shell.state.checkpoint_modal;
    let hash_preview = format!(
        "{:02x}{:02x}{:02x}{:02x}..{:02x}{:02x}",
        modal.dom_node_hash[0],
        modal.dom_node_hash[1],
        modal.dom_node_hash[2],
        modal.dom_node_hash[3],
        modal.dom_node_hash[30],
        modal.dom_node_hash[31]
    );

    div()
        .id("aether-checkpoint-backdrop")
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .bg(theme.bg.alpha(0.72))
        .occlude()
        .child(
            div()
                .id("aether-checkpoint-card")
                .w(px(460.0))
                .flex()
                .flex_col()
                .gap_3()
                .p_4()
                .rounded(px(theme.layout.radius_lg))
                .bg(theme.elevated)
                .border_1()
                .border_color(theme.warning_fg)
                .shadow_lg()
                .occlude()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::BOLD)
                                .text_color(theme.warning_fg)
                                .child("Aether Pilot — Tier-3 Checkpoint"),
                        )
                        .child(
                            div()
                                .px_2()
                                .py_1()
                                .rounded(px(4.0))
                                .bg(theme.input)
                                .text_xs()
                                .text_color(theme.text_secondary)
                                .child(format!("{:?}", modal.risk_tier)),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .p_2()
                        .rounded(px(theme.layout.radius_md))
                        .bg(theme.input)
                        .border_1()
                        .border_color(theme.border)
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.text)
                                .child(format!(
                                    "Action: {:?} on {}",
                                    modal.action_kind, modal.origin
                                )),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.text_secondary)
                                .child(modal.target_summary.clone()),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.text_muted)
                                .child(format!("TOCTOU dom_node_hash: {hash_preview}")),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_end()
                        .gap_2()
                        .child(pill_button(
                            "checkpoint-deny",
                            "Deny",
                            false,
                            theme,
                            cx.listener(|this, _, _, cx| {
                                this.state.checkpoint_modal.deny();
                                cx.notify();
                            }),
                        ))
                        .child(pill_button(
                            "checkpoint-approve",
                            "Approve (HMAC Grant)",
                            true,
                            theme,
                            cx.listener(|this, _, _, cx| {
                                this.approve_active_checkpoint();
                                cx.notify();
                            }),
                        )),
                ),
        )
}
