use super::{
    clamp_windowpos_to_fullscreen_rect, compute_fullscreen_minmaxinfo, hit_test_frameless_client,
    hit_test_max_button_rect, parse_max_button_rect, should_bypass_nccalcsize_for_fullscreen,
    strip_fullscreen_window_style, FullscreenMonitorRect, MaxButtonRect,
    FULLSCREEN_STRIP_STYLE_MASK, FULLSCREEN_SWP_NOMOVE, FULLSCREEN_SWP_NOSIZE,
};
use serde_json::json;

#[test]
fn bypasses_nccalcsize_only_for_valid_rect_calc_in_fullscreen() {
    assert!(should_bypass_nccalcsize_for_fullscreen(true, true));
    assert!(!should_bypass_nccalcsize_for_fullscreen(false, true));
    assert!(!should_bypass_nccalcsize_for_fullscreen(true, false));
    assert!(!should_bypass_nccalcsize_for_fullscreen(false, false));
}

#[test]
fn strip_fullscreen_style_clears_maximize_and_frame_bits() {
    let original = 0x16CF_0000u32 as i32; // WS_VISIBLE | WS_CLIPSIBLINGS | WS_CLIPCHILDREN | WS_MAXIMIZE | WS_CAPTION | WS_THICKFRAME | WS_MINIMIZEBOX | WS_MAXIMIZEBOX
    let stripped = strip_fullscreen_window_style(original);
    assert_eq!((stripped as u32) & FULLSCREEN_STRIP_STYLE_MASK, 0);
    assert_ne!((stripped as u32) & 0x1000_0000, 0); // WS_VISIBLE preserved

    #[cfg(target_os = "windows")]
    {
        use windows::Win32::UI::WindowsAndMessaging::{
            WS_CAPTION, WS_MAXIMIZE, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_THICKFRAME,
        };
        let sdk_mask =
            (WS_MAXIMIZE | WS_CAPTION | WS_THICKFRAME | WS_MINIMIZEBOX | WS_MAXIMIZEBOX).0;
        assert_eq!(FULLSCREEN_STRIP_STYLE_MASK, sdk_mask);
    }
}

#[test]
fn windowposchanging_overrides_rc_work_clamping_to_exact_rc_monitor() {
    let mon = FullscreenMonitorRect {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1080,
    };

    #[cfg(target_os = "windows")]
    {
        use windows::Win32::UI::WindowsAndMessaging::{SWP_NOMOVE, SWP_NOSIZE};
        assert_eq!(FULLSCREEN_SWP_NOSIZE, SWP_NOSIZE.0);
        assert_eq!(FULLSCREEN_SWP_NOMOVE, SWP_NOMOVE.0);
    }

    // Delayed tao SWP_ASYNCWINDOWPOS / ShowWindow shrinking height to rcWork (1032) is overridden
    assert_eq!(
        clamp_windowpos_to_fullscreen_rect(0, 0, 0, 1920, 1032, mon),
        Some((0, 0, 1920, 1080))
    );
    // SWP_NOMOVE with shrunk size still restores monitor size while keeping x/y
    assert_eq!(
        clamp_windowpos_to_fullscreen_rect(FULLSCREEN_SWP_NOMOVE, 0, 0, 1920, 1032, mon),
        Some((0, 0, 1920, 1080))
    );
    // SWP_NOSIZE with shifted origin restores monitor origin while keeping cx/cy
    assert_eq!(
        clamp_windowpos_to_fullscreen_rect(FULLSCREEN_SWP_NOSIZE, 12, 24, 1920, 1080, mon),
        Some((0, 0, 1920, 1080))
    );
    // Secondary monitor rect also enforced exactly
    let mon2 = FullscreenMonitorRect {
        left: 1920,
        top: 0,
        right: 4480,
        bottom: 1440,
    };
    assert_eq!(
        clamp_windowpos_to_fullscreen_rect(0, 1920, 0, 2560, 1392, mon2),
        Some((1920, 0, 2560, 1440))
    );
    // Exact rcMonitor match requires no override
    assert_eq!(
        clamp_windowpos_to_fullscreen_rect(0, 1920, 0, 2560, 1440, mon2),
        None
    );
    // Z-order-only (SWP_NOMOVE | SWP_NOSIZE) is left untouched
    assert_eq!(
        clamp_windowpos_to_fullscreen_rect(
            FULLSCREEN_SWP_NOSIZE | FULLSCREEN_SWP_NOMOVE,
            0,
            0,
            0,
            0,
            mon
        ),
        None
    );
    // MINMAXINFO matches full monitor size
    assert_eq!(compute_fullscreen_minmaxinfo(mon2), (0, 0, 2560, 1440));
}

