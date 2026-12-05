//! Window bounds clamping helpers so borderless/restored windows stay inside monitor work areas.

use tao::dpi::{PhysicalPosition as TaoPhysicalPosition, PhysicalSize as TaoPhysicalSize};
use tao::window::Window;

/// Computes a clamped physical `(x, y, width, height)` rectangle so a restored or newly created
/// borderless window never overflows off-screen (keeping top-right window controls reachable).
/// Returns `None` when the current rect already sits comfortably inside the work area and does
/// not need shrinking.
#[allow(clippy::too_many_arguments)]
pub fn compute_clamped_window_rect(
    win_x: i32,
    win_y: i32,
    win_w: u32,
    win_h: u32,
    mon_x: i32,
    mon_y: i32,
    mon_w: u32,
    mon_h: u32,
    scale_factor: f64,
    min_w: u32,
    min_h: u32,
    shrink_if_near_full: bool,
) -> Option<(i32, i32, u32, u32)> {
    if mon_w == 0 || mon_h == 0 || win_w == 0 || win_h == 0 {
        return None;
    }

    let scale = if scale_factor.is_finite() && scale_factor > 0.0 {
        scale_factor
    } else {
        1.0
    };
    let taskbar_margin = (48.0 * scale).round() as u32;
    let work_h = mon_h
        .saturating_sub(taskbar_margin)
        .max(min_h.min(mon_h))
        .max(1);

    let effective_min_w = min_w.min(mon_w).max(1);
    let effective_min_h = min_h.min(work_h).max(1);

    let max_w = (((mon_w as f64) * 0.94).round() as u32).clamp(effective_min_w, mon_w);
    let max_h = (((work_h as f64) * 0.92).round() as u32).clamp(effective_min_h, work_h);

    let near_full = shrink_if_near_full
        && (win_w >= mon_w.saturating_sub(16) || win_h >= work_h.saturating_sub(16));

    let (target_w, target_h, center_requested) = if near_full {
        let w = (((mon_w as f64) * 0.82).round().min(1360.0 * scale) as u32)
            .clamp(effective_min_w, max_w);
        let h = (((work_h as f64) * 0.82).round().min(860.0 * scale) as u32)
            .clamp(effective_min_h, max_h);
        (w, h, true)
    } else {
        (win_w.min(max_w), win_h.min(max_h), false)
    };

    let mut target_x = if center_requested {
        mon_x + ((mon_w.saturating_sub(target_w)) / 2) as i32
    } else {
        win_x
    };
    let mut target_y = if center_requested {
        mon_y + ((work_h.saturating_sub(target_h)) / 2) as i32
    } else {
        win_y
    };

    let max_x = mon_x + (mon_w.saturating_sub(target_w)) as i32;
    let max_y = mon_y + (work_h.saturating_sub(target_h)) as i32;
    target_x = target_x.clamp(mon_x, max_x.max(mon_x));
    target_y = target_y.clamp(mon_y, max_y.max(mon_y));

    if !center_requested
        && target_x == win_x
        && target_y == win_y
        && target_w == win_w
        && target_h == win_h
    {
        None
    } else {
        Some((target_x, target_y, target_w, target_h))
    }
}

/// Computes a physical `(x, y, width, height)` rectangle for a newly detached window so its
/// top-left tab strip sits near `(cursor_x, cursor_y)` while remaining strictly inside the
/// target monitor's usable work area.
#[allow(clippy::too_many_arguments)]
pub fn compute_detached_window_rect(
    cursor_x: i32,
    cursor_y: i32,
    pref_w: u32,
    pref_h: u32,
    mon_x: i32,
    mon_y: i32,
    mon_w: u32,
    mon_h: u32,
    scale_factor: f64,
    min_w: u32,
    min_h: u32,
) -> (i32, i32, u32, u32) {
    let scale = if scale_factor.is_finite() && scale_factor > 0.0 {
        scale_factor
    } else {
        1.0
    };
    let offset_x = (180.0 * scale).round() as i32;
    let offset_y = (18.0 * scale).round() as i32;
    let raw_x = cursor_x.saturating_sub(offset_x);
    let raw_y = cursor_y.saturating_sub(offset_y);
    let w = pref_w.max(min_w);
    let h = pref_h.max(min_h);

    compute_clamped_window_rect(
        raw_x,
        raw_y,
        w,
        h,
        mon_x,
        mon_y,
        mon_w,
        mon_h,
        scale,
        min_w,
        min_h,
        true,
    )
    .unwrap_or((raw_x, raw_y, w, h))
}

/// Positions a newly created detached window around the screen drop coordinates `(cursor_x, cursor_y)`
/// on the matching monitor, clamping to work area bounds.
pub fn position_window_at_point(
    window: &Window,
    cursor_x: i32,
    cursor_y: i32,
    pref_w: Option<u32>,
    pref_h: Option<u32>,
) {
    let monitor = window
        .available_monitors()
        .find(|m| {
            let mp = m.position();
            let ms = m.size();
            cursor_x >= mp.x
                && cursor_x < mp.x.saturating_add(ms.width as i32)
                && cursor_y >= mp.y
                && cursor_y < mp.y.saturating_add(ms.height as i32)
        })
        .or_else(|| window.current_monitor())
        .or_else(|| window.primary_monitor());

    let Some(monitor) = monitor else {
        return;
    };

    let mon_pos = monitor.position();
    let mon_size = monitor.size();
    let scale = monitor.scale_factor();
    let cur_size = window.inner_size();
    let target_w = pref_w.unwrap_or(cur_size.width).max(1);
    let target_h = pref_h.unwrap_or(cur_size.height).max(1);
    let min_w = (760.0 * scale).round() as u32;
    let min_h = (520.0 * scale).round() as u32;

    let (x, y, w, h) = compute_detached_window_rect(
        cursor_x,
        cursor_y,
        target_w,
        target_h,
        mon_pos.x,
        mon_pos.y,
        mon_size.width,
        mon_size.height,
        scale,
        min_w,
        min_h,
    );
    window.set_inner_size(TaoPhysicalSize::new(w, h));
    window.set_outer_position(TaoPhysicalPosition::new(x, y));
}

