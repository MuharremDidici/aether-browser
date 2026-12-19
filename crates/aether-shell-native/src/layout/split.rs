//! N-pane split view geometry solver supporting 2–4 panes and RTL mirroring.

use aether_core::layout::{compute_single_bounds, Rect};
use aether_core::models::{ChromeLayoutInsets, SplitLayoutPreset};
use serde::{Deserialize, Serialize};

/// Solved N-pane split view geometry supporting 2–4 panes and divider tracks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SplitBoundsN {
    pub layout: SplitLayoutPreset,
    pub panes: Vec<Rect>,
    pub dividers: Vec<Rect>,
}

#[inline]
fn clamp_split_f64(ratio: f64) -> f64 {
    if ratio.is_finite() {
        ratio.clamp(0.2, 0.8)
    } else {
        0.5
    }
}

#[inline]
fn split_two_axis(total: i32, div: i32, ratio: f64) -> (i32, i32) {
    let inner = total.saturating_sub(div).max(0);
    let first = ((inner as f64) * clamp_split_f64(ratio)).floor() as i32;
    let second = inner.saturating_sub(first).max(0);
    (first, second)
}

#[inline]
fn split_three_axis(total: i32, div: i32, ratio: f64, secondary_ratio: f64) -> (i32, i32, i32) {
    let inner = total.saturating_sub(div.saturating_mul(2)).max(0);
    let r1 = if ratio.is_finite() {
        ratio.clamp(0.15, 0.70)
    } else {
        1.0 / 3.0
    };
    let r2 = clamp_split_f64(secondary_ratio);
    let first = ((inner as f64) * r1).floor() as i32;
    let rem = inner.saturating_sub(first).max(0);
    let second = ((rem as f64) * r2).floor() as i32;
    let third = rem.saturating_sub(second).max(0);
    (first, second, third)
}

#[inline]
fn mirror_core_rect_in_avail(rect: Rect, avail: Rect) -> Rect {
    let rel_x = rect.x.saturating_sub(avail.x);
    let mirrored_rel_x = avail.width.saturating_sub(rel_x).saturating_sub(rect.width);
    Rect {
        x: avail.x.saturating_add(mirrored_rel_x.max(0)),
        y: rect.y,
        width: rect.width,
        height: rect.height,
    }
}

