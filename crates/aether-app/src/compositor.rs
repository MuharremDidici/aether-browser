//! Native Windows 11 DWM compositor backdrop, rounded corners, immersive dark mode,
//! Windows Registry system theme resolution, theme-matched GDI background brushes,
//! WebView2 theme background synchronization, and initial paint flush.

use aether_core::models::BrowserSettings;
use aether_core::storage::StorageManager;
use aether_shell_native::{
    BackdropMaterial, CornerStyle, DwmWindowPolicy, ThemeModifiers, ThemePreset,
    Win32DwmCompositor, WindowGeometryFlags,
};
use std::collections::{HashMap, HashSet};
use std::sync::{LazyLock, Mutex, OnceLock, Weak};

static WINDOW_BG_COLORREFS: LazyLock<Mutex<HashMap<isize, u32>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static MICA_ACTIVE_HWNDS: LazyLock<Mutex<HashSet<isize>>> =
    LazyLock::new(|| Mutex::new(HashSet::new()));
static WINDOW_THEME_MODIFIERS: LazyLock<Mutex<HashMap<isize, ThemeModifiers>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static SETTINGS_STORAGE: LazyLock<Mutex<Option<Weak<Mutex<StorageManager>>>>> =
    LazyLock::new(|| Mutex::new(None));

/// Registers a weak handle to the active [`StorageManager`] so existing DWM theme/Mica
/// entry points read live `high_contrast` and `eco.mode` settings without signature churn.
pub fn register_settings_storage(storage: Weak<Mutex<StorageManager>>) {
    if let Ok(mut slot) = SETTINGS_STORAGE.lock() {
        *slot = Some(storage);
    }
}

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
    if let Ok(mut set) = MICA_ACTIVE_HWNDS.lock() {
        set.remove(&raw_hwnd);
    }
    if let Ok(mut mods) = WINDOW_THEME_MODIFIERS.lock() {
        mods.remove(&raw_hwnd);
    }
}

fn set_window_theme_modifiers(raw_hwnd: isize, modifiers: ThemeModifiers) {
    if raw_hwnd == 0 {
        return;
    }
    if let Ok(mut map) = WINDOW_THEME_MODIFIERS.lock() {
        map.insert(raw_hwnd, modifiers);
    }
}

fn resolve_window_theme_modifiers(
    raw_hwnd: isize,
    live_modifiers: Option<ThemeModifiers>,
) -> ThemeModifiers {
    if let Some(live) = live_modifiers {
        return live;
    }
    let cached = if raw_hwnd != 0 {
        WINDOW_THEME_MODIFIERS
            .lock()
            .ok()
            .and_then(|map| map.get(&raw_hwnd).copied())
            .unwrap_or_default()
    } else {
        ThemeModifiers::default()
    };

    let storage_arc = SETTINGS_STORAGE
        .lock()
        .ok()
        .and_then(|slot| slot.as_ref().and_then(Weak::upgrade));
    if let Some(storage) = storage_arc {
        if let Ok(guard) = storage.try_lock() {
            return theme_modifiers_from_settings(
                guard.settings_ref(),
                cached.private_override.is_enabled(),
            );
        }
    }
    cached
}

fn set_hwnd_mica_active(raw_hwnd: isize, active: bool) {
    if raw_hwnd == 0 {
        return;
    }
    if let Ok(mut set) = MICA_ACTIVE_HWNDS.lock() {
        if active {
            set.insert(raw_hwnd);
        } else {
            set.remove(&raw_hwnd);
        }
    }
}

fn is_hwnd_mica_active(raw_hwnd: isize) -> bool {
    raw_hwnd != 0
        && MICA_ACTIVE_HWNDS
            .lock()
            .map(|set| set.contains(&raw_hwnd))
            .unwrap_or(false)
}

/// Derives [`ThemeModifiers`] from persisted [`BrowserSettings`] and per-window private context.
#[inline]
pub fn theme_modifiers_from_settings(
    settings: &BrowserSettings,
    is_private: bool,
) -> ThemeModifiers {
    ThemeModifiers::from_browser_settings(settings, is_private)
}

