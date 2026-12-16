//! DWM compositor policy derivation and platform-agnostic backend abstraction.
//!
//! Decouples pure-Rust window backdrop, corner rounding, and immersive dark-mode
//! policy computation from Win32 `DwmSetWindowAttribute` / DirectComposition calls.

pub use crate::d2d_backend::Win32DwmCompositor;

use crate::theme::{ShellThemeTokens, ThemeModifiers, ThemePreset};
use serde::{Deserialize, Serialize};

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

/// Trait implemented by Win32 DWM/DirectComposition backends and test mocks.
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
