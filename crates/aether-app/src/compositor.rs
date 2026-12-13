//! Native Windows 11 DWM compositor backdrop, rounded corners, immersive dark mode,
//! theme-matched GDI background brushes, and initial paint flush.

use crate::webview2_hooks;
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
pub const DWM_BACKDROP_MAINWINDOW: i32 = 2;
/// Canonical DWM window corner preference for square corners (`DWMWCP_DONOTROUND`).
pub const DWM_CORNER_DONOTROUND: i32 = 1;
/// Canonical DWM window corner preference for rounded corners (`DWMWCP_ROUND`).
pub const DWM_CORNER_ROUND: i32 = 2;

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
/// backdrop type, and corner preference for the given Aether theme name.
pub fn resolve_theme_spec(theme: &str) -> CompositorThemeSpec {
    if theme.trim().eq_ignore_ascii_case("paper") {
        CompositorThemeSpec {
            brush_kind: ThemeBrushKind::Paper,
            colorref: 0x00E0_EDF3,
            use_dark_mode: false,
            backdrop_type: DWM_BACKDROP_MAINWINDOW,
            corner_preference: DWM_CORNER_ROUND,
        }
    } else if webview2_hooks::map_theme_to_color_scheme_name(theme) == "light" {
        CompositorThemeSpec {
            brush_kind: ThemeBrushKind::Light,
            colorref: 0x00F5_EFEC,
            use_dark_mode: false,
            backdrop_type: DWM_BACKDROP_MAINWINDOW,
            corner_preference: DWM_CORNER_ROUND,
        }
    } else {
        CompositorThemeSpec {
            brush_kind: ThemeBrushKind::Dark,
            colorref: 0x0016_100E,
            use_dark_mode: true,
            backdrop_type: DWM_BACKDROP_MAINWINDOW,
            corner_preference: DWM_CORNER_ROUND,
        }
    }
}

#[cfg(target_os = "windows")]
mod imp {
    use super::resolve_theme_spec;
    use core::ffi::c_void;
    use tao::platform::windows::WindowExtWindows;
    use tao::window::Window;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Dwm::{
        DwmSetWindowAttribute, DWMWINDOWATTRIBUTE, DWMWA_SYSTEMBACKDROP_TYPE,
        DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
    };
    use windows::Win32::Graphics::Gdi::{InvalidateRect, UpdateWindow};
    use windows::Win32::UI::WindowsAndMessaging::IsWindowVisible;

    pub fn apply_dwm_window_theme_inner(window: &Window, theme: &str, include_backdrop: bool) {
        let raw_hwnd = window.hwnd();
        let hwnd = HWND(raw_hwnd as *mut _);
        if hwnd.is_invalid() {
            return;
        }
        let spec = resolve_theme_spec(theme);
        let use_dark: i32 = i32::from(spec.use_dark_mode);
        let corner = if crate::window_subclass::is_window_fullscreen(window) {
            super::DWM_CORNER_DONOTROUND
        } else {
            spec.corner_preference
        };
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
        resolve_theme_spec, ThemeBrushKind, DWM_BACKDROP_MAINWINDOW, DWM_CORNER_DONOTROUND,
        DWM_CORNER_ROUND,
    };

    #[test]
    fn resolve_theme_spec_maps_dark_light_paper_and_variants() {
        let dark = resolve_theme_spec("dark");
        assert_eq!(dark.brush_kind, ThemeBrushKind::Dark);
        assert_eq!(dark.colorref, 0x0016_100E);
        assert!(dark.use_dark_mode);
        assert_eq!(dark.backdrop_type, DWM_BACKDROP_MAINWINDOW);
        assert_eq!(dark.corner_preference, DWM_CORNER_ROUND);

        for name in ["midnight", "nord", "rose-pine", "forest", "auto", "unknown"] {
            let spec = resolve_theme_spec(name);
            assert_eq!(spec.brush_kind, ThemeBrushKind::Dark, "theme={name}");
            assert_eq!(spec.colorref, 0x0016_100E, "theme={name}");
            assert!(spec.use_dark_mode, "theme={name}");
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
