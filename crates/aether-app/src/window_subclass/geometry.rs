use serde_json::Value;
use std::time::Duration;

/// Win32 global hotkey identifier (`0xAE74`) used by `RegisterHotKey` / `UnregisterHotKey`.
pub const GLOBAL_LAUNCHER_HOTKEY_ID: i32 = 0xAE74;

#[inline]
pub(crate) fn is_global_launcher_hotkey_wparam(wparam: usize) -> bool {
    wparam == GLOBAL_LAUNCHER_HOTKEY_ID as usize
}

/// Monitor bounds (`rcMonitor` in virtual screen physical pixels) recorded while a window is fullscreen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FullscreenMonitorRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl FullscreenMonitorRect {
    #[inline]
    pub fn width(self) -> i32 {
        (self.right - self.left).max(1)
    }

    #[inline]
    pub fn height(self) -> i32 {
        (self.bottom - self.top).max(1)
    }
}

/// Logical CSS-pixel bounding box (relative to client top-left) of the active maximize button,
/// reported by the frontend inside `window:set-insets` (`maxButtonRect`), paired with the
/// Chrome UI CSS-to-physical scale factor (`scale`; `0.0` falls back to monitor DPI).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MaxButtonRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub scale: f64,
}

impl MaxButtonRect {
    /// Returns a copy of this rect tagged with the Chrome CSS-to-physical scale factor.
    #[inline]
    pub fn with_scale(self, scale: f64) -> Self {
        let s = if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            1.0
        };
        Self { scale: s, ..self }
    }

    /// Resolves the positive finite scale factor for hit-testing this rect, falling back to
    /// `fallback_scale` (monitor DPI) when `self.scale` is unset (`<= 0.0`) or invalid.
    #[inline]
    pub fn effective_scale(self, fallback_scale: f64) -> f64 {
        if self.scale.is_finite() && self.scale > 0.0 {
            self.scale
        } else if fallback_scale.is_finite() && fallback_scale > 0.0 {
            fallback_scale
        } else {
            1.0
        }
    }
}

/// Parses an optional `maxButtonRect: { x, y, width, height } | null` JSON field.
pub fn parse_max_button_rect(val: Option<&Value>) -> Option<MaxButtonRect> {
    let obj = val?.as_object()?;
    let x = obj.get("x")?.as_f64()?;
    let y = obj.get("y")?.as_f64()?;
    let width = obj.get("width")?.as_f64()?;
    let height = obj.get("height")?.as_f64()?;
    if !x.is_finite()
        || !y.is_finite()
        || !width.is_finite()
        || !height.is_finite()
        || width <= 0.0
        || height <= 0.0
    {
        return None;
    }
    let scale = obj
        .get("scale")
        .and_then(Value::as_f64)
        .filter(|&s| s.is_finite() && s > 0.0)
        .unwrap_or(0.0);
    Some(MaxButtonRect {
        x,
        y,
        width,
        height,
        scale,
    })
}

/// Hit-tests frameless window resize borders (at `monitor_scale`) and the optional Windows 11
/// Snap Layouts `HTMAXBUTTON` (at `max_btn_rect.scale`, falling back to `monitor_scale`).
#[cfg_attr(not(any(target_os = "windows", test)), allow(dead_code))]
#[allow(clippy::too_many_arguments)]
pub fn hit_test_frameless_client(
    pt_x: i32,
    pt_y: i32,
    client_w: i32,
    client_h: i32,
    monitor_scale: f64,
    is_maximized: bool,
    is_fullscreen: bool,
    max_btn_rect: Option<MaxButtonRect>,
) -> Option<isize> {
    if is_fullscreen
        || client_w <= 0
        || client_h <= 0
        || pt_x < 0
        || pt_y < 0
        || pt_x >= client_w
        || pt_y >= client_h
    {
        return None;
    }
    let mon_s = if monitor_scale.is_finite() && monitor_scale > 0.0 {
        monitor_scale as f32
    } else {
        1.0
    };
    if !is_maximized {
        if let Some(edge) =
            aether_shell_native::hit_test_resize_border(pt_x, pt_y, client_w, client_h, mon_s)
        {
            return Some(edge.to_win32_ht());
        }
    }
    if let Some(r) = max_btn_rect {
        let btn_scale = r.effective_scale(mon_s as f64);
        let shell_rect = aether_shell_native::ShellRect::new(
            r.x as f32,
            r.y as f32,
            r.width as f32,
            r.height as f32,
        );
        if shell_rect.contains_physical(pt_x, pt_y, btn_scale as f32) {
            return Some(aether_shell_native::HitTestResult::MaximizeButton.to_win32_ht());
        }
    }
    None
}

/// Hit-tests a client-relative physical point `(pt_x, pt_y)` against an optional logical `MaxButtonRect`
/// via `aether_shell_native::ShellRect` as the single source of truth.
#[cfg(test)]
pub fn hit_test_max_button_rect(
    pt_x: i32,
    pt_y: i32,
    scale: f64,
    rect: Option<MaxButtonRect>,
) -> bool {
    let Some(r) = rect else {
        return false;
    };
    if !scale.is_finite() || scale <= 0.0 {
        return false;
    }
    let eff = r.effective_scale(scale);
    aether_shell_native::ShellRect::new(r.x as f32, r.y as f32, r.width as f32, r.height as f32)
        .contains_physical(pt_x, pt_y, eff as f32)
}

