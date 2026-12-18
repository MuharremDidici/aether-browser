//! Deterministic synchronous `WM_NCHITTEST` hit-testing for the native shell.
//!
//! Eliminates async DOM `maxButtonRect` IPC and `-webkit-app-region: drag` lag by
//! resolving resize borders, `HTMAXBUTTON` Snap Layouts, interactive chrome exclusions,
//! and `HTCAPTION` window drag directly from [`ShellLayout`] in physical pixel space.

use crate::layout::{InteractiveKind, ShellLayout, ShellRect};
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

/// Result of synchronous shell hit-testing for a client-relative cursor point.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HitTestResult {
    /// Frameless resize border (disabled when maximized or fullscreen).
    ResizeBorder(ResizeEdge),
    /// Native maximize/restore button (`HTMAXBUTTON` for Windows 11 Snap Layouts).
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

/// Computes the physical resize border thickness in pixels matching `window_subclass.rs`.
#[inline]
pub fn resize_border_thickness_px(dpi_scale: f32) -> i32 {
    let scale = if dpi_scale.is_finite() && dpi_scale > 0.0 {
        dpi_scale.clamp(0.5, 4.0)
    } else {
        1.0
    };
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

/// Hit-tests a frameless window's resize borders and optional maximize button (`HTMAXBUTTON`)
/// in physical client coordinates `(phys_x, phys_y)`.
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
    if is_fullscreen || is_maximized {
        return None;
    }
    if let Some(edge) = hit_test_resize_border(phys_x, phys_y, phys_w, phys_h, dpi_scale) {
        return Some(HitTestResult::ResizeBorder(edge));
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
                    if layout.modal_overlay_active {
                        HitTestResult::ClientContent
                    } else {
                        HitTestResult::MinimizeButton
                    }
                }
                InteractiveKind::CloseButton => {
                    if layout.modal_overlay_active {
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
