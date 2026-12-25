//! Deterministic synchronous `WM_NCHITTEST` frameless window and native shell hit-testing.
//!
//! Resolves the 8 frameless resize borders (when restored), Windows 11 Snap Layouts
//! (`HTMAXBUTTON`) over the maximize/restore button in both restored and maximized states,
//! interactive chrome exclusions, and `HTCAPTION` window dragging directly from [`ShellLayout`].

pub use crate::layout::ShellRect;
use crate::layout::{sanitize_dpi, InteractiveKind, ShellLayout};
use serde::{Deserialize, Serialize};

/// Win32 `WM_NCHITTEST` `HTCLIENT` return code (`1`).
pub const HT_CLIENT: isize = 1;
/// Win32 `WM_NCHITTEST` `HTCAPTION` return code (`2`).
pub const HT_CAPTION: isize = 2;
/// Win32 `WM_NCHITTEST` `HTMAXBUTTON` return code (`9`, enables Windows 11 Snap Layouts).
pub const HT_MAXBUTTON: isize = 9;
/// Win32 `WM_NCHITTEST` `HTLEFT` return code (`10`).
pub const HT_LEFT: isize = 10;
/// Win32 `WM_NCHITTEST` `HTRIGHT` return code (`11`).
pub const HT_RIGHT: isize = 11;
/// Win32 `WM_NCHITTEST` `HTTOP` return code (`12`).
pub const HT_TOP: isize = 12;
/// Win32 `WM_NCHITTEST` `HTTOPLEFT` return code (`13`).
pub const HT_TOPLEFT: isize = 13;
/// Win32 `WM_NCHITTEST` `HTTOPRIGHT` return code (`14`).
pub const HT_TOPRIGHT: isize = 14;
/// Win32 `WM_NCHITTEST` `HTBOTTOM` return code (`15`).
pub const HT_BOTTOM: isize = 15;
/// Win32 `WM_NCHITTEST` `HTBOTTOMLEFT` return code (`16`).
pub const HT_BOTTOMLEFT: isize = 16;
/// Win32 `WM_NCHITTEST` `HTBOTTOMRIGHT` return code (`17`).
pub const HT_BOTTOMRIGHT: isize = 17;

/// Eight frameless window resize borders matching Win32 `HTTOPLEFT..HTBOTTOMRIGHT`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ResizeEdge {
    TopLeft,
    Top,
    TopRight,
    Left,
    Right,
    BottomLeft,
    Bottom,
    BottomRight,
}

impl ResizeEdge {
    /// Converts the edge to its exact Win32 `WM_NCHITTEST` `HT*` code.
    #[inline]
    pub const fn to_win32_ht(self) -> isize {
        match self {
            Self::TopLeft => HT_TOPLEFT,
            Self::Top => HT_TOP,
            Self::TopRight => HT_TOPRIGHT,
            Self::Left => HT_LEFT,
            Self::Right => HT_RIGHT,
            Self::BottomLeft => HT_BOTTOMLEFT,
            Self::Bottom => HT_BOTTOM,
            Self::BottomRight => HT_BOTTOMRIGHT,
        }
    }
}

/// Result of synchronous shell or frameless window hit-testing for a client-relative point.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HitTestResult {
    /// Frameless resize border (disabled when maximized or fullscreen).
    ResizeBorder(ResizeEdge),
    /// Native maximize/restore button (`HTMAXBUTTON`, enables Windows 11 Snap Layouts).
    MaximizeButton,
    /// Window minimize button (`HTCLIENT`).
    MinimizeButton,
    /// Window close button (`HTCLIENT`).
    CloseButton,
    /// Interactive chrome control excluded from caption dragging (`HTCLIENT`).
    ClientInteractive(InteractiveKind),
    /// Empty caption bar or draggable header area (`HTCAPTION`).
    CaptionDrag,
    /// Web content, vertical rail client space, or non-caption area (`HTCLIENT`).
    ClientContent,
}

impl HitTestResult {
    /// Converts the hit-test classification to its Win32 `WM_NCHITTEST` return value.
    #[inline]
    pub const fn to_win32_ht(self) -> isize {
        match self {
            Self::ResizeBorder(edge) => edge.to_win32_ht(),
            Self::MaximizeButton => HT_MAXBUTTON,
            Self::CaptionDrag => HT_CAPTION,
            Self::MinimizeButton
            | Self::CloseButton
            | Self::ClientInteractive(_)
            | Self::ClientContent => HT_CLIENT,
        }
    }
}

