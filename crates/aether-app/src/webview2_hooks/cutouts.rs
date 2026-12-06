/// Rectangle (logical CSS pixels) representing a floating UI overlay cutout on top of a tab WebView2.
#[derive(Debug, Clone, serde::Deserialize)]
pub struct OverlayCutoutRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    #[serde(default)]
    pub radius: f64,
    #[serde(default)]
    pub persistent: bool,
    #[serde(default)]
    pub kind: Option<String>,
}

/// Clamps a CSS border-radius (in logical pixels) scaled to physical pixels against half of the
/// minimum cutout dimension so `rounded-full` (`9999px`) pills never produce oversized Win32
/// `CreateRoundRectRgn` ellipses that clip pill text.
pub fn clamp_cutout_radius(radius: f64, scale_factor: f64, rect_w: i32, rect_h: i32) -> i32 {
    if !radius.is_finite() || !scale_factor.is_finite() || scale_factor <= 0.0 {
        return 0;
    }
    let max_rad = rect_w.min(rect_h).max(0) / 2;
    let raw = (radius * scale_factor).round().max(0.0) as i32;
    raw.min(max_rad)
}

/// Returns true if a single cutout rectangle covers the entire child WebView2 HWND,
/// which would carve an empty `SetWindowRgn` and blank out the live webpage.
/// Intentional full-viewport hiding uses `window:set-overlay-visible(true)` instead.
pub fn is_full_viewport_cutout(
    l: i32,
    t: i32,
    r: i32,
    b: i32,
    phys_w: i32,
    phys_h: i32,
) -> bool {
    phys_w > 0 && phys_h > 0 && l <= 0 && t <= 0 && r >= phys_w && b >= phys_h
}

#[cfg(target_os = "windows")]
mod imp {
    use super::{clamp_cutout_radius, OverlayCutoutRect};
    use tao::platform::windows::WindowExtWindows;
    use tao::window::Window;
    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Gdi::{
        CombineRgn, CreateRectRgn, CreateRoundRectRgn, DeleteObject, SetWindowRgn, RGN_DIFF,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        SetWindowPos, HWND_TOP, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
    };
    use wry::{WebView, WebViewExtWindows};

