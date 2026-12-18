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
pub(crate) struct CarvedCutoutRect {
    pub l: i32,
    pub t: i32,
    pub r: i32,
    pub b: i32,
    pub radius: i32,
}

/// Converts floating UI `OverlayCutoutRect`s into valid, non-full-viewport physical cutout rects.
pub(crate) fn collect_carved_cutout_rects(
    child_phys_x: i32,
    child_phys_y: i32,
    phys_w: i32,
    phys_h: i32,
    scale_factor: f64,
    cutouts: &[OverlayCutoutRect],
) -> Vec<CarvedCutoutRect> {
    if phys_w <= 0 || phys_h <= 0 || !scale_factor.is_finite() || scale_factor <= 0.0 {
        return Vec::new();
    }
    let mut carved = Vec::new();
    let child_x_f = child_phys_x as f64;
    let child_y_f = child_phys_y as f64;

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
        let raw_l = ((rect.x * scale_factor) - child_x_f).floor() as i32 - 1;
        let raw_t = ((rect.y * scale_factor) - child_y_f).floor() as i32 - 1;
        let raw_r = (((rect.x + rect.width) * scale_factor) - child_x_f).ceil() as i32 + 1;
        let raw_b = (((rect.y + rect.height) * scale_factor) - child_y_f).ceil() as i32 + 1;

        let clamped_l = raw_l.clamp(0, phys_w);
        let clamped_t = raw_t.clamp(0, phys_h);
        let clamped_r = raw_r.clamp(0, phys_w);
        let clamped_b = raw_b.clamp(0, phys_h);

        if clamped_r <= clamped_l || clamped_b <= clamped_t {
            continue;
        }
        if is_full_viewport_cutout(clamped_l, clamped_t, clamped_r, clamped_b, phys_w, phys_h) {
            continue;
        }
        // Preserve unclamped coordinates so `CreateRoundRectRgn` places rounded corners at the
        // true overlay bounds when a dropdown straddles a viewport edge (`CombineRgn` clips cleanly).
        let radius = clamp_cutout_radius(rect.radius, scale_factor, raw_r - raw_l, raw_b - raw_t);
        carved.push(CarvedCutoutRect {
            l: raw_l,
            t: raw_t,
            r: raw_r,
            b: raw_b,
            radius,
        });
    }
    carved
}