/// Computes the physical resize border thickness in pixels at `dpi_scale`.
#[inline]
pub fn resize_border_thickness_px(dpi_scale: f32) -> i32 {
    let scale = sanitize_dpi(dpi_scale);
    (6.0 * scale).round().max(4.0) as i32
}

/// Hit-tests the 8 frameless resize borders in physical client coordinates `(phys_x, phys_y)`
/// for a viewport of `(phys_w, phys_h)` at `dpi_scale`.
pub fn hit_test_resize_border(
    phys_x: i32,
    phys_y: i32,
    phys_w: i32,
    phys_h: i32,
    dpi_scale: f32,
) -> Option<ResizeEdge> {
    if phys_w <= 0
        || phys_h <= 0
        || phys_x < 0
        || phys_y < 0
        || phys_x >= phys_w
        || phys_y >= phys_h
    {
        return None;
    }

    let border = resize_border_thickness_px(dpi_scale);
    let left = phys_x < border;
    let right = phys_x >= phys_w - border;
    let top = phys_y < border;
    let bottom = phys_y >= phys_h - border;

    match (left, right, top, bottom) {
        (true, _, true, _) => Some(ResizeEdge::TopLeft),
        (_, true, true, _) => Some(ResizeEdge::TopRight),
        (true, _, _, true) => Some(ResizeEdge::BottomLeft),
        (_, true, _, true) => Some(ResizeEdge::BottomRight),
        (true, _, _, _) => Some(ResizeEdge::Left),
        (_, true, _, _) => Some(ResizeEdge::Right),
        (_, _, true, _) => Some(ResizeEdge::Top),
        (_, _, _, true) => Some(ResizeEdge::Bottom),
        _ => None,
    }
}

/// Hit-tests a frameless window's resize borders and optional maximize/restore button (`HTMAXBUTTON`)
/// in physical client coordinates `(phys_x, phys_y)`.
///
/// - When `is_fullscreen` is `true`, both resize borders and `HTMAXBUTTON` are suppressed.
/// - When `is_maximized` is `true`, resize borders are disabled while `HTMAXBUTTON` remains active
///   so Windows 11 Snap Layouts still appear when hovering the Restore button.
#[allow(clippy::too_many_arguments)]
pub fn hit_test_frameless_window(
    phys_x: i32,
    phys_y: i32,
    phys_w: i32,
    phys_h: i32,
    dpi_scale: f32,
    is_maximized: bool,
    is_fullscreen: bool,
    max_button_rect: Option<ShellRect>,
) -> Option<HitTestResult> {
    if is_fullscreen
        || phys_w <= 0
        || phys_h <= 0
        || phys_x < 0
        || phys_y < 0
        || phys_x >= phys_w
        || phys_y >= phys_h
    {
        return None;
    }
    if !is_maximized {
        if let Some(edge) = hit_test_resize_border(phys_x, phys_y, phys_w, phys_h, dpi_scale) {
            return Some(HitTestResult::ResizeBorder(edge));
        }
    }
    if let Some(rect) = max_button_rect {
        if dpi_scale.is_finite()
            && dpi_scale > 0.0
            && rect.contains_physical(phys_x, phys_y, dpi_scale)
        {
            return Some(HitTestResult::MaximizeButton);
        }
    }
    None
}

