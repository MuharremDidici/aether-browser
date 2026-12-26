//! Win32 monitor `rcWork` clamping, mixed-DPI window positioning, redock drop hit-testing,
//! and OS Z-order window lookup helpers.

use tao::dpi::{PhysicalPosition, PhysicalSize};
use tao::window::Window;

/// Physical rectangle in screen or work-area coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BoundsRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// Inputs for positioning and clamping a detached browser window near a cursor.
#[derive(Debug, Clone, Copy)]
pub struct DetachedWindowSpec {
    pub cursor: (i32, i32),
    pub logical_size: (Option<f64>, Option<f64>),
    pub work_area: BoundsRect,
    pub scale: f64,
}

/// Clamps an existing window rectangle `current` strictly against a monitor's
/// true usable work area (`rcWork`: excluding Windows taskbar & docked toolbars).
/// Returns `None` when the window already fits inside `rcWork` without needing adjustment.
pub fn compute_clamped_window_rect(
    current: BoundsRect,
    work_area: BoundsRect,
    min_size: (u32, u32),
) -> Option<BoundsRect> {
    if work_area.width == 0 || work_area.height == 0 {
        return None;
    }

    let eff_min_w = min_size.0.min(work_area.width);
    let eff_min_h = min_size.1.min(work_area.height);
    let target_w = current.width.max(eff_min_w).min(work_area.width);
    let target_h = current.height.max(eff_min_h).min(work_area.height);

    let max_x = work_area
        .x
        .saturating_add(work_area.width.saturating_sub(target_w) as i32);
    let max_y = work_area
        .y
        .saturating_add(work_area.height.saturating_sub(target_h) as i32);

    let target_x = current.x.max(work_area.x).min(max_x);
    let target_y = current.y.max(work_area.y).min(max_y);

    if target_x == current.x
        && target_y == current.y
        && target_w == current.width
        && target_h == current.height
    {
        None
    } else {
        Some(BoundsRect {
            x: target_x,
            y: target_y,
            width: target_w,
            height: target_h,
        })
    }
}

/// Computes a safe physical rectangle centered horizontally around `spec.cursor`
/// and clamped within the monitor's `rcWork` work area.
pub fn compute_detached_window_rect(spec: DetachedWindowSpec) -> BoundsRect {
    let eff_scale = if spec.scale.is_finite() && spec.scale > 0.0 {
        spec.scale
    } else {
        1.0
    };
    let want_w = (spec.logical_size.0.unwrap_or(1180.0).max(520.0) * eff_scale).round() as u32;
    let want_h = (spec.logical_size.1.unwrap_or(780.0).max(420.0) * eff_scale).round() as u32;
    let min_w = (520.0 * eff_scale).round() as u32;
    let min_h = (420.0 * eff_scale).round() as u32;

    let raw_w = want_w.min(spec.work_area.width.max(1));
    let raw_h = want_h.min(spec.work_area.height.max(1));
    let raw_rect = BoundsRect {
        x: spec.cursor.0.saturating_sub((raw_w / 2) as i32),
        y: spec
            .cursor
            .1
            .saturating_sub((18.0 * eff_scale).round() as i32),
        width: raw_w,
        height: raw_h,
    };

    compute_clamped_window_rect(raw_rect, spec.work_area, (min_w, min_h)).unwrap_or(raw_rect)
}

/// Computes normalized `[0.0, 1.0]` tab-strip insertion ratio when dragging a single-tab window
/// over a target Aether window's client rect `(client_x, client_y, client_w, client_h)`.
pub fn compute_redock_drop_ratio(
    cursor: (i32, i32),
    client_rect: (i32, i32, u32, u32),
    scale: f64,
    vertical_tabs_width: f64,
) -> Option<f64> {
    let (cursor_x, cursor_y) = cursor;
    let (client_x, client_y, client_w, client_h) = client_rect;
    if client_w == 0 || client_h == 0 {
        return None;
    }
    let eff_scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    let rel_x = (cursor_x - client_x) as f64;
    let rel_y = (cursor_y - client_y) as f64;
    let w = client_w as f64;
    let h = client_h as f64;
    let edge_tol = 18.0 * eff_scale;

    if vertical_tabs_width > 1.0 {
        let strip_w = vertical_tabs_width * eff_scale;
        if rel_x >= -edge_tol && rel_x <= strip_w + edge_tol && rel_y >= -edge_tol && rel_y <= h {
            return Some((rel_y / h).clamp(0.0, 1.0));
        }
        return None;
    }

    let top_strip_h = 96.0 * eff_scale;
    if rel_x >= -edge_tol && rel_x <= w + edge_tol && rel_y >= -edge_tol && rel_y <= top_strip_h {
        return Some((rel_x / w).clamp(0.0, 1.0));
    }
    None
}