/// Decision produced by the per-HWND zero-cutout MPO fast-path state machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ZeroCutoutDecision {
    /// Signature matches cached state; skip all GDI calls.
    CachedNoop,
    /// Zero active cutouts and `has_region == false`; skip `SetWindowRgn` so Win11 MPO zero-copy scanout stays active.
    SkipMpoFastPath,
    /// Transitioned from active region (`has_region == true`) to zero cutouts; reset once via `SetWindowRgn(hwnd, None, true)`.
    ResetRegionOnce,
    /// Active cutouts present; carve GDI region and apply via `SetWindowRgn`.
    ApplyCarvedRegion,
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

    pub(crate) fn decide_region_action(
        &self,
        hwnd_key: isize,
        sig: &RegionSignature,
        has_active_cutouts: bool,
    ) -> ZeroCutoutDecision {
        if self.matches(hwnd_key, sig) {
            return ZeroCutoutDecision::CachedNoop;
        }
        if !has_active_cutouts {
            if self.has_region(hwnd_key) {
                ZeroCutoutDecision::ResetRegionOnce
            } else {
                ZeroCutoutDecision::SkipMpoFastPath
            }
        } else {
            ZeroCutoutDecision::ApplyCarvedRegion
        }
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

#[cfg(test)]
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
fn region_cache_decide(
    hwnd_key: isize,
    sig: &RegionSignature,
    has_active_cutouts: bool,
) -> ZeroCutoutDecision {
    REGION_CACHE
        .lock()
        .map(|c| c.decide_region_action(hwnd_key, sig, has_active_cutouts))
        .unwrap_or({
            if has_active_cutouts {
                ZeroCutoutDecision::ApplyCarvedRegion
            } else {
                ZeroCutoutDecision::ResetRegionOnce
            }
        })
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

/// Returns the effective outer viewport GDI region corner radius when carving transient cutouts.
/// Always `0` so opening a transient popover/dropdown never snaps the rectangular MPO viewport
/// corners to jagged 1-bit GDI rounded corners (keeping outer corners identical between the
/// zero-cutout MPO fast path and active-cutout states, while carved cutout holes keep smooth radii).
pub(crate) fn effective_outer_region_radius(_corner_radius: i32) -> i32 {
    0
}

#[cfg(target_os = "windows")]
mod imp {
    use super::super::AsWebViewRef;
    use super::OverlayCutoutRect;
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
        let Some(sig) = super::RegionSignature::new(
            child_phys_x,
            child_phys_y,
            phys_w,
            phys_h,
            corner_radius,
            scale_factor,
            cutouts,
        ) else {
            let had_region = super::region_cache_has_region(hwnd_key);
            super::invalidate_hwnd_region_cache(hwnd_key);
            if had_region {
                let _ = SetWindowRgn(hwnd, None, redraw);
            }
            return;
        };

        let carved = super::collect_carved_cutout_rects(
            child_phys_x,
            child_phys_y,
            phys_w,
            phys_h,
            scale_factor,
            cutouts,
        );
        match super::region_cache_decide(hwnd_key, &sig, !carved.is_empty()) {
            super::ZeroCutoutDecision::CachedNoop => return,
            super::ZeroCutoutDecision::SkipMpoFastPath => {
                // Zero active cutouts and no prior region on this HWND: skip SetWindowRgn
                // completely (even when corner_radius > 0) so Win11 hardware MPO zero-copy
                // video scanout stays active.
                super::region_cache_record(hwnd_key, sig, false);
                return;
            }
            super::ZeroCutoutDecision::ResetRegionOnce => {
                let _ = SetWindowRgn(hwnd, None, true);
                super::region_cache_record(hwnd_key, sig, false);
                return;
            }
            super::ZeroCutoutDecision::ApplyCarvedRegion => {}
        }

        let _outer_rad = super::effective_outer_region_radius(corner_radius);
        // Always start from a crisp rectangular base region matching the 0-cutout MPO fast-path
        // outer boundary so opening/closing transient popovers never snaps outer corners into
        // jagged 1-bit GDI rounded edges.
        let full_rgn = CreateRectRgn(0, 0, phys_w, phys_h);
        if full_rgn.is_invalid() {
            super::invalidate_hwnd_region_cache(hwnd_key);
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
            CombineRgn(Some(full_rgn), Some(full_rgn), Some(hole), RGN_DIFF);
            let _ = DeleteObject(hole.into());
            carved_any = true;
        }

        if !carved_any {
            let had_region = super::region_cache_has_region(hwnd_key);
            let _ = DeleteObject(full_rgn.into());
            if had_region {
                let _ = SetWindowRgn(hwnd, None, true);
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
                let had_region = super::region_cache_has_region(hwnd.0 as isize);
                super::invalidate_hwnd_region_cache(hwnd.0 as isize);
                if had_region {
                    let _ = SetWindowRgn(hwnd, None, true);
                }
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

    pub fn invalidate_webview_region_cache<W: AsWebViewRef + ?Sized>(webview: &W) {
        if let Some(hwnd) = webview.wv_hwnd() {
            super::invalidate_hwnd_region_cache(hwnd.0 as isize);
        }
    }
}

#[cfg(not(target_os = "windows"))]
mod imp {
    use super::super::AsWebViewRef;
    use super::OverlayCutoutRect;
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

    #[test]
    fn zero_cutout_mpo_fast_path_skips_empty_to_empty_and_resets_once_on_non_empty_to_empty() {
        use super::{collect_carved_cutout_rects, ZeroCutoutDecision};

        let mut cache = RegionSignatureCache::default();
        let hwnd: isize = 0x5555_0001;

        // Even with corner_radius = 12 (Spatial framed mode), 0 cutouts must stay on the MPO fast-path.
        let empty_cutouts: Vec<OverlayCutoutRect> = Vec::new();
        let carved_empty = collect_carved_cutout_rects(0, 40, 1280, 760, 1.0, &empty_cutouts);
        assert!(carved_empty.is_empty());

        let sig_empty_1 = RegionSignature::new(0, 40, 1280, 760, 12, 1.0, &empty_cutouts).unwrap();
        assert_eq!(
            cache.decide_region_action(hwnd, &sig_empty_1, !carved_empty.is_empty()),
            ZeroCutoutDecision::SkipMpoFastPath
        );
        cache.record(hwnd, sig_empty_1, false);
        assert!(!cache.has_region(hwnd));

        // Same empty geometry hits cache -> CachedNoop
        assert_eq!(
            cache.decide_region_action(hwnd, &sig_empty_1, false),
            ZeroCutoutDecision::CachedNoop
        );

        // Resized empty -> empty still skips SetWindowRgn (no GDI calls, MPO stays active)
        let sig_empty_resized =
            RegionSignature::new(0, 40, 1440, 900, 12, 1.0, &empty_cutouts).unwrap();
        assert_eq!(
            cache.decide_region_action(hwnd, &sig_empty_resized, false),
            ZeroCutoutDecision::SkipMpoFastPath
        );
        cache.record(hwnd, sig_empty_resized, false);
        assert!(!cache.has_region(hwnd));

        // Degenerate / full-viewport-only cutouts also produce 0 carved rects -> SkipMpoFastPath
        let full_scrim = vec![sample_cutout(0.0, 40.0, 1440.0, 900.0, 0.0)];
        let carved_scrim = collect_carved_cutout_rects(0, 40, 1440, 900, 1.0, &full_scrim);
        assert!(carved_scrim.is_empty());

        // Transition empty -> non-empty applies GDI region and marks has_region = true
        let popover = vec![sample_cutout(1080.0, 52.0, 320.0, 400.0, 12.0)];
        let carved_popover = collect_carved_cutout_rects(0, 40, 1440, 900, 1.0, &popover);
        assert_eq!(carved_popover.len(), 1);
        let sig_popover = RegionSignature::new(0, 40, 1440, 900, 12, 1.0, &popover).unwrap();
        assert_eq!(
            cache.decide_region_action(hwnd, &sig_popover, !carved_popover.is_empty()),
            ZeroCutoutDecision::ApplyCarvedRegion
        );
        cache.record(hwnd, sig_popover, true);
        assert!(cache.has_region(hwnd));

        // Transition non-empty -> empty resets SetWindowRgn(hwnd, None, true) ONCE and clears has_region
        assert_eq!(
            cache.decide_region_action(hwnd, &sig_empty_resized, false),
            ZeroCutoutDecision::ResetRegionOnce
        );
        cache.record(hwnd, sig_empty_resized, false);
        assert!(!cache.has_region(hwnd));

        // Subsequent empty -> empty (even after another resize) skips SetWindowRgn again
        let sig_empty_3 = RegionSignature::new(0, 40, 1600, 900, 12, 1.0, &empty_cutouts).unwrap();
        assert_eq!(
            cache.decide_region_action(hwnd, &sig_empty_3, false),
            ZeroCutoutDecision::SkipMpoFastPath
        );

        // Outer viewport GDI radius stays 0 even when spatial corner_radius > 0 so transient
        // popovers never snap the rectangular MPO viewport into jagged 1-bit rounded corners.
        assert_eq!(super::effective_outer_region_radius(0), 0);
        assert_eq!(super::effective_outer_region_radius(12), 0);
        assert_eq!(super::effective_outer_region_radius(24), 0);
    }

    #[test]
    fn collect_carved_cutout_rects_preserves_unclamped_top_edge_for_straddling_dropdowns() {
        use super::collect_carved_cutout_rects;

        // Dropdown starts above the tab WebView2 (rect.y = 38 < child_phys_y = 60).
        // Keeping raw `t < 0` prevents CreateRoundRectRgn from carving rounded notches mid-edge.
        let dropdown = vec![sample_cutout(200.0, 38.0, 420.0, 140.0, 16.0)];
        let carved = collect_carved_cutout_rects(0, 60, 1280, 720, 1.0, &dropdown);
        assert_eq!(carved.len(), 1);
        assert_eq!(carved[0].t, -23);
        assert_eq!(carved[0].b, 119);
        assert_eq!(carved[0].radius, 16);

        // Cutout completely above the viewport is still skipped cleanly.
        let above = vec![sample_cutout(200.0, 0.0, 420.0, 40.0, 16.0)];
        assert!(collect_carved_cutout_rects(0, 60, 1280, 720, 1.0, &above).is_empty());
    }
}
