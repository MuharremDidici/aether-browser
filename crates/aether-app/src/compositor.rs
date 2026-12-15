//! Native Windows 11 DWM compositor backdrop, rounded corners, immersive dark mode,
//! theme-matched GDI background brushes, and initial paint flush.

use aether_shell_native::{
    BackdropMaterial, CornerStyle, DwmWindowPolicy, ThemeModifiers, ThemePreset,
    WindowGeometryFlags,
};
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

static WINDOW_BG_COLORREFS: LazyLock<Mutex<HashMap<isize, u32>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub fn set_window_bg_colorref(raw_hwnd: isize, colorref: u32) {
    if raw_hwnd == 0 {
        return;
    }
    if let Ok(mut map) = WINDOW_BG_COLORREFS.lock() {
        map.insert(raw_hwnd, colorref);
    }
}

pub fn get_window_bg_colorref(raw_hwnd: isize) -> Option<u32> {
    if raw_hwnd == 0 {
        return None;
    }
    WINDOW_BG_COLORREFS
        .lock()
        .ok()
        .and_then(|map| map.get(&raw_hwnd).copied())
}

pub fn clear_window_bg_colorref(raw_hwnd: isize) {
    if raw_hwnd == 0 {
        return;
    }
    if let Ok(mut map) = WINDOW_BG_COLORREFS.lock() {
        map.remove(&raw_hwnd);
    }
}

/// Canonical DWM system backdrop value for Mica (`DWMSBT_MAINWINDOW`).
pub const DWM_BACKDROP_MAINWINDOW: i32 = BackdropMaterial::Mica.to_dwm_value();
/// Canonical DWM window corner preference for square corners (`DWMWCP_DONOTROUND`).
pub const DWM_CORNER_DONOTROUND: i32 = CornerStyle::Square.to_dwm_value();
/// Canonical DWM window corner preference for rounded corners (`DWMWCP_ROUND`).
pub const DWM_CORNER_ROUND: i32 = CornerStyle::Rounded.to_dwm_value();

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeBrushKind {
    Dark,
    Light,
    Paper,
}

/// Theme-matched Win32/DWM compositor attributes resolved from an Aether theme name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CompositorThemeSpec {
    pub brush_kind: ThemeBrushKind,
    pub colorref: u32,
    pub use_dark_mode: bool,
    pub backdrop_type: i32,
    pub corner_preference: i32,
}

/// Resolves native GDI brush color (`COLORREF` `0x00BBGGRR`), DWM dark-mode flag,
/// backdrop type, and corner preference for the given Aether theme name and window geometry
/// using `aether_shell_native` as the single source of truth.
pub fn resolve_theme_spec_for_geometry(
    theme: &str,
    is_maximized: bool,
    is_fullscreen: bool,
) -> CompositorThemeSpec {
    let preset = ThemePreset::from_name(theme);
    let policy = DwmWindowPolicy::derive(
        preset,
        ThemeModifiers::default(),
        WindowGeometryFlags {
            is_maximized,
            is_fullscreen,
            preferred_backdrop: Some(BackdropMaterial::Mica),
        },
    );
    let brush_kind = match preset {
        ThemePreset::Paper => ThemeBrushKind::Paper,
        ThemePreset::Light => ThemeBrushKind::Light,
        ThemePreset::Dark
        | ThemePreset::Midnight
        | ThemePreset::Nord
        | ThemePreset::RosePine
        | ThemePreset::Forest => ThemeBrushKind::Dark,
    };
    CompositorThemeSpec {
        brush_kind,
        colorref: policy.bg_colorref,
        use_dark_mode: policy.use_dark_mode,
        backdrop_type: policy.backdrop.to_dwm_value(),
        corner_preference: policy.corner_style.to_dwm_value(),
    }
}

/// Resolves native GDI brush color (`COLORREF` `0x00BBGGRR`), DWM dark-mode flag,
/// backdrop type, and corner preference for the given Aether theme name.
#[allow(dead_code)]
pub fn resolve_theme_spec(theme: &str) -> CompositorThemeSpec {
    resolve_theme_spec_for_geometry(theme, false, false)
}

