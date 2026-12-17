//! DWM compositor policy derivation, platform-agnostic backend abstraction,
//! and live Win32 `DwmSetWindowAttribute` / `DwmExtendFrameIntoClientArea` compositor.

use crate::theme::{ShellThemeTokens, ThemeModifiers, ThemePreset};
use serde::{Deserialize, Serialize};
use std::fmt;

/// Errors returned by Win32 DWM compositor operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NativeShellError {
    /// A null or invalid `HWND` (`0`) was passed to a window-bound API.
    InvalidHwnd,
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
    /// `DWMSBT_NONE` (`1`) — forced when `eco_reduced_motion || high_contrast`.
    Solid = 1,
    /// `DWMSBT_MAINWINDOW` (`2`) — default Windows 11 Mica backdrop.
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
    pub fn derive(
        preset: ThemePreset,
        modifiers: ThemeModifiers,
        geometry: WindowGeometryFlags,
    ) -> Self {
        let tokens = ShellThemeTokens::resolve(preset, modifiers);
        let preferred = geometry
            .preferred_backdrop
            .unwrap_or(BackdropMaterial::Mica);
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

        Self {
            backdrop,
            corner_style,
            use_dark_mode: tokens.is_dark,
            bg_colorref: tokens.dwm_bg_colorref,
            blur_enabled: tokens.backdrop_blur,
        }
    }
}

/// Trait implemented by Win32 DWM backends and test mocks.
pub trait CompositorBackend {
    /// Applies derived DWM policy attributes to the target native window handle (`HWND`).
    fn apply_policy(&mut self, hwnd_raw: isize, policy: DwmWindowPolicy);
    /// Signals start of a retained shell composition frame.
    fn begin_frame(&mut self);
    /// Signals end/commit of a retained shell composition frame.
    fn end_frame(&mut self);
}

/// Zero-overhead no-op compositor backend.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoopCompositor;

impl CompositorBackend for NoopCompositor {
    fn apply_policy(&mut self, _hwnd_raw: isize, _policy: DwmWindowPolicy) {}
    fn begin_frame(&mut self) {}
    fn end_frame(&mut self) {}
}

/// Deterministic test mock recording every applied [`DwmWindowPolicy`] and frame boundary.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RecordingCompositor {
    pub applied_policies: Vec<(isize, DwmWindowPolicy)>,
    pub begin_frames: usize,
    pub end_frames: usize,
}

impl RecordingCompositor {
    /// Creates an empty recording compositor.
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the most recent policy recorded for `hwnd_raw`, if any.
    pub fn last_policy_for(&self, hwnd_raw: isize) -> Option<DwmWindowPolicy> {
        self.applied_policies
            .iter()
            .rev()
            .find(|(hwnd, _)| *hwnd == hwnd_raw)
            .map(|(_, policy)| *policy)
    }

    /// Clears recorded policies and frame counters.
    pub fn clear(&mut self) {
        self.applied_policies.clear();
        self.begin_frames = 0;
        self.end_frames = 0;
    }
}

impl CompositorBackend for RecordingCompositor {
    fn apply_policy(&mut self, hwnd_raw: isize, policy: DwmWindowPolicy) {
        if hwnd_raw == 0 {
            return;
        }
        self.applied_policies.push((hwnd_raw, policy));
    }

    fn begin_frame(&mut self) {
        self.begin_frames += 1;
    }

    fn end_frame(&mut self) {
        self.end_frames += 1;
    }
}

/// Live Win32 DWM compositor applying backdrop material (Mica/Acrylic/MicaAlt/Solid),
/// rounded corners, immersive dark mode, and client-area glass frame extension.
#[derive(Debug, Default)]
pub struct Win32DwmCompositor {
    pub last_policy: Option<DwmWindowPolicy>,
    pub last_margins: Option<(i32, i32, i32, i32)>,
    pub applied_count: u64,
    pub frame_count: u64,
    in_frame: bool,
}

impl Win32DwmCompositor {
    /// Creates a new [`Win32DwmCompositor`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Applies backdrop material (`Mica`, `Acrylic`, `MicaAlt`, `Solid`) via `DWMWA_SYSTEMBACKDROP_TYPE`.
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

impl CompositorBackend for Win32DwmCompositor {
    fn apply_policy(&mut self, hwnd_raw: isize, policy: DwmWindowPolicy) {
        if hwnd_raw == 0 {
            return;
        }
        let _ = self.apply_policy_checked(hwnd_raw, policy);
    }

    fn begin_frame(&mut self) {
        self.in_frame = true;
    }

    fn end_frame(&mut self) {
        if self.in_frame {
            self.in_frame = false;
            self.frame_count += 1;
        }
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
        let valid = unsafe { IsWindow(Some(hwnd)).as_bool() };
        if !valid {
            return Err(NativeShellError::InvalidHwnd);
        }
        Ok(hwnd)
    }

    pub fn apply_dark_mode(hwnd_raw: isize, use_dark_mode: bool) -> Result<(), NativeShellError> {
        let hwnd = validate_hwnd(hwnd_raw)?;
        let value: i32 = i32::from(use_dark_mode);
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
        Ok(())
    }

    pub fn apply_corner_style(
        hwnd_raw: isize,
        _corner_style: CornerStyle,
    ) -> Result<(), NativeShellError> {
        if hwnd_raw == 0 {
            return Err(NativeShellError::InvalidHwnd);
        }
        Ok(())
    }

    pub fn apply_backdrop(
        hwnd_raw: isize,
        _backdrop: BackdropMaterial,
    ) -> Result<(), NativeShellError> {
        if hwnd_raw == 0 {
            return Err(NativeShellError::InvalidHwnd);
        }
        Ok(())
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
        Ok(())
    }

    pub fn apply_policy(hwnd_raw: isize, _policy: DwmWindowPolicy) -> Result<(), NativeShellError> {
        if hwnd_raw == 0 {
            return Err(NativeShellError::InvalidHwnd);
        }
        Ok(())
    }
}
