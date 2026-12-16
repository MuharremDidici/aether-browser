use aether_shell_native::{
    action_button_rects, compute_ntp_geometry, nav_button_rects, run_native_frame_state_pass,
    tab_close_button_rect, BackdropMaterial, ChromeStyle, CompositorBackend, CornerStyle,
    D3dDriverKind, DwmWindowPolicy, HitTestResult, InteractiveKind, NativeD2dShellRenderer,
    NativeShellAction, NativeShellError, NativeShellFrameState, NativeShellTabItem,
    RenderTargetKind, ShellThemeTokens, ThemeModifiers, ThemePreset, TunnelStatus,
    Win32DwmCompositor, WindowGeometryFlags,
};

fn build_sample_frame_state(style: ChromeStyle, is_ntp: bool) -> NativeShellFrameState {
    let mut state = NativeShellFrameState::default();
    state.layout_config.chrome_style = style;
    state.layout_config.viewport_width = 1280.0;
    state.layout_config.viewport_height = 800.0;
    state.layout_config.dpi_scale = 1.0;

    let mut pinned = NativeShellTabItem::new("tab-pin", "Mail", "https://mail.example.com");
    pinned.is_pinned = true;

    let mut ntp_tab = NativeShellTabItem::new("tab-ntp", "New Tab", "aether://newtab");
    ntp_tab.is_active = is_ntp;

    let mut web_tab = NativeShellTabItem::new("tab-web", "Docs", "https://docs.rs");
    web_tab.is_active = !is_ntp;
    web_tab.can_go_back = true;

    state.tabs = vec![pinned, ntp_tab, web_tab];
    state.active_tab_id = Some(if is_ntp {
        "tab-ntp".to_string()
    } else {
        "tab-web".to_string()
    });
    state.security.shield_blocked_count = 17;
    state.security.trackers_blocked_total = 142;
    state.security.tunnel_status = TunnelStatus::ConnectedQuic;
    state.sync_from_active_tab();
    state
}

#[test]
fn win32_dwm_compositor_handles_invalid_hwnd_and_policy_safely() {
    let mut dwm = Win32DwmCompositor::new();
    let policy = DwmWindowPolicy::derive(
        ThemePreset::Dark,
        ThemeModifiers::default(),
        WindowGeometryFlags::default(),
    );

    assert_eq!(
        dwm.apply_policy_checked(0, policy),
        Err(NativeShellError::InvalidHwnd)
    );
    assert_eq!(
        dwm.extend_frame_into_client_area(0, -1, -1, -1, -1),
        Err(NativeShellError::InvalidHwnd)
    );
    assert_eq!(
        dwm.apply_backdrop(0, BackdropMaterial::Acrylic),
        Err(NativeShellError::InvalidHwnd)
    );
    assert_eq!(
        dwm.apply_corner_style(0, CornerStyle::Rounded),
        Err(NativeShellError::InvalidHwnd)
    );

    // CompositorBackend::apply_policy must never panic on invalid HWND.
    dwm.begin_frame();
    dwm.apply_policy(0, policy);
    dwm.end_frame();
    assert_eq!(dwm.frame_count, 1);
    assert_eq!(dwm.applied_count, 0);
}