#[cfg(target_os = "windows")]
mod imp {
    use super::resolve_theme_spec_for_geometry;
    use core::ffi::c_void;
    use tao::platform::windows::WindowExtWindows;
    use tao::window::Window;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Dwm::{
        DwmSetWindowAttribute, DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_IMMERSIVE_DARK_MODE,
        DWMWA_WINDOW_CORNER_PREFERENCE, DWMWINDOWATTRIBUTE,
    };
    use windows::Win32::Graphics::Gdi::{InvalidateRect, UpdateWindow};
    use windows::Win32::UI::WindowsAndMessaging::IsWindowVisible;

    pub fn apply_dwm_window_theme_inner(window: &Window, theme: &str, include_backdrop: bool) {
        let raw_hwnd = window.hwnd();
        let hwnd = HWND(raw_hwnd as *mut _);
        if hwnd.is_invalid() {
            return;
        }
        let is_fullscreen = crate::window_subclass::is_window_fullscreen(window);
        let is_maximized = window.is_maximized();
        let spec = resolve_theme_spec_for_geometry(theme, is_maximized, is_fullscreen);
        let use_dark: i32 = i32::from(spec.use_dark_mode);
        let corner = spec.corner_preference;
        let backdrop = spec.backdrop_type;
        super::set_window_bg_colorref(raw_hwnd, spec.colorref);
        unsafe {
            if IsWindowVisible(hwnd).as_bool() {
                let _ = InvalidateRect(Some(hwnd), None, true);
            }
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                (&use_dark as *const i32).cast::<c_void>(),
                std::mem::size_of::<i32>() as u32,
            );
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWINDOWATTRIBUTE(DWMWA_WINDOW_CORNER_PREFERENCE.0),
                std::ptr::from_ref(&corner).cast::<c_void>(),
                std::mem::size_of_val(&corner) as u32,
            );
            if include_backdrop {
                // Safe on Windows 10 (returns E_INVALIDARG and is ignored); enables Mica on Windows 11.
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_SYSTEMBACKDROP_TYPE,
                    (&backdrop as *const i32).cast::<c_void>(),
                    std::mem::size_of::<i32>() as u32,
                );
            }
        }
    }

    pub fn apply_dwm_window_theme(window: &Window, theme: &str) {
        apply_dwm_window_theme_inner(window, theme, true);
    }

    pub fn flush_initial_window_paint(window: &Window) {
        let hwnd = HWND(window.hwnd() as *mut _);
        if !hwnd.is_invalid() {
            unsafe {
                let _ = UpdateWindow(hwnd);
            }
        }
    }

    pub fn set_hwnd_corner_preference(raw_hwnd: isize, corner_preference: i32) {
        let hwnd = HWND(raw_hwnd as *mut _);
        if hwnd.is_invalid() {
            return;
        }
        unsafe {
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWINDOWATTRIBUTE(DWMWA_WINDOW_CORNER_PREFERENCE.0),
                std::ptr::from_ref(&corner_preference).cast::<c_void>(),
                std::mem::size_of_val(&corner_preference) as u32,
            );
        }
    }

    pub fn apply_dwm_system_backdrop(window: &Window) {
        let hwnd = HWND(window.hwnd() as *mut _);
        if hwnd.is_invalid() {
            return;
        }
        let backdrop = super::DWM_BACKDROP_MAINWINDOW;
        unsafe {
            // Safe on Windows 10 (returns E_INVALIDARG and is ignored); enables Mica on Windows 11.
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_SYSTEMBACKDROP_TYPE,
                (&backdrop as *const i32).cast::<c_void>(),
                std::mem::size_of::<i32>() as u32,
            );
        }
    }
}

#[cfg(not(target_os = "windows"))]
mod imp {
    use tao::window::Window;

    pub fn apply_dwm_window_theme_inner(_window: &Window, _theme: &str, _include_backdrop: bool) {}
    pub fn apply_dwm_window_theme(_window: &Window, _theme: &str) {}
    pub fn flush_initial_window_paint(_window: &Window) {}
    pub fn apply_dwm_system_backdrop(_window: &Window) {}
    pub fn set_hwnd_corner_preference(_raw_hwnd: isize, _corner_preference: i32) {}
}

