use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, VecDeque};
use std::hash::{Hash, Hasher};
use std::sync::{LazyLock, Mutex};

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
pub fn is_full_viewport_cutout(l: i32, t: i32, r: i32, b: i32, phys_w: i32, phys_h: i32) -> bool {
    phys_w > 0 && phys_h > 0 && l <= 0 && t <= 0 && r >= phys_w && b >= phys_h
}

#[inline]
fn canonical_f64_bits(v: f64) -> u64 {
    if v == 0.0 {
        0.0f64.to_bits()
    } else {
        v.to_bits()
    }
}

pub(crate) fn hash_cutouts(cutouts: &[OverlayCutoutRect]) -> u64 {
    let mut hasher = DefaultHasher::new();
    let mut active_count = 0usize;
    for rect in cutouts {
        if rect.width <= 0.0
            || rect.height <= 0.0
            || !rect.x.is_finite()
            || !rect.y.is_finite()
            || !rect.width.is_finite()
            || !rect.height.is_finite()
        {
            continue;
        }
        active_count += 1;
        canonical_f64_bits(rect.x).hash(&mut hasher);
        canonical_f64_bits(rect.y).hash(&mut hasher);
        canonical_f64_bits(rect.width).hash(&mut hasher);
        canonical_f64_bits(rect.height).hash(&mut hasher);
        let rad = if rect.radius.is_finite() && rect.radius > 0.0 {
            rect.radius
        } else {
            0.0
        };
        canonical_f64_bits(rad).hash(&mut hasher);
    }
    active_count.hash(&mut hasher);
    hasher.finish()
}

/// Geometry + cutout signature used to skip redundant GDI `CreateRoundRectRgn` / `CombineRgn` / `SetWindowRgn`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct RegionSignature {
    pub phys_x: i32,
    pub phys_y: i32,
    pub phys_w: i32,
    pub phys_h: i32,
    pub corner_radius: i32,
    pub scale_bits: u64,
    pub cutouts_hash: u64,
}