/// Synchronously hit-tests a physical client-relative point `(phys_x, phys_y)` against `layout`.
///
/// Order of precedence (zero heap allocations):
/// 1. 8 frameless resize borders (only when `!layout.is_maximized && !layout.is_fullscreen`).
/// 2. Window controls (`HTMAXBUTTON`, `MinimizeButton`, `CloseButton`) and `interactive_exclusions`.
/// 3. `CaptionDrag` (`HTCAPTION`) anywhere inside `caption_rect` not claimed by steps 1–2.
/// 4. `ClientContent` (`HTCLIENT`) everywhere else.
pub fn hit_test_shell(layout: &ShellLayout, phys_x: i32, phys_y: i32) -> HitTestResult {
    let (phys_w, phys_h) = layout.physical_viewport_size();
    if phys_w <= 0
        || phys_h <= 0
        || phys_x < 0
        || phys_y < 0
        || phys_x >= phys_w
        || phys_y >= phys_h
    {
        return HitTestResult::ClientContent;
    }

    if !layout.is_maximized && !layout.is_fullscreen {
        if let Some(edge) = hit_test_resize_border(phys_x, phys_y, phys_w, phys_h, layout.dpi_scale)
        {
            return HitTestResult::ResizeBorder(edge);
        }
    }

    let scale = layout.dpi_scale;

    if !layout.is_fullscreen && !layout.modal_overlay_active {
        if layout
            .window_controls
            .maximize
            .contains_physical(phys_x, phys_y, scale)
        {
            return HitTestResult::MaximizeButton;
        }
        if layout
            .window_controls
            .minimize
            .contains_physical(phys_x, phys_y, scale)
        {
            return HitTestResult::MinimizeButton;
        }
        if layout
            .window_controls
            .close
            .contains_physical(phys_x, phys_y, scale)
        {
            return HitTestResult::CloseButton;
        }
    }

    for region in &layout.interactive_exclusions {
        if region.rect.contains_physical(phys_x, phys_y, scale) {
            return match region.kind {
                InteractiveKind::MaximizeButton => {
                    if layout.is_fullscreen || layout.modal_overlay_active {
                        HitTestResult::ClientContent
                    } else {
                        HitTestResult::MaximizeButton
                    }
                }
                InteractiveKind::MinimizeButton => {
                    if layout.is_fullscreen || layout.modal_overlay_active {
                        HitTestResult::ClientContent
                    } else {
                        HitTestResult::MinimizeButton
                    }
                }
                InteractiveKind::CloseButton => {
                    if layout.is_fullscreen || layout.modal_overlay_active {
                        HitTestResult::ClientContent
                    } else {
                        HitTestResult::CloseButton
                    }
                }
                other => HitTestResult::ClientInteractive(other),
            };
        }
    }

    if layout.caption_rect.contains_physical(phys_x, phys_y, scale) {
        return HitTestResult::CaptionDrag;
    }

    HitTestResult::ClientContent
}

/// Convenience wrapper converting logical DIP coordinates `(logical_x, logical_y)` to physical
/// client pixels using `layout.dpi_scale` before calling [`hit_test_shell`].
#[inline]
pub fn hit_test_shell_logical(
    layout: &ShellLayout,
    logical_x: f32,
    logical_y: f32,
) -> HitTestResult {
    if !logical_x.is_finite() || !logical_y.is_finite() {
        return HitTestResult::ClientContent;
    }
    let phys_x = (logical_x * layout.dpi_scale).round() as i32;
    let phys_y = (logical_y * layout.dpi_scale).round() as i32;
    hit_test_shell(layout, phys_x, phys_y)
}

/// Returns the 0-based index of the split-view pane containing `(logical_x, logical_y)`.
pub fn hit_test_split_pane_n(
    panes: &[aether_core::layout::Rect],
    logical_x: i32,
    logical_y: i32,
) -> Option<usize> {
    panes.iter().position(|r| {
        r.width > 0
            && r.height > 0
            && logical_x >= r.x
            && logical_x < r.x.saturating_add(r.width)
            && logical_y >= r.y
            && logical_y < r.y.saturating_add(r.height)
    })
}

#[cfg(test)]
mod tests {
    use super::{
        hit_test_frameless_window, hit_test_resize_border, resize_border_thickness_px,
        HitTestResult, ResizeEdge, ShellRect, HT_BOTTOM, HT_BOTTOMLEFT, HT_BOTTOMRIGHT, HT_LEFT,
        HT_MAXBUTTON, HT_RIGHT, HT_TOP, HT_TOPLEFT, HT_TOPRIGHT,
    };

