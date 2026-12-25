use crate::models::ChromeLayoutInsets;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SplitBounds {
    pub left: Rect,
    pub right: Rect,
}

/// Computes the single-pane WebView2 bounds given window dimensions and chrome insets.
pub fn compute_single_bounds(
    window_width: i32,
    window_height: i32,
    insets: ChromeLayoutInsets,
) -> Rect {
    let left = insets.left.max(0);
    let top = insets.top.max(0);
    let right = insets.right.max(0);
    let bottom = insets.bottom.max(0);
    let width = window_width
        .saturating_sub(left)
        .saturating_sub(right)
        .max(0);
    let height = window_height
        .saturating_sub(top)
        .saturating_sub(bottom)
        .max(0);
    Rect {
        x: left,
        y: top,
        width,
        height,
    }
}

/// Computes side-by-side Split View bounds with ratio clamped to [0.2, 0.8].
pub fn compute_split_bounds(
    window_width: i32,
    window_height: i32,
    insets: ChromeLayoutInsets,
    ratio: f64,
    divider_width: i32,
) -> SplitBounds {
    let safe_ratio = if ratio.is_finite() { ratio } else { 0.5 };
    let clamped = safe_ratio.clamp(0.2, 0.8);
    let avail = compute_single_bounds(window_width, window_height, insets);
    let div = divider_width.max(0);
    let inner_w = avail.width.saturating_sub(div).max(0);
    let left_w = ((inner_w as f64) * clamped).floor() as i32;
    let right_w = inner_w.saturating_sub(left_w).max(0);

    SplitBounds {
        left: Rect {
            x: avail.x,
            y: avail.y,
            width: left_w,
            height: avail.height,
        },
        right: Rect {
            x: avail.x.saturating_add(left_w).saturating_add(div),
            y: avail.y,
            width: right_w,
            height: avail.height,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_bounds_respect_insets_divider_and_ratio_clamping() {
        let insets = ChromeLayoutInsets {
            top: 84,
            left: 200,
            right: 0,
            bottom: 0,
            sidebar_stage_rect: None,
            glance_stage_rect: None,
        };
        let bounds = compute_split_bounds(1204, 884, insets, 0.5, 4);
        assert_eq!(
            bounds.left,
            Rect {
                x: 200,
                y: 84,
                width: 500,
                height: 800
            }
        );
        assert_eq!(
            bounds.right,
            Rect {
                x: 704,
                y: 84,
                width: 500,
                height: 800
            }
        );

        let neg = compute_single_bounds(
            800,
            600,
            ChromeLayoutInsets {
                top: -10,
                left: -20,
                right: -5,
                bottom: -15,
                sidebar_stage_rect: None,
                glance_stage_rect: None,
            },
        );
        assert_eq!(
            neg,
            Rect {
                x: 0,
                y: 0,
                width: 800,
                height: 600
            }
        );

        let clamped = compute_split_bounds(
            1004,
            800,
            ChromeLayoutInsets {
                top: 0,
                left: 0,
                right: 0,
                bottom: 0,
                sidebar_stage_rect: None,
                glance_stage_rect: None,
            },
            0.99,
            4,
        );
        assert_eq!(clamped.left.width, 800);
        assert_eq!(clamped.right.width, 200);

        let nan_bounds = compute_split_bounds(
            1004,
            800,
            ChromeLayoutInsets {
                top: 0,
                left: 0,
                right: 0,
                bottom: 0,
                sidebar_stage_rect: None,
                glance_stage_rect: None,
            },
            f64::NAN,
            4,
        );
        assert_eq!(nan_bounds.left.width, 500);
        assert_eq!(nan_bounds.right.width, 500);

        let inf_bounds = compute_split_bounds(
            1004,
            800,
            ChromeLayoutInsets {
                top: 0,
                left: 0,
                right: 0,
                bottom: 0,
                sidebar_stage_rect: None,
                glance_stage_rect: None,
            },
            f64::INFINITY,
            4,
        );
        assert_eq!(inf_bounds.left.width, 500);

        // Extreme i32 inputs do not panic on overflow
        let extreme = compute_split_bounds(
            i32::MAX,
            i32::MIN,
            ChromeLayoutInsets {
                top: 10,
                left: i32::MAX,
                right: 10,
                bottom: 10,
                sidebar_stage_rect: None,
                glance_stage_rect: None,
            },
            0.5,
            i32::MAX,
        );
        assert_eq!(extreme.left.width, 0);
        assert_eq!(extreme.right.width, 0);
    }
}