#[cfg(target_os = "windows")]
mod win32_bounds {
    use super::*;
    use tao::platform::windows::WindowExtWindows;
    use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT};
    use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
    use windows::Win32::Graphics::Gdi::{
        ClientToScreen, GetMonitorInfoW, MonitorFromPoint, MonitorFromWindow, HMONITOR,
        MONITORINFO, MONITOR_DEFAULTTONEAREST,
    };
    use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON};
    use windows::Win32::UI::WindowsAndMessaging::{
        GetClientRect, GetCursorPos, GetSystemMetrics, GetTopWindow, GetWindow, GetWindowLongW,
        GetWindowRect, IsIconic, IsWindowVisible, GWL_EXSTYLE, GW_HWNDNEXT, SM_SWAPBUTTON,
        WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
    };

    fn monitor_work_area_and_scale(
        hmon: HMONITOR,
        fallback_scale: f64,
    ) -> Option<(i32, i32, u32, u32, f64)> {
        if hmon.is_invalid() {
            return None;
        }
        // SAFETY: `hmon` was validated non-null above; `mi.cbSize` is initialized to
        // `size_of::<MONITORINFO>()` and `dpi_x`/`dpi_y` point to valid stack locals.
        unsafe {
            let mut mi = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if !GetMonitorInfoW(hmon, &mut mi).as_bool() {
                return None;
            }
            let rc = mi.rcWork;
            let w = (rc.right - rc.left).max(1) as u32;
            let h = (rc.bottom - rc.top).max(1) as u32;
            let mut dpi_x = 96u32;
            let mut dpi_y = 96u32;
            let scale = if GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y).is_ok()
                && dpi_x > 0
            {
                dpi_x as f64 / 96.0
            } else {
                fallback_scale
            };
            Some((rc.left, rc.top, w, h, scale))
        }
    }

    pub fn get_monitor_work_area(window: &Window) -> Option<(i32, i32, u32, u32, f64)> {
        // SAFETY: `window` is a live tao `Window` whose Win32 `HWND` is valid for the
        // duration of this call; `MonitorFromWindow` accepts any HWND safely.
        unsafe {
            let hwnd = HWND(window.hwnd() as *mut _);
            let hmon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
            monitor_work_area_and_scale(hmon, window.scale_factor())
        }
    }

    pub fn get_monitor_work_area_at_point(
        screen_x: i32,
        screen_y: i32,
        fallback_scale: f64,
    ) -> Option<(i32, i32, u32, u32, f64)> {
        // SAFETY: `MonitorFromPoint` takes a value `POINT` and returns a valid `HMONITOR` or null.
        unsafe {
            let hmon = MonitorFromPoint(
                POINT {
                    x: screen_x,
                    y: screen_y,
                },
                MONITOR_DEFAULTTONEAREST,
            );
            monitor_work_area_and_scale(hmon, fallback_scale)
        }
    }

    pub fn get_cursor_screen_pos() -> Option<(i32, i32)> {
        // SAFETY: `pt` is a valid mutable stack `POINT` passed to Win32 `GetCursorPos`.
        unsafe {
            let mut pt = POINT::default();
            if GetCursorPos(&mut pt).is_ok() {
                Some((pt.x, pt.y))
            } else {
                None
            }
        }
    }

    /// Checks whether the logical primary mouse button is currently depressed, respecting
    /// Windows left-handed mouse button swap (`SM_SWAPBUTTON`).
    pub fn is_primary_mouse_button_down() -> bool {
        // SAFETY: `GetSystemMetrics` and `GetAsyncKeyState` are stateless Win32 queries with no pointer args.
        unsafe {
            let swapped = GetSystemMetrics(SM_SWAPBUTTON) != 0;
            let vk = if swapped { VK_RBUTTON } else { VK_LBUTTON };
            (GetAsyncKeyState(vk.0 as i32) as u16 & 0x8000) != 0
        }
    }

    /// Returns `(left, top, width, height)` of the window's client area in physical screen coordinates.
    pub fn get_window_client_screen_rect(window: &Window) -> Option<(i32, i32, u32, u32)> {
        // SAFETY: `window` is a live Win32 window; `rc` and `top_left` are valid stack structs.
        unsafe {
            let hwnd = HWND(window.hwnd() as *mut _);
            let mut rc = RECT::default();
            if GetClientRect(hwnd, &mut rc).is_err() {
                return None;
            }
            let mut top_left = POINT {
                x: rc.left,
                y: rc.top,
            };
            if !ClientToScreen(hwnd, &mut top_left).as_bool() {
                return None;
            }
            let w = (rc.right - rc.left).max(0) as u32;
            let h = (rc.bottom - rc.top).max(0) as u32;
            if w == 0 || h == 0 {
                return None;
            }
            Some((top_left.x, top_left.y, w, h))
        }
    }

    fn is_window_cloaked(hwnd: HWND) -> bool {
        // SAFETY: `cloaked` is a valid stack `u32` matching `DWMWA_CLOAKED` (`size_of::<u32>()`).
        unsafe {
            let mut cloaked: u32 = 0;
            DwmGetWindowAttribute(
                hwnd,
                DWMWA_CLOAKED,
                (&mut cloaked as *mut u32).cast(),
                std::mem::size_of::<u32>() as u32,
            )
            .is_ok()
                && cloaked != 0
        }
    }

    /// Walks top-level windows in true OS Z-order (`GetTopWindow` -> `GW_HWNDNEXT`), skipping
    /// `exclude_hwnd`, hidden/minimized/cloaked/transparent windows, and returns the topmost
    /// candidate HWND under `(screen_x, screen_y)` (or `None` if covered by an unrelated window).
    pub fn find_topmost_window_at_point(
        screen_x: i32,
        screen_y: i32,
        exclude_hwnd: isize,
        candidate_hwnds: &[isize],
    ) -> Option<isize> {
        if candidate_hwnds.is_empty() {
            return None;
        }
        // SAFETY: Walks Win32 top-level window handles starting from `GetTopWindow(None)` via
        // `GW_HWNDNEXT`; each read-only Win32 query handles stale HWNDs gracefully via error return.
        unsafe {
            let mut cur = GetTopWindow(None).ok()?;
            while !cur.is_invalid() {
                let raw = cur.0 as isize;
                if raw != exclude_hwnd && IsWindowVisible(cur).as_bool() && !IsIconic(cur).as_bool()
                {
                    let ex_style = GetWindowLongW(cur, GWL_EXSTYLE) as u32;
                    let is_transparent = (ex_style & WS_EX_TRANSPARENT.0) != 0;
                    let is_tool = (ex_style & WS_EX_TOOLWINDOW.0) != 0;
                    if !is_transparent && !is_tool && !is_window_cloaked(cur) {
                        let mut rc = RECT::default();
                        if GetWindowRect(cur, &mut rc).is_ok()
                            && screen_x >= rc.left
                            && screen_x < rc.right
                            && screen_y >= rc.top
                            && screen_y < rc.bottom
                        {
                            if candidate_hwnds.contains(&raw) {
                                return Some(raw);
                            }
                            // Covered by another visible opaque top-level window above candidates.
                            return None;
                        }
                    }
                }
                match GetWindow(cur, GW_HWNDNEXT) {
                    Ok(next) if !next.is_invalid() => cur = next,
                    _ => break,
                }
            }
            let _ = LPARAM(0);
            None
        }
    }
}

