//! Geometry calculations, cutout hashing, zero-cutout MPO fast-path state machine, and LRU region cache.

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

/// Converts a logical rect `(x, y, w, h)` to physical pixel bounds `(px, py, pw, ph)` using
/// edge rounding (`((x + w) * s).round() - (x * s).round()`) so adjacent panes, sidebars,
/// glance surfaces, and `SetWindowRgn` cutout regions share exact integer pixel boundaries
/// with zero ±1px fractional-DPI seam or region-cache mismatch.
pub fn logical_rect_f64_to_phys_bounds(
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    scale: f64,
) -> (i32, i32, i32, i32) {
    let s = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    let px = (x * s).round() as i32;
    let py = (y * s).round() as i32;
    let right_px = ((x + w) * s).round() as i32;
    let bottom_px = ((y + h) * s).round() as i32;
    let pw = right_px.saturating_sub(px).max(1);
    let ph = bottom_px.saturating_sub(py).max(1);
    (px, py, pw, ph)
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RegionCacheEntry {
    pub sig: RegionSignature,
    pub has_region: bool,
    pub last_outer_radius: i32,
    pub last_carved: Vec<CarvedCutoutRect>,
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

    pub(crate) fn outer_radius(&self, hwnd_key: isize) -> Option<i32> {
        self.entries.get(&hwnd_key).map(|e| e.last_outer_radius)
    }

    pub(crate) fn decide_region_action(
        &self,
        hwnd_key: isize,
        sig: &RegionSignature,
        has_active_cutouts: bool,
        outer_radius: i32,
    ) -> ZeroCutoutDecision {
        if self.matches(hwnd_key, sig) {
            return ZeroCutoutDecision::CachedNoop;
        }
        let needs_region = has_active_cutouts || outer_radius > 0;
        if !needs_region {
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
        self.record_with_carved(hwnd_key, sig, has_region, 0, Vec::new());
    }

    pub(crate) fn record_with_carved(
        &mut self,
        hwnd_key: isize,
        sig: RegionSignature,
        has_region: bool,
        last_outer_radius: i32,
        last_carved: Vec<CarvedCutoutRect>,
    ) {
        let entry = RegionCacheEntry {
            sig,
            has_region,
            last_outer_radius,
            last_carved,
        };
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

    pub(crate) fn carved_matches(
        &self,
        hwnd_key: isize,
        phys_w: i32,
        phys_h: i32,
        outer_radius: i32,
        carved: &[CarvedCutoutRect],
    ) -> bool {
        self.entries.get(&hwnd_key).is_some_and(|e| {
            e.has_region
                && e.sig.phys_w == phys_w
                && e.sig.phys_h == phys_h
                && e.last_outer_radius == outer_radius
                && e.last_carved == carved
        })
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
pub(super) fn region_cache_matches(hwnd_key: isize, sig: &RegionSignature) -> bool {
    REGION_CACHE
        .lock()
        .map(|c| c.matches(hwnd_key, sig))
        .unwrap_or(false)
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn region_cache_has_region(hwnd_key: isize) -> bool {
    REGION_CACHE
        .lock()
        .map(|c| c.has_region(hwnd_key))
        .unwrap_or(false)
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn region_cache_outer_radius(hwnd_key: isize) -> Option<i32> {
    REGION_CACHE
        .lock()
        .ok()
        .and_then(|c| c.outer_radius(hwnd_key))
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn region_cache_decide(
    hwnd_key: isize,
    sig: &RegionSignature,
    has_active_cutouts: bool,
    outer_radius: i32,
) -> ZeroCutoutDecision {
    REGION_CACHE
        .lock()
        .map(|c| c.decide_region_action(hwnd_key, sig, has_active_cutouts, outer_radius))
        .unwrap_or({
            if has_active_cutouts || outer_radius > 0 {
                ZeroCutoutDecision::ApplyCarvedRegion
            } else {
                ZeroCutoutDecision::ResetRegionOnce
            }
        })
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn region_cache_record(hwnd_key: isize, sig: RegionSignature, has_region: bool) {
    if let Ok(mut c) = REGION_CACHE.lock() {
        c.record(hwnd_key, sig, has_region);
    }
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn region_cache_record_with_carved(
    hwnd_key: isize,
    sig: RegionSignature,
    has_region: bool,
    outer_radius: i32,
    carved: Vec<CarvedCutoutRect>,
) {
    if let Ok(mut c) = REGION_CACHE.lock() {
        c.record_with_carved(hwnd_key, sig, has_region, outer_radius, carved);
    }
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn region_cache_carved_matches(
    hwnd_key: isize,
    phys_w: i32,
    phys_h: i32,
    outer_radius: i32,
    carved: &[CarvedCutoutRect],
) -> bool {
    REGION_CACHE
        .lock()
        .map(|c| c.carved_matches(hwnd_key, phys_w, phys_h, outer_radius, carved))
        .unwrap_or(false)
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn bounds_cache_matches(hwnd_key: isize, bounds: (i32, i32, i32, i32)) -> bool {
    REGION_CACHE
        .lock()
        .map(|c| c.bounds_matches(hwnd_key, bounds))
        .unwrap_or(false)
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn bounds_cache_record(hwnd_key: isize, bounds: (i32, i32, i32, i32)) {
    if let Ok(mut c) = REGION_CACHE.lock() {
        c.record_bounds(hwnd_key, bounds);
    }
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn invalidate_hwnd_region_cache(hwnd_key: isize) {
    if let Ok(mut c) = REGION_CACHE.lock() {
        c.invalidate(hwnd_key);
    }
}

/// Returns the DPI-scaled effective outer viewport GDI region corner radius (in physical pixels).
/// - Maximized / fullscreen / unframed (`corner_radius <= 0`): returns `0` so zero-cutout windows
///   remain on the `SkipMpoFastPath` (zero `SetWindowRgn`, full Win11 Hardware MPO / Independent Flip).
/// - Unmaximized framed mode (`corner_radius > 0`): scales logical `corner_radius` by `scale_factor`
///   and clamps against half the minimum viewport dimension so `CreateRoundRectRgn` clips the live
///   WebView2 HWND cleanly to the `.aether-stage-frame` border radius.
pub(crate) fn effective_outer_region_radius(
    corner_radius: i32,
    scale_factor: f64,
    phys_w: i32,
    phys_h: i32,
) -> i32 {
    if corner_radius <= 0 {
        return 0;
    }
    clamp_cutout_radius(corner_radius as f64, scale_factor, phys_w, phys_h)
}

/// Returns `true` when `SetWindowRgn` should trigger an immediate repaint (`bRedraw = true`):
/// either explicitly requested by caller OR when the child HWND bounds did not change (so no
/// `SetWindowPos` repaint occurred to flush an updated cutout/scale region, e.g. Zen / fullscreen).
#[cfg_attr(not(any(target_os = "windows", test)), allow(dead_code))]
#[inline]
pub(crate) const fn should_redraw_cutout_region(redraw_rgn: bool, bounds_changed: bool) -> bool {
    redraw_rgn || !bounds_changed
}

#[cfg(test)]
mod tests {
    use super::{
        effective_outer_region_radius, OverlayCutoutRect, RegionSignature, RegionSignatureCache,
        ZeroCutoutDecision,
    };

    #[test]
    fn maximized_radius_zero_preserves_mpo_fast_path_and_unmaximized_framed_applies_round_rgn() {
        let mut cache = RegionSignatureCache::default();
        let hwnd: isize = 0xAA00_0012;
        let empty: Vec<OverlayCutoutRect> = Vec::new();

        // 1. Maximized (corner_radius = 0) + 0 cutouts -> effective radius 0 -> SkipMpoFastPath
        let max_radius = effective_outer_region_radius(0, 1.25, 1920, 1080);
        assert_eq!(max_radius, 0);
        let sig_max = RegionSignature::new(0, 38, 1920, 1042, 0, 1.25, &empty).unwrap();
        assert_eq!(
            cache.decide_region_action(hwnd, &sig_max, false, max_radius),
            ZeroCutoutDecision::SkipMpoFastPath
        );
        cache.record_with_carved(hwnd, sig_max, false, max_radius, Vec::new());
        assert!(!cache.has_region(hwnd));

        // 2. Unmaximized framed mode (corner_radius = 12 @ 125% DPI -> 15px) -> ApplyCarvedRegion
        let framed_radius = effective_outer_region_radius(12, 1.25, 1280, 760);
        assert_eq!(framed_radius, 15);
        let sig_framed = RegionSignature::new(244, 38, 1280, 760, 12, 1.25, &empty).unwrap();
        assert_eq!(
            cache.decide_region_action(hwnd, &sig_framed, false, framed_radius),
            ZeroCutoutDecision::ApplyCarvedRegion
        );
        cache.record_with_carved(hwnd, sig_framed, true, framed_radius, Vec::new());
        assert!(cache.has_region(hwnd));
        assert_eq!(cache.outer_radius(hwnd), Some(15));

        // Identical framed geometry -> CachedNoop
        assert_eq!(
            cache.decide_region_action(hwnd, &sig_framed, false, framed_radius),
            ZeroCutoutDecision::CachedNoop
        );

        // Resizing unmaximized framed viewport invalidates carved_matches so rounded region updates!
        assert!(!cache.carved_matches(hwnd, 1400, 760, framed_radius, &[]));
        assert!(cache.carved_matches(hwnd, 1280, 760, framed_radius, &[]));

        // 3. Transition back to maximized (corner_radius = 0) + 0 cutouts -> ResetRegionOnce (restores MPO!)
        assert_eq!(
            cache.decide_region_action(hwnd, &sig_max, false, max_radius),
            ZeroCutoutDecision::ResetRegionOnce
        );
        cache.record_with_carved(hwnd, sig_max, false, max_radius, Vec::new());
        assert!(!cache.has_region(hwnd));

        // Subsequent maximized resize stays on SkipMpoFastPath (zero SetWindowRgn)
        let sig_max_resized = RegionSignature::new(0, 38, 2560, 1402, 0, 1.25, &empty).unwrap();
        assert_eq!(
            cache.decide_region_action(hwnd, &sig_max_resized, false, 0),
            ZeroCutoutDecision::SkipMpoFastPath
        );
    }

    #[test]
    fn effective_outer_region_radius_scales_with_dpi_and_clamps_small_viewports() {
        assert_eq!(effective_outer_region_radius(-4, 1.0, 1280, 800), 0);
        assert_eq!(effective_outer_region_radius(0, 1.5, 1280, 800), 0);
        assert_eq!(effective_outer_region_radius(12, 1.0, 1280, 800), 12);
        assert_eq!(effective_outer_region_radius(12, 1.25, 1280, 800), 15);
        assert_eq!(effective_outer_region_radius(12, 1.5, 1280, 800), 18);
        assert_eq!(effective_outer_region_radius(12, 2.0, 1280, 800), 24);
        assert_eq!(effective_outer_region_radius(12, 2.0, 20, 20), 10);
    }

    #[test]
    fn cutout_region_redraw_triggers_when_bounds_unchanged_and_skips_during_resize_drag() {
        use super::should_redraw_cutout_region;

        // Resize drag (`bounds_changed == true`, `redraw_rgn == false`): skip extra GDI redraw.
        assert!(!should_redraw_cutout_region(false, true));
        // Unchanged bounds (e.g. Zen / fullscreen cutout or scale change): force immediate redraw.
        assert!(should_redraw_cutout_region(false, false));
        // Explicit caller redraw always respected.
        assert!(should_redraw_cutout_region(true, true));
        assert!(should_redraw_cutout_region(true, false));
    }
}
