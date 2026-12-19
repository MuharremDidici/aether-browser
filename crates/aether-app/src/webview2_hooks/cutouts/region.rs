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
        self.record_with_carved(hwnd_key, sig, has_region, Vec::new());
    }

    pub(crate) fn record_with_carved(
        &mut self,
        hwnd_key: isize,
        sig: RegionSignature,
        has_region: bool,
        last_carved: Vec<CarvedCutoutRect>,
    ) {
        let entry = RegionCacheEntry {
            sig,
            has_region,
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

    pub(crate) fn carved_matches(&self, hwnd_key: isize, carved: &[CarvedCutoutRect]) -> bool {
        self.entries
            .get(&hwnd_key)
            .is_some_and(|e| e.has_region && e.last_carved == carved)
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
pub(crate) fn region_cache_decide(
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
    carved: Vec<CarvedCutoutRect>,
) {
    if let Ok(mut c) = REGION_CACHE.lock() {
        c.record_with_carved(hwnd_key, sig, has_region, carved);
    }
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn region_cache_carved_matches(hwnd_key: isize, carved: &[CarvedCutoutRect]) -> bool {
    REGION_CACHE
        .lock()
        .map(|c| c.carved_matches(hwnd_key, carved))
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

/// Returns the effective outer viewport GDI region corner radius when carving transient cutouts.
/// Always `0` so opening a transient popover/dropdown never snaps the rectangular MPO viewport
/// corners to jagged 1-bit GDI rounded corners (keeping outer corners identical between the
/// zero-cutout MPO fast path and active-cutout states, while carved cutout holes keep smooth radii).
pub(crate) fn effective_outer_region_radius(_corner_radius: i32) -> i32 {
    0
}