#[test]
fn native_d2d_renderer_offscreen_render_resize_ntp_and_drop() {
    let mut renderer = NativeD2dShellRenderer::new_offscreen(1280, 800, 1.0)
        .expect("offscreen D3D11/WARP + Direct2D renderer must initialize in headless/CI");

    #[cfg(windows)]
    assert!(matches!(
        renderer.driver_kind(),
        D3dDriverKind::Hardware | D3dDriverKind::Warp
    ));
    #[cfg(not(windows))]
    assert_eq!(renderer.driver_kind(), D3dDriverKind::Stub);

    let mut state = build_sample_frame_state(ChromeStyle::Island, true);
    state.omnibox_focused = true;
    state.omnibox_text = "https://aether.dev".to_string();
    state.omnibox_caret_pos = 8;
    state.ntp_search_focused = true;
    state.ntp_search_text = "rust direct2d".to_string();
    state.hover_target = Some(HitTestResult::CloseButton);

    let frame1 = renderer
        .render(&state)
        .expect("initial NTP render should succeed");
    assert_eq!(frame1.frame_index, 1);
    assert!(frame1.active_tab_is_ntp);
    assert_eq!(frame1.physical_width, 1280);
    assert_eq!(frame1.physical_height, 800);

    // Switch to external HTTPS tab and Light theme, then render frame 2.
    state.active_tab_id = Some("tab-web".to_string());
    state.tabs[1].is_active = false;
    state.tabs[2].is_active = true;
    state.omnibox_focused = false;
    state.theme = ShellThemeTokens::resolve(ThemePreset::Light, ThemeModifiers::default());
    state.sync_from_active_tab();
    assert!(!state.active_tab_is_ntp);

    let frame2 = renderer
        .render(&state)
        .expect("external web tab render should succeed");
    assert_eq!(frame2.frame_index, 2);
    assert!(!frame2.active_tab_is_ntp);

    // Resize cleanly, including sanitized zero/NaN edge inputs.
    renderer
        .resize(0, 0, f32::NAN)
        .expect("sanitized zero/NaN resize must not fail");
    assert_eq!(renderer.viewport_size(), (1, 1));
    assert_eq!(renderer.dpi_scale(), 1.0);

    renderer
        .resize(1920, 1080, 1.5)
        .expect("resize to 1920x1080 @ 1.5x DPI should succeed");
    assert_eq!(renderer.viewport_size(), (1920, 1080));
    assert_eq!(renderer.dpi_scale(), 1.5);

    state.layout_config.viewport_width = 1280.0;
    state.layout_config.viewport_height = 720.0;
    state.layout_config.dpi_scale = 1.5;
    state.layout_config.chrome_style = ChromeStyle::Classic;
    let frame3 = renderer
        .render(&state)
        .expect("post-resize classic chrome render should succeed");
    assert_eq!(frame3.frame_index, 3);
    assert_eq!(renderer.frame_count(), 3);

    drop(renderer);
}

#[test]
fn native_d2d_renderer_invalid_hwnd_rejected_cleanly() {
    let res = NativeD2dShellRenderer::new_for_hwnd(0, 1024, 720, 1.0);
    assert!(matches!(res, Err(NativeShellError::InvalidHwnd)));
}

