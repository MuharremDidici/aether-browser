//! DWM compositor policy derivation and live Win32 `DwmSetWindowAttribute` /
//! `DwmExtendFrameIntoClientArea` compositor.

use crate::theme::{ThemeModifiers, ThemePalette, ThemePreset};
use serde::{Deserialize, Serialize};
use std::fmt;

/// Errors returned by Win32 DWM compositor operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NativeShellError {
    /// A null or invalid `HWND` (`0`) was passed to a window-bound API.
    InvalidHwnd,
    /// DWM compositor operations are only supported on Windows.
    UnsupportedPlatform,
    /// Underlying Win32/COM HRESULT failure with context.
    Win32CallFailed {
        operation: &'static str,
        hresult: i32,
    },
}

impl fmt::Display for NativeShellError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidHwnd => write!(f, "invalid or null HWND"),
            Self::UnsupportedPlatform => write!(f, "DWM compositor is only supported on Windows"),
            Self::Win32CallFailed { operation, hresult } => {
                write!(f, "{operation} failed with HRESULT 0x{hresult:08X}")
            }
        }
    }
}

impl std::error::Error for NativeShellError {}

/// Win32 Windows 11 `DWM_SYSTEMBACKDROP_TYPE` values (`DWMSBT_*`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[repr(i32)]
pub enum BackdropMaterial {
    /// `DWMSBT_NONE` (`1`) — opaque solid surface; forced when `eco_reduced_motion || high_contrast`.
    Solid = 1,
    /// `DWMSBT_MAINWINDOW` (`2`) — Windows 11 Mica backdrop.
    #[default]
    Mica = 2,
    /// `DWMSBT_TRANSIENTWINDOW` (`3`) — Acrylic backdrop for transient surfaces.
    Acrylic = 3,
    /// `DWMSBT_TABBEDWINDOW` (`4`) — Mica Alt backdrop for tabbed windows.
    MicaAlt = 4,
}

impl BackdropMaterial {
    /// Returns the exact Win32 `DWMSBT_*` integer constant.
    #[inline]
    pub const fn to_dwm_value(self) -> i32 {
        self as i32
    }
}

/// Win32 Windows 11 `DWM_WINDOW_CORNER_PREFERENCE` values (`DWMWCP_*`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[repr(i32)]
pub enum CornerStyle {
    /// `DWMWCP_DONOTROUND` (`1`) — forced when `is_fullscreen || is_maximized`.
    Square = 1,
    /// `DWMWCP_ROUND` (`2`) — default desktop rounded corners.
    #[default]
    Rounded = 2,
}

impl CornerStyle {
    /// Returns the exact Win32 `DWMWCP_*` integer constant.
    #[inline]
    pub const fn to_dwm_value(self) -> i32 {
        self as i32
    }
}

/// Window state flags affecting DWM corner rounding and backdrop material.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct WindowGeometryFlags {
    pub is_maximized: bool,
    pub is_fullscreen: bool,
    pub preferred_backdrop: Option<BackdropMaterial>,
}

/// Derived DWM compositor attributes for a top-level shell window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DwmWindowPolicy {
    pub backdrop: BackdropMaterial,
    pub corner_style: CornerStyle,
    pub use_dark_mode: bool,
    pub bg_colorref: u32,
    pub blur_enabled: bool,
}

impl DwmWindowPolicy {
    /// Pure-Rust derivation of DWM backdrop, corner style, dark mode, background `COLORREF`,
    /// and blur state from `(ThemePreset, ThemeModifiers, WindowGeometryFlags)`.
    pub const fn derive(
        preset: ThemePreset,
        modifiers: ThemeModifiers,
        geometry: WindowGeometryFlags,
    ) -> Self {
        let palette = ThemePalette::resolve(preset, modifiers);
        let preferred = match geometry.preferred_backdrop {
            Some(b) => b,
            None => BackdropMaterial::Mica,
        };
        let backdrop = if modifiers.eco_reduced_motion || modifiers.high_contrast {
            BackdropMaterial::Solid
        } else {
            preferred
        };
        let corner_style = if geometry.is_fullscreen || geometry.is_maximized {
            CornerStyle::Square
        } else {
            CornerStyle::Rounded
        };
        let blur_enabled = !matches!(backdrop, BackdropMaterial::Solid);

        Self {
            backdrop,
            corner_style,
            use_dark_mode: palette.is_dark,
            bg_colorref: palette.dwm_bg_colorref,
            blur_enabled,
        }
    }
}

