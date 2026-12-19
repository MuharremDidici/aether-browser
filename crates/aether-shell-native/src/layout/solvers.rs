//! Per-style chrome bar, tab strip, split divider, and RTL mirroring solvers.

use super::{
    InteractiveKind, InteractiveRegion, ShellLayout, ShellRect, WindowControlRects,
    HORIZONTAL_TAB_HEIGHT, MAX_HORIZONTAL_TAB_WIDTH, MIN_HORIZONTAL_TAB_WIDTH, OMNIBOX_MAX_WIDTH,
    OMNIBOX_MIN_WIDTH, PINNED_TAB_WIDTH, SPLIT_DIVIDER_WIDTH, VERTICAL_TAB_HEIGHT,
    VIRTUAL_SCROLL_THRESHOLD, WINDOW_CONTROL_COMPACT_WIDTH, WINDOW_CONTROL_WIDTH,
};
use aether_core::layout::compute_split_bounds;
use aether_core::models::ChromeLayoutInsets;
use std::ops::Range;

pub(super) fn compute_window_controls(
    vw: f32,
    caption_h: f32,
    compact_pill: bool,
    exclusions: &mut Vec<InteractiveRegion>,
) -> WindowControlRects {
    if vw <= 0.0 || caption_h <= 0.0 {
        return WindowControlRects::default();
    }
    let desired_w = if compact_pill {
        WINDOW_CONTROL_COMPACT_WIDTH
    } else {
        WINDOW_CONTROL_WIDTH
    };
    let ctrl_w = desired_w.min(vw / 3.0);
    let ctrl_h = caption_h;
    let ctrl_y = 0.0;

    let close = ShellRect::new((vw - ctrl_w).max(0.0), ctrl_y, ctrl_w, ctrl_h);
    let maximize = ShellRect::new((vw - 2.0 * ctrl_w).max(0.0), ctrl_y, ctrl_w, ctrl_h);
    let minimize = ShellRect::new((vw - 3.0 * ctrl_w).max(0.0), ctrl_y, ctrl_w, ctrl_h);

    for (kind, rect) in [
        (InteractiveKind::MinimizeButton, minimize),
        (InteractiveKind::MaximizeButton, maximize),
        (InteractiveKind::CloseButton, close),
    ] {
        if !rect.is_empty() {
            exclusions.push(InteractiveRegion { kind, rect });
        }
    }

    WindowControlRects {
        minimize,
        maximize,
        close,
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn solve_island_caption(
    vw: f32,
    caption_h: f32,
    controls_left: f32,
    vertical_tabs: bool,
    total_tab_count: usize,
    pinned_count: usize,
    omnibox_rect: &mut ShellRect,
    tab_strip_rect: &mut ShellRect,
    tab_rects: &mut Vec<ShellRect>,
    visible_tab_range: &mut Range<usize>,
    is_tab_strip_scrollable: &mut bool,
    new_tab_button_rect: &mut Option<ShellRect>,
    exclusions: &mut Vec<InteractiveRegion>,
) {
    let pad = 8.0_f32;
    let gap = 6.0_f32;
    let item_h = (caption_h - 12.0).clamp(24.0, 34.0);
    let item_y = ((caption_h - item_h) * 0.5).max(0.0);

    let mut left_cursor = pad;
    let nav_w = if vw < 680.0 { 64.0 } else { 88.0 };
    if left_cursor + nav_w <= controls_left {
        let nav_rect = ShellRect::new(left_cursor, item_y, nav_w, item_h);
        exclusions.push(InteractiveRegion {
            kind: InteractiveKind::NavigationCluster,
            rect: nav_rect,
        });
        left_cursor = nav_rect.right() + gap;
    }

    let ws_w = if vw < 680.0 { 36.0 } else { 76.0 };
    if left_cursor + ws_w <= controls_left - 40.0 {
        let ws_rect = ShellRect::new(left_cursor, item_y, ws_w, item_h);
        exclusions.push(InteractiveRegion {
            kind: InteractiveKind::WorkspaceBadge,
            rect: ws_rect,
        });
        left_cursor = ws_rect.right() + gap;
    }

    let action_w = if vw >= 1080.0 {
        112.0
    } else if vw >= 720.0 {
        64.0
    } else {
        34.0
    };
    let mut right_cursor = (controls_left - gap).max(left_cursor);
    if right_cursor - action_w >= left_cursor + 80.0 {
        let action_rect = ShellRect::new(right_cursor - action_w, item_y, action_w, item_h);
        exclusions.push(InteractiveRegion {
            kind: InteractiveKind::ActionPill,
            rect: action_rect,
        });
        right_cursor = (action_rect.x - gap).max(left_cursor);
    }

    let avail = (right_cursor - left_cursor).max(0.0);
    if avail <= 0.0 {
        return;
    }

    if vertical_tabs {
        let omni_w = avail.min(OMNIBOX_MAX_WIDTH);
        let omni_x = left_cursor + ((avail - omni_w) * 0.5).max(0.0);
        *omnibox_rect = ShellRect::new(omni_x, item_y, omni_w, item_h);
        exclusions.push(InteractiveRegion {
            kind: InteractiveKind::Omnibox,
            rect: *omnibox_rect,
        });
        return;
    }

    let omni_w = if avail >= OMNIBOX_MIN_WIDTH + 120.0 {
        ((avail * 0.36).clamp(OMNIBOX_MIN_WIDTH, OMNIBOX_MAX_WIDTH)).min(avail - 120.0)
    } else if avail >= 200.0 {
        (avail * 0.45).max(110.0)
    } else {
        avail
    };
    *omnibox_rect = ShellRect::new(left_cursor, item_y, omni_w, item_h);
    if !omnibox_rect.is_empty() {
        exclusions.push(InteractiveRegion {
            kind: InteractiveKind::Omnibox,
            rect: *omnibox_rect,
        });
    }

    let strip_x = omnibox_rect.right() + gap;
    let strip_w = (right_cursor - strip_x).max(0.0);
    if strip_w >= 32.0 {
        let strip_h = HORIZONTAL_TAB_HEIGHT.min(caption_h);
        let strip_y = ((caption_h - strip_h) * 0.5).max(0.0);
        *tab_strip_rect = ShellRect::new(strip_x, strip_y, strip_w, strip_h);
        layout_horizontal_tabs(
            *tab_strip_rect,
            total_tab_count,
            pinned_count,
            tab_rects,
            visible_tab_range,
            is_tab_strip_scrollable,
            new_tab_button_rect,
            exclusions,
        );
    }
}

pub(super) fn solve_spatial_caption(
    vw: f32,
    caption_h: f32,
    controls_left: f32,
    omnibox_rect: &mut ShellRect,
    exclusions: &mut Vec<InteractiveRegion>,
) {
    let pad = 10.0_f32;
    let gap = 6.0_f32;
    let item_h = (caption_h - 8.0).clamp(20.0, 26.0);
    let item_y = ((caption_h - item_h) * 0.5).max(0.0);

    let mut left_cursor = pad;
    let ws_w = if vw < 640.0 { 44.0 } else { 88.0 };
    if left_cursor + ws_w <= controls_left - 40.0 {
        let ws_rect = ShellRect::new(left_cursor, item_y, ws_w, item_h);
        exclusions.push(InteractiveRegion {
            kind: InteractiveKind::WorkspaceBadge,
            rect: ws_rect,
        });
        left_cursor = ws_rect.right() + gap;
    }

    let action_w = if vw >= 800.0 { 88.0 } else { 32.0 };
    let mut right_cursor = (controls_left - gap).max(left_cursor);
    if right_cursor - action_w >= left_cursor + 80.0 {
        let action_rect = ShellRect::new(right_cursor - action_w, item_y, action_w, item_h);
        exclusions.push(InteractiveRegion {
            kind: InteractiveKind::ActionPill,
            rect: action_rect,
        });
        right_cursor = (action_rect.x - gap).max(left_cursor);
    }

    let avail = (right_cursor - left_cursor).max(0.0);
    if avail > 0.0 {
        let omni_w = avail.min(OMNIBOX_MAX_WIDTH);
        *omnibox_rect = ShellRect::new(left_cursor, item_y, omni_w, item_h);
        exclusions.push(InteractiveRegion {
            kind: InteractiveKind::Omnibox,
            rect: *omnibox_rect,
        });
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn solve_classic_bars(
    vw: f32,
    caption_h: f32,
    toolbar_h: f32,
    controls_left: f32,
    vertical_tabs: bool,
    compact_mode: bool,
    total_tab_count: usize,
    pinned_count: usize,
    omnibox_rect: &mut ShellRect,
    tab_strip_rect: &mut ShellRect,
    tab_rects: &mut Vec<ShellRect>,
    visible_tab_range: &mut Range<usize>,
    is_tab_strip_scrollable: &mut bool,
    new_tab_button_rect: &mut Option<ShellRect>,
    exclusions: &mut Vec<InteractiveRegion>,
) {
    let pad = 8.0_f32;
    let gap = 6.0_f32;

    // Top 34 px titlebar row: workspace pill + horizontal tab strip (when not vertical) + window controls.
    let title_item_h = (caption_h - 6.0).clamp(20.0, 28.0);
    let title_item_y = ((caption_h - title_item_h) * 0.5).max(0.0);
    let mut top_left = pad;
    let ws_w = if vw < 640.0 { 44.0 } else { 96.0 };
    if top_left + ws_w <= controls_left - 24.0 {
        let ws_rect = ShellRect::new(top_left, title_item_y, ws_w, title_item_h);
        exclusions.push(InteractiveRegion {
            kind: InteractiveKind::WorkspaceBadge,
            rect: ws_rect,
        });
        top_left = ws_rect.right() + gap;
    }

    if !vertical_tabs {
        let strip_right = (controls_left - gap).max(top_left);
        let strip_w = (strip_right - top_left).max(0.0);
        if strip_w >= 32.0 {
            let strip_h = HORIZONTAL_TAB_HEIGHT.min(caption_h);
            let strip_y = (caption_h - strip_h).max(0.0);
            *tab_strip_rect = ShellRect::new(top_left, strip_y, strip_w, strip_h);
            layout_horizontal_tabs(
                *tab_strip_rect,
                total_tab_count,
                pinned_count,
                tab_rects,
                visible_tab_range,
                is_tab_strip_scrollable,
                new_tab_button_rect,
                exclusions,
            );
        }
    }

    // Second toolbar row: nav cluster + omnibox + utility cluster.
    if toolbar_h > 0.0 {
        let tb_y = caption_h;
        let omni_h = (if compact_mode { 29.0_f32 } else { 34.0_f32 }).min(toolbar_h);
        let omni_y = tb_y + ((toolbar_h - omni_h) * 0.5).max(0.0);

        let mut tb_left = pad;
        let nav_w = if vw < 640.0 { 68.0 } else { 112.0 };
        if tb_left + nav_w <= vw - pad {
            let nav_rect = ShellRect::new(tb_left, omni_y, nav_w, omni_h);
            exclusions.push(InteractiveRegion {
                kind: InteractiveKind::NavigationCluster,
                rect: nav_rect,
            });
            tb_left = nav_rect.right() + gap;
        }

        let action_w = if vw >= 960.0 { 160.0 } else { 80.0 };
        let mut tb_right = (vw - pad).max(tb_left);
        if tb_right - action_w >= tb_left + 80.0 {
            let action_rect = ShellRect::new(tb_right - action_w, omni_y, action_w, omni_h);
            exclusions.push(InteractiveRegion {
                kind: InteractiveKind::ActionPill,
                rect: action_rect,
            });
            tb_right = (action_rect.x - gap).max(tb_left);
        }

        let omni_avail = (tb_right - tb_left).max(0.0);
        if omni_avail > 0.0 {
            *omnibox_rect = ShellRect::new(tb_left, omni_y, omni_avail, omni_h);
            exclusions.push(InteractiveRegion {
                kind: InteractiveKind::Omnibox,
                rect: *omnibox_rect,
            });
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn layout_horizontal_tabs(
    strip: ShellRect,
    total_tab_count: usize,
    pinned_count: usize,
    tab_rects: &mut Vec<ShellRect>,
    visible_tab_range: &mut Range<usize>,
    is_tab_strip_scrollable: &mut bool,
    new_tab_button_rect: &mut Option<ShellRect>,
    exclusions: &mut Vec<InteractiveRegion>,
) {
    if strip.is_empty() {
        return;
    }

    let gap = 4.0_f32;
    let new_btn_size = 28.0_f32.min(strip.height).min(strip.width);
    let reserve_new_btn = if strip.width >= new_btn_size + gap {
        new_btn_size + gap
    } else {
        0.0
    };
    let tabs_avail_w = (strip.width - reserve_new_btn).max(0.0);
    let tab_h = HORIZONTAL_TAB_HEIGHT.min(strip.height);
    let tab_y = strip.y + ((strip.height - tab_h) * 0.5).max(0.0);

    if total_tab_count == 0 {
        if reserve_new_btn > 0.0 {
            let btn_rect = ShellRect::new(
                strip.x,
                strip.y + ((strip.height - new_btn_size) * 0.5).max(0.0),
                new_btn_size,
                new_btn_size,
            );
            *new_tab_button_rect = Some(btn_rect);
            exclusions.push(InteractiveRegion {
                kind: InteractiveKind::NewTabButton,
                rect: btn_rect,
            });
        }
        return;
    }

    let mut cursor_x = strip.x;
    let max_x = strip.x + tabs_avail_w;
    let mut laid_out = 0usize;

    for idx in 0..pinned_count {
        if cursor_x + PINNED_TAB_WIDTH > max_x + 0.01 {
            *is_tab_strip_scrollable = true;
            break;
        }
        let rect = ShellRect::new(cursor_x, tab_y, PINNED_TAB_WIDTH, tab_h);
        tab_rects.push(rect);
        exclusions.push(InteractiveRegion {
            kind: InteractiveKind::Tab(idx),
            rect,
        });
        cursor_x = rect.right() + gap;
        laid_out += 1;
    }

    let unpinned_count = total_tab_count.saturating_sub(pinned_count);
    if unpinned_count > 0 && laid_out == pinned_count {
        let rem_w = (max_x - cursor_x).max(0.0);
        let unpinned_w = if rem_w > 0.0 {
            let total_gaps = gap * (unpinned_count.saturating_sub(1) as f32);
            ((rem_w - total_gaps) / (unpinned_count as f32))
                .clamp(MIN_HORIZONTAL_TAB_WIDTH, MAX_HORIZONTAL_TAB_WIDTH)
        } else {
            MIN_HORIZONTAL_TAB_WIDTH
        };

        for offset in 0..unpinned_count {
            let idx = pinned_count + offset;
            if cursor_x + unpinned_w > max_x + 0.01 {
                *is_tab_strip_scrollable = true;
                break;
            }
            let rect = ShellRect::new(cursor_x, tab_y, unpinned_w, tab_h);
            tab_rects.push(rect);
            exclusions.push(InteractiveRegion {
                kind: InteractiveKind::Tab(idx),
                rect,
            });
            cursor_x = rect.right() + gap;
            laid_out += 1;
        }
    }

    if total_tab_count > VIRTUAL_SCROLL_THRESHOLD && laid_out < total_tab_count {
        *is_tab_strip_scrollable = true;
    }
    *visible_tab_range = 0..laid_out;

    if reserve_new_btn > 0.0 {
        let btn_x = cursor_x.min(strip.right() - new_btn_size).max(strip.x);
        let btn_y = strip.y + ((strip.height - new_btn_size) * 0.5).max(0.0);
        let btn_rect = ShellRect::new(btn_x, btn_y, new_btn_size, new_btn_size);
        *new_tab_button_rect = Some(btn_rect);
        exclusions.push(InteractiveRegion {
            kind: InteractiveKind::NewTabButton,
            rect: btn_rect,
        });
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn solve_vertical_tab_rail(
    rail: ShellRect,
    collapsed: bool,
    total_tab_count: usize,
    tab_strip_rect: &mut ShellRect,
    tab_rects: &mut Vec<ShellRect>,
    visible_tab_range: &mut Range<usize>,
    is_tab_strip_scrollable: &mut bool,
    new_tab_button_rect: &mut Option<ShellRect>,
    exclusions: &mut Vec<InteractiveRegion>,
) {
    if rail.is_empty() {
        return;
    }

    let pad = if collapsed { 8.0 } else { 10.0 };
    let header_h = 36.0_f32.min(rail.height);
    if header_h >= 24.0 && rail.width >= 32.0 {
        let toggle_size = 28.0_f32.min(rail.width - 8.0).max(16.0);
        let toggle_x = if collapsed {
            rail.x + (rail.width - toggle_size) * 0.5
        } else {
            rail.right() - pad - toggle_size
        };
        let toggle_rect = ShellRect::new(
            toggle_x.max(rail.x),
            rail.y + ((header_h - toggle_size) * 0.5).max(0.0),
            toggle_size,
            toggle_size,
        );
        exclusions.push(InteractiveRegion {
            kind: InteractiveKind::VerticalRailToggle,
            rect: toggle_rect,
        });
    }

    let strip_y = rail.y + header_h;
    let footer_reserve = 36.0_f32;
    let strip_h = (rail.bottom() - strip_y - footer_reserve).max(0.0);
    let strip_w = (rail.width - pad * 2.0).max(0.0);

    *tab_strip_rect = ShellRect::new(rail.x + pad, strip_y, strip_w, strip_h);
    tab_rects.clear();
    *is_tab_strip_scrollable = false;

    let mut cursor_y = tab_strip_rect.y;
    let gap = 2.0_f32;
    let mut laid_out = 0usize;
    for idx in 0..total_tab_count {
        if cursor_y + VERTICAL_TAB_HEIGHT > tab_strip_rect.bottom() + 0.01 {
            *is_tab_strip_scrollable = true;
            break;
        }
        let rect = ShellRect::new(tab_strip_rect.x, cursor_y, strip_w, VERTICAL_TAB_HEIGHT);
        tab_rects.push(rect);
        exclusions.push(InteractiveRegion {
            kind: InteractiveKind::Tab(idx),
            rect,
        });
        cursor_y = rect.bottom() + gap;
        laid_out += 1;
    }

    *visible_tab_range = 0..laid_out;
    if total_tab_count > VIRTUAL_SCROLL_THRESHOLD && laid_out < total_tab_count {
        *is_tab_strip_scrollable = true;
    }

    if strip_w > 0.0 && rail.bottom() - strip_y >= 28.0 {
        let btn_h = 28.0_f32;
        let btn_y = (rail.bottom() - btn_h - 4.0).max(strip_y);
        let btn_rect = ShellRect::new(rail.x + pad, btn_y, strip_w, btn_h);
        *new_tab_button_rect = Some(btn_rect);
        exclusions.push(InteractiveRegion {
            kind: InteractiveKind::NewTabButton,
            rect: btn_rect,
        });
    }
}

pub(super) fn compute_split_divider(
    vw: f32,
    vh: f32,
    insets: ChromeLayoutInsets,
    split_ratio: f32,
    exclusions: &mut Vec<InteractiveRegion>,
) -> Option<ShellRect> {
    let bounds = compute_split_bounds(
        vw.round() as i32,
        vh.round() as i32,
        insets,
        f64::from(split_ratio),
        SPLIT_DIVIDER_WIDTH as i32,
    );
    let div_w = (bounds.right.x - (bounds.left.x + bounds.left.width)).max(0);
    if div_w <= 0 || bounds.left.height <= 0 {
        return None;
    }
    let rect = ShellRect::new(
        (bounds.left.x + bounds.left.width) as f32,
        bounds.left.y as f32,
        div_w as f32,
        bounds.left.height as f32,
    );
    exclusions.push(InteractiveRegion {
        kind: InteractiveKind::SplitDivider,
        rect,
    });
    Some(rect)
}

#[inline]
pub(super) fn mirror_shell_rect_x(rect: ShellRect, viewport_w: f32) -> ShellRect {
    if rect.is_empty() {
        return rect;
    }
    ShellRect::new(
        (viewport_w - rect.right()).max(0.0),
        rect.y,
        rect.width,
        rect.height,
    )
}

pub(super) fn apply_rtl_mirror(layout: &mut ShellLayout) {
    let vw = layout.viewport_width;
    layout.caption_rect = mirror_shell_rect_x(layout.caption_rect, vw);
    layout.toolbar_rect = layout.toolbar_rect.map(|r| mirror_shell_rect_x(r, vw));
    layout.bookmarks_bar_rect = layout
        .bookmarks_bar_rect
        .map(|r| mirror_shell_rect_x(r, vw));
    layout.window_controls.minimize = mirror_shell_rect_x(layout.window_controls.minimize, vw);
    layout.window_controls.maximize = mirror_shell_rect_x(layout.window_controls.maximize, vw);
    layout.window_controls.close = mirror_shell_rect_x(layout.window_controls.close, vw);
    layout.tab_strip_rect = mirror_shell_rect_x(layout.tab_strip_rect, vw);
    for rect in &mut layout.tab_rects {
        *rect = mirror_shell_rect_x(*rect, vw);
    }
    layout.new_tab_button_rect = layout
        .new_tab_button_rect
        .map(|r| mirror_shell_rect_x(r, vw));
    layout.omnibox_rect = mirror_shell_rect_x(layout.omnibox_rect, vw);
    layout.vertical_rail_rect = layout
        .vertical_rail_rect
        .map(|r| mirror_shell_rect_x(r, vw));
    layout.split_divider_rect = layout
        .split_divider_rect
        .map(|r| mirror_shell_rect_x(r, vw));
    for region in &mut layout.interactive_exclusions {
        region.rect = mirror_shell_rect_x(region.rect, vw);
    }
    std::mem::swap(
        &mut layout.content_insets.left,
        &mut layout.content_insets.right,
    );
}