/// Extracts `(r, g, b)` byte channels from a Win32 `COLORREF` (`0x00BBGGRR`).
#[inline]
pub const fn colorref_to_rgb(colorref: u32) -> (u8, u8, u8) {
    (
        (colorref & 0xFF) as u8,
        ((colorref >> 8) & 0xFF) as u8,
        ((colorref >> 16) & 0xFF) as u8,
    )
}

/// Pure helper mapping Windows Registry `AppsUseLightTheme` DWORD (`0` = Dark, `1` = Light)
/// to dark-mode polarity. Falls back to `true` (Dark) when the key is missing or unreadable.
#[inline]
pub const fn apps_use_light_theme_is_dark(dword_value: Option<u32>) -> bool {
    match dword_value {
        Some(v) => v == 0,
        None => true,
    }
}

#[cfg(target_os = "windows")]
fn query_apps_use_light_theme_dword() -> Option<u32> {
    use core::ffi::c_void;
    use windows::core::w;
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};

    let mut value: u32 = 0;
    let mut data_size = std::mem::size_of::<u32>() as u32;
    // SAFETY: `RegGetValueW` is called with static null-terminated wide string literals,
    // `RRF_RT_REG_DWORD` restricting output to 4 bytes, and a valid stack `u32` buffer matching `data_size`.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some(std::ptr::from_mut(&mut value).cast::<c_void>()),
            Some(&mut data_size),
        )
    };
    (status == ERROR_SUCCESS).then_some(value)
}

#[cfg(not(target_os = "windows"))]
fn query_apps_use_light_theme_dword() -> Option<u32> {
    None
}

/// Queries live Windows Registry `HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize\AppsUseLightTheme`
/// (`0` = Dark, `1` = Light) to resolve `"auto"` / `"system"` theme polarity.
pub fn system_prefers_dark_theme() -> bool {
    apps_use_light_theme_is_dark(query_apps_use_light_theme_dword())
}

#[cfg(target_os = "windows")]
pub use aether_platform_win::backdrop::is_windows_11_22h2_or_newer;
#[cfg(all(target_os = "windows", test))]
pub use aether_platform_win::backdrop::is_windows_11_build_or_newer;

fn cached_windows_major_build() -> (u32, u32) {
    static WIN_VER: OnceLock<(u32, u32)> = OnceLock::new();
    *WIN_VER.get_or_init(|| {
        #[cfg(target_os = "windows")]
        {
            let (major, _minor, build) = aether_platform_win::backdrop::query_windows_version();
            (major, build)
        }
        #[cfg(not(target_os = "windows"))]
        {
            (0, 0)
        }
    })
}

/// Pure OS-version helper verifying whether Mica backdrop may activate for `(major, build, modifiers)`.
/// Prevents the silent `E_INVALIDARG` transparent-backdrop hazard on Windows 11 21H2 (build 22000)
/// while enabling Mica safely on Windows 11 22H2+ (build >= 22621) unless Eco or High-Contrast is active.
#[inline]
pub const fn should_enable_mica_for_os_version(
    requested: bool,
    major_version: u32,
    build_number: u32,
    modifiers: ThemeModifiers,
) -> bool {
    #[cfg(target_os = "windows")]
    {
        requested
            && is_windows_11_22h2_or_newer(major_version, build_number)
            && !modifiers.high_contrast
            && !modifiers.eco_reduced_motion
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (requested, major_version, build_number, modifiers);
        false
    }
}

/// Returns `true` when hardware Mica should be enabled (`requested && Win11 22H2 build >= 22621`).
#[inline]
pub fn should_enable_mica_backdrop(requested: bool) -> bool {
    let (major, build) = cached_windows_major_build();
    should_enable_mica_for_os_version(requested, major, build, ThemeModifiers::default())
}