/// Live Win32 DWM compositor applying backdrop material (`Solid`/`Mica`/`Acrylic`/`MicaAlt`),
/// rounded corners, immersive dark mode, and client-area glass frame extension.
#[derive(Debug, Default)]
pub struct Win32DwmCompositor {
    pub last_policy: Option<DwmWindowPolicy>,
    pub last_margins: Option<(i32, i32, i32, i32)>,
    pub applied_count: u64,
}

impl Win32DwmCompositor {
    /// Creates a new [`Win32DwmCompositor`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Applies backdrop material (`Solid`, `Mica`, `Acrylic`, `MicaAlt`) via `DWMWA_SYSTEMBACKDROP_TYPE`.
    pub fn apply_backdrop(
        &self,
        hwnd_raw: isize,
        backdrop: BackdropMaterial,
    ) -> Result<(), NativeShellError> {
        win32_dwm::apply_backdrop(hwnd_raw, backdrop)
    }

    /// Applies Windows immersive dark mode attribute via `DWMWA_USE_IMMERSIVE_DARK_MODE`.
    pub fn apply_dark_mode(
        &self,
        hwnd_raw: isize,
        use_dark_mode: bool,
    ) -> Result<(), NativeShellError> {
        win32_dwm::apply_dark_mode(hwnd_raw, use_dark_mode)
    }

    /// Applies Windows 11 corner preference (`Rounded` or `Square`) via `DWMWA_WINDOW_CORNER_PREFERENCE`.
    pub fn apply_corner_style(
        &self,
        hwnd_raw: isize,
        corner_style: CornerStyle,
    ) -> Result<(), NativeShellError> {
        win32_dwm::apply_corner_style(hwnd_raw, corner_style)
    }

    /// Safely calls Win32 `DwmExtendFrameIntoClientArea` with explicit margins.
    pub fn extend_frame_into_client_area(
        &mut self,
        hwnd_raw: isize,
        left: i32,
        right: i32,
        top: i32,
        bottom: i32,
    ) -> Result<(), NativeShellError> {
        win32_dwm::extend_frame(hwnd_raw, left, right, top, bottom)?;
        self.last_margins = Some((left, right, top, bottom));
        Ok(())
    }

    /// Extends the DWM frame across the entire client area (`MARGINS = -1`) for Mica backdrop translucency.
    pub fn extend_sheet_of_glass(&mut self, hwnd_raw: isize) -> Result<(), NativeShellError> {
        self.extend_frame_into_client_area(hwnd_raw, -1, -1, -1, -1)
    }

    /// Applies a complete [`DwmWindowPolicy`] and returns an explicit error on invalid `HWND` or Win32 failure.
    pub fn apply_policy_checked(
        &mut self,
        hwnd_raw: isize,
        policy: DwmWindowPolicy,
    ) -> Result<(), NativeShellError> {
        win32_dwm::apply_policy(hwnd_raw, policy)?;
        self.last_policy = Some(policy);
        self.applied_count += 1;
        Ok(())
    }
}

#[cfg(windows)]
mod win32_dwm {
    use super::{BackdropMaterial, CornerStyle, DwmWindowPolicy, NativeShellError};
    use core::ffi::c_void;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Dwm::{
        DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMWA_SYSTEMBACKDROP_TYPE,
        DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
    };
    use windows::Win32::UI::Controls::MARGINS;
    use windows::Win32::UI::WindowsAndMessaging::IsWindow;