#[test]
fn hit_test_and_action_resolution_integration_across_chrome_styles() {
    for (style, scale) in [
        (ChromeStyle::Island, 1.0_f32),
        (ChromeStyle::Classic, 1.5_f32),
        (ChromeStyle::Spatial, 1.25_f32),
    ] {
        let mut state = build_sample_frame_state(style, true);
        state.layout_config.dpi_scale = scale;
        let layout = state.solve_layout();

        let to_phys = |lx: f32, ly: f32| -> (i32, i32) {
            ((lx * scale).round() as i32, (ly * scale).round() as i32)
        };

        // Window controls
        let min_r = layout.window_controls.minimize;
        let (_, action) = run_native_frame_state_pass(
            &state,
            to_phys(min_r.x + min_r.width * 0.5, min_r.y + min_r.height * 0.5),
        );
        assert_eq!(action, Some(NativeShellAction::WindowMinimize));

        let max_r = layout.window_controls.maximize;
        let (out, action) = run_native_frame_state_pass(
            &state,
            to_phys(max_r.x + max_r.width * 0.5, max_r.y + max_r.height * 0.5),
        );
        assert_eq!(out.hit_test, HitTestResult::MaximizeButton);
        assert_eq!(action, Some(NativeShellAction::WindowMaximize));

        let close_r = layout.window_controls.close;
        let (_, action) = run_native_frame_state_pass(
            &state,
            to_phys(
                close_r.x + close_r.width * 0.5,
                close_r.y + close_r.height * 0.5,
            ),
        );
        assert_eq!(action, Some(NativeShellAction::WindowClose));

        // Omnibox focus
        let omni = layout.omnibox_rect;
        let (_, action) = run_native_frame_state_pass(
            &state,
            to_phys(omni.x + omni.width * 0.5, omni.y + omni.height * 0.5),
        );
        assert_eq!(action, Some(NativeShellAction::OmniboxFocus));

        // Tabs & close button sub-rect
        if let Some(pinned_r) = layout.tab_rects.first() {
            assert!(tab_close_button_rect(*pinned_r, true).is_none());
            let (_, action) = run_native_frame_state_pass(
                &state,
                to_phys(
                    pinned_r.x + pinned_r.width * 0.5,
                    pinned_r.y + pinned_r.height * 0.5,
                ),
            );
            assert_eq!(
                action,
                Some(NativeShellAction::TabSelect("tab-pin".to_string()))
            );
        }

        if let Some(tab1_r) = layout.tab_rects.get(1) {
            if let Some(close_btn) = tab_close_button_rect(*tab1_r, false) {
                let (_, action) = run_native_frame_state_pass(
                    &state,
                    to_phys(
                        close_btn.x + close_btn.width * 0.5,
                        close_btn.y + close_btn.height * 0.5,
                    ),
                );
                assert_eq!(
                    action,
                    Some(NativeShellAction::TabClose("tab-ntp".to_string()))
                );
            }
            let (_, action) =
                run_native_frame_state_pass(&state, to_phys(tab1_r.x + 12.0, tab1_r.y + 12.0));
            assert_eq!(
                action,
                Some(NativeShellAction::TabSelect("tab-ntp".to_string()))
            );
        }

        // New tab button
        if let Some(new_btn) = layout.new_tab_button_rect {
            let (_, action) = run_native_frame_state_pass(
                &state,
                to_phys(
                    new_btn.x + new_btn.width * 0.5,
                    new_btn.y + new_btn.height * 0.5,
                ),
            );
            assert_eq!(action, Some(NativeShellAction::NewTab));
        }

        // Navigation cluster (Back / Forward / Reload)
        if let Some(nav) = layout
            .interactive_exclusions
            .iter()
            .find(|r| r.kind == InteractiveKind::NavigationCluster)
        {
            let [back, fwd, reload] = nav_button_rects(nav.rect);
            assert_eq!(
                state.resolve_action_at(
                    &layout,
                    to_phys(back.x + back.width * 0.5, back.y + back.height * 0.5).0,
                    to_phys(back.x + back.width * 0.5, back.y + back.height * 0.5).1,
                ),
                Some(NativeShellAction::Back)
            );
            assert_eq!(
                state.resolve_action_at(
                    &layout,
                    to_phys(fwd.x + fwd.width * 0.5, fwd.y + fwd.height * 0.5).0,
                    to_phys(fwd.x + fwd.width * 0.5, fwd.y + fwd.height * 0.5).1,
                ),
                Some(NativeShellAction::Forward)
            );
            assert_eq!(
                state.resolve_action_at(
                    &layout,
                    to_phys(
                        reload.x + reload.width * 0.5,
                        reload.y + reload.height * 0.5
                    )
                    .0,
                    to_phys(
                        reload.x + reload.width * 0.5,
                        reload.y + reload.height * 0.5
                    )
                    .1,
                ),
                Some(NativeShellAction::Reload)
            );
        }

        // Action pill (Shield / Vault / Sidebar / Settings)
        if let Some(act) = layout
            .interactive_exclusions
            .iter()
            .find(|r| r.kind == InteractiveKind::ActionPill)
        {
            let [shield, vault, sidebar, settings] = action_button_rects(act.rect);
            for (rect, expected) in [
                (shield, NativeShellAction::OpenShield),
                (vault, NativeShellAction::OpenVault),
                (sidebar, NativeShellAction::ToggleSidebar),
                (settings, NativeShellAction::OpenSettings),
            ] {
                let (px, py) = to_phys(rect.x + rect.width * 0.5, rect.y + rect.height * 0.5);
                assert_eq!(state.resolve_action_at(&layout, px, py), Some(expected));
            }
        }

        // NTP canvas hit-testing (Search box + Quick link tiles)
        let ntp = compute_ntp_geometry(&layout, state.quick_links.len());
        let (sx, sy) = to_phys(
            ntp.search_box.x + ntp.search_box.width * 0.5,
            ntp.search_box.y + ntp.search_box.height * 0.5,
        );
        assert_eq!(
            state.resolve_action_at(&layout, sx, sy),
            Some(NativeShellAction::OmniboxFocus)
        );
        if let Some(tile0) = ntp.quick_link_tiles.first() {
            let (tx, ty) = to_phys(tile0.x + tile0.width * 0.5, tile0.y + tile0.height * 0.5);
            assert_eq!(
                state.resolve_action_at(&layout, tx, ty),
                Some(NativeShellAction::ActivateQuickLink(
                    state.quick_links[0].id.clone()
                ))
            );
        }

        // External web tab passes content clicks to WebView2 (None)
        let web_state = build_sample_frame_state(style, false);
        let web_layout = web_state.solve_layout();
        assert_eq!(web_state.resolve_action_at(&web_layout, sx, sy), None);
    }
}