impl RegionSignature {
    pub(crate) fn new(
        phys_x: i32,
        phys_y: i32,
        phys_w: i32,
        phys_h: i32,
        corner_radius: i32,
        scale_factor: f64,
        cutouts: &[OverlayCutoutRect],
    ) -> Option<Self> {
        if phys_w <= 0 || phys_h <= 0 || !scale_factor.is_finite() || scale_factor <= 0.0 {
            return None;
        }
        Some(Self {
            phys_x,
            phys_y,
            phys_w,
            phys_h,
            corner_radius: corner_radius.max(0),
            scale_bits: canonical_f64_bits(scale_factor),
            cutouts_hash: hash_cutouts(cutouts),
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RegionCacheEntry {
    pub sig: RegionSignature,
    pub has_region: bool,
}

#[derive(Debug, Default)]
pub(crate) struct RegionSignatureCache {
    entries: HashMap<isize, RegionCacheEntry>,
    order: VecDeque<isize>,
    bounds: HashMap<isize, (i32, i32, i32, i32)>,
    bounds_order: VecDeque<isize>,
}

impl RegionSignatureCache {
    pub(crate) fn matches(&self, hwnd_key: isize, sig: &RegionSignature) -> bool {
        self.entries.get(&hwnd_key).is_some_and(|e| &e.sig == sig)
    }

    pub(crate) fn has_region(&self, hwnd_key: isize) -> bool {
        self.entries.get(&hwnd_key).is_some_and(|e| e.has_region)
    }

    pub(crate) fn record(&mut self, hwnd_key: isize, sig: RegionSignature, has_region: bool) {
        let entry = RegionCacheEntry { sig, has_region };
        if self.entries.contains_key(&hwnd_key) {
            self.order.retain(|&k| k != hwnd_key);
            self.order.push_back(hwnd_key);
            self.entries.insert(hwnd_key, entry);
            return;
        }
        while self.entries.len() >= 512 {
            if let Some(oldest) = self.order.pop_front() {
                self.entries.remove(&oldest);
            } else {
                break;
            }
        }
        self.order.push_back(hwnd_key);
        self.entries.insert(hwnd_key, entry);
    }

    pub(crate) fn bounds_matches(&self, hwnd_key: isize, bounds: (i32, i32, i32, i32)) -> bool {
        self.bounds.get(&hwnd_key) == Some(&bounds)
    }

    pub(crate) fn record_bounds(&mut self, hwnd_key: isize, bounds: (i32, i32, i32, i32)) {
        if self.bounds.contains_key(&hwnd_key) {
            self.bounds_order.retain(|&k| k != hwnd_key);
            self.bounds_order.push_back(hwnd_key);
            self.bounds.insert(hwnd_key, bounds);
            return;
        }
        while self.bounds.len() >= 512 {
            if let Some(oldest) = self.bounds_order.pop_front() {
                self.bounds.remove(&oldest);
            } else {
                break;
            }
        }
        self.bounds_order.push_back(hwnd_key);
        self.bounds.insert(hwnd_key, bounds);
    }

    pub(crate) fn invalidate(&mut self, hwnd_key: isize) -> bool {
        let removed_sig = self.entries.remove(&hwnd_key).is_some();
        if removed_sig {
            self.order.retain(|&k| k != hwnd_key);
        }
        let removed_bounds = self.bounds.remove(&hwnd_key).is_some();
        if removed_bounds {
            self.bounds_order.retain(|&k| k != hwnd_key);
        }
        removed_sig || removed_bounds
    }
}

static REGION_CACHE: LazyLock<Mutex<RegionSignatureCache>> =
    LazyLock::new(|| Mutex::new(RegionSignatureCache::default()));

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn region_cache_matches(hwnd_key: isize, sig: &RegionSignature) -> bool {
    REGION_CACHE
        .lock()
        .map(|c| c.matches(hwnd_key, sig))
        .unwrap_or(false)
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn region_cache_has_region(hwnd_key: isize) -> bool {
    REGION_CACHE
        .lock()
        .map(|c| c.has_region(hwnd_key))
        .unwrap_or(false)
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn region_cache_record(hwnd_key: isize, sig: RegionSignature, has_region: bool) {
    if let Ok(mut c) = REGION_CACHE.lock() {
        c.record(hwnd_key, sig, has_region);
    }
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn bounds_cache_matches(hwnd_key: isize, bounds: (i32, i32, i32, i32)) -> bool {
    REGION_CACHE
        .lock()
        .map(|c| c.bounds_matches(hwnd_key, bounds))
        .unwrap_or(false)
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn bounds_cache_record(hwnd_key: isize, bounds: (i32, i32, i32, i32)) {
    if let Ok(mut c) = REGION_CACHE.lock() {
        c.record_bounds(hwnd_key, bounds);
    }
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn invalidate_hwnd_region_cache(hwnd_key: isize) {
    if let Ok(mut c) = REGION_CACHE.lock() {
        c.invalidate(hwnd_key);
    }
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
                let hwnd_key = hwnd.0 as isize;
                let target_bounds = (phys_x, phys_y, w, h);
                if !super::bounds_cache_matches(hwnd_key, target_bounds) {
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
                    super::bounds_cache_record(hwnd_key, target_bounds);
                }
                apply_rgn_to_hwnd(
                    hwnd,
                    phys_x,
                    phys_y,
                    w,
                    h,
                    scale_factor,
                    cutouts,
                    redraw_rgn,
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
        let Some(sig) = super::RegionSignature::new(
            child_phys_x,
            child_phys_y,
            phys_w,
            phys_h,
            corner_radius,
            scale_factor,
            cutouts,
        ) else {
            super::invalidate_hwnd_region_cache(hwnd_key);
            let _ = SetWindowRgn(hwnd, None, redraw);
            return;
        };

        if super::region_cache_matches(hwnd_key, &sig) {
            return;
        }

        let outer_rad =
            clamp_cutout_radius(corner_radius.max(0) as f64, scale_factor, phys_w, phys_h);
        let prev_has_region = super::region_cache_has_region(hwnd_key);
        if cutouts.is_empty() && outer_rad == 0 {
            if prev_has_region {
                let _ = SetWindowRgn(hwnd, None, redraw);
            }
            super::region_cache_record(hwnd_key, sig, false);
            return;
        }

        let full_rgn = if outer_rad > 0 {
            CreateRoundRectRgn(0, 0, phys_w + 1, phys_h + 1, outer_rad * 2, outer_rad * 2)
        } else {
            CreateRectRgn(0, 0, phys_w, phys_h)
        };
        if full_rgn.is_invalid() {
            super::invalidate_hwnd_region_cache(hwnd_key);
            return;
        }
        let mut carved_any = false;
        let child_x_f = child_phys_x as f64;
        let child_y_f = child_phys_y as f64;

        for rect in cutouts {
            if rect.width <= 0.0 || rect.height <= 0.0 {
                continue;
            }
            let l = (((rect.x * scale_factor) - child_x_f).floor() as i32 - 1).clamp(0, phys_w);
            let t = (((rect.y * scale_factor) - child_y_f).floor() as i32 - 1).clamp(0, phys_h);
            let r = ((((rect.x + rect.width) * scale_factor) - child_x_f).ceil() as i32 + 1)
                .clamp(0, phys_w);
            let b = ((((rect.y + rect.height) * scale_factor) - child_y_f).ceil() as i32 + 1)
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
            if hole.is_invalid() {
                continue;
            }
            CombineRgn(Some(full_rgn), Some(full_rgn), Some(hole), RGN_DIFF);
            let _ = DeleteObject(hole.into());
            carved_any = true;
        }

        if !carved_any && outer_rad == 0 {
            let _ = DeleteObject(full_rgn.into());
            if prev_has_region {
                let _ = SetWindowRgn(hwnd, None, redraw);
            }
            super::region_cache_record(hwnd_key, sig, false);
        } else {
            let res = SetWindowRgn(hwnd, Some(full_rgn), redraw);
            if res == 0 {
                let _ = DeleteObject(full_rgn.into());
                super::invalidate_hwnd_region_cache(hwnd_key);
            } else {
                super::region_cache_record(hwnd_key, sig, true);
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
                super::invalidate_hwnd_region_cache(hwnd.0 as isize);
                let _ = SetWindowRgn(hwnd, None, true);
                return;
            }
            let phys_x = (child_logical_x * scale_factor).round() as i32;
            let phys_y = (child_logical_y * scale_factor).round() as i32;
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
                let hwnd_key = hwnd.0 as isize;
                let target_bounds = (0, 0, w, h);
                if !super::bounds_cache_matches(hwnd_key, target_bounds) {
                    let _ = SetWindowPos(hwnd, None, 0, 0, w, h, SWP_NOACTIVATE | SWP_NOZORDER);
                    let _ = controller.SetBounds(RECT {
                        left: 0,
                        top: 0,
                        right: w,
                        bottom: h,
                    });
                    super::bounds_cache_record(hwnd_key, target_bounds);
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
    pub fn notify_parent_position_changed(webview: &WebView) {
        let _ = unsafe { webview.controller().NotifyParentWindowPositionChanged() };
    }

    pub fn send_webview_to_bottom(webview: &WebView) {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::{GetWindow, GW_HWNDNEXT, HWND_BOTTOM};
        unsafe {
            let mut hwnd = HWND::default();
            if webview.controller().ParentWindow(&mut hwnd).is_ok() && !hwnd.is_invalid() {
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

    pub fn bring_webview_to_top(webview: &WebView) {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::{GetWindow, GW_HWNDPREV};
        unsafe {
            let mut hwnd = HWND::default();
            if webview.controller().ParentWindow(&mut hwnd).is_ok() && !hwnd.is_invalid() {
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
            super::invalidate_hwnd_region_cache(child_hwnd.0 as isize);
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

    pub fn invalidate_webview_region_cache(webview: &WebView) {
        unsafe {
            let mut hwnd = windows::Win32::Foundation::HWND::default();
            if webview.controller().ParentWindow(&mut hwnd).is_ok() && !hwnd.is_invalid() {
                super::invalidate_hwnd_region_cache(hwnd.0 as isize);
            }
        }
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

    pub fn bring_webview_to_top(_webview: &WebView) {}

    pub fn invalidate_webview_region_cache(_webview: &WebView) {}
}

pub use imp::{
    apply_webview_cutouts, bring_webview_to_top, invalidate_webview_region_cache,
    notify_parent_position_changed, reparent_tab_webview, send_webview_to_bottom,
    set_tab_webview_bounds_and_cutouts_sync, sync_webview_to_client_rect,
};

#[cfg(test)]
mod tests {
    use super::{
        clamp_cutout_radius, is_full_viewport_cutout, OverlayCutoutRect, RegionSignature,
        RegionSignatureCache,
    };

    fn sample_cutout(x: f64, y: f64, w: f64, h: f64, radius: f64) -> OverlayCutoutRect {
        OverlayCutoutRect {
            x,
            y,
            width: w,
            height: h,
            radius,
            persistent: false,
            kind: None,
        }
    }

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

    #[test]
    fn region_signature_equality_and_geometry_sensitivity() {
        let cutouts_a = vec![sample_cutout(100.0, 20.0, 320.0, 48.0, 12.0)];
        let cutouts_b = vec![
            sample_cutout(100.0, 20.0, 320.0, 48.0, 12.0),
            sample_cutout(0.0, 0.0, 0.0, 10.0, 0.0), // zero-width ignored
        ];
        let sig_a = RegionSignature::new(56, 42, 1200, 800, 12, 1.25, &cutouts_a).unwrap();
        let sig_b = RegionSignature::new(56, 42, 1200, 800, 12, 1.25, &cutouts_b).unwrap();
        assert_eq!(sig_a, sig_b);

        // Any geometry, corner radius, DPI scale, or cutout change invalidates equality
        assert_ne!(
            sig_a,
            RegionSignature::new(57, 42, 1200, 800, 12, 1.25, &cutouts_a).unwrap()
        );
        assert_ne!(
            sig_a,
            RegionSignature::new(56, 43, 1200, 800, 12, 1.25, &cutouts_a).unwrap()
        );
        assert_ne!(
            sig_a,
            RegionSignature::new(56, 42, 1201, 800, 12, 1.25, &cutouts_a).unwrap()
        );
        assert_ne!(
            sig_a,
            RegionSignature::new(56, 42, 1200, 801, 12, 1.25, &cutouts_a).unwrap()
        );
        assert_ne!(
            sig_a,
            RegionSignature::new(56, 42, 1200, 800, 8, 1.25, &cutouts_a).unwrap()
        );
        assert_ne!(
            sig_a,
            RegionSignature::new(56, 42, 1200, 800, 12, 1.5, &cutouts_a).unwrap()
        );
        let cutouts_c = vec![sample_cutout(101.0, 20.0, 320.0, 48.0, 12.0)];
        assert_ne!(
            sig_a,
            RegionSignature::new(56, 42, 1200, 800, 12, 1.25, &cutouts_c).unwrap()
        );

        // Zero / invalid bounds return None
        assert!(RegionSignature::new(0, 0, 0, 800, 12, 1.0, &cutouts_a).is_none());
        assert!(RegionSignature::new(0, 0, 800, 0, 12, 1.0, &cutouts_a).is_none());
        assert!(RegionSignature::new(0, 0, 800, 600, 12, f64::NAN, &cutouts_a).is_none());
        assert!(RegionSignature::new(0, 0, 800, 600, 12, 0.0, &cutouts_a).is_none());
    }

    #[test]
    fn region_signature_cache_hits_updates_and_invalidates() {
        let mut cache = RegionSignatureCache::default();
        let hwnd: isize = 0x1234_5678;
        let cutouts = vec![sample_cutout(10.0, 10.0, 200.0, 40.0, 8.0)];
        let sig1 = RegionSignature::new(0, 40, 1280, 760, 12, 1.0, &cutouts).unwrap();

        assert!(!cache.matches(hwnd, &sig1));
        assert!(!cache.has_region(hwnd));
        cache.record(hwnd, sig1, true);
        assert!(cache.matches(hwnd, &sig1));
        assert!(cache.has_region(hwnd));

        // Updating signature replaces previous entry
        let sig2 = RegionSignature::new(0, 40, 1280, 760, 12, 1.0, &[]).unwrap();
        assert!(!cache.matches(hwnd, &sig2));
        cache.record(hwnd, sig2, false);
        assert!(cache.matches(hwnd, &sig2));
        assert!(!cache.has_region(hwnd));
        assert!(!cache.matches(hwnd, &sig1));

        // Bounds cache tracks last applied geometry and invalidates alongside region cache
        assert!(!cache.bounds_matches(hwnd, (0, 40, 1280, 760)));
        cache.record_bounds(hwnd, (0, 40, 1280, 760));
        assert!(cache.bounds_matches(hwnd, (0, 40, 1280, 760)));
        assert!(!cache.bounds_matches(hwnd, (0, 40, 1281, 760)));

        // Invalidation clears entry (e.g., on reparent or zero/invalid bounds)
        assert!(cache.invalidate(hwnd));
        assert!(!cache.matches(hwnd, &sig2));
        assert!(!cache.has_region(hwnd));
        assert!(!cache.bounds_matches(hwnd, (0, 40, 1280, 760)));
        assert!(!cache.invalidate(hwnd));
    }

    #[test]
    fn global_hwnd_region_cache_invalidates_on_webview_teardown() {
        let hwnd: isize = 0x7FFF_1234;
        let cutouts = vec![sample_cutout(10.0, 20.0, 100.0, 50.0, 6.0)];
        let sig = RegionSignature::new(0, 40, 800, 600, 12, 1.0, &cutouts).unwrap();

        super::region_cache_record(hwnd, sig, true);
        super::bounds_cache_record(hwnd, (0, 40, 800, 600));
        assert!(super::region_cache_matches(hwnd, &sig));
        assert!(super::region_cache_has_region(hwnd));
        assert!(super::bounds_cache_matches(hwnd, (0, 40, 800, 600)));

        super::invalidate_hwnd_region_cache(hwnd);
        assert!(!super::region_cache_matches(hwnd, &sig));
        assert!(!super::region_cache_has_region(hwnd));
        assert!(!super::bounds_cache_matches(hwnd, (0, 40, 800, 600)));
    }

    #[test]
    fn region_signature_cache_evicts_oldest_bounded_at_512() {
        let mut cache = RegionSignatureCache::default();
        let make_sig = |x: i32| RegionSignature::new(x, 40, 800, 600, 12, 1.0, &[]).unwrap();

        for i in 1..=512isize {
            cache.record(i, make_sig(i as i32), false);
        }
        assert!(cache.matches(1, &make_sig(1)));
        assert!(cache.matches(512, &make_sig(512)));

        // Refreshing an existing key keeps size at 512 and moves it to the back of FIFO order.
        cache.record(1, make_sig(1001), true);
        assert!(cache.matches(1, &make_sig(1001)));
        assert!(cache.matches(2, &make_sig(2)));

        // Adding a 513th distinct key evicts only the oldest entry (key 2), preserving the rest.
        cache.record(513, make_sig(513), false);
        assert!(!cache.matches(2, &make_sig(2)));
        assert!(cache.matches(1, &make_sig(1001)));
        assert!(cache.matches(3, &make_sig(3)));
        assert!(cache.matches(513, &make_sig(513)));
    }
}