    #[inline]
    fn validate_hwnd(hwnd_raw: isize) -> Result<HWND, NativeShellError> {
        if hwnd_raw == 0 {
            return Err(NativeShellError::InvalidHwnd);
        }
        let hwnd = HWND(hwnd_raw as *mut c_void);
        // SAFETY: `IsWindow` safely validates whether an arbitrary non-null HWND handle is live.
        let valid = unsafe { IsWindow(Some(hwnd)).as_bool() };
        if !valid {
            return Err(NativeShellError::InvalidHwnd);
        }
        Ok(hwnd)
    }

    pub fn apply_dark_mode(hwnd_raw: isize, use_dark_mode: bool) -> Result<(), NativeShellError> {
        let hwnd = validate_hwnd(hwnd_raw)?;
        let value: i32 = i32::from(use_dark_mode);
        // SAFETY: `hwnd` was validated by `IsWindow`, and `&value` points to a live stack `i32`
        // matching `size_of::<i32>()` for `DWMWA_USE_IMMERSIVE_DARK_MODE`.
        unsafe {
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                std::ptr::from_ref(&value).cast::<c_void>(),
                std::mem::size_of::<i32>() as u32,
            )
            .map_err(|e| NativeShellError::Win32CallFailed {
                operation: "DwmSetWindowAttribute(DWMWA_USE_IMMERSIVE_DARK_MODE)",
                hresult: e.code().0,
            })
        }
    }

    pub fn apply_corner_style(
        hwnd_raw: isize,
        corner_style: CornerStyle,
    ) -> Result<(), NativeShellError> {
        let hwnd = validate_hwnd(hwnd_raw)?;
        let value: i32 = corner_style.to_dwm_value();
        // SAFETY: `hwnd` was validated by `IsWindow`, and `&value` points to a live stack `i32`
        // matching `size_of::<i32>()` for `DWMWA_WINDOW_CORNER_PREFERENCE`.
        unsafe {
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                std::ptr::from_ref(&value).cast::<c_void>(),
                std::mem::size_of::<i32>() as u32,
            )
            .map_err(|e| NativeShellError::Win32CallFailed {
                operation: "DwmSetWindowAttribute(DWMWA_WINDOW_CORNER_PREFERENCE)",
                hresult: e.code().0,
            })
        }
    }

    pub fn apply_backdrop(
        hwnd_raw: isize,
        backdrop: BackdropMaterial,
    ) -> Result<(), NativeShellError> {
        let hwnd = validate_hwnd(hwnd_raw)?;
        let value: i32 = backdrop.to_dwm_value();
        // SAFETY: `hwnd` was validated by `IsWindow`, and `&value` points to a live stack `i32`
        // matching `size_of::<i32>()` for `DWMWA_SYSTEMBACKDROP_TYPE`.
        let res = unsafe {
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_SYSTEMBACKDROP_TYPE,
                std::ptr::from_ref(&value).cast::<c_void>(),
                std::mem::size_of::<i32>() as u32,
            )
        };
        if let Err(err) = res {
            // Windows 10 returns E_INVALIDARG (0x80070057) for DWMWA_SYSTEMBACKDROP_TYPE.
            const E_INVALIDARG: i32 = -2147024809_i32;
            if err.code().0 != E_INVALIDARG {
                return Err(NativeShellError::Win32CallFailed {
                    operation: "DwmSetWindowAttribute(DWMWA_SYSTEMBACKDROP_TYPE)",
                    hresult: err.code().0,
                });
            }
        }
        Ok(())
    }

    pub fn extend_frame(
        hwnd_raw: isize,
        left: i32,
        right: i32,
        top: i32,
        bottom: i32,
    ) -> Result<(), NativeShellError> {
        let hwnd = validate_hwnd(hwnd_raw)?;
        let margins = MARGINS {
            cxLeftWidth: left,
            cxRightWidth: right,
            cyTopHeight: top,
            cyBottomHeight: bottom,
        };
        // SAFETY: `hwnd` was validated by `IsWindow` and `&margins` is a valid stack `MARGINS`.
        unsafe {
            DwmExtendFrameIntoClientArea(hwnd, &margins).map_err(|e| {
                NativeShellError::Win32CallFailed {
                    operation: "DwmExtendFrameIntoClientArea",
                    hresult: e.code().0,
                }
            })
        }
    }

    pub fn apply_policy(hwnd_raw: isize, policy: DwmWindowPolicy) -> Result<(), NativeShellError> {
        apply_dark_mode(hwnd_raw, policy.use_dark_mode)?;
        let _ = apply_corner_style(hwnd_raw, policy.corner_style);
        apply_backdrop(hwnd_raw, policy.backdrop)?;
        Ok(())
    }
}