#[test]
fn htmaxbutton_hit_test_uses_reported_rect_with_dpi_and_disables_when_absent() {
    // Omitted, null, or invalid rects disable HTMAXBUTTON completely
    assert_eq!(parse_max_button_rect(None), None);
    assert_eq!(parse_max_button_rect(Some(&json!(null))), None);
    assert_eq!(
        parse_max_button_rect(Some(&json!({ "x": 100, "y": 4, "width": 0, "height": 28 }))),
        None
    );
    assert!(!hit_test_max_button_rect(1200, 14, 1.0, None));

    // Reported rect from AuraCaptionBar / UnifiedIslandBar / Titlebar
    let rect = parse_max_button_rect(Some(&json!({
        "x": 1190,
        "y": 4,
        "width": 32,
        "height": 28
    })))
    .expect("valid maxButtonRect");
    assert_eq!(
        rect,
        MaxButtonRect {
            x: 1190.0,
            y: 4.0,
            width: 32.0,
            height: 28.0,
            scale: 0.0,
        }
    );

    // At 100% DPI: [1190, 1222) x [4, 32)
    assert!(hit_test_max_button_rect(1190, 4, 1.0, Some(rect)));
    assert!(hit_test_max_button_rect(1205, 18, 1.0, Some(rect)));
    assert!(!hit_test_max_button_rect(1189, 18, 1.0, Some(rect))); // Minimize button neighbor
    assert!(!hit_test_max_button_rect(1222, 18, 1.0, Some(rect))); // Close button neighbor

    // At 150% DPI: [1785, 1833) x [6, 48)
    assert!(hit_test_max_button_rect(1800, 20, 1.5, Some(rect)));
    assert!(!hit_test_max_button_rect(1780, 20, 1.5, Some(rect)));

    // TextScaleFactor 120% on 100% monitor DPI: max_btn.scale = 1.2 overrides monitor_scale = 1.0
    // while outer window resize borders stay at monitor DPI (6px at 1.0x).
    let scaled_btn = parse_max_button_rect(Some(&json!({
        "x": 1520.5,
        "y": 4.0,
        "width": 32.0,
        "height": 28.0
    })))
    .unwrap()
    .with_scale(1.2);
    // Physical bounds at 1.20x: x in [1825, 1863), y in [5, 38)
    assert_eq!(
        hit_test_frameless_client(1840, 20, 1920, 1080, 1.0, true, false, Some(scaled_btn)),
        Some(aether_shell_native::hit_test::HT_MAXBUTTON)
    );
    // Old 1.0x position (1536, 18) must NOT trigger HTMAXBUTTON when Chrome is at 1.20x!
    assert_eq!(
        hit_test_frameless_client(1536, 18, 1920, 1080, 1.0, true, false, Some(scaled_btn)),
        None
    );
    // Restored window resize border thickness stays 6px at monitor_scale = 1.0 (not 7px from 1.2x).
    assert_eq!(
        hit_test_frameless_client(5, 500, 1920, 1080, 1.0, false, false, Some(scaled_btn)),
        Some(aether_shell_native::hit_test::HT_LEFT)
    );
    assert_eq!(
        hit_test_frameless_client(6, 500, 1920, 1080, 1.0, false, false, Some(scaled_btn)),
        None
    );
    // Restored window HTMAXBUTTON still works at 1.20x below the 6px top resize border.
    assert_eq!(
        hit_test_frameless_client(1840, 20, 1920, 1080, 1.0, false, false, Some(scaled_btn)),
        Some(aether_shell_native::hit_test::HT_MAXBUTTON)
    );
}

#[test]
fn cross_monitor_windowpos_skips_fullscreen_clamping() {
    let mon1 = FullscreenMonitorRect {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1080,
    };
    let mon2 = FullscreenMonitorRect {
        left: 1920,
        top: 0,
        right: 4480,
        bottom: 1440,
    };
    assert!(super::should_clamp_windowpos_for_monitor(mon1, mon1));
    assert!(!super::should_clamp_windowpos_for_monitor(mon1, mon2));
}

