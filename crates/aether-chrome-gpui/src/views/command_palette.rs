//! Command Palette overlay view (`CommandPaletteView`).
//!
//! Renders native GPUI overlay (no GDI cutouts), honoring `AiPosture::Pure` by omitting
//! Pilot filters and AI items when AI is disabled.

use crate::state::{CommandPaletteState, PaletteFilter};
use crate::views::{AetherGpuiShell, pill_button};
use gpui::{Context, FontWeight, IntoElement, MouseButton, div, prelude::*, px};

/// Renders the Command Palette overlay when `state.command_palette.is_open` is `true`.
pub fn render_command_palette(
    shell: &AetherGpuiShell,
    cx: &mut Context<AetherGpuiShell>,
) -> impl IntoElement {
    let theme = &shell.resolved_theme;
    let state = &shell.state;
    let palette = &state.command_palette;
    let filters = CommandPaletteState::available_filters(state.ai_posture);
    let items = palette.matching_items(state);
    let total_items = items.len();
    let selected_clamped = if total_items == 0 {
        0
    } else {
        palette.selected_index.min(total_items - 1)
    };
    let window_start = selected_clamped.saturating_sub(7);
    let visible_items: Vec<_> = items
        .into_iter()
        .enumerate()
        .skip(window_start)
        .take(8)
        .collect();

    div()
        .id("aether-command-palette-backdrop")
        .absolute()
        .inset_0()
        .flex()
        .items_start()
        .justify_center()
        .pt(px(72.0))
        .bg(theme.bg.alpha(0.65))
        .occlude()
        .on_click(cx.listener(|this, _, _, cx| {
            this.state.command_palette.is_open = false;
            cx.notify();
        }))
        .child(
            div()
                .id("aether-command-palette-card")
                .w(px(560.0))
                .max_w(px(560.0))
                .flex()
                .flex_col()
                .gap_2()
                .p_3()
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
                        .px_2()
                        .py_1()
                        .rounded(px(theme.layout.radius_md))
                        .bg(theme.input)
                        .border_1()
                        .border_color(theme.accent)
                        .child(
                            div()
                                .text_sm()
                                .text_color(if palette.query.is_empty() {
                                    theme.text_muted
                                } else {
                                    theme.text
                                })
                                .child(if palette.query.is_empty() {
                                    "Type a command, tab, or Space...".to_string()
                                } else {
                                    palette.query.clone()
                                }),
                        )
                        .child(pill_button(
                            "palette-close",
                            "Esc",
                            false,
                            theme,
                            cx.listener(|this, _, _, cx| {
                                this.state.command_palette.is_open = false;
                                cx.notify();
                            }),
                        )),
                )
                .child(div().flex().flex_row().items_center().gap_1().children(
                    filters.into_iter().map(|filter| {
                        let label = match filter {
                            PaletteFilter::All => "All",
                            PaletteFilter::Tabs => "Tabs",
                            PaletteFilter::Spaces => "Spaces",
                            PaletteFilter::Actions => "Actions",
                            PaletteFilter::Pilot => "Pilot",
                        };
                        pill_button(
                            format!("palette-filter-{label}"),
                            label,
                            palette.filter == filter,
                            theme,
                            cx.listener(move |this, _, _, cx| {
                                this.state.command_palette.filter = filter;
                                this.state.command_palette.selected_index = 0;
                                cx.notify();
                            }),
                        )
                    }),
                ))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .max_h(px(300.0))
                        .overflow_hidden()
                        .children(visible_items.into_iter().map(|(idx, item)| {
                            let item_id = item.id.clone();
                            let selected = idx == selected_clamped;
                            div()
                                .id(format!("palette-item-{idx}"))
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .px_2()
                                .py_1()
                                .rounded(px(theme.layout.radius_sm))
                                .bg(if selected { theme.hover } else { theme.surface })
                                .border_1()
                                .border_color(if selected { theme.accent } else { theme.border })
                                .cursor_pointer()
                                .hover(|s| s.bg(theme.hover))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.execute_palette_item(&item_id);
                                    cx.notify();
                                }))
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(theme.text)
                                                .child(item.title),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(theme.text_muted)
                                                .child(item.subtitle),
                                        ),
                                )
                                .when_some(item.shortcut, |el, sc| {
                                    el.child(
                                        div()
                                            .px_1()
                                            .rounded(px(4.0))
                                            .bg(theme.input)
                                            .text_xs()
                                            .text_color(theme.text_secondary)
                                            .child(sc),
                                    )
                                })
                        })),
                ),
        )
}