/// Computes deterministic N-pane split view rectangles for all 7 [`SplitLayoutPreset`] modes
/// (`cols-2`, `rows-2`, `cols-3`, `rows-3`, `main-left-3`, `main-top-3`, `grid-4`), with optional RTL mirroring.
#[allow(clippy::too_many_arguments)]
pub fn compute_split_bounds_n(
    window_width: i32,
    window_height: i32,
    insets: ChromeLayoutInsets,
    layout: SplitLayoutPreset,
    ratio: f64,
    secondary_ratio: f64,
    cross_ratio: f64,
    divider_width: i32,
    is_rtl: bool,
) -> SplitBoundsN {
    let avail = compute_single_bounds(window_width, window_height, insets);
    let div = divider_width.max(0);

    let (mut panes, mut dividers) = match layout {
        SplitLayoutPreset::Cols2 => {
            let (w0, w1) = split_two_axis(avail.width, div, ratio);
            let p0 = Rect {
                x: avail.x,
                y: avail.y,
                width: w0,
                height: avail.height,
            };
            let d0 = Rect {
                x: avail.x.saturating_add(w0),
                y: avail.y,
                width: div,
                height: avail.height,
            };
            let p1 = Rect {
                x: d0.x.saturating_add(div),
                y: avail.y,
                width: w1,
                height: avail.height,
            };
            (vec![p0, p1], vec![d0])
        }
        SplitLayoutPreset::Rows2 => {
            let (h0, h1) = split_two_axis(avail.height, div, ratio);
            let p0 = Rect {
                x: avail.x,
                y: avail.y,
                width: avail.width,
                height: h0,
            };
            let d0 = Rect {
                x: avail.x,
                y: avail.y.saturating_add(h0),
                width: avail.width,
                height: div,
            };
            let p1 = Rect {
                x: avail.x,
                y: d0.y.saturating_add(div),
                width: avail.width,
                height: h1,
            };
            (vec![p0, p1], vec![d0])
        }
        SplitLayoutPreset::Cols3 => {
            let (w0, w1, w2) = split_three_axis(avail.width, div, ratio, secondary_ratio);
            let p0 = Rect {
                x: avail.x,
                y: avail.y,
                width: w0,
                height: avail.height,
            };
            let d0 = Rect {
                x: avail.x.saturating_add(w0),
                y: avail.y,
                width: div,
                height: avail.height,
            };
            let p1 = Rect {
                x: d0.x.saturating_add(div),
                y: avail.y,
                width: w1,
                height: avail.height,
            };
            let d1 = Rect {
                x: p1.x.saturating_add(w1),
                y: avail.y,
                width: div,
                height: avail.height,
            };
            let p2 = Rect {
                x: d1.x.saturating_add(div),
                y: avail.y,
                width: w2,
                height: avail.height,
            };
            (vec![p0, p1, p2], vec![d0, d1])
        }
        SplitLayoutPreset::Rows3 => {
            let (h0, h1, h2) = split_three_axis(avail.height, div, ratio, secondary_ratio);
            let p0 = Rect {
                x: avail.x,
                y: avail.y,
                width: avail.width,
                height: h0,
            };
            let d0 = Rect {
                x: avail.x,
                y: avail.y.saturating_add(h0),
                width: avail.width,
                height: div,
            };
            let p1 = Rect {
                x: avail.x,
                y: d0.y.saturating_add(div),
                width: avail.width,
                height: h1,
            };
            let d1 = Rect {
                x: avail.x,
                y: p1.y.saturating_add(h1),
                width: avail.width,
                height: div,
            };
            let p2 = Rect {
                x: avail.x,
                y: d1.y.saturating_add(div),
                width: avail.width,
                height: h2,
            };
            (vec![p0, p1, p2], vec![d0, d1])
        }
        SplitLayoutPreset::MainLeft3 => {
            let (left_w, right_w) = split_two_axis(avail.width, div, ratio);
            let (top_h, bottom_h) = split_two_axis(avail.height, div, cross_ratio);
            let right_x = avail.x.saturating_add(left_w).saturating_add(div);
            let p0 = Rect {
                x: avail.x,
                y: avail.y,
                width: left_w,
                height: avail.height,
            };
            let d_vert = Rect {
                x: avail.x.saturating_add(left_w),
                y: avail.y,
                width: div,
                height: avail.height,
            };
            let p1 = Rect {
                x: right_x,
                y: avail.y,
                width: right_w,
                height: top_h,
            };
            let d_horiz = Rect {
                x: right_x,
                y: avail.y.saturating_add(top_h),
                width: right_w,
                height: div,
            };
            let p2 = Rect {
                x: right_x,
                y: d_horiz.y.saturating_add(div),
                width: right_w,
                height: bottom_h,
            };
            (vec![p0, p1, p2], vec![d_vert, d_horiz])
        }
        SplitLayoutPreset::MainTop3 => {
            let (top_h, bottom_h) = split_two_axis(avail.height, div, ratio);
            let (left_w, right_w) = split_two_axis(avail.width, div, cross_ratio);
            let bottom_y = avail.y.saturating_add(top_h).saturating_add(div);
            let p0 = Rect {
                x: avail.x,
                y: avail.y,
                width: avail.width,
                height: top_h,
            };
            let d_horiz = Rect {
                x: avail.x,
                y: avail.y.saturating_add(top_h),
                width: avail.width,
                height: div,
            };
            let p1 = Rect {
                x: avail.x,
                y: bottom_y,
                width: left_w,
                height: bottom_h,
            };
            let d_vert = Rect {
                x: avail.x.saturating_add(left_w),
                y: bottom_y,
                width: div,
                height: bottom_h,
            };
            let p2 = Rect {
                x: d_vert.x.saturating_add(div),
                y: bottom_y,
                width: right_w,
                height: bottom_h,
            };
            (vec![p0, p1, p2], vec![d_horiz, d_vert])
        }
        SplitLayoutPreset::Grid4 => {
            let (left_w, right_w) = split_two_axis(avail.width, div, ratio);
            let (top_h, bottom_h) = split_two_axis(avail.height, div, cross_ratio);
            let right_x = avail.x.saturating_add(left_w).saturating_add(div);
            let bottom_y = avail.y.saturating_add(top_h).saturating_add(div);
            let p0 = Rect {
                x: avail.x,
                y: avail.y,
                width: left_w,
                height: top_h,
            };
            let p1 = Rect {
                x: right_x,
                y: avail.y,
                width: right_w,
                height: top_h,
            };
            let p2 = Rect {
                x: avail.x,
                y: bottom_y,
                width: left_w,
                height: bottom_h,
            };
            let p3 = Rect {
                x: right_x,
                y: bottom_y,
                width: right_w,
                height: bottom_h,
            };
            let d_vert = Rect {
                x: avail.x.saturating_add(left_w),
                y: avail.y,
                width: div,
                height: avail.height,
            };
            let d_horiz = Rect {
                x: avail.x,
                y: avail.y.saturating_add(top_h),
                width: avail.width,
                height: div,
            };
            (vec![p0, p1, p2, p3], vec![d_vert, d_horiz])
        }
    };

    if is_rtl {
        for p in &mut panes {
            *p = mirror_core_rect_in_avail(*p, avail);
        }
        for d in &mut dividers {
            *d = mirror_core_rect_in_avail(*d, avail);
        }
    }

    SplitBoundsN {
        layout,
        panes,
        dividers,
    }
}