#[test]
fn frameless_hit_test_delegates_resize_borders_and_htmaxbutton_to_native_shell() {
    use aether_shell_native::{
        hit_test::{
            HT_BOTTOM, HT_BOTTOMLEFT, HT_BOTTOMRIGHT, HT_CAPTION, HT_CLIENT, HT_LEFT, HT_MAXBUTTON,
            HT_RIGHT, HT_TOP, HT_TOPLEFT, HT_TOPRIGHT,
        },
        hit_test_frameless_window, HitTestResult, ResizeEdge, ShellRect,
    };

    let max_btn = Some(ShellRect::new(1190.0, 4.0, 32.0, 28.0));

    // 8 resize borders at 100% DPI (border = 6px)
    assert_eq!(
        hit_test_frameless_window(2, 2, 1280, 800, 1.0, false, false, max_btn),
        Some(HitTestResult::ResizeBorder(ResizeEdge::TopLeft))
    );
    assert_eq!(
        hit_test_frameless_window(1278, 2, 1280, 800, 1.0, false, false, max_btn),
        Some(HitTestResult::ResizeBorder(ResizeEdge::TopRight))
    );
    assert_eq!(
        hit_test_frameless_window(2, 798, 1280, 800, 1.0, false, false, max_btn),
        Some(HitTestResult::ResizeBorder(ResizeEdge::BottomLeft))
    );
    assert_eq!(
        hit_test_frameless_window(1278, 798, 1280, 800, 1.0, false, false, max_btn),
        Some(HitTestResult::ResizeBorder(ResizeEdge::BottomRight))
    );
    assert_eq!(
        hit_test_frameless_window(2, 400, 1280, 800, 1.0, false, false, max_btn),
        Some(HitTestResult::ResizeBorder(ResizeEdge::Left))
    );
    assert_eq!(
        hit_test_frameless_window(1278, 400, 1280, 800, 1.0, false, false, max_btn),
        Some(HitTestResult::ResizeBorder(ResizeEdge::Right))
    );
    assert_eq!(
        hit_test_frameless_window(640, 2, 1280, 800, 1.0, false, false, max_btn),
        Some(HitTestResult::ResizeBorder(ResizeEdge::Top))
    );
    assert_eq!(
        hit_test_frameless_window(640, 798, 1280, 800, 1.0, false, false, max_btn),
        Some(HitTestResult::ResizeBorder(ResizeEdge::Bottom))
    );

    // HTMAXBUTTON inside caption area (below top 6px resize border)
    assert_eq!(
        hit_test_frameless_window(1205, 18, 1280, 800, 1.0, false, false, max_btn),
        Some(HitTestResult::MaximizeButton)
    );

    // Maximized suppresses all 8 resize borders while preserving HTMAXBUTTON (Windows 11 Snap Layouts)
    for (px, py) in [
        (2, 2),
        (1278, 2),
        (2, 798),
        (1278, 798),
        (2, 400),
        (1278, 400),
        (640, 2),
        (640, 798),
    ] {
        assert_eq!(
            hit_test_frameless_window(px, py, 1280, 800, 1.0, true, false, max_btn),
            None,
            "maximized resize border ({px}, {py}) must be disabled"
        );
    }
    assert_eq!(
        hit_test_frameless_window(1205, 18, 1280, 800, 1.0, true, false, max_btn),
        Some(HitTestResult::MaximizeButton)
    );
    // Even inside top 6px strip, maximized Restore button returns HTMAXBUTTON instead of HTTOP
    assert_eq!(
        hit_test_frameless_window(1205, 4, 1280, 800, 1.0, true, false, max_btn),
        Some(HitTestResult::MaximizeButton)
    );
    // 150% DPI maximized HTMAXBUTTON hit-testing
    assert_eq!(
        hit_test_frameless_window(1800, 20, 1920, 1200, 1.5, true, false, max_btn),
        Some(HitTestResult::MaximizeButton)
    );
    // Absent max_btn (e.g. modal overlay) disables HTMAXBUTTON while maximized
    assert_eq!(
        hit_test_frameless_window(1205, 18, 1280, 800, 1.0, true, false, None),
        None
    );

    // Fullscreen suppresses both resize borders and HTMAXBUTTON
    assert_eq!(
        hit_test_frameless_window(2, 2, 1280, 800, 1.0, false, true, max_btn),
        None
    );
    assert_eq!(
        hit_test_frameless_window(1205, 18, 1280, 800, 1.0, false, true, max_btn),
        None
    );

    // Window subclass gate keeps HTMAXBUTTON enabled when not fullscreen and no overlay is active
    assert!(super::should_allow_max_button_hit_test(false, false, false));
    assert!(!super::should_allow_max_button_hit_test(true, false, false));
    assert!(!super::should_allow_max_button_hit_test(false, true, false));
    assert!(!super::should_allow_max_button_hit_test(false, false, true));

    #[cfg(target_os = "windows")]
    {
        use windows::Win32::UI::WindowsAndMessaging::{
            HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT, HTCAPTION, HTCLIENT, HTLEFT, HTMAXBUTTON,
            HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT,
        };
        assert_eq!(HT_CLIENT, HTCLIENT as isize);
        assert_eq!(HT_CAPTION, HTCAPTION as isize);
        assert_eq!(HT_MAXBUTTON, HTMAXBUTTON as isize);
        assert_eq!(HT_LEFT, HTLEFT as isize);
        assert_eq!(HT_RIGHT, HTRIGHT as isize);
        assert_eq!(HT_TOP, HTTOP as isize);
        assert_eq!(HT_TOPLEFT, HTTOPLEFT as isize);
        assert_eq!(HT_TOPRIGHT, HTTOPRIGHT as isize);
        assert_eq!(HT_BOTTOM, HTBOTTOM as isize);
        assert_eq!(HT_BOTTOMLEFT, HTBOTTOMLEFT as isize);
        assert_eq!(HT_BOTTOMRIGHT, HTBOTTOMRIGHT as isize);
    }
}

