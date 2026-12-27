//! Platform Win32 GDI `SetWindowRgn`, bounds synchronization, Z-order, and reparenting helpers.

#[cfg(target_os = "windows")]
mod imp {
    use super::super::region::{self, OverlayCutoutRect, RegionSignature, ZeroCutoutDecision};
    use crate::webview2_hooks::AsWebViewRef;
    use tao::platform::windows::WindowExtWindows;
    use tao::window::Window;
    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Gdi::{
        CombineRgn, CreateRectRgn, CreateRoundRectRgn, DeleteObject, SetWindowRgn, RGN_DIFF,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        SetWindowPos, HWND_TOP, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
    };

    /// Synchronously positions, sizes, and clips a tab WebView2 container HWND + controller in
    /// exact physical pixels without `SWP_ASYNCWINDOWPOS` or extra erase redraws (`bRedraw = false`),
    /// eliminating black boxes and resize/scroll flicker.
    #[allow(clippy::too_many_arguments)]
    pub fn set_tab_webview_bounds_and_cutouts_sync<W: AsWebViewRef + ?Sized>(
        webview: &W,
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
        // SAFETY: Called on the UI thread owning `webview`'s Win32 container HWND and COM controller.
        unsafe {
            let Some(controller) = webview.wv_controller() else {
                return;
            };
            let mut hwnd = windows::Win32::Foundation::HWND::default();
            if controller.ParentWindow(&mut hwnd).is_ok() && !hwnd.is_invalid() {
                let hwnd_key = hwnd.0 as isize;
                let target_bounds = (phys_x, phys_y, w, h);
                let bounds_changed = !region::bounds_cache_matches(hwnd_key, target_bounds);
                if bounds_changed {
                    let _ = SetWindowPos(
                        hwnd,
                        None,
                        phys_x,
                        phys_y,
                        w,
                        h,
                        SWP_NOACTIVATE | SWP_NOZORDER,
                    );
                    let _ = controller.SetBounds(RECT {
                        left: 0,
                        top: 0,
                        right: w,
                        bottom: h,
                    });
                    region::bounds_cache_record(hwnd_key, target_bounds);
                }
                let effective_redraw =
                    region::should_redraw_cutout_region(redraw_rgn, bounds_changed);
                apply_rgn_to_hwnd(
                    hwnd,
                    phys_x,
                    phys_y,
                    w,
                    h,
                    scale_factor,
                    cutouts,
                    effective_redraw,
                    corner_radius,
                );
            } else {
                let _ = controller.SetBounds(RECT {
                    left: 0,
                    top: 0,
                    right: w,
                    bottom: h,
                });
            }
        }
    }

