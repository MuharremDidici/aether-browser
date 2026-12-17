use aether_shell_native::{
    BackdropMaterial, CompositorBackend, CornerStyle, DwmWindowPolicy, NativeShellError,
    ThemeModifiers, ThemePreset, Win32DwmCompositor, WindowGeometryFlags,
};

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

#[cfg(windows)]
#[test]
fn win32_hidden_hwnd_dwm_compositor_lifecycle() {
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
            w!("AetherShellNativeDwmTest"),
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
        // Restricted headless session without a window station.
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

    unsafe {
        let _ = DestroyWindow(hwnd);
    }
}