#[cfg(not(target_os = "windows"))]
mod win32_bounds {
    use super::*;

    pub fn get_monitor_work_area(window: &Window) -> Option<(i32, i32, u32, u32, f64)> {
        let mon = window
            .current_monitor()
            .or_else(|| window.primary_monitor())
            .or_else(|| window.available_monitors().next())?;
        let pos = mon.position();
        let size = mon.size();
        Some((pos.x, pos.y, size.width, size.height, mon.scale_factor()))
    }

    pub fn get_monitor_work_area_at_point(
        screen_x: i32,
        screen_y: i32,
        fallback_scale: f64,
    ) -> Option<(i32, i32, u32, u32, f64)> {
        let _ = (screen_x, screen_y, fallback_scale);
        None
    }

    pub fn get_cursor_screen_pos() -> Option<(i32, i32)> {
        None
    }

    pub fn is_primary_mouse_button_down() -> bool {
        false
    }

    pub fn get_window_client_screen_rect(window: &Window) -> Option<(i32, i32, u32, u32)> {
        let pos = window
            .inner_position()
            .or_else(|_| window.outer_position())
            .ok()?;
        let size = window.inner_size();
        Some((pos.x, pos.y, size.width, size.height))
    }

    pub fn find_topmost_window_at_point(
        _screen_x: i32,
        _screen_y: i32,
        _exclude_hwnd: isize,
        candidate_hwnds: &[isize],
    ) -> Option<isize> {
        candidate_hwnds.first().copied()
    }
}