#[cfg(not(windows))]
mod win32_dwm {
    use super::{BackdropMaterial, CornerStyle, DwmWindowPolicy, NativeShellError};

    pub fn apply_dark_mode(hwnd_raw: isize, _use_dark_mode: bool) -> Result<(), NativeShellError> {
        if hwnd_raw == 0 {
            return Err(NativeShellError::InvalidHwnd);
        }
        Err(NativeShellError::UnsupportedPlatform)
    }

    pub fn apply_corner_style(
        hwnd_raw: isize,
        _corner_style: CornerStyle,
    ) -> Result<(), NativeShellError> {
        if hwnd_raw == 0 {
            return Err(NativeShellError::InvalidHwnd);
        }
        Err(NativeShellError::UnsupportedPlatform)
    }

    pub fn apply_backdrop(
        hwnd_raw: isize,
        _backdrop: BackdropMaterial,
    ) -> Result<(), NativeShellError> {
        if hwnd_raw == 0 {
            return Err(NativeShellError::InvalidHwnd);
        }
        Err(NativeShellError::UnsupportedPlatform)
    }

    pub fn extend_frame(
        hwnd_raw: isize,
        _left: i32,
        _right: i32,
        _top: i32,
        _bottom: i32,
    ) -> Result<(), NativeShellError> {
        if hwnd_raw == 0 {
            return Err(NativeShellError::InvalidHwnd);
        }
        Err(NativeShellError::UnsupportedPlatform)
    }

    pub fn apply_policy(hwnd_raw: isize, _policy: DwmWindowPolicy) -> Result<(), NativeShellError> {
        if hwnd_raw == 0 {
            return Err(NativeShellError::InvalidHwnd);
        }
        Err(NativeShellError::UnsupportedPlatform)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        BackdropMaterial, CornerStyle, DwmWindowPolicy, NativeShellError, Win32DwmCompositor,
        WindowGeometryFlags,
    };
    use crate::theme::{PrivateOverride, ThemeModifiers, ThemePreset};

    #[test]
    fn dwm_enum_constants_match_win32_values() {
        assert_eq!(BackdropMaterial::Solid.to_dwm_value(), 1);
        assert_eq!(BackdropMaterial::Mica.to_dwm_value(), 2);
        assert_eq!(BackdropMaterial::Acrylic.to_dwm_value(), 3);
        assert_eq!(BackdropMaterial::MicaAlt.to_dwm_value(), 4);
        assert_eq!(CornerStyle::Square.to_dwm_value(), 1);
        assert_eq!(CornerStyle::Rounded.to_dwm_value(), 2);

        #[cfg(windows)]
        {
            use windows::Win32::Graphics::Dwm::{
                DWMSBT_MAINWINDOW, DWMSBT_NONE, DWMSBT_TABBEDWINDOW, DWMSBT_TRANSIENTWINDOW,
                DWMWCP_DONOTROUND, DWMWCP_ROUND,
            };
            assert_eq!(BackdropMaterial::Solid.to_dwm_value(), DWMSBT_NONE.0);
            assert_eq!(BackdropMaterial::Mica.to_dwm_value(), DWMSBT_MAINWINDOW.0);
            assert_eq!(
                BackdropMaterial::Acrylic.to_dwm_value(),
                DWMSBT_TRANSIENTWINDOW.0
            );
            assert_eq!(
                BackdropMaterial::MicaAlt.to_dwm_value(),
                DWMSBT_TABBEDWINDOW.0
            );
            assert_eq!(CornerStyle::Square.to_dwm_value(), DWMWCP_DONOTROUND.0);
            assert_eq!(CornerStyle::Rounded.to_dwm_value(), DWMWCP_ROUND.0);
        }
    }