#[cfg(windows)]
#[test]
fn win32_hidden_hwnd_dwm_and_dcomp_renderer_lifecycle() {
    use windows::core::w;
    use windows::Win32::Foundation::HINSTANCE;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, WS_EX_TOOLWINDOW, WS_POPUP,
    };

    // Create an invisible popup HWND (never shown) using the built-in "STATIC" class.
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW,
            w!("STATIC"),
            w!("AetherShellNativeTest"),
            WS_POPUP,
            0,
            0,
            1024,
            720,
            None,
            None,
            Some(HINSTANCE::default()),
            None,
        )
    };

    let Ok(hwnd) = hwnd else {
        // Restricted headless session without a window station: offscreen test already covers GPU init.
        return;
    };
    let raw_hwnd = hwnd.0 as isize;
    if raw_hwnd == 0 {
        return;
    }

    let mut dwm = Win32DwmCompositor::new();
    let policy = DwmWindowPolicy::derive(
        ThemePreset::Dark,
        ThemeModifiers::default(),
        WindowGeometryFlags::default(),
    );
    dwm.begin_frame();
    let _ = dwm.apply_policy_checked(raw_hwnd, policy);
    let _ = dwm.extend_sheet_of_glass(raw_hwnd);
    dwm.end_frame();
    assert_eq!(dwm.frame_count, 1);

    let mut renderer = NativeD2dShellRenderer::new_for_hwnd(raw_hwnd, 1024, 720, 1.25).expect(
        "HWND renderer should initialize with DComp, HWND swapchain, or offscreen fallback",
    );
    assert!(matches!(
        renderer.render_target_kind(),
        RenderTargetKind::DirectCompositionSwapChain
            | RenderTargetKind::HwndSwapChain
            | RenderTargetKind::OffscreenTexture
    ));

    let state = build_sample_frame_state(ChromeStyle::Island, true);
    let stats = renderer
        .render(&state)
        .expect("HWND renderer initial render should succeed");
    assert_eq!(stats.frame_index, 1);

    renderer
        .resize(1280, 800, 1.5)
        .expect("HWND renderer resize should succeed");
    let stats2 = renderer
        .render(&state)
        .expect("HWND renderer post-resize render should succeed");
    assert_eq!(stats2.frame_index, 2);

    drop(renderer);
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
}