    #[test]
    fn shell_rect_sanitizes_inputs_and_checks_physical_bounds_across_dpi() {
        let invalid = ShellRect::new(f32::NAN, f32::INFINITY, -10.0, f32::NEG_INFINITY);
        assert_eq!(invalid, ShellRect::default());
        assert!(invalid.is_empty());
        assert!(!invalid.contains_physical(0, 0, 1.0));

        let rect = ShellRect::new(1190.0, 4.0, 32.0, 28.0);
        assert!(!rect.is_empty());
        assert_eq!(rect.to_physical_bounds(1.0), (1190, 4, 1222, 32));
        assert_eq!(rect.to_physical_bounds(1.5), (1785, 6, 1833, 48));
        assert_eq!(rect.to_physical_bounds(2.0), (2380, 8, 2444, 64));

        // Half-open [left, right) x [top, bottom) at 100% DPI
        assert!(rect.contains_physical(1190, 4, 1.0));
        assert!(rect.contains_physical(1221, 31, 1.0));
        assert!(!rect.contains_physical(1189, 10, 1.0));
        assert!(!rect.contains_physical(1222, 10, 1.0));
        assert!(!rect.contains_physical(1200, 3, 1.0));
        assert!(!rect.contains_physical(1200, 32, 1.0));

        // 150% DPI containment
        assert!(rect.contains_physical(1785, 6, 1.5));
        assert!(rect.contains_physical(1832, 47, 1.5));
        assert!(!rect.contains_physical(1784, 20, 1.5));
        assert!(!rect.contains_physical(1833, 20, 1.5));
    }

    #[test]
    fn resize_border_thickness_scales_and_clamps_safely() {
        assert_eq!(resize_border_thickness_px(0.5), 4);
        assert_eq!(resize_border_thickness_px(1.0), 6);
        assert_eq!(resize_border_thickness_px(1.25), 8);
        assert_eq!(resize_border_thickness_px(1.5), 9);
        assert_eq!(resize_border_thickness_px(2.0), 12);
        assert_eq!(resize_border_thickness_px(f32::NAN), 6);
        assert_eq!(resize_border_thickness_px(0.0), 6);
        assert_eq!(resize_border_thickness_px(-2.0), 6);
    }

    #[test]
    fn restored_window_detects_all_8_resize_borders_and_htmaxbutton_across_dpi() {
        let max_btn = Some(ShellRect::new(1190.0, 4.0, 32.0, 28.0));

        for scale in [1.0_f32, 1.25, 1.5, 2.0] {
            let pw = (1280.0 * scale).round() as i32;
            let ph = (800.0 * scale).round() as i32;

            assert_eq!(
                hit_test_frameless_window(1, 1, pw, ph, scale, false, false, max_btn),
                Some(HitTestResult::ResizeBorder(ResizeEdge::TopLeft))
            );
            assert_eq!(
                hit_test_frameless_window(pw / 2, 1, pw, ph, scale, false, false, max_btn),
                Some(HitTestResult::ResizeBorder(ResizeEdge::Top))
            );
            assert_eq!(
                hit_test_frameless_window(pw - 2, 1, pw, ph, scale, false, false, max_btn),
                Some(HitTestResult::ResizeBorder(ResizeEdge::TopRight))
            );
            assert_eq!(
                hit_test_frameless_window(1, ph / 2, pw, ph, scale, false, false, max_btn),
                Some(HitTestResult::ResizeBorder(ResizeEdge::Left))
            );
            assert_eq!(
                hit_test_frameless_window(pw - 2, ph / 2, pw, ph, scale, false, false, max_btn),
                Some(HitTestResult::ResizeBorder(ResizeEdge::Right))
            );
            assert_eq!(
                hit_test_frameless_window(1, ph - 2, pw, ph, scale, false, false, max_btn),
                Some(HitTestResult::ResizeBorder(ResizeEdge::BottomLeft))
            );
            assert_eq!(
                hit_test_frameless_window(pw / 2, ph - 2, pw, ph, scale, false, false, max_btn),
                Some(HitTestResult::ResizeBorder(ResizeEdge::Bottom))
            );
            assert_eq!(
                hit_test_frameless_window(pw - 2, ph - 2, pw, ph, scale, false, false, max_btn),
                Some(HitTestResult::ResizeBorder(ResizeEdge::BottomRight))
            );

            // Center of Maximize button (below the top resize border) -> HTMAXBUTTON
            let mx = (1206.0 * scale).round() as i32;
            let my = (18.0 * scale).round() as i32;
            let hit = hit_test_frameless_window(mx, my, pw, ph, scale, false, false, max_btn);
            assert_eq!(hit, Some(HitTestResult::MaximizeButton));
            assert_eq!(hit.unwrap().to_win32_ht(), HT_MAXBUTTON);

            // Client interior returns None (delegate to WebView / DefSubclassProc)
            assert_eq!(
                hit_test_frameless_window(pw / 2, ph / 2, pw, ph, scale, false, false, max_btn),
                None
            );
        }

        // Win32 HT* mapping parity
        assert_eq!(ResizeEdge::TopLeft.to_win32_ht(), HT_TOPLEFT);
        assert_eq!(ResizeEdge::Top.to_win32_ht(), HT_TOP);
        assert_eq!(ResizeEdge::TopRight.to_win32_ht(), HT_TOPRIGHT);
        assert_eq!(ResizeEdge::Left.to_win32_ht(), HT_LEFT);
        assert_eq!(ResizeEdge::Right.to_win32_ht(), HT_RIGHT);
        assert_eq!(ResizeEdge::BottomLeft.to_win32_ht(), HT_BOTTOMLEFT);
        assert_eq!(ResizeEdge::Bottom.to_win32_ht(), HT_BOTTOM);
        assert_eq!(ResizeEdge::BottomRight.to_win32_ht(), HT_BOTTOMRIGHT);
    }