pub use win32_bounds::{
    find_topmost_window_at_point, get_cursor_screen_pos, get_monitor_work_area,
    get_monitor_work_area_at_point, get_window_client_screen_rect, is_primary_mouse_button_down,
};

/// Positions and sizes a window around `(screen_x, screen_y)` using the target monitor's `rcWork`
/// and DPI, always moving BEFORE resizing so mixed-DPI monitors compute sizes at the target DPI.
pub fn position_window_at_point(
    window: &Window,
    screen_x: i32,
    screen_y: i32,
    logical_w: Option<f64>,
    logical_h: Option<f64>,
) {
    let fallback_scale = window.scale_factor();
    let work = get_monitor_work_area_at_point(screen_x, screen_y, fallback_scale)
        .or_else(|| get_monitor_work_area(window));
    let Some((wx, wy, ww, wh, scale)) = work else {
        return;
    };
    let rect = compute_detached_window_rect(DetachedWindowSpec {
        cursor: (screen_x, screen_y),
        logical_size: (logical_w, logical_h),
        work_area: BoundsRect {
            x: wx,
            y: wy,
            width: ww,
            height: wh,
        },
        scale,
    });
    // Move before resize so Windows applies the target monitor's DPI before sizing client bounds.
    window.set_outer_position(PhysicalPosition::new(rect.x, rect.y));
    window.set_inner_size(PhysicalSize::new(rect.width, rect.height));
}