/// Returns `true` when hardware Mica is permitted for both OS capability (Win11 22H2 build >= 22621)
/// and active [`ThemeModifiers`]. High-Contrast and Ultra-Eco (`eco_reduced_motion`) always force
/// opaque solid surfaces.
#[inline]
pub fn should_enable_mica_backdrop_for_modifiers(
    requested: bool,
    modifiers: ThemeModifiers,
) -> bool {
    should_enable_mica_backdrop(requested)
        && !modifiers.high_contrast
        && !modifiers.eco_reduced_motion
}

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
/// backdrop type, and corner preference for explicit `(theme, modifiers, geometry, backdrop, system_is_dark)`
/// using `aether_shell_native` as the single source of truth.
pub fn resolve_theme_spec_full(
    theme: &str,
    modifiers: ThemeModifiers,
    is_maximized: bool,
    is_fullscreen: bool,
    preferred_backdrop: BackdropMaterial,
    system_is_dark: bool,
) -> CompositorThemeSpec {
    let preset = ThemePreset::from_name_with_system(theme, system_is_dark);
    let policy = DwmWindowPolicy::derive(
        preset,
        modifiers,
        WindowGeometryFlags {
            is_maximized,
            is_fullscreen,
            preferred_backdrop: Some(preferred_backdrop),
        },
    );
    let brush_kind = if policy.use_dark_mode {
        ThemeBrushKind::Dark
    } else if matches!(preset, ThemePreset::Paper) && !modifiers.high_contrast {
        ThemeBrushKind::Paper
    } else {
        ThemeBrushKind::Light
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
/// backdrop type, and corner preference for the given Aether theme name and window geometry,
/// resolving `"auto"` / `"system"` against the live Windows Registry.
#[cfg(test)]
pub fn resolve_theme_spec_for_geometry(
    theme: &str,
    is_maximized: bool,
    is_fullscreen: bool,
) -> CompositorThemeSpec {
    resolve_theme_spec_full(
        theme,
        ThemeModifiers::default(),
        is_maximized,
        is_fullscreen,
        BackdropMaterial::Solid,
        system_prefers_dark_theme(),
    )
}

#[cfg(target_os = "windows")]
mod imp {
    use super::{
        colorref_to_rgb, resolve_theme_spec_full, resolve_window_theme_modifiers,
        set_window_theme_modifiers, should_enable_mica_backdrop_for_modifiers,
        system_prefers_dark_theme, BackdropMaterial, DwmWindowPolicy, ThemeModifiers, ThemePreset,
        Win32DwmCompositor, WindowGeometryFlags,
    };
    use tao::platform::windows::WindowExtWindows;
    use tao::window::Window;
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2Controller2, COREWEBVIEW2_COLOR,
    };
    use windows::core::Interface;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Gdi::{InvalidateRect, UpdateWindow};
    use windows::Win32::UI::WindowsAndMessaging::IsWindowVisible;

    fn apply_dwm_window_theme_with_modifiers(
        window: &Window,
        theme: &str,
        modifiers: ThemeModifiers,
        include_backdrop: bool,
    ) {
        let raw_hwnd = window.hwnd();
        let hwnd = HWND(raw_hwnd as *mut _);
        if hwnd.is_invalid() {
            return;
        }
        set_window_theme_modifiers(raw_hwnd, modifiers);
        let is_fullscreen = crate::window_subclass::is_window_fullscreen(window);
        let is_maximized = window.is_maximized();
        let mica_active = super::is_hwnd_mica_active(raw_hwnd)
            && !modifiers.high_contrast
            && !modifiers.eco_reduced_motion;
        let preferred_backdrop = if mica_active {
            BackdropMaterial::Mica
        } else {
            BackdropMaterial::Solid
        };
        let spec = resolve_theme_spec_full(
            theme,
            modifiers,
            is_maximized,
            is_fullscreen,
            preferred_backdrop,
            system_prefers_dark_theme(),
        );
        let use_dark: i32 = i32::from(spec.use_dark_mode);
        let corner = spec.corner_preference;
        let backdrop = spec.backdrop_type;
        if mica_active {
            if let Ok(mut map) = super::WINDOW_BG_COLORREFS.lock() {
                map.remove(&raw_hwnd);
            }
        } else {
            super::set_hwnd_mica_active(raw_hwnd, false);
            super::set_window_bg_colorref(raw_hwnd, spec.colorref);
        }
        // SAFETY: `hwnd` is a live top-level window handle checked via `!is_invalid()`.
        unsafe {
            if IsWindowVisible(hwnd).as_bool() {
                let _ = InvalidateRect(Some(hwnd), None, true);
            }
        }
        aether_platform_win::backdrop::apply_dwm_theme_attrs_best_effort(
            raw_hwnd,
            use_dark != 0,
            corner,
            include_backdrop.then_some(backdrop),
        );
    }

    pub fn apply_dwm_window_theme(window: &Window, theme: &str) {
        apply_dwm_window_theme_with_live_modifiers(window, theme, None);
    }

    pub fn apply_dwm_window_theme_with_live_modifiers(
        window: &Window,
        theme: &str,
        live_modifiers: Option<ThemeModifiers>,
    ) {
        let modifiers = resolve_window_theme_modifiers(window.hwnd(), live_modifiers);
        apply_dwm_window_theme_with_modifiers(window, theme, modifiers, true);
    }

    pub fn flush_initial_window_paint(window: &Window) {
        let hwnd = HWND(window.hwnd() as *mut _);
        if !hwnd.is_invalid() {
            // SAFETY: `hwnd` is a valid top-level window owned by `window`.
            unsafe {
                let _ = UpdateWindow(hwnd);
            }
        }
    }

    pub fn set_hwnd_corner_preference(raw_hwnd: isize, corner_preference: i32) {
        aether_platform_win::backdrop::apply_corner_preference_best_effort(
            raw_hwnd,
            corner_preference,
        );
    }

    /// Applies WebView2's `DefaultBackgroundColor` to transparent when `mica_active` is true,
    /// or to the exact opaque theme RGB when `mica_active` is false to eliminate startup white flash.
    pub fn apply_webview_theme_background<W: crate::webview2_hooks::AsWebViewRef + ?Sized>(
        webview: &W,
        colorref: u32,
        mica_active: bool,
    ) {
        if mica_active {
            let _ = crate::webview2_hooks::set_webview_transparent_background(webview, true);
            return;
        }
        if let Some(ctrl) = webview.wv_controller() {
            if let Ok(ctrl2) = ctrl.cast::<ICoreWebView2Controller2>() {
                let (r, g, b) = colorref_to_rgb(colorref);
                let color = COREWEBVIEW2_COLOR {
                    A: 255,
                    R: r,
                    G: g,
                    B: b,
                };
                // SAFETY: `ctrl2` is a live COM `ICoreWebView2Controller2` obtained from `wv_controller`.
                if unsafe { ctrl2.SetDefaultBackgroundColor(color) }.is_ok() {
                    return;
                }
            }
        }
        let _ = crate::webview2_hooks::set_webview_transparent_background(webview, false);
    }

    /// Applies DWM dark mode, corners, backdrop (`Mica` when `mica_active`, else `Solid`/`DWMSBT_NONE`),
    /// frame margins, and GDI solid background brush before creating or revealing the Chrome WebView2.
    /// Returns `(mica_active, bg_colorref)`.
    pub fn apply_hwnd_mica_pre_webview_with_modifiers(
        window: &Window,
        theme: &str,
        modifiers: ThemeModifiers,
        enabled: bool,
    ) -> (bool, u32) {
        let raw_hwnd = window.hwnd();
        let hwnd = HWND(raw_hwnd as *mut _);
        if hwnd.is_invalid() {
            return (false, 0);
        }
        set_window_theme_modifiers(raw_hwnd, modifiers);
        let mica_active = should_enable_mica_backdrop_for_modifiers(enabled, modifiers);
        let is_fullscreen = crate::window_subclass::is_window_fullscreen(window);
        let is_maximized = window.is_maximized();
        let preset = ThemePreset::from_name_with_system(theme, system_prefers_dark_theme());
        let policy = DwmWindowPolicy::derive(
            preset,
            modifiers,
            WindowGeometryFlags {
                is_maximized,
                is_fullscreen,
                preferred_backdrop: Some(if mica_active {
                    BackdropMaterial::Mica
                } else {
                    BackdropMaterial::Solid
                }),
            },
        );
        let mut compositor = Win32DwmCompositor::new();
        let policy_applied = compositor.apply_policy_checked(raw_hwnd, policy).is_ok();
        let glass_ok =
            mica_active && policy_applied && compositor.extend_sheet_of_glass(raw_hwnd).is_ok();
        let effective_mica = mica_active && glass_ok;
        if effective_mica {
            super::set_hwnd_mica_active(raw_hwnd, true);
            if let Ok(mut map) = super::WINDOW_BG_COLORREFS.lock() {
                map.remove(&raw_hwnd);
            }
        } else {
            let _ = compositor.extend_frame_into_client_area(raw_hwnd, 0, 0, 0, 0);
            super::set_hwnd_mica_active(raw_hwnd, false);
            super::set_window_bg_colorref(raw_hwnd, policy.bg_colorref);
        }
        // SAFETY: `hwnd` is a valid top-level window checked via `!is_invalid()`.
        unsafe {
            if IsWindowVisible(hwnd).as_bool() {
                let _ = InvalidateRect(Some(hwnd), None, true);
            }
        }
        (effective_mica, policy.bg_colorref)
    }

    pub fn apply_window_mica_policy_with_modifiers<
        W: crate::webview2_hooks::AsWebViewRef + ?Sized,
    >(
        window: &Window,
        chrome_webview: &W,
        theme: &str,
        modifiers: ThemeModifiers,
        enabled: bool,
    ) -> bool {
        let (mica_active, bg_colorref) =
            apply_hwnd_mica_pre_webview_with_modifiers(window, theme, modifiers, enabled);
        apply_webview_theme_background(chrome_webview, bg_colorref, mica_active);
        mica_active
    }

    pub fn apply_window_mica_policy<W: crate::webview2_hooks::AsWebViewRef + ?Sized>(
        window: &Window,
        chrome_webview: &W,
        theme: &str,
        enabled: bool,
    ) -> bool {
        let modifiers = resolve_window_theme_modifiers(window.hwnd(), None);
        apply_window_mica_policy_with_modifiers(window, chrome_webview, theme, modifiers, enabled)
    }
}

#[cfg(not(target_os = "windows"))]
mod imp {
    use super::ThemeModifiers;
    use tao::window::Window;

    pub fn apply_dwm_window_theme(_window: &Window, _theme: &str) {}
    pub fn apply_dwm_window_theme_with_live_modifiers(
        _window: &Window,
        _theme: &str,
        _live_modifiers: Option<ThemeModifiers>,
    ) {
    }
    pub fn flush_initial_window_paint(_window: &Window) {}
    pub fn set_hwnd_corner_preference(_raw_hwnd: isize, _corner_preference: i32) {}
    pub fn apply_webview_theme_background<W: crate::webview2_hooks::AsWebViewRef + ?Sized>(
        _webview: &W,
        _colorref: u32,
        _mica_active: bool,
    ) {
    }
    pub fn apply_hwnd_mica_pre_webview_with_modifiers(
        _window: &Window,
        _theme: &str,
        _modifiers: ThemeModifiers,
        _enabled: bool,
    ) -> (bool, u32) {
        (false, 0)
    }
    pub fn apply_window_mica_policy_with_modifiers<
        W: crate::webview2_hooks::AsWebViewRef + ?Sized,
    >(
        _window: &Window,
        _chrome_webview: &W,
        _theme: &str,
        _modifiers: ThemeModifiers,
        _enabled: bool,
    ) -> bool {
        false
    }
    pub fn apply_window_mica_policy<W: crate::webview2_hooks::AsWebViewRef + ?Sized>(
        _window: &Window,
        _chrome_webview: &W,
        _theme: &str,
        _enabled: bool,
    ) -> bool {
        false
    }
}

pub use imp::{
    apply_dwm_window_theme, apply_dwm_window_theme_with_live_modifiers,
    apply_hwnd_mica_pre_webview_with_modifiers, apply_webview_theme_background,
    apply_window_mica_policy, apply_window_mica_policy_with_modifiers, flush_initial_window_paint,
    set_hwnd_corner_preference,
};

#[cfg(test)]
mod tests {
    use super::{
        apps_use_light_theme_is_dark, colorref_to_rgb, resolve_theme_spec_for_geometry,
        resolve_theme_spec_full, should_enable_mica_backdrop,
        should_enable_mica_backdrop_for_modifiers, system_prefers_dark_theme,
        theme_modifiers_from_settings, ThemeBrushKind, DWM_CORNER_DONOTROUND, DWM_CORNER_ROUND,
    };
    use aether_core::models::{BrowserSettings, EcoMode};
    use aether_shell_native::{BackdropMaterial, PrivateOverride, ThemeModifiers};

    const DWM_BACKDROP_NONE: i32 = BackdropMaterial::Solid.to_dwm_value();
    const DWM_BACKDROP_MAINWINDOW: i32 = BackdropMaterial::Mica.to_dwm_value();

    #[test]
    fn resolve_theme_spec_matches_renderer_palette_and_geometry_corners() {
        let dark = resolve_theme_spec_for_geometry("dark", false, false);
        assert_eq!(dark.brush_kind, ThemeBrushKind::Dark);
        assert_eq!(dark.colorref, 0x0016_1411);
        assert!(dark.use_dark_mode);
        assert_eq!(dark.backdrop_type, DWM_BACKDROP_NONE);
        assert_eq!(dark.corner_preference, DWM_CORNER_ROUND);

        let expected_dark_themes = [
            ("midnight", 0x0000_0000),
            ("nord", 0x0032_2823),
            ("rose-pine", 0x0022_1517),
            ("forest", 0x0011_150C),
            ("unknown", 0x0016_1411),
        ];
        for (name, expected_colorref) in expected_dark_themes {
            let spec = resolve_theme_spec_for_geometry(name, false, false);
            assert_eq!(spec.brush_kind, ThemeBrushKind::Dark, "theme={name}");
            assert_eq!(spec.colorref, expected_colorref, "theme={name}");
            assert!(spec.use_dark_mode, "theme={name}");
            assert_eq!(spec.backdrop_type, DWM_BACKDROP_NONE);
            assert_eq!(spec.corner_preference, DWM_CORNER_ROUND);
        }

        let light = resolve_theme_spec_for_geometry(" Light ", false, false);
        assert_eq!(light.brush_kind, ThemeBrushKind::Light);
        assert_eq!(light.colorref, 0x00F7_F3F2);
        assert!(!light.use_dark_mode);
        assert_eq!(light.backdrop_type, DWM_BACKDROP_NONE);

        let paper = resolve_theme_spec_for_geometry(" PAPER ", false, false);
        assert_eq!(paper.brush_kind, ThemeBrushKind::Paper);
        assert_eq!(paper.colorref, 0x00E0_EDF3);
        assert!(!paper.use_dark_mode);
        assert_eq!(paper.backdrop_type, DWM_BACKDROP_NONE);

        let fs = resolve_theme_spec_for_geometry("dark", false, true);
        assert_eq!(fs.corner_preference, DWM_CORNER_DONOTROUND);
        let max = resolve_theme_spec_for_geometry("light", true, false);
        assert_eq!(max.corner_preference, DWM_CORNER_DONOTROUND);
    }

    #[test]
    fn auto_and_system_themes_resolve_against_windows_apps_use_light_theme_registry() {
        assert!(apps_use_light_theme_is_dark(Some(0)));
        assert!(!apps_use_light_theme_is_dark(Some(1)));
        assert!(!apps_use_light_theme_is_dark(Some(2)));
        assert!(apps_use_light_theme_is_dark(None));

        for name in ["auto", "AUTO", "system", " System "] {
            let dark_os = resolve_theme_spec_full(
                name,
                ThemeModifiers::default(),
                false,
                false,
                BackdropMaterial::Mica,
                true,
            );
            assert_eq!(dark_os.brush_kind, ThemeBrushKind::Dark, "name={name}");
            assert_eq!(dark_os.colorref, 0x0016_1411, "name={name}");
            assert!(dark_os.use_dark_mode, "name={name}");
            assert_eq!(dark_os.backdrop_type, DWM_BACKDROP_MAINWINDOW);

            let light_os = resolve_theme_spec_full(
                name,
                ThemeModifiers::default(),
                false,
                false,
                BackdropMaterial::Mica,
                false,
            );
            assert_eq!(light_os.brush_kind, ThemeBrushKind::Light, "name={name}");
            assert_eq!(light_os.colorref, 0x00F7_F3F2, "name={name}");
            assert!(!light_os.use_dark_mode, "name={name}");
            assert_eq!(light_os.backdrop_type, DWM_BACKDROP_MAINWINDOW);
        }

        // Live OS query parity check
        let live_auto = resolve_theme_spec_for_geometry("auto", false, false);
        let expected_live = resolve_theme_spec_for_geometry(
            if system_prefers_dark_theme() {
                "dark"
            } else {
                "light"
            },
            false,
            false,
        );
        assert_eq!(live_auto, expected_live);
    }

    #[test]
    fn theme_modifiers_wire_private_high_contrast_and_ultra_eco_into_dwm_policy() {
        let mut settings = BrowserSettings::default();
        let default_mods = theme_modifiers_from_settings(&settings, false);
        assert_eq!(default_mods, ThemeModifiers::default());

        settings.high_contrast = true;
        settings.eco.mode = EcoMode::UltraEco;
        let full_mods = theme_modifiers_from_settings(&settings, true);
        assert_eq!(
            full_mods,
            ThemeModifiers::new(PrivateOverride::Enabled, true, true)
        );
        assert!(!should_enable_mica_backdrop_for_modifiers(true, full_mods));

        // Private mode overrides Light to Graphite-Plum #131118
        let private_spec = resolve_theme_spec_full(
            "light",
            ThemeModifiers::new(PrivateOverride::Enabled, false, false),
            false,
            false,
            BackdropMaterial::Mica,
            false,
        );
        assert!(private_spec.use_dark_mode);
        assert_eq!(private_spec.brush_kind, ThemeBrushKind::Dark);
        assert_eq!(private_spec.colorref, 0x0018_1113);
        assert_eq!(private_spec.backdrop_type, DWM_BACKDROP_MAINWINDOW);

        // Private + High-Contrast forces #0c0914 and DWMSBT_NONE
        let private_hc = resolve_theme_spec_full(
            "light",
            ThemeModifiers::new(PrivateOverride::Enabled, true, false),
            false,
            false,
            BackdropMaterial::Mica,
            false,
        );
        assert!(private_hc.use_dark_mode);
        assert_eq!(private_hc.colorref, 0x0014_090C);
        assert_eq!(private_hc.backdrop_type, DWM_BACKDROP_NONE);

        // Light + High-Contrast forces #ffffff and DWMSBT_NONE
        let hc_light = resolve_theme_spec_full(
            "paper",
            ThemeModifiers::new(PrivateOverride::Disabled, true, false),
            false,
            false,
            BackdropMaterial::Mica,
            false,
        );
        assert!(!hc_light.use_dark_mode);
        assert_eq!(hc_light.brush_kind, ThemeBrushKind::Light);
        assert_eq!(hc_light.colorref, 0x00FF_FFFF);
        assert_eq!(hc_light.backdrop_type, DWM_BACKDROP_NONE);

        // Ultra-Eco forces DWMSBT_NONE even when Mica is preferred
        let eco_spec = resolve_theme_spec_full(
            "dark",
            ThemeModifiers::new(PrivateOverride::Disabled, false, true),
            false,
            false,
            BackdropMaterial::Mica,
            true,
        );
        assert_eq!(eco_spec.backdrop_type, DWM_BACKDROP_NONE);
        assert!(!should_enable_mica_backdrop_for_modifiers(
            true,
            ThemeModifiers::new(PrivateOverride::Disabled, false, true)
        ));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn dwm_constants_match_win32_sdk() {
        use windows::Win32::Graphics::Dwm::{
            DWMSBT_MAINWINDOW, DWMSBT_NONE, DWMWCP_DONOTROUND, DWMWCP_ROUND,
        };
        assert_eq!(DWM_BACKDROP_NONE, DWMSBT_NONE.0);
        assert_eq!(DWM_BACKDROP_MAINWINDOW, DWMSBT_MAINWINDOW.0);
        assert_eq!(DWM_CORNER_DONOTROUND, DWMWCP_DONOTROUND.0);
        assert_eq!(DWM_CORNER_ROUND, DWMWCP_ROUND.0);
    }

    #[test]
    fn per_window_bg_colorrefs_and_rgb_extraction_are_isolated_and_cleaned_up() {
        assert_eq!(colorref_to_rgb(0x0016_1411), (0x11, 0x14, 0x16));
        assert_eq!(colorref_to_rgb(0x00F7_F3F2), (0xF2, 0xF3, 0xF7));
        assert_eq!(colorref_to_rgb(0x0018_1113), (0x13, 0x11, 0x18));

        super::set_window_bg_colorref(101, 0x0016_1411);
        super::set_window_bg_colorref(202, 0x00E0_EDF3);
        assert_eq!(super::get_window_bg_colorref(101), Some(0x0016_1411));
        assert_eq!(super::get_window_bg_colorref(202), Some(0x00E0_EDF3));
        super::clear_window_bg_colorref(101);
        assert_eq!(super::get_window_bg_colorref(101), None);
        assert_eq!(super::get_window_bg_colorref(202), Some(0x00E0_EDF3));
        super::clear_window_bg_colorref(202);
    }

    #[test]
    fn windows_11_22h2_build_check_and_mica_gate_work() {
        #[cfg(target_os = "windows")]
        {
            assert!(!super::is_windows_11_build_or_newer(10, 19045));
            assert!(!super::is_windows_11_build_or_newer(10, 21999));
            assert!(super::is_windows_11_build_or_newer(10, 22000));
            assert!(super::is_windows_11_build_or_newer(10, 26100));
            assert!(super::is_windows_11_build_or_newer(11, 0));

            // DWMWA_SYSTEMBACKDROP_TYPE Mica gate requires Win11 22H2 (build >= 22621), NOT 21H2 (22000).
            assert!(!super::is_windows_11_22h2_or_newer(10, 19045));
            assert!(!super::is_windows_11_22h2_or_newer(10, 22000));
            assert!(!super::is_windows_11_22h2_or_newer(10, 22620));
            assert!(super::is_windows_11_22h2_or_newer(10, 22621));
            assert!(super::is_windows_11_22h2_or_newer(10, 26100));
            assert!(super::is_windows_11_22h2_or_newer(11, 0));

            let normal = ThemeModifiers::default();
            let hc = ThemeModifiers::new(PrivateOverride::Disabled, true, false);
            let eco = ThemeModifiers::new(PrivateOverride::Disabled, false, true);
            assert!(!super::should_enable_mica_for_os_version(
                true, 10, 19045, normal
            ));
            assert!(!super::should_enable_mica_for_os_version(
                true, 10, 22000, normal
            ));
            assert!(super::should_enable_mica_for_os_version(
                true, 10, 22621, normal
            ));
            assert!(super::should_enable_mica_for_os_version(
                true, 10, 26100, normal
            ));
            assert!(!super::should_enable_mica_for_os_version(
                false, 10, 22621, normal
            ));
            assert!(!super::should_enable_mica_for_os_version(
                true, 10, 22621, hc
            ));
            assert!(!super::should_enable_mica_for_os_version(
                true, 10, 22621, eco
            ));
        }
        assert!(!should_enable_mica_backdrop(false));
        assert!(!should_enable_mica_backdrop_for_modifiers(
            false,
            ThemeModifiers::default()
        ));
    }

    #[test]
    fn resolve_window_theme_modifiers_prefers_caller_live_override_over_cached_fallback() {
        let fake_hwnd = 909_090_123isize;
        let stale = ThemeModifiers::new(PrivateOverride::Disabled, false, false);
        let live = ThemeModifiers::new(PrivateOverride::Enabled, true, true);
        super::set_window_theme_modifiers(fake_hwnd, stale);
        assert_eq!(
            super::resolve_window_theme_modifiers(fake_hwnd, Some(live)),
            live
        );
        super::clear_window_bg_colorref(fake_hwnd);
    }
}
