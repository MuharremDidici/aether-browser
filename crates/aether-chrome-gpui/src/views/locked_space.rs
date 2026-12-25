//! Biometric Locked Space gate view (`LockedSpaceView`).
//!
//! Redacts tab metadata and blocks WebView content when the active workspace is locked
//! (`locked_by_biometric` or `biometricLockOnBlur`).

use crate::views::{AetherGpuiShell, pill_button};
use gpui::{Context, FontWeight, IntoElement, div, prelude::*, px};

/// Renders the biometric lock overlay for a locked active workspace.
pub fn render_locked_space(
    shell: &AetherGpuiShell,
    cx: &mut Context<AetherGpuiShell>,
) -> impl IntoElement {
    let theme = &shell.resolved_theme;
    let state = &shell.state;
    let ws = state.active_workspace();
    let ws_id = ws.map_or("ws-default", |w| w.id.as_str()).to_string();
    let ws_name = ws.map_or("Space", |w| w.name.as_str()).to_string();
    let lock_on_blur = ws.is_some_and(|w| w.biometric_lock_on_blur);
    let awaiting_biometric =
        state.locked_spaces.prompt_active_workspace_id.as_deref() == Some(ws_id.as_str());

    div()
        .id("aether-locked-space-view")
        .flex()
        .flex_col()
        .flex_1()
        .h_full()
        .items_center()
        .justify_center()
        .gap_3()
        .bg(theme.bg)
        .child(
            div()
                .w(px(380.0))
                .flex()
                .flex_col()
                .items_center()
                .gap_3()
                .p_4()
                .rounded(px(theme.layout.radius_lg))
                .bg(theme.surface)
                .border_1()
                .border_color(theme.border_strong)
                .child(
                    div()
                        .text_base()
                        .font_weight(FontWeight::BOLD)
                        .text_color(theme.text)
                        .child(format!("{ws_name} Space Locked")),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.text_secondary)
                        .child(if awaiting_biometric {
                            "Awaiting OS biometric verification from the host shell."
                        } else {
                            "Titles, URLs, and previews are redacted at the shell boundary."
                        }),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(pill_button(
                            "unlock-space-btn",
                            if awaiting_biometric {
                                "Verification Pending"
                            } else {
                                "Request Biometric Unlock"
                            },
                            true,
                            theme,
                            cx.listener(move |this, _, _, cx| {
                                // Never bypass biometric authentication on click; only flag a
                                // verification request for the privileged OS host shell.
                                this.state.locked_spaces.prompt_active_workspace_id =
                                    Some(ws_id.clone());
                                cx.notify();
                            }),
                        ))
                        .child(div().text_xs().text_color(theme.text_muted).child(
                            if lock_on_blur {
                                "Lock-on-Blur: ON"
                            } else {
                                "Lock-on-Blur: OFF"
                            },
                        )),
                ),
        )
}
