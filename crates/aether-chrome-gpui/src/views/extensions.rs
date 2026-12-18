//! Extension toolbar strip (`ExtensionStripView`).
//!
//! Renders pinned MV2/MV3 extension icons and blocked/status badges, respecting
//! `mod.json` `hide-extensions-strip` token overrides.

use crate::views::AetherGpuiShell;
use gpui::{Context, FontWeight, IntoElement, div, prelude::*, px};

/// Renders pinned extensions in the outer GPUI toolbar.
pub fn render_extension_strip(
    shell: &AetherGpuiShell,
    cx: &mut Context<AetherGpuiShell>,
) -> impl IntoElement {
    let theme = &shell.resolved_theme;
    if theme.layout.hide_extensions_strip {
        return div().into_any_element();
    }

    let pinned: Vec<_> = shell
        .state
        .extensions
        .iter()
        .filter(|e| e.pinned_to_toolbar)
        .cloned()
        .collect();

    div()
        .id("aether-extension-strip")
        .flex()
        .flex_row()
        .items_center()
        .gap_1()
        .children(pinned.into_iter().map(|ext| {
            let ext_id = ext.id.clone();
            let badge = ext.badge_text.clone();
            let enabled = ext.enabled;
            div()
                .id(format!("ext-btn-{}", ext.id))
                .flex()
                .flex_row()
                .items_center()
                .gap_1()
                .px_1()
                .h(px(22.0))
                .rounded(px(theme.layout.radius_sm))
                .bg(if enabled { theme.elevated } else { theme.input })
                .border_1()
                .border_color(if enabled {
                    theme.border_strong
                } else {
                    theme.border
                })
                .cursor_pointer()
                .hover(|s| s.bg(theme.hover))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.toggle_extension_enabled(&ext_id);
                    cx.notify();
                }))
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::BOLD)
                        .text_color(if enabled {
                            theme.accent
                        } else {
                            theme.text_muted
                        })
                        .child(ext.icon_text),
                )
                .when_some(badge, |el, txt| {
                    el.child(div().text_xs().text_color(theme.text_secondary).child(txt))
                })
        }))
        .into_any_element()
}
