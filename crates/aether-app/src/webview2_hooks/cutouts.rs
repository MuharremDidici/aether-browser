/// Rectangle (logical CSS pixels) representing a floating UI overlay cutout on top of a tab WebView2.
#[derive(Debug, Clone, serde::Deserialize)]
pub struct OverlayCutoutRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    #[serde(default)]
    pub radius: f64,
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

#[cfg(target_os = "windows")]
mod imp {
    use super::{clamp_cutout_radius, OverlayCutoutRect};
    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Gdi::{
        CombineRgn, CreateRectRgn, CreateRoundRectRgn, DeleteObject, SetWindowRgn, RGN_DIFF,
    };
    use windows::Win32::UI::WindowsAndMessaging::{SetWindowPos, SWP_NOACTIVATE, SWP_NOZORDER};
    use wry::{WebView, WebViewExtWindows};

    /// Carves rounded transparent cutouts out of a child WebView2 container HWND using
    /// Win32 `SetWindowRgn` so floating Chrome UI popovers, dropdowns, context menus,
    /// modals, toasts, and status pills render live at 60 FPS above playing video without freezing.
    pub fn apply_webview_cutouts(
        webview: &WebView,
        child_logical_x: f64,
        child_logical_y: f64,
        child_logical_w: f64,
        child_logical_h: f64,
        scale_factor: f64,
        cutouts: &[OverlayCutoutRect],
    ) {
        unsafe {
            let mut hwnd = windows::Win32::Foundation::HWND::default();
            if webview.controller().ParentWindow(&mut hwnd).is_err() || hwnd.is_invalid() {
                return;
            }
            if cutouts.is_empty()
                || child_logical_w <= 0.0
                || child_logical_h <= 0.0
                || !scale_factor.is_finite()
                || scale_factor <= 0.0
            {
                let _ = SetWindowRgn(hwnd, None, true);
                return;
            }

            let phys_w = (child_logical_w * scale_factor).round().max(1.0) as i32;
            let phys_h = (child_logical_h * scale_factor).round().max(1.0) as i32;
            let full_rgn = CreateRectRgn(0, 0, phys_w, phys_h);
            let mut carved_any = false;

            for rect in cutouts {
                if rect.width <= 0.0 || rect.height <= 0.0 {
                    continue;
                }
                let l = (((rect.x - child_logical_x) * scale_factor).floor() as i32 - 1)
                    .clamp(0, phys_w);
                let t = (((rect.y - child_logical_y) * scale_factor).floor() as i32 - 1)
                    .clamp(0, phys_h);
                let r = (((rect.x + rect.width - child_logical_x) * scale_factor).ceil() as i32
                    + 1)
                .clamp(0, phys_w);
                let b = (((rect.y + rect.height - child_logical_y) * scale_factor).ceil() as i32
                    + 1)
                .clamp(0, phys_h);

                if r <= l || b <= t {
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

            if !carved_any {
                let _ = DeleteObject(full_rgn.into());
                let _ = SetWindowRgn(hwnd, None, true);
            } else {
                let res = SetWindowRgn(hwnd, Some(full_rgn), true);
                if res == 0 {
                    let _ = DeleteObject(full_rgn.into());
                }
            }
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
}

#[cfg(not(target_os = "windows"))]
mod imp {
    use super::OverlayCutoutRect;
    use wry::WebView;

    pub fn apply_webview_cutouts(
        _webview: &WebView,
        _child_logical_x: f64,
        _child_logical_y: f64,
        _child_logical_w: f64,
        _child_logical_h: f64,
        _scale_factor: f64,
        _cutouts: &[OverlayCutoutRect],
    ) {
    }

    pub fn sync_webview_to_client_rect(_webview: &WebView, _width: u32, _height: u32) {}

    pub fn notify_parent_position_changed(_webview: &WebView) {}
}

pub use imp::{apply_webview_cutouts, notify_parent_position_changed, sync_webview_to_client_rect};

#[cfg(test)]
mod tests {
    use super::clamp_cutout_radius;

    #[test]
    fn clamp_cutout_radius_caps_rounded_full_to_half_min_dimension() {
        // 300x32 pill with Tailwind rounded-full (9999px) must clamp to 16, not 19998
        assert_eq!(clamp_cutout_radius(9999.0, 1.0, 300, 32), 16);
        assert_eq!(clamp_cutout_radius(9999.0, 1.5, 450, 48), 24);
        assert_eq!(clamp_cutout_radius(12.0, 1.0, 200, 100), 12);
        assert_eq!(clamp_cutout_radius(-5.0, 1.0, 200, 100), 0);
    }
}