    /// Carves cutout regions into `hwnd` via Win32 GDI `SetWindowRgn`.
    ///
    /// # Safety
    /// Caller must invoke on the UI thread owning `hwnd` with a valid live window handle.
    #[allow(clippy::too_many_arguments)]
    unsafe fn apply_rgn_to_hwnd(
        hwnd: windows::Win32::Foundation::HWND,
        child_phys_x: i32,
        child_phys_y: i32,
        phys_w: i32,
        phys_h: i32,
        scale_factor: f64,
        cutouts: &[OverlayCutoutRect],
        redraw: bool,
        corner_radius: i32,
    ) {
        let hwnd_key = hwnd.0 as isize;
        let Some(sig) = RegionSignature::new(
            child_phys_x,
            child_phys_y,
            phys_w,
            phys_h,
            corner_radius,
            scale_factor,
            cutouts,
        ) else {
            let had_region = region::region_cache_has_region(hwnd_key);
            region::invalidate_hwnd_region_cache(hwnd_key);
            if had_region {
                let _ = SetWindowRgn(hwnd, None, redraw);
            }
            return;
        };

        let carved = region::collect_carved_cutout_rects(
            child_phys_x,
            child_phys_y,
            phys_w,
            phys_h,
            scale_factor,
            cutouts,
        );
        let outer_radius =
            region::effective_outer_region_radius(corner_radius, scale_factor, phys_w, phys_h);
        match region::region_cache_decide(hwnd_key, &sig, !carved.is_empty(), outer_radius) {
            ZeroCutoutDecision::CachedNoop => return,
            ZeroCutoutDecision::SkipMpoFastPath => {
                // Maximized / unframed (`outer_radius == 0`) with zero active cutouts and no prior
                // region: skip SetWindowRgn completely so Win11 hardware MPO / Independent Flip
                // zero-copy scanout stays active.
                region::region_cache_record(hwnd_key, sig, false);
                return;
            }
            ZeroCutoutDecision::ResetRegionOnce => {
                let _ = SetWindowRgn(hwnd, None, true);
                region::region_cache_record(hwnd_key, sig, false);
                return;
            }
            ZeroCutoutDecision::ApplyCarvedRegion => {
                if region::region_cache_carved_matches(
                    hwnd_key,
                    phys_w,
                    phys_h,
                    outer_radius,
                    &carved,
                ) {
                    region::region_cache_record_with_carved(
                        hwnd_key,
                        sig,
                        true,
                        outer_radius,
                        carved,
                    );
                    return;
                }
            }
        }

        // Unmaximized framed mode (`outer_radius > 0`) clips the WebView2 container HWND to the
        // DPI-scaled `.aether-stage-frame` border radius via `CreateRoundRectRgn`; maximized and
        // unframed modes (`outer_radius == 0`) use a crisp rectangular base region.
        let full_rgn = if outer_radius > 0 {
            let diameter = outer_radius.saturating_mul(2);
            CreateRoundRectRgn(0, 0, phys_w + 1, phys_h + 1, diameter, diameter)
        } else {
            CreateRectRgn(0, 0, phys_w, phys_h)
        };
        if full_rgn.is_invalid() {
            region::invalidate_hwnd_region_cache(hwnd_key);
            return;
        }
        let mut carved_any = false;
        for hole_rect in &carved {
            let hole = if hole_rect.radius > 0 {
                CreateRoundRectRgn(
                    hole_rect.l,
                    hole_rect.t,
                    hole_rect.r + 1,
                    hole_rect.b + 1,
                    hole_rect.radius * 2,
                    hole_rect.radius * 2,
                )
            } else {
                CreateRectRgn(hole_rect.l, hole_rect.t, hole_rect.r, hole_rect.b)
            };
            if hole.is_invalid() {
                continue;
            }
            let combined = CombineRgn(Some(full_rgn), Some(full_rgn), Some(hole), RGN_DIFF);
            let _ = DeleteObject(hole.into());
            if combined.0 != 0 {
                carved_any = true;
            }
        }

        if !carved_any && outer_radius == 0 {
            let had_region = region::region_cache_has_region(hwnd_key);
            let _ = DeleteObject(full_rgn.into());
            if had_region {
                let _ = SetWindowRgn(hwnd, None, true);
            }
            region::region_cache_record(hwnd_key, sig, false);
        } else {
            let radius_changed = region::region_cache_outer_radius(hwnd_key) != Some(outer_radius);
            let res = SetWindowRgn(hwnd, Some(full_rgn), redraw || radius_changed);
            if res == 0 {
                let _ = DeleteObject(full_rgn.into());
                region::invalidate_hwnd_region_cache(hwnd_key);
            } else {
                region::region_cache_record_with_carved(hwnd_key, sig, true, outer_radius, carved);
            }
        }
    }