#[test]
fn single_tab_drag_guards_ignore_sibling_focus_descendants_and_active_sizemove() {
    use super::{
        should_abort_drag_on_capture_changed, should_abort_drag_on_killfocus,
        should_expire_single_tab_drag,
    };
    use std::time::Duration;

    // WM_KILLFOCUS: never abort sibling windows, descendant child WebViews, pending drag start, or live move loop
    assert!(!should_abort_drag_on_killfocus(false, false, false, false));
    assert!(!should_abort_drag_on_killfocus(true, false, false, true));
    assert!(!should_abort_drag_on_killfocus(true, false, true, false));
    assert!(!should_abort_drag_on_killfocus(true, true, false, false));
    assert!(should_abort_drag_on_killfocus(true, false, false, false));

    // WM_CAPTURECHANGED: never abort during ReleaseCapture, pending drag start, live sizemove, or capture=NULL
    assert!(!should_abort_drag_on_capture_changed(
        false, false, false, false, true
    ));
    assert!(!should_abort_drag_on_capture_changed(
        true, true, false, false, true
    ));
    assert!(!should_abort_drag_on_capture_changed(
        true, false, false, true, true
    ));
    assert!(!should_abort_drag_on_capture_changed(
        true, false, true, false, true
    ));
    assert!(!should_abort_drag_on_capture_changed(
        true, false, false, false, false
    ));
    assert!(should_abort_drag_on_capture_changed(
        true, false, false, false, true
    ));

    // Timeout applies only before entering Win32 modal move loop; once entered_sizemove=true, long drags stay valid
    assert!(!should_expire_single_tab_drag(
        false,
        Duration::from_secs(5),
        Duration::from_secs(10)
    ));
    assert!(should_expire_single_tab_drag(
        false,
        Duration::from_secs(11),
        Duration::from_secs(10)
    ));
    assert!(!should_expire_single_tab_drag(
        true,
        Duration::from_secs(30),
        Duration::from_secs(10)
    ));
}

#[test]
fn global_launcher_hotkey_id_and_wparam_match() {
    use super::{is_global_launcher_hotkey_wparam, GLOBAL_LAUNCHER_HOTKEY_ID};
    assert_eq!(GLOBAL_LAUNCHER_HOTKEY_ID, 0xAE74);
    assert!(is_global_launcher_hotkey_wparam(0xAE74));
    assert!(!is_global_launcher_hotkey_wparam(0xAE75));
    assert!(!is_global_launcher_hotkey_wparam(0));
}