    #[test]
    fn dwm_policy_derives_backdrop_corners_dark_mode_and_colorref() {
        let dark = DwmWindowPolicy::derive(
            ThemePreset::Dark,
            ThemeModifiers::default(),
            WindowGeometryFlags::default(),
        );
        assert_eq!(dark.backdrop, BackdropMaterial::Mica);
        assert_eq!(dark.corner_style, CornerStyle::Rounded);
        assert!(dark.use_dark_mode);
        assert!(dark.blur_enabled);
        assert_eq!(dark.bg_colorref, 0x0016_1411);

        let solid_light = DwmWindowPolicy::derive(
            ThemePreset::Light,
            ThemeModifiers::default(),
            WindowGeometryFlags {
                is_maximized: false,
                is_fullscreen: false,
                preferred_backdrop: Some(BackdropMaterial::Solid),
            },
        );
        assert_eq!(solid_light.backdrop, BackdropMaterial::Solid);
        assert!(!solid_light.use_dark_mode);
        assert!(!solid_light.blur_enabled);
        assert_eq!(solid_light.bg_colorref, 0x00F7_F3F2);

        // Eco reduced motion and high contrast both force Solid backdrop + blur_enabled=false
        for modifiers in [
            ThemeModifiers::new(PrivateOverride::Disabled, false, true),
            ThemeModifiers::new(PrivateOverride::Disabled, true, false),
        ] {
            let p = DwmWindowPolicy::derive(
                ThemePreset::Light,
                modifiers,
                WindowGeometryFlags {
                    is_maximized: true,
                    is_fullscreen: false,
                    preferred_backdrop: Some(BackdropMaterial::MicaAlt),
                },
            );
            assert_eq!(p.backdrop, BackdropMaterial::Solid);
            assert!(!p.blur_enabled);
            assert_eq!(p.corner_style, CornerStyle::Square);
            assert!(!p.use_dark_mode);
        }

        // Private mode forces dark mode and Graphite-Plum #131118 background
        let private = DwmWindowPolicy::derive(
            ThemePreset::Light,
            ThemeModifiers::new(PrivateOverride::Enabled, false, false),
            WindowGeometryFlags {
                is_maximized: false,
                is_fullscreen: true,
                preferred_backdrop: Some(BackdropMaterial::Acrylic),
            },
        );
        assert!(private.use_dark_mode);
        assert_eq!(private.bg_colorref, 0x0018_1113);
        assert_eq!(private.corner_style, CornerStyle::Square);
        assert_eq!(private.backdrop, BackdropMaterial::Acrylic);
        assert!(private.blur_enabled);
    }

    #[test]
    fn win32_dwm_compositor_rejects_null_hwnd_and_formats_errors() {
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
            dwm.apply_backdrop(0, BackdropMaterial::Solid),
            Err(NativeShellError::InvalidHwnd)
        );
        assert_eq!(
            dwm.apply_dark_mode(0, true),
            Err(NativeShellError::InvalidHwnd)
        );
        assert_eq!(
            dwm.apply_corner_style(0, CornerStyle::Square),
            Err(NativeShellError::InvalidHwnd)
        );
        assert_eq!(
            dwm.extend_frame_into_client_area(0, 0, 0, 0, 0),
            Err(NativeShellError::InvalidHwnd)
        );
        assert_eq!(
            dwm.extend_sheet_of_glass(0),
            Err(NativeShellError::InvalidHwnd)
        );
        assert_eq!(dwm.applied_count, 0);
        assert_eq!(dwm.last_policy, None);
        assert_eq!(dwm.last_margins, None);

        assert_eq!(
            NativeShellError::InvalidHwnd.to_string(),
            "invalid or null HWND"
        );
        assert_eq!(
            NativeShellError::Win32CallFailed {
                operation: "DwmTest",
                hresult: 0x8007_0057u32 as i32,
            }
            .to_string(),
            "DwmTest failed with HRESULT 0x80070057"
        );
    }
}