    /// Carves rounded transparent cutouts out of a child WebView2 container HWND using
    /// Win32 `SetWindowRgn` so floating Chrome UI popovers, dropdowns, context menus,
    /// modals, toasts, and status pills render live at 60 FPS above playing video without freezing.
    #[allow(clippy::too_many_arguments)]
    pub fn apply_webview_cutouts<W: AsWebViewRef + ?Sized>(
        webview: &W,
        child_logical_x: f64,
        child_logical_y: f64,
        child_logical_w: f64,
        child_logical_h: f64,
        scale_factor: f64,
        cutouts: &[OverlayCutoutRect],
        corner_radius: i32,
    ) {
        // SAFETY: Called on the UI thread owning `webview`'s Win32 container HWND.
        unsafe {
            let Some(hwnd) = webview.wv_hwnd() else {
                return;
            };
            if child_logical_w <= 0.0
                || child_logical_h <= 0.0
                || !scale_factor.is_finite()
                || scale_factor <= 0.0
            {
                let had_region = region::region_cache_has_region(hwnd.0 as isize);
                region::invalidate_hwnd_region_cache(hwnd.0 as isize);
                if had_region {
                    let _ = SetWindowRgn(hwnd, None, true);
                }
                return;
            }
            let (phys_x, phys_y, phys_w, phys_h) = region::logical_rect_f64_to_phys_bounds(
                child_logical_x,
                child_logical_y,
                child_logical_w,
                child_logical_h,
                scale_factor,
            );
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
    pub fn sync_webview_to_client_rect<W: AsWebViewRef + ?Sized>(
        webview: &W,
        width: u32,
        height: u32,
    ) {
        if width == 0 || height == 0 {
            return;
        }
        let w = width.min(i32::MAX as u32) as i32;
        let h = height.min(i32::MAX as u32) as i32;
        // SAFETY: Called on the UI thread owning `webview`'s container HWND and WebView2 controller.
        unsafe {
            let Some(controller) = webview.wv_controller() else {
                return;
            };
            let mut hwnd = windows::Win32::Foundation::HWND::default();
            if controller.ParentWindow(&mut hwnd).is_ok() && !hwnd.is_invalid() {
                let hwnd_key = hwnd.0 as isize;
                let target_bounds = (0, 0, w, h);
                if !region::bounds_cache_matches(hwnd_key, target_bounds) {
                    let _ = SetWindowPos(hwnd, None, 0, 0, w, h, SWP_NOACTIVATE | SWP_NOZORDER);
                    let _ = controller.SetBounds(RECT {
                        left: 0,
                        top: 0,
                        right: w,
                        bottom: h,
                    });
                    region::bounds_cache_record(hwnd_key, target_bounds);
                }
            } else {
                let _ = controller.SetBounds(RECT {
                    left: 0,
                    top: 0,
                    right: w,
                    bottom: h,
                });
            }
        }
    }

    /// Notifies the WebView2 controller that its parent window moved so native popups/dropdowns
    /// remain anchored correctly.
    pub fn notify_parent_position_changed<W: AsWebViewRef + ?Sized>(webview: &W) {
        if let Some(ctrl) = webview.wv_controller() {
            // SAFETY: Notifies a live `ICoreWebView2Controller` on the UI STA thread.
            let _ = unsafe { ctrl.NotifyParentWindowPositionChanged() };
        }
    }

    pub fn send_webview_to_bottom<W: AsWebViewRef + ?Sized>(webview: &W) {
        use windows::Win32::UI::WindowsAndMessaging::{GetWindow, GW_HWNDNEXT, HWND_BOTTOM};
        // SAFETY: Queries sibling Z-order and repositions `webview`'s live container HWND on the UI thread.
        unsafe {
            if let Some(hwnd) = webview.wv_hwnd() {
                if let Ok(next) = GetWindow(hwnd, GW_HWNDNEXT) {
                    if !next.is_invalid() {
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
        }
    }

    pub fn bring_webview_to_top<W: AsWebViewRef + ?Sized>(webview: &W) {
        use windows::Win32::UI::WindowsAndMessaging::{GetWindow, GW_HWNDPREV};
        // SAFETY: Queries sibling Z-order and raises `webview`'s live container HWND on the UI thread.
        unsafe {
            if let Some(hwnd) = webview.wv_hwnd() {
                if let Ok(prev) = GetWindow(hwnd, GW_HWNDPREV) {
                    if !prev.is_invalid() {
                        let _ = SetWindowPos(
                            hwnd,
                            Some(HWND_TOP),
                            0,
                            0,
                            0,
                            0,
                            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                        );
                    }
                }
            }
        }
    }

    /// Reparents an existing live child WebView2 container HWND & controller into `new_window`
    /// directly via Win32 `SetParent` + `ICoreWebView2Controller::SetParentWindow`, bypassing
    /// `wry::reparent()`'s stale `self.parent` behavior and keeping live session/DOM/video intact.
    pub fn reparent_tab_webview<W: AsWebViewRef + ?Sized>(
        webview: &W,
        new_window: &Window,
    ) -> Result<(), String> {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::{SetParent, SWP_FRAMECHANGED};

        let new_parent_hwnd = HWND(new_window.hwnd() as *mut core::ffi::c_void);
        if new_parent_hwnd.is_invalid() {
            return Err("Target window HWND is invalid".into());
        }
        // SAFETY: Both `new_parent_hwnd` and `child_hwnd` are live Win32 HWNDs on the UI thread;
        // `SetParent` + `SetParentWindow` reparents the WebView2 container synchronously.
        unsafe {
            let controller = webview
                .wv_controller()
                .ok_or_else(|| "WebView2 controller unavailable".to_string())?;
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
            webview.wv_on_reparented(new_parent_hwnd);
            region::invalidate_hwnd_region_cache(child_hwnd.0 as isize);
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

    pub fn invalidate_webview_region_cache<W: AsWebViewRef + ?Sized>(webview: &W) {
        if let Some(hwnd) = webview.wv_hwnd() {
            region::invalidate_hwnd_region_cache(hwnd.0 as isize);
        }
    }
}

#[cfg(not(target_os = "windows"))]
mod imp {
    use super::super::region::OverlayCutoutRect;
    use crate::webview2_hooks::AsWebViewRef;
    use tao::window::Window;

    #[allow(clippy::too_many_arguments)]
    pub fn set_tab_webview_bounds_and_cutouts_sync<W: AsWebViewRef + ?Sized>(
        _webview: &W,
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
    pub fn apply_webview_cutouts<W: AsWebViewRef + ?Sized>(
        _webview: &W,
        _child_logical_x: f64,
        _child_logical_y: f64,
        _child_logical_w: f64,
        _child_logical_h: f64,
        _scale_factor: f64,
        _cutouts: &[OverlayCutoutRect],
        _corner_radius: i32,
    ) {
    }

    pub fn sync_webview_to_client_rect<W: AsWebViewRef + ?Sized>(
        _webview: &W,
        _width: u32,
        _height: u32,
    ) {
    }

    pub fn notify_parent_position_changed<W: AsWebViewRef + ?Sized>(_webview: &W) {}

    pub fn reparent_tab_webview<W: AsWebViewRef + ?Sized>(
        _webview: &W,
        _new_window: &Window,
    ) -> Result<(), String> {
        Err("reparent unsupported on non-Windows".into())
    }

    pub fn send_webview_to_bottom<W: AsWebViewRef + ?Sized>(_webview: &W) {}

    pub fn bring_webview_to_top<W: AsWebViewRef + ?Sized>(_webview: &W) {}

    pub fn invalidate_webview_region_cache<W: AsWebViewRef + ?Sized>(_webview: &W) {}
}

pub use imp::{
    apply_webview_cutouts, bring_webview_to_top, invalidate_webview_region_cache,
    notify_parent_position_changed, reparent_tab_webview, send_webview_to_bottom,
    set_tab_webview_bounds_and_cutouts_sync, sync_webview_to_client_rect,
};
