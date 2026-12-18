use aether_shell_native::{
    BackdropMaterial, CornerStyle, DwmWindowPolicy, NativeShellError, ThemeModifiers, ThemePreset,
    Win32DwmCompositor, WindowGeometryFlags,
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

    // SAFETY: Creating a hidden popup window using the built-in "STATIC" class with static wide
    // string literals and valid default parameters; destroyed before the test returns.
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
    let _ = dwm.apply_policy_checked(raw_hwnd, policy);
    let _ = dwm.extend_sheet_of_glass(raw_hwnd);

    // SAFETY: `hwnd` was created above in this test on the current thread and is destroyed once.
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
}