/// Clamps an unmaximized window to its current monitor's `rcWork` without forcing arbitrary shrinking.
pub fn clamp_window_to_monitor(window: &Window) {
    if window.is_maximized() || window.fullscreen().is_some() {
        return;
    }
    let Some((wx, wy, ww, wh, scale)) = get_monitor_work_area(window) else {
        return;
    };
    let Ok(pos) = window.outer_position() else {
        return;
    };
    let size = window.inner_size();
    let min_w = (520.0 * scale).round() as u32;
    let min_h = (360.0 * scale).round() as u32;
    if let Some(next) = compute_clamped_window_rect(
        BoundsRect {
            x: pos.x,
            y: pos.y,
            width: size.width,
            height: size.height,
        },
        BoundsRect {
            x: wx,
            y: wy,
            width: ww,
            height: wh,
        },
        (min_w, min_h),
    ) {
        if next.x != pos.x || next.y != pos.y {
            window.set_outer_position(PhysicalPosition::new(next.x, next.y));
        }
        if next.width != size.width || next.height != size.height {
            window.set_inner_size(PhysicalSize::new(next.width, next.height));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        compute_clamped_window_rect, compute_detached_window_rect, compute_redock_drop_ratio,
        BoundsRect, DetachedWindowSpec,
    };

    #[test]
    fn compute_clamped_window_rect_respects_rc_work_without_forced_shrink() {
        let primary = BoundsRect {
            x: 0,
            y: 0,
            width: 1920,
            height: 1032,
        };
        // Window fitting cleanly in rcWork needs no change (no forced 94%/92% shrink).
        assert_eq!(
            compute_clamped_window_rect(
                BoundsRect {
                    x: 100,
                    y: 100,
                    width: 1280,
                    height: 820,
                },
                primary,
                (520, 360),
            ),
            None
        );

        // Off-screen negative origin is pulled onto rcWork.
        assert_eq!(
            compute_clamped_window_rect(
                BoundsRect {
                    x: -300,
                    y: -100,
                    width: 1000,
                    height: 700,
                },
                primary,
                (520, 360),
            ),
            Some(BoundsRect {
                x: 0,
                y: 0,
                width: 1000,
                height: 700,
            })
        );

        // Oversized window is clamped strictly to rcWork.
        assert_eq!(
            compute_clamped_window_rect(
                BoundsRect {
                    x: 200,
                    y: 100,
                    width: 2200,
                    height: 1200,
                },
                primary,
                (520, 360),
            ),
            Some(BoundsRect {
                x: 0,
                y: 0,
                width: 1920,
                height: 1032,
            })
        );

        // Secondary monitor with positive offset rcWork.
        let secondary = BoundsRect {
            x: 1920,
            y: 0,
            width: 1920,
            height: 1040,
        };
        assert_eq!(
            compute_clamped_window_rect(
                BoundsRect {
                    x: 3500,
                    y: 900,
                    width: 900,
                    height: 600,
                },
                secondary,
                (520, 360),
            ),
            Some(BoundsRect {
                x: 2940,
                y: 440,
                width: 900,
                height: 600,
            })
        );
    }

    #[test]
    fn compute_detached_window_rect_places_near_cursor_and_clamps_multimonitor() {
        let r1 = compute_detached_window_rect(DetachedWindowSpec {
            cursor: (960, 120),
            logical_size: (None, None),
            work_area: BoundsRect {
                x: 0,
                y: 0,
                width: 1920,
                height: 1032,
            },
            scale: 1.0,
        });
        assert!(r1.x >= 0 && r1.x + r1.width as i32 <= 1920);
        assert!(r1.y >= 0 && r1.y + r1.height as i32 <= 1032);

        let r2 = compute_detached_window_rect(DetachedWindowSpec {
            cursor: (2500, 300),
            logical_size: (Some(900.0), Some(600.0)),
            work_area: BoundsRect {
                x: 1920,
                y: 0,
                width: 1920,
                height: 1040,
            },
            scale: 1.0,
        });
        assert!(r2.x >= 1920 && r2.x + r2.width as i32 <= 3840);
        assert!(r2.y >= 0 && r2.y + r2.height as i32 <= 1040);
    }

    #[test]
    fn compute_redock_drop_ratio_handles_horizontal_vertical_dpi_and_edge_forgiveness() {
        assert_eq!(
            compute_redock_drop_ratio((600, 40), (100, 20, 1000, 800), 1.0, 0.0),
            Some(0.5)
        );
        assert_eq!(
            compute_redock_drop_ratio((95, 40), (100, 20, 1000, 800), 1.0, 0.0),
            Some(0.0)
        );
        assert_eq!(
            compute_redock_drop_ratio((500, -12), (0, 0, 1000, 800), 1.0, 0.0),
            Some(0.5)
        );
        assert_eq!(
            compute_redock_drop_ratio((500, 144), (0, 0, 1000, 800), 1.5, 0.0),
            Some(0.5)
        );
        assert_eq!(
            compute_redock_drop_ratio((500, 150), (0, 0, 1000, 800), 1.5, 0.0),
            None
        );
        assert_eq!(
            compute_redock_drop_ratio((180, 450), (100, 50, 1200, 800), 1.0, 220.0),
            Some(0.5)
        );
        assert_eq!(
            compute_redock_drop_ratio((700, 80), (100, 50, 1200, 800), 1.0, 220.0),
            None
        );
        assert_eq!(
            compute_redock_drop_ratio((700, 450), (100, 50, 1200, 800), 1.0, 220.0),
            None
        );
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn get_monitor_work_area_returns_valid_rc_work_on_windows() {
        let (_wx, _wy, w, h, scale) = super::get_monitor_work_area_at_point(0, 0, 1.0)
            .expect("GetMonitorInfoW must succeed with initialized MONITORINFO.cbSize");
        assert!(w > 0 && h > 0, "expected positive work area, got {w}x{h}");
        assert!(scale.is_finite() && scale > 0.0, "invalid scale: {scale}");
    }
}
