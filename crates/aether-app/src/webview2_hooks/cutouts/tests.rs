use super::region::{
    bounds_cache_matches, bounds_cache_record, clamp_cutout_radius, collect_carved_cutout_rects,
    effective_outer_region_radius, invalidate_hwnd_region_cache, is_full_viewport_cutout,
    region_cache_has_region, region_cache_matches, region_cache_record, OverlayCutoutRect,
    RegionSignature, RegionSignatureCache, ZeroCutoutDecision,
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

    region_cache_record(hwnd, sig, true);
    bounds_cache_record(hwnd, (0, 40, 800, 600));
    assert!(region_cache_matches(hwnd, &sig));
    assert!(region_cache_has_region(hwnd));
    assert!(bounds_cache_matches(hwnd, (0, 40, 800, 600)));

    invalidate_hwnd_region_cache(hwnd);
    assert!(!region_cache_matches(hwnd, &sig));
    assert!(!region_cache_has_region(hwnd));
    assert!(!bounds_cache_matches(hwnd, (0, 40, 800, 600)));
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
fn zero_cutout_mpo_fast_path_skips_maximized_empty_and_rounds_unmaximized_framed() {
    let mut cache = RegionSignatureCache::default();
    let hwnd: isize = 0x5555_0001;

    // Maximized (`corner_radius = 0`) + 0 cutouts must stay on the MPO fast-path.
    let empty_cutouts: Vec<OverlayCutoutRect> = Vec::new();
    let carved_empty = collect_carved_cutout_rects(0, 40, 1280, 760, 1.0, &empty_cutouts);
    assert!(carved_empty.is_empty());

    let sig_empty_1 = RegionSignature::new(0, 40, 1280, 760, 0, 1.0, &empty_cutouts).unwrap();
    let r0 = effective_outer_region_radius(0, 1.0, 1280, 760);
    assert_eq!(r0, 0);
    assert_eq!(
        cache.decide_region_action(hwnd, &sig_empty_1, !carved_empty.is_empty(), r0),
        ZeroCutoutDecision::SkipMpoFastPath
    );
    cache.record_with_carved(hwnd, sig_empty_1, false, r0, Vec::new());
    assert!(!cache.has_region(hwnd));

    // Same empty geometry hits cache -> CachedNoop
    assert_eq!(
        cache.decide_region_action(hwnd, &sig_empty_1, false, r0),
        ZeroCutoutDecision::CachedNoop
    );

    // Resized maximized empty -> empty still skips SetWindowRgn (no GDI calls, MPO stays active)
    let sig_empty_resized = RegionSignature::new(0, 40, 1440, 900, 0, 1.0, &empty_cutouts).unwrap();
    assert_eq!(
        cache.decide_region_action(hwnd, &sig_empty_resized, false, 0),
        ZeroCutoutDecision::SkipMpoFastPath
    );
    cache.record_with_carved(hwnd, sig_empty_resized, false, 0, Vec::new());
    assert!(!cache.has_region(hwnd));

    // Degenerate / full-viewport-only cutouts also produce 0 carved rects -> SkipMpoFastPath
    let full_scrim = vec![sample_cutout(0.0, 40.0, 1440.0, 900.0, 0.0)];
    let carved_scrim = collect_carved_cutout_rects(0, 40, 1440, 900, 1.0, &full_scrim);
    assert!(carved_scrim.is_empty());

    // Transition empty -> non-empty popover applies GDI region and marks has_region = true
    let popover = vec![sample_cutout(1080.0, 52.0, 320.0, 400.0, 12.0)];
    let carved_popover = collect_carved_cutout_rects(0, 40, 1440, 900, 1.0, &popover);
    assert_eq!(carved_popover.len(), 1);
    let sig_popover = RegionSignature::new(0, 40, 1440, 900, 0, 1.0, &popover).unwrap();
    assert_eq!(
        cache.decide_region_action(hwnd, &sig_popover, !carved_popover.is_empty(), 0),
        ZeroCutoutDecision::ApplyCarvedRegion
    );
    cache.record_with_carved(hwnd, sig_popover, true, 0, carved_popover);
    assert!(cache.has_region(hwnd));

    // Transition non-empty -> maximized empty resets SetWindowRgn(hwnd, None, true) ONCE and clears has_region
    assert_eq!(
        cache.decide_region_action(hwnd, &sig_empty_resized, false, 0),
        ZeroCutoutDecision::ResetRegionOnce
    );
    cache.record_with_carved(hwnd, sig_empty_resized, false, 0, Vec::new());
    assert!(!cache.has_region(hwnd));

    // Unmaximized framed mode (`corner_radius = 12`) applies rounded outer region even with 0 cutouts
    let r12 = effective_outer_region_radius(12, 1.0, 1280, 760);
    assert_eq!(r12, 12);
    let sig_framed = RegionSignature::new(0, 40, 1280, 760, 12, 1.0, &empty_cutouts).unwrap();
    assert_eq!(
        cache.decide_region_action(hwnd, &sig_framed, false, r12),
        ZeroCutoutDecision::ApplyCarvedRegion
    );
    cache.record_with_carved(hwnd, sig_framed, true, r12, Vec::new());
    assert!(cache.has_region(hwnd));

    // Maximizing back (`corner_radius = 0`, 0 cutouts) resets SetWindowRgn(hwnd, None, true) once
    let sig_empty_3 = RegionSignature::new(0, 40, 1600, 900, 0, 1.0, &empty_cutouts).unwrap();
    assert_eq!(
        cache.decide_region_action(hwnd, &sig_empty_3, false, 0),
        ZeroCutoutDecision::ResetRegionOnce
    );
    cache.record_with_carved(hwnd, sig_empty_3, false, 0, Vec::new());
    assert!(!cache.has_region(hwnd));

    // Subsequent maximized empty resize returns to SkipMpoFastPath
    let sig_empty_4 = RegionSignature::new(0, 40, 1920, 1040, 0, 1.0, &empty_cutouts).unwrap();
    assert_eq!(
        cache.decide_region_action(hwnd, &sig_empty_4, false, 0),
        ZeroCutoutDecision::SkipMpoFastPath
    );

    // DPI-scaled effective outer radius verification
    assert_eq!(effective_outer_region_radius(0, 1.0, 1280, 760), 0);
    assert_eq!(effective_outer_region_radius(12, 1.0, 1280, 760), 12);
    assert_eq!(effective_outer_region_radius(12, 1.25, 1600, 900), 15);
    assert_eq!(effective_outer_region_radius(24, 1.5, 1920, 1080), 36);
}

#[test]
fn collect_carved_cutout_rects_preserves_unclamped_top_edge_for_straddling_dropdowns() {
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

#[test]
fn logical_rect_f64_to_phys_bounds_uses_edge_rounding_without_fractional_dpi_seams() {
    use super::region::logical_rect_f64_to_phys_bounds;

    // Fractional DPI edge case where width-rounding `(497 * 1.25).round() == 621`
    // disagreed by 1px with edge-rounding `((241 + 497) * 1.25).round() - (241 * 1.25).round() == 622`.
    let (px, py, pw, ph) = logical_rect_f64_to_phys_bounds(241.0, 38.0, 497.0, 762.0, 1.25);
    assert_eq!((px, py, pw, ph), (301, 48, 622, 952));

    // Adjacent left + right panes spanning [0..1600] CSS px at 1.20x TextScaleFactor = exact 1920px.
    for scale in [1.0, 1.2, 1.25, 1.5, 1.75, 2.0, 2.25] {
        let (lx, ly, lw, lh) = logical_rect_f64_to_phys_bounds(0.0, 38.0, 244.0, 862.0, scale);
        let (rx, ry, rw, rh) = logical_rect_f64_to_phys_bounds(244.0, 38.0, 1356.0, 862.0, scale);
        assert_eq!(lx + lw, rx, "sidebar/content seam must be 0px at {scale}x");
        assert_eq!(ly, ry);
        assert_eq!(lh, rh);
        assert_eq!(
            rx + rw,
            (1600.0 * scale).round() as i32,
            "right edge must match physical viewport width at {scale}x"
        );
    }

    // Invalid scales fall back safely to 1.0 and degenerate dims clamp to >= 1.
    assert_eq!(
        logical_rect_f64_to_phys_bounds(10.0, 20.0, 0.0, -5.0, f64::NAN),
        (10, 20, 1, 1)
    );
}