/// Queries the current cursor position in virtual screen coordinates.
pub fn get_cursor_screen_pos() -> Option<(i32, i32)> {
    #[cfg(target_os = "windows")]
    {
        use windows::Win32::Foundation::POINT;
        use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
        let mut pt = POINT::default();
        if unsafe { GetCursorPos(&mut pt) }.is_ok() {
            return Some((pt.x, pt.y));
        }
        None
    }
    #[cfg(not(target_os = "windows"))]
    {
        None
    }
}

/// Ensures the native window fits inside its current monitor's usable work area and optionally
/// shrinks oversized restored windows so the top-right window controls stay visible.
pub fn clamp_window_to_monitor(window: &Window, shrink_if_near_full: bool) {
    if window.is_maximized() || window.is_minimized() || window.fullscreen().is_some() {
        return;
    }
    let Some(monitor) = window.current_monitor() else {
        return;
    };
    let Ok(pos) = window.outer_position() else {
        return;
    };
    let size = window.inner_size();
    let mon_pos = monitor.position();
    let mon_size = monitor.size();
    let scale = window.scale_factor();
    let min_w = (760.0 * scale).round() as u32;
    let min_h = (520.0 * scale).round() as u32;

    if let Some((x, y, w, h)) = compute_clamped_window_rect(
        pos.x,
        pos.y,
        size.width,
        size.height,
        mon_pos.x,
        mon_pos.y,
        mon_size.width,
        mon_size.height,
        scale,
        min_w,
        min_h,
        shrink_if_near_full,
    ) {
        window.set_inner_size(TaoPhysicalSize::new(w, h));
        window.set_outer_position(TaoPhysicalPosition::new(x, y));
    }
}

#[cfg(test)]
mod tests {
    use super::{compute_clamped_window_rect, compute_detached_window_rect};

    #[test]
    fn preserves_window_cleanly_inside_large_monitor() {
        let res = compute_clamped_window_rect(
            200, 100, 1400, 900, 0, 0, 2560, 1440, 1.0, 760, 520, true,
        );
        assert_eq!(res, None);
    }

    #[test]
    fn clamps_oversized_window_to_small_monitor_width() {
        let res = compute_clamped_window_rect(
            100, 40, 1400, 900, 0, 0, 1280, 1024, 1.0, 760, 520, false,
        );
        let (x, y, w, h) = res.expect("expected clamp on 1280px wide monitor");
        assert!(w <= 1203, "expected width <= 1203, got {w}");
        assert!(x >= 0 && x + w as i32 <= 1280);
        assert!(y >= 0 && y + h as i32 <= 976);
    }

    #[test]
    fn shrinks_and_centers_when_restored_rect_is_near_fullscreen() {
        let res = compute_clamped_window_rect(
            0, 0, 2560, 1388, 0, 0, 2560, 1440, 1.0, 760, 520, true,
        );
        let (x, y, w, h) = res.expect("expected shrink from near-fullscreen");
        assert_eq!((w, h), (1360, 860));
        assert!(x > 0 && y > 0);
        assert!(x + w as i32 <= 2560);
    }

    #[test]
    fn clamps_window_shifted_off_right_edge_back_into_monitor() {
        let res = compute_clamped_window_rect(
            1900, 50, 1200, 800, 0, 0, 2560, 1440, 1.0, 760, 520, false,
        );
        let (x, y, w, h) = res.expect("expected off-screen x clamp");
        assert_eq!((w, h), (1200, 800));
        assert_eq!((x, y), (1360, 50));
        assert!(x + w as i32 <= 2560);
    }

    #[test]
    fn compute_detached_window_rect_places_near_cursor_and_clamps_multimonitor() {
        // Normal drop on primary 2560x1440 monitor
        let (x, y, w, h) = compute_detached_window_rect(
            800, 300, 1280, 820, 0, 0, 2560, 1440, 1.0, 760, 520,
        );
        assert_eq!((x, y, w, h), (620, 282, 1280, 820));

        // Near bottom-right edge: clamped inside monitor work area
        let (x2, y2, w2, h2) = compute_detached_window_rect(
            2500, 1380, 1280, 820, 0, 0, 2560, 1440, 1.0, 760, 520,
        );
        assert!(x2 >= 0 && x2 + w2 as i32 <= 2560);
        assert!(y2 >= 0 && y2 + h2 as i32 <= 1392);

        // Secondary monitor to the left with negative coordinates
        let (x3, y3, w3, h3) = compute_detached_window_rect(
            -1800, 100, 1200, 800, -1920, 0, 1920, 1080, 1.0, 760, 520,
        );
        assert!(x3 >= -1920 && x3 + w3 as i32 <= 0);
        assert!(y3 >= 0 && y3 + h3 as i32 <= 1032);
    }
}