    #[test]
    fn maximized_window_preserves_htmaxbutton_for_snap_layouts_and_disables_resize_borders() {
        let max_btn = Some(ShellRect::new(1828.0, 0.0, 46.0, 32.0));

        for scale in [1.0_f32, 1.25, 1.5, 2.0] {
            let pw = (1920.0 * scale).round() as i32;
            let ph = (1040.0 * scale).round() as i32;

            // All 8 resize borders must be disabled while maximized
            for (px, py) in [
                (0, 0),
                (pw / 2, 1),
                (pw - 1, 0),
                (1, ph / 2),
                (pw - 1, ph / 2),
                (0, ph - 1),
                (pw / 2, ph - 1),
                (pw - 1, ph - 1),
            ] {
                assert_eq!(
                    hit_test_frameless_window(px, py, pw, ph, scale, true, false, max_btn),
                    None,
                    "resize edge ({px}, {py}) at scale={scale} must be None when maximized"
                );
            }

            // Maximize/Restore button MUST return HTMAXBUTTON in maximized mode (including y=1 top strip!)
            let mx = (1851.0 * scale).round() as i32;
            let top_hit = hit_test_frameless_window(mx, 1, pw, ph, scale, true, false, max_btn);
            assert_eq!(top_hit, Some(HitTestResult::MaximizeButton));
            assert_eq!(top_hit.unwrap().to_win32_ht(), HT_MAXBUTTON);

            let mid_y = (16.0 * scale).round() as i32;
            let mid_hit = hit_test_frameless_window(mx, mid_y, pw, ph, scale, true, false, max_btn);
            assert_eq!(mid_hit, Some(HitTestResult::MaximizeButton));

            // Neighboring minimize/close buttons do not trigger HTMAXBUTTON
            let min_x = (1805.0 * scale).round() as i32;
            let close_x = (1895.0 * scale).round() as i32;
            assert_eq!(
                hit_test_frameless_window(min_x, mid_y, pw, ph, scale, true, false, max_btn),
                None
            );
            assert_eq!(
                hit_test_frameless_window(close_x, mid_y, pw, ph, scale, true, false, max_btn),
                None
            );

            // Absent max_button_rect (e.g. modal overlay active) returns None when maximized
            assert_eq!(
                hit_test_frameless_window(mx, mid_y, pw, ph, scale, true, false, None),
                None
            );
        }
    }

    #[test]
    fn fullscreen_and_out_of_bounds_points_return_none() {
        let max_btn = Some(ShellRect::new(1190.0, 4.0, 32.0, 28.0));

        assert_eq!(
            hit_test_frameless_window(1205, 18, 1280, 800, 1.0, false, true, max_btn),
            None
        );
        assert_eq!(
            hit_test_frameless_window(1, 1, 1280, 800, 1.0, false, true, max_btn),
            None
        );
        assert_eq!(
            hit_test_frameless_window(-1, 18, 1280, 800, 1.0, false, false, max_btn),
            None
        );
        assert_eq!(
            hit_test_frameless_window(1280, 18, 1280, 800, 1.0, false, false, max_btn),
            None
        );
        assert_eq!(
            hit_test_frameless_window(10, 10, 0, 800, 1.0, false, false, max_btn),
            None
        );
        assert_eq!(hit_test_resize_border(-1, 0, 1280, 800, 1.0), None);
        assert_eq!(hit_test_resize_border(0, 0, 0, 0, 1.0), None);
    }
}