pub use imp::{
    apply_dwm_system_backdrop, apply_dwm_window_theme, apply_dwm_window_theme_inner,
    flush_initial_window_paint, set_hwnd_corner_preference,
};

#[cfg(test)]
mod tests {
    use super::{
        resolve_theme_spec, resolve_theme_spec_for_geometry, ThemeBrushKind,
        DWM_BACKDROP_MAINWINDOW, DWM_CORNER_DONOTROUND, DWM_CORNER_ROUND,
    };

    #[test]
    fn resolve_theme_spec_maps_dark_light_paper_and_variants() {
        let dark = resolve_theme_spec("dark");
        assert_eq!(dark.brush_kind, ThemeBrushKind::Dark);
        assert_eq!(dark.colorref, 0x0016_100E);
        assert!(dark.use_dark_mode);
        assert_eq!(dark.backdrop_type, DWM_BACKDROP_MAINWINDOW);
        assert_eq!(dark.corner_preference, DWM_CORNER_ROUND);

        let expected_dark_themes = [
            ("midnight", 0x0000_0000),
            ("nord", 0x0032_2823),
            ("rose-pine", 0x0022_1517),
            ("forest", 0x0011_150C),
            ("auto", 0x0016_100E),
            ("unknown", 0x0016_100E),
        ];
        for (name, expected_colorref) in expected_dark_themes {
            let spec = resolve_theme_spec(name);
            assert_eq!(spec.brush_kind, ThemeBrushKind::Dark, "theme={name}");
            assert_eq!(spec.colorref, expected_colorref, "theme={name}");
            assert!(spec.use_dark_mode, "theme={name}");
            assert_eq!(spec.backdrop_type, DWM_BACKDROP_MAINWINDOW);
            assert_eq!(spec.corner_preference, DWM_CORNER_ROUND);
        }

        let light = resolve_theme_spec(" Light ");
        assert_eq!(light.brush_kind, ThemeBrushKind::Light);
        assert_eq!(light.colorref, 0x00F5_EFEC);
        assert!(!light.use_dark_mode);
        assert_eq!(light.backdrop_type, DWM_BACKDROP_MAINWINDOW);

        let paper = resolve_theme_spec(" PAPER ");
        assert_eq!(paper.brush_kind, ThemeBrushKind::Paper);
        assert_eq!(paper.colorref, 0x00E0_EDF3);
        assert!(!paper.use_dark_mode);
        assert_eq!(paper.backdrop_type, DWM_BACKDROP_MAINWINDOW);

        let fs = resolve_theme_spec_for_geometry("dark", false, true);
        assert_eq!(fs.corner_preference, DWM_CORNER_DONOTROUND);
        let max = resolve_theme_spec_for_geometry("light", true, false);
        assert_eq!(max.corner_preference, DWM_CORNER_DONOTROUND);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn dwm_constants_match_win32_sdk() {
        use windows::Win32::Graphics::Dwm::{DWMSBT_MAINWINDOW, DWMWCP_DONOTROUND, DWMWCP_ROUND};
        assert_eq!(DWM_BACKDROP_MAINWINDOW, DWMSBT_MAINWINDOW.0);
        assert_eq!(DWM_CORNER_DONOTROUND, DWMWCP_DONOTROUND.0);
        assert_eq!(DWM_CORNER_ROUND, DWMWCP_ROUND.0);
    }

    #[test]
    fn per_window_bg_colorrefs_are_isolated_and_cleaned_up() {
        super::set_window_bg_colorref(101, 0x0016_100E);
        super::set_window_bg_colorref(202, 0x00E0_EDF3);
        assert_eq!(super::get_window_bg_colorref(101), Some(0x0016_100E));
        assert_eq!(super::get_window_bg_colorref(202), Some(0x00E0_EDF3));
        super::clear_window_bg_colorref(101);
        assert_eq!(super::get_window_bg_colorref(101), None);
        assert_eq!(super::get_window_bg_colorref(202), Some(0x00E0_EDF3));
        super::clear_window_bg_colorref(202);
    }
}