/// Returns `true` when `HTMAXBUTTON` (Windows 11 Snap Layouts) is permitted for the window.
/// Remains enabled in maximized mode so hovering the Restore button opens Snap Layouts.
#[inline]
pub(crate) const fn should_allow_max_button_hit_test(
    is_fullscreen: bool,
    overlay_visible: bool,
    overlay_interactive: bool,
) -> bool {
    !is_fullscreen && !overlay_visible && !overlay_interactive
}

/// Window style mask stripped during borderless fullscreen (`WS_MAXIMIZE | WS_CAPTION | WS_THICKFRAME | WS_MINIMIZEBOX | WS_MAXIMIZEBOX`).
pub const FULLSCREEN_STRIP_STYLE_MASK: u32 =
    0x0100_0000 | 0x00C0_0000 | 0x0004_0000 | 0x0002_0000 | 0x0001_0000;

/// Strips `WS_MAXIMIZE`, `WS_CAPTION`, `WS_THICKFRAME`, `WS_MINIMIZEBOX`, and `WS_MAXIMIZEBOX`
/// from a Win32 `GWL_STYLE` value so `tao`/`ShowWindow(SW_MAXIMIZE)` cannot clamp fullscreen to `rcWork`.
#[inline]
pub fn strip_fullscreen_window_style(style: i32) -> i32 {
    ((style as u32) & !FULLSCREEN_STRIP_STYLE_MASK) as i32
}

/// Computes `MINMAXINFO` `(ptMaxPosition.x, ptMaxPosition.y, ptMaxSize.x/ptMaxTrackSize.x, ptMaxSize.y/ptMaxTrackSize.y)`
/// for a fullscreen monitor rect so Windows never clamps to `rcWork`.
#[inline]
pub fn compute_fullscreen_minmaxinfo(rc: FullscreenMonitorRect) -> (i32, i32, i32, i32) {
    (0, 0, rc.width(), rc.height())
}

/// Win32 `SWP_NOSIZE` (`0x0001`) and `SWP_NOMOVE` (`0x0002`) flag values for `WM_WINDOWPOSCHANGING`.
pub const FULLSCREEN_SWP_NOSIZE: u32 = 0x0001;
pub const FULLSCREEN_SWP_NOMOVE: u32 = 0x0002;

/// Checks an incoming `WM_WINDOWPOSCHANGING` `(flags, x, y, cx, cy)` against the fullscreen
/// `rcMonitor` bounds. Returns `Some((nx, ny, ncx, ncy))` if coordinates/size must be overridden.
pub fn clamp_windowpos_to_fullscreen_rect(
    flags: u32,
    x: i32,
    y: i32,
    cx: i32,
    cy: i32,
    rc: FullscreenMonitorRect,
) -> Option<(i32, i32, i32, i32)> {
    let no_size = (flags & FULLSCREEN_SWP_NOSIZE) != 0;
    let no_move = (flags & FULLSCREEN_SWP_NOMOVE) != 0;
    if no_size && no_move {
        return None;
    }
    let nx = if no_move { x } else { rc.left };
    let ny = if no_move { y } else { rc.top };
    let ncx = if no_size { cx } else { rc.width() };
    let ncy = if no_size { cy } else { rc.height() };
    if (nx, ny, ncx, ncy) != (x, y, cx, cy) {
        Some((nx, ny, ncx, ncy))
    } else {
        None
    }
}

/// Returns `true` when `WM_WINDOWPOSCHANGING` should clamp to `cached_rc`
/// (i.e. when the target position's monitor matches `cached_rc`, not during cross-monitor moves).
#[inline]
pub fn should_clamp_windowpos_for_monitor(
    cached_rc: FullscreenMonitorRect,
    target_monitor_rc: FullscreenMonitorRect,
) -> bool {
    cached_rc == target_monitor_rc
}

#[inline]
pub(crate) fn should_abort_drag_on_killfocus(
    is_drag_window: bool,
    in_sizemove: bool,
    pending_start: bool,
    focus_moved_to_descendant: bool,
) -> bool {
    is_drag_window && !in_sizemove && !pending_start && !focus_moved_to_descendant
}

#[inline]
pub(crate) fn should_abort_drag_on_capture_changed(
    is_drag_window: bool,
    starting_native_drag: bool,
    in_sizemove: bool,
    pending_start: bool,
    lost_to_unrelated_window: bool,
) -> bool {
    is_drag_window
        && !starting_native_drag
        && !in_sizemove
        && !pending_start
        && lost_to_unrelated_window
}

#[inline]
pub(crate) fn should_expire_single_tab_drag(
    entered_sizemove: bool,
    elapsed: Duration,
    pre_sizemove_timeout: Duration,
) -> bool {
    !entered_sizemove && elapsed > pre_sizemove_timeout
}

/// Returns `true` when `WM_NCCALCSIZE` (`wparam != 0`) should return `0` directly for a
/// borderless fullscreen window so `tao`'s maximized `rcWork` clamp cannot shrink the client rect.
pub fn should_bypass_nccalcsize_for_fullscreen(wparam_nonzero: bool, is_fullscreen: bool) -> bool {
    wparam_nonzero && is_fullscreen
}