    /// Synchronously positions, sizes, and clips a tab WebView2 container HWND + controller in
    /// exact physical pixels without `SWP_ASYNCWINDOWPOS` or extra erase redraws (`bRedraw = false`),
    /// eliminating black boxes and resize/scroll flicker.
    #[allow(clippy::too_many_arguments)]
    pub fn set_tab_webview_bounds_and_cutouts_sync(
        webview: &WebView,
        phys_x: i32,
        phys_y: i32,
        phys_w: i32,
        phys_h: i32,
        scale_factor: f64,
        cutouts: &[OverlayCutoutRect],
        redraw_rgn: bool,
        corner_radius: i32,
    ) {
        let w = phys_w.max(1);
        let h = phys_h.max(1);
        unsafe {
            let controller = webview.controller();
            let mut hwnd = windows::Win32::Foundation::HWND::default();
            if controller.ParentWindow(&mut hwnd).is_ok() && !hwnd.is_invalid() {
                let _ = SetWindowPos(hwnd, None, phys_x, phys_y, w, h, SWP_NOACTIVATE | SWP_NOZORDER);
                apply_rgn_to_hwnd(
                    hwnd,
                    phys_x as f64,
                    phys_y as f64,
                    w,
                    h,
                    scale_factor,
                    cutouts,
                    redraw_rgn,
                    corner_radius,
                );
            }
            let _ = controller.SetBounds(RECT {
                left: 0,
                top: 0,
                right: w,
                bottom: h,
            });
        }
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn apply_rgn_to_hwnd(
        hwnd: windows::Win32::Foundation::HWND,
        child_phys_x: f64,
        child_phys_y: f64,
        phys_w: i32,
        phys_h: i32,
        scale_factor: f64,
        cutouts: &[OverlayCutoutRect],
        redraw: bool,
        corner_radius: i32,
    ) {
        if phys_w <= 0 || phys_h <= 0 || !scale_factor.is_finite() || scale_factor <= 0.0 {
            let _ = SetWindowRgn(hwnd, None, redraw);
            return;
        }
        let outer_rad = clamp_cutout_radius(corner_radius.max(0) as f64, scale_factor, phys_w, phys_h);
        if cutouts.is_empty() && outer_rad == 0 {
            let _ = SetWindowRgn(hwnd, None, redraw);
            return;
        }

        let full_rgn = if outer_rad > 0 {
            CreateRoundRectRgn(0, 0, phys_w + 1, phys_h + 1, outer_rad * 2, outer_rad * 2)
        } else {
            CreateRectRgn(0, 0, phys_w, phys_h)
        };
        let mut carved_any = false;

        for rect in cutouts {
            if rect.width <= 0.0 || rect.height <= 0.0 {
                continue;
            }
            let l = (((rect.x * scale_factor) - child_phys_x).floor() as i32 - 1).clamp(0, phys_w);
            let t = (((rect.y * scale_factor) - child_phys_y).floor() as i32 - 1).clamp(0, phys_h);
            let r = ((((rect.x + rect.width) * scale_factor) - child_phys_x).ceil() as i32 + 1)
                .clamp(0, phys_w);
            let b = ((((rect.y + rect.height) * scale_factor) - child_phys_y).ceil() as i32 + 1)
                .clamp(0, phys_h);

            if r <= l || b <= t {
                continue;
            }
            if super::is_full_viewport_cutout(l, t, r, b, phys_w, phys_h) {
                continue;
            }

            let rad = clamp_cutout_radius(rect.radius, scale_factor, r - l, b - t);
            let hole = if rad > 0 {
                CreateRoundRectRgn(l, t, r + 1, b + 1, rad * 2, rad * 2)
            } else {
                CreateRectRgn(l, t, r, b)
            };
            CombineRgn(Some(full_rgn), Some(full_rgn), Some(hole), RGN_DIFF);
            let _ = DeleteObject(hole.into());
            carved_any = true;
        }

        if !carved_any && outer_rad == 0 {
            let _ = DeleteObject(full_rgn.into());
            let _ = SetWindowRgn(hwnd, None, redraw);
        } else {
            let res = SetWindowRgn(hwnd, Some(full_rgn), redraw);
            if res == 0 {
                let _ = DeleteObject(full_rgn.into());
            }
        }
    }

    /// Carves rounded transparent cutouts out of a child WebView2 container HWND using
    /// Win32 `SetWindowRgn` so floating Chrome UI popovers, dropdowns, context menus,
    /// modals, toasts, and status pills render live at 60 FPS above playing video without freezing.
    #[allow(clippy::too_many_arguments)]
    pub fn apply_webview_cutouts(
        webview: &WebView,
        child_logical_x: f64,
        child_logical_y: f64,
        child_logical_w: f64,
        child_logical_h: f64,
        scale_factor: f64,
        cutouts: &[OverlayCutoutRect],
        corner_radius: i32,
    ) {
        unsafe {
            let mut hwnd = windows::Win32::Foundation::HWND::default();
            if webview.controller().ParentWindow(&mut hwnd).is_err() || hwnd.is_invalid() {
                return;
            }
            if child_logical_w <= 0.0
                || child_logical_h <= 0.0
                || !scale_factor.is_finite()
                || scale_factor <= 0.0
            {
                let _ = SetWindowRgn(hwnd, None, true);
                return;
            }
            let phys_x = (child_logical_x * scale_factor).round();
            let phys_y = (child_logical_y * scale_factor).round();
            let phys_w = (child_logical_w * scale_factor).round().max(1.0) as i32;
            let phys_h = (child_logical_h * scale_factor).round().max(1.0) as i32;
            apply_rgn_to_hwnd(
                hwnd,
                phys_x,
                phys_y,
                phys_w,
                phys_h,
                scale_factor,
                cutouts,
                true,
                corner_radius,
            );
        }
    }

    /// Synchronously resizes both the WebView2 container HWND and its `ICoreWebView2Controller`
    /// bounds to match the parent client rect `(width x height)`, bypassing wry's parent subclass
    /// which gets detached when sibling child webviews are dropped.
    pub fn sync_webview_to_client_rect(webview: &WebView, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        let w = width.min(i32::MAX as u32) as i32;
        let h = height.min(i32::MAX as u32) as i32;
        unsafe {
            let controller = webview.controller();
            let mut hwnd = windows::Win32::Foundation::HWND::default();
            if controller.ParentWindow(&mut hwnd).is_ok() && !hwnd.is_invalid() {
                let _ = SetWindowPos(hwnd, None, 0, 0, w, h, SWP_NOACTIVATE | SWP_NOZORDER);
            }
            let _ = controller.SetBounds(RECT {
                left: 0,
                top: 0,
                right: w,
                bottom: h,
            });
        }
    }

    /// Notifies the WebView2 controller that its parent window moved so native popups/dropdowns
    /// remain anchored correctly.
    pub fn notify_parent_position_changed(webview: &WebView) {
        let _ = unsafe { webview.controller().NotifyParentWindowPositionChanged() };
    }

    pub fn send_webview_to_bottom(webview: &WebView) {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::HWND_BOTTOM;
        unsafe {
            let mut hwnd = HWND::default();
            if webview.controller().ParentWindow(&mut hwnd).is_ok() && !hwnd.is_invalid() {
                let _ = SetWindowPos(
                    hwnd,
                    Some(HWND_BOTTOM),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
        }
    }

    /// Reparents an existing live child WebView2 container HWND & controller into `new_window`
    /// directly via Win32 `SetParent` + `ICoreWebView2Controller::SetParentWindow`, bypassing
    /// `wry::reparent()`'s stale `self.parent` behavior and keeping live session/DOM/video intact.
    pub fn reparent_tab_webview(webview: &WebView, new_window: &Window) -> Result<(), String> {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::{SetParent, SWP_FRAMECHANGED};

        let new_parent_hwnd = HWND(new_window.hwnd() as *mut core::ffi::c_void);
        if new_parent_hwnd.is_invalid() {
            return Err("Target window HWND is invalid".into());
        }
        unsafe {
            let controller = webview.controller();
            let mut child_hwnd = HWND::default();
            controller
                .ParentWindow(&mut child_hwnd)
                .map_err(|e| format!("Failed to query WebView2 container HWND: {e}"))?;
            if child_hwnd.is_invalid() {
                return Err("WebView2 container HWND is invalid".into());
            }
            SetParent(child_hwnd, Some(new_parent_hwnd))
                .map_err(|e| format!("SetParent failed: {e}"))?;
            let _ = controller.SetParentWindow(child_hwnd);
            let _ = SetWindowRgn(child_hwnd, None, false);
            let _ = SetWindowPos(
                child_hwnd,
                Some(HWND_TOP),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
            let _ = controller.NotifyParentWindowPositionChanged();
        }
        Ok(())
    }
}

#[cfg(not(target_os = "windows"))]
mod imp {
    use super::OverlayCutoutRect;
    use tao::window::Window;
    use wry::WebView;

    #[allow(clippy::too_many_arguments)]
    pub fn set_tab_webview_bounds_and_cutouts_sync(
        _webview: &WebView,
        _phys_x: i32,
        _phys_y: i32,
        _phys_w: i32,
        _phys_h: i32,
        _scale_factor: f64,
        _cutouts: &[OverlayCutoutRect],
        _redraw_rgn: bool,
        _corner_radius: i32,
    ) {
    }

    #[allow(clippy::too_many_arguments)]
    pub fn apply_webview_cutouts(
        _webview: &WebView,
        _child_logical_x: f64,
        _child_logical_y: f64,
        _child_logical_w: f64,
        _child_logical_h: f64,
        _scale_factor: f64,
        _cutouts: &[OverlayCutoutRect],
        _corner_radius: i32,
    ) {
    }

    pub fn sync_webview_to_client_rect(_webview: &WebView, _width: u32, _height: u32) {}

    pub fn notify_parent_position_changed(_webview: &WebView) {}

    pub fn reparent_tab_webview(_webview: &WebView, _new_window: &Window) -> Result<(), String> {
        Err("reparent unsupported on non-Windows".into())
    }

    pub fn send_webview_to_bottom(_webview: &WebView) {}
}

pub use imp::{
    apply_webview_cutouts, notify_parent_position_changed, reparent_tab_webview,
    send_webview_to_bottom, set_tab_webview_bounds_and_cutouts_sync, sync_webview_to_client_rect,
};

#[cfg(test)]
mod tests {
    use super::{clamp_cutout_radius, is_full_viewport_cutout};

    #[test]
    fn clamp_cutout_radius_caps_rounded_full_to_half_min_dimension() {
        // 300x32 pill with Tailwind rounded-full (9999px) must clamp to 16, not 19998
        assert_eq!(clamp_cutout_radius(9999.0, 1.0, 300, 32), 16);
        assert_eq!(clamp_cutout_radius(9999.0, 1.5, 450, 48), 24);
        assert_eq!(clamp_cutout_radius(12.0, 1.0, 200, 100), 12);
        assert_eq!(clamp_cutout_radius(-5.0, 1.0, 200, 100), 0);
        // Viewport stage corner radius scales cleanly with DPI
        assert_eq!(clamp_cutout_radius(12.0, 1.25, 1600, 900), 15);
    }

    #[test]
    fn is_full_viewport_cutout_blocks_full_screen_scrims_only() {
        assert!(is_full_viewport_cutout(0, 0, 1440, 816, 1440, 816));
        assert!(is_full_viewport_cutout(-1, -1, 1441, 817, 1440, 816));
        // Normal popovers, menus, and centered modals must pass through
        assert!(!is_full_viewport_cutout(1080, 12, 1428, 520, 1440, 816));
        assert!(!is_full_viewport_cutout(420, 90, 1020, 560, 1440, 816));
        assert!(!is_full_viewport_cutout(0, 0, 0, 0, 0, 0));
    }
}
