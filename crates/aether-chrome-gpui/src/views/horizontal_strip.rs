//! Horizontal tab strip view (`HorizontalStripView`) for Classic and horizontal Island layouts.

use crate::state::TabStripScope;
use crate::views::AetherGpuiShell;
use gpui::{Context, FontWeight, IntoElement, div, prelude::*, px};

/// Renders the horizontal tab strip honoring `TabStripScope` (Workspace vs Unified)
/// and biometric Space redaction.
pub fn render_horizontal_strip(
    shell: &AetherGpuiShell,
    cx: &mut Context<AetherGpuiShell>,
) -> impl IntoElement {
    let theme = &shell.resolved_theme;
    let state = &shell.state;
    let is_unified = matches!(state.tab_strip_scope, TabStripScope::Unified);
    let visible_tabs: Vec<_> = state.visible_strip_tabs().into_iter().cloned().collect();

    div()
        .id("aether-horizontal-strip")
        .flex()
        .flex_row()
        .items_center()
        .w_full()
        .h(px(theme.layout.tab_height))
        .px_2()
        .gap_1()
        .bg(theme.bg)
        .border_b_1()
        .border_color(theme.border)
        .overflow_hidden()
        .children(visible_tabs.into_iter().map(|tab| {
            let tab_id = tab.id.clone();
            let is_active = state.active_tab_id.as_deref() == Some(tab.id.as_str());
            let redacted = state.locked_spaces.redact_tab(&tab);
            let container_color = theme.container_color(&tab.container_color);

            div()
                .id(format!("htab-{}", tab.id))
                .flex()
                .flex_row()
                .items_center()
                .gap_1()
                .px_2()
                .h(px((theme.layout.tab_height - 6.0).max(22.0)))
                .max_w(px(190.0))
                .min_w(px(72.0))
                .rounded(px(theme.layout.radius_sm))
                .bg(if is_active {
                    theme.elevated
                } else {
                    theme.surface
                })
                .border_1()
                .border_color(if is_active {
                    theme.border_strong
                } else {
                    theme.border
                })
                .when(is_unified, |el| {
                    el.border_b_2().border_color(container_color)
                })
                .cursor_pointer()
                .hover(|s| s.bg(theme.hover))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.state.select_tab(&tab_id);
                    cx.notify();
                }))
                .child(
                    div()
                        .size(px(8.0))
                        .rounded_full()
                        .bg(container_color)
                        .flex_none(),
                )
                .child(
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
        }))
}
