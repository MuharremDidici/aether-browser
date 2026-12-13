use crate::models::ChromeLayoutInsets;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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
    let width = (window_width - left - right).max(0);
    let height = (window_height - top - bottom).max(0);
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
    let clamped = ratio.clamp(0.2, 0.8);
    let avail = compute_single_bounds(window_width, window_height, insets);
    let div = divider_width.max(0);
    let left_w = (((avail.width - div).max(0) as f64) * clamped).floor() as i32;
    let right_w = (avail.width - div - left_w).max(0);

    SplitBounds {
        left: Rect {
            x: avail.x,
            y: avail.y,
            width: left_w,
            height: avail.height,
        },
        right: Rect {
            x: avail.x + left_w + div,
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
        };
        let bounds = compute_split_bounds(1204, 884, insets, 0.5, 4);
        assert_eq!(bounds.left, Rect { x: 200, y: 84, width: 500, height: 800 });
        assert_eq!(bounds.right, Rect { x: 704, y: 84, width: 500, height: 800 });

        let neg = compute_single_bounds(
            800,
            600,
            ChromeLayoutInsets {
                top: -10,
                left: -20,
                right: -5,
                bottom: -15,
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

        let clamped = compute_split_bounds(1004, 800, ChromeLayoutInsets { top: 0, left: 0, right: 0, bottom: 0 }, 0.99, 4);
        assert_eq!(clamped.left.width, 800);
        assert_eq!(clamped.right.width, 200);
    }
}
