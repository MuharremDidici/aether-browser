//! WebView2 child container bounds, Z-order ordering, reparenting, and Win32 GDI cutout regions.

mod region;
#[cfg(test)]
mod tests;
mod win32;

#[allow(unused_imports)]
pub(crate) use region::{
    bounds_cache_matches, bounds_cache_record, collect_carved_cutout_rects,
    effective_outer_region_radius, hash_cutouts, invalidate_hwnd_region_cache,
    region_cache_carved_matches, region_cache_decide, region_cache_has_region, region_cache_record,
    region_cache_record_with_carved, CarvedCutoutRect, RegionCacheEntry, RegionSignature,
    RegionSignatureCache, ZeroCutoutDecision,
};
pub use region::{logical_rect_f64_to_phys_bounds, OverlayCutoutRect};
pub use win32::{
    apply_webview_cutouts, bring_webview_to_top, invalidate_webview_region_cache,
    notify_parent_position_changed, reparent_tab_webview, send_webview_to_bottom,
    set_tab_webview_bounds_and_cutouts_sync, sync_webview_to_client_rect,
};
