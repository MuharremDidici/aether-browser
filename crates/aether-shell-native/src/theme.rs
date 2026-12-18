//! Synced native shell theme palette and Win32 `COLORREF` resolution.
//!
//! Every hex value in this module matches `src/renderer/src/index.css` 1:1 so
//! Win32 GDI `WM_ERASEBKGND` brushes, WebView2 default backgrounds, DWM dark mode,
//! and CSS custom properties never drift.

use aether_core::models::{BrowserSettings, EcoMode};
use serde::{Deserialize, Serialize};

/// Supported Aether theme presets matching `src/renderer/src/index.css`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ThemePreset {
    Light,
    #[default]
    Dark,
    Paper,
    Midnight,
    Nord,
    RosePine,
    Forest,
}

impl ThemePreset {
    /// Returns `true` when `raw` requests OS-driven system theme resolution (`"auto"` or `"system"`).
    #[inline]
    pub fn is_system_name(raw: &str) -> bool {
        matches!(raw.trim().to_ascii_lowercase().as_str(), "auto" | "system")
    }

    /// Parses a theme preset name (case-insensitive), falling back to [`Self::Dark`].
    pub fn from_name(raw: &str) -> Self {
        Self::from_name_with_system(raw, true)
    }

    /// Parses a theme preset name (case-insensitive), resolving `"auto"` and `"system"`
    /// against `system_is_dark`.
    pub fn from_name_with_system(raw: &str, system_is_dark: bool) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "light" => Self::Light,
            "paper" => Self::Paper,
            "midnight" => Self::Midnight,
            "nord" => Self::Nord,
            "rose-pine" | "rosepine" | "rose_pine" => Self::RosePine,
            "forest" => Self::Forest,
            "auto" | "system" => {
                if system_is_dark {
                    Self::Dark
                } else {
                    Self::Light
                }
            }
            _ => Self::Dark,
        }
    }

    /// Returns `true` for dark-polarity presets.
    #[inline]
    pub const fn is_dark(self) -> bool {
        !matches!(self, Self::Light | Self::Paper)
    }
}

pub use crate::layout::ChromeStyle;

/// Private / Incognito Graphite-Plum theme override (`html.aether-private-mode`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum PrivateOverride {
    #[default]
    Disabled,
    Enabled,
}

impl PrivateOverride {
    /// Returns `true` when private Graphite-Plum styling is active.
    #[inline]
    pub const fn is_enabled(self) -> bool {
        matches!(self, Self::Enabled)
    }
}

/// Accessibility, Eco power-saving, and Private mode modifiers applied over a [`ThemePreset`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ThemeModifiers {
    pub private_override: PrivateOverride,
    pub high_contrast: bool,
    pub eco_reduced_motion: bool,
}

impl ThemeModifiers {
    /// Constructs a [`ThemeModifiers`] bundle.
    #[inline]
    pub const fn new(
        private_override: PrivateOverride,
        high_contrast: bool,
        eco_reduced_motion: bool,
    ) -> Self {
        Self {
            private_override,
            high_contrast,
            eco_reduced_motion,
        }
    }

    /// Derives [`ThemeModifiers`] directly from [`BrowserSettings`] and private window state.
    #[inline]
    pub fn from_browser_settings(settings: &BrowserSettings, is_private: bool) -> Self {
        Self::new(
            if is_private {
                PrivateOverride::Enabled
            } else {
                PrivateOverride::Disabled
            },
            settings.high_contrast,
            matches!(settings.eco.mode, EcoMode::UltraEco),
        )
    }
}

/// 8-bit per channel sRGB color with Win32 `COLORREF` conversion and WCAG luminance math.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Rgb8 {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb8 {
    /// Constructs an opaque sRGB color.
    #[inline]
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    /// Converts RGB channels to Win32 GDI `COLORREF` (`0x00BBGGRR`).
    #[inline]
    pub const fn to_colorref(self) -> u32 {
        ((self.b as u32) << 16) | ((self.g as u32) << 8) | (self.r as u32)
    }

    /// Computes WCAG 2.1 relative luminance (`0.0..=1.0`) from sRGB channels.
    #[inline]
    pub fn relative_luminance(self) -> f64 {
        fn linearize(channel: u8) -> f64 {
            let s = f64::from(channel) / 255.0;
            if s <= 0.04045 {
                s / 12.92
            } else {
                ((s + 0.055) / 1.055).powf(2.4)
            }
        }
        0.2126 * linearize(self.r) + 0.7152 * linearize(self.g) + 0.0722 * linearize(self.b)
    }

    /// Computes WCAG 2.1 contrast ratio (`1.0..=21.0`) between two opaque colors.
    #[inline]
    pub fn wcag_contrast_ratio(self, other: Rgb8) -> f64 {
        let l1 = self.relative_luminance();
        let l2 = other.relative_luminance();
        let lighter = l1.max(l2);
        let darker = l1.min(l2);
        (lighter + 0.05) / (darker + 0.05)
    }
}

/// 8-bit per channel sRGBA color with Win32 `COLORREF` and Direct2D conversions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Rgba8 {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Rgba8 {
    /// Constructs an opaque color (`a = 255`).
    #[inline]
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    /// Constructs a color with explicit alpha (`0..=255`).
    #[inline]
    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    /// Converts RGB channels to Win32 GDI `COLORREF` (`0x00BBGGRR`).
    #[inline]
    pub const fn to_colorref(self) -> u32 {
        ((self.b as u32) << 16) | ((self.g as u32) << 8) | (self.r as u32)
    }

    /// Converts RGBA channels to normalized Direct2D `D2D1_COLOR_F` (`[r, g, b, a]` in `0.0..=1.0`).
    #[inline]
    pub fn to_d2d_color_f(self) -> [f32; 4] {
        [
            f32::from(self.r) / 255.0,
            f32::from(self.g) / 255.0,
            f32::from(self.b) / 255.0,
            f32::from(self.a) / 255.0,
        ]
    }

    /// Computes WCAG 2.1 relative luminance (`0.0..=1.0`) from sRGB channels.
    #[inline]
    pub fn relative_luminance(self) -> f64 {
        Rgb8::from(self).relative_luminance()
    }

    /// Computes WCAG 2.1 contrast ratio (`1.0..=21.0`) between two opaque colors.
    #[inline]
    pub fn wcag_contrast_ratio(self, other: Rgba8) -> f64 {
        Rgb8::from(self).wcag_contrast_ratio(Rgb8::from(other))
    }
}

impl From<Rgba8> for Rgb8 {
    #[inline]
    fn from(c: Rgba8) -> Self {
        Self::new(c.r, c.g, c.b)
    }
}

/// Computes the WCAG 2.1 contrast ratio (`1.0..=21.0`) between foreground and background colors.
/// Accepts either [`Rgb8`] or [`Rgba8`].
#[inline]
pub fn wcag_contrast_ratio(fg: impl Into<Rgb8>, bg: impl Into<Rgb8>) -> f64 {
    fg.into().wcag_contrast_ratio(bg.into())
}

/// Resolved native chrome shell color and motion/surface tokens (used by `aether-chrome-gpui`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ShellThemeTokens {
    pub preset: ThemePreset,
    pub is_dark: bool,
    pub is_private: bool,
    pub high_contrast: bool,
    pub eco_reduced_motion: bool,
    pub bg: Rgba8,
    pub surface: Rgba8,
    pub input: Rgba8,
    pub elevated: Rgba8,
    pub hover: Rgba8,
    pub text: Rgba8,
    pub text_secondary: Rgba8,
    pub text_muted: Rgba8,
    pub border: Rgba8,
    pub border_strong: Rgba8,
    pub accent: Rgba8,
    pub accent_hover: Rgba8,
    pub accent_fg: Rgba8,
    pub danger_fg: Rgba8,
    pub warning_fg: Rgba8,
    pub success_fg: Rgba8,
    pub info_fg: Rgba8,
    pub private_accent: Rgba8,
    pub border_width_px: f32,
    pub glass_opacity: f32,
    pub backdrop_blur: bool,
    pub shadow_enabled: bool,
    pub transition_ms: u16,
    pub spinner_animations: bool,
    pub dwm_bg_colorref: u32,
}

impl ShellThemeTokens {
    /// Resolves complete shell theme tokens for `preset` and `modifiers`.
    pub fn resolve(preset: ThemePreset, modifiers: ThemeModifiers) -> Self {
        let is_private = modifiers.private_override.is_enabled();
        let mut tokens = if is_private {
            base_private_tokens(preset)
        } else {
            base_preset_tokens(preset)
        };

        tokens.high_contrast = modifiers.high_contrast;
        tokens.eco_reduced_motion = modifiers.eco_reduced_motion;

        if modifiers.high_contrast {
            apply_high_contrast(&mut tokens);
        }

        if modifiers.eco_reduced_motion {
            tokens.backdrop_blur = false;
            tokens.transition_ms = 0;
            tokens.spinner_animations = false;
            tokens.glass_opacity = 1.0;
        }

        tokens.dwm_bg_colorref = tokens.bg.to_colorref();
        tokens
    }
}

fn base_preset_tokens(preset: ThemePreset) -> ShellThemeTokens {
    match preset {
        ThemePreset::Light => ShellThemeTokens {
            preset,
            is_dark: false,
            is_private: false,
            high_contrast: false,
            eco_reduced_motion: false,
            bg: Rgba8::rgb(0xEC, 0xEF, 0xF5),
            surface: Rgba8::rgb(0xFF, 0xFF, 0xFF),
            input: Rgba8::rgb(0xF2, 0xF5, 0xFA),
            elevated: Rgba8::rgb(0xE6, 0xEA, 0xF2),
            hover: Rgba8::rgb(0xDC, 0xE2, 0xEE),
            text: Rgba8::rgb(0x0F, 0x17, 0x2A),
            text_secondary: Rgba8::rgb(0x33, 0x41, 0x55),
            text_muted: Rgba8::rgb(0x52, 0x60, 0x75),
            border: Rgba8::rgba(15, 23, 42, 24),
            border_strong: Rgba8::rgba(15, 23, 42, 48),
            accent: Rgba8::rgb(0x63, 0x66, 0xF1),
            accent_hover: Rgba8::rgb(0x4F, 0x46, 0xE5),
            accent_fg: Rgba8::rgb(0xFF, 0xFF, 0xFF),
            danger_fg: Rgba8::rgb(0xB9, 0x1C, 0x1C),
            warning_fg: Rgba8::rgb(0x92, 0x40, 0x0E),
            success_fg: Rgba8::rgb(0x04, 0x78, 0x57),
            info_fg: Rgba8::rgb(0x43, 0x38, 0xCA),
            private_accent: Rgba8::rgb(0x6D, 0x28, 0xD9),
            border_width_px: 1.0,
            glass_opacity: 0.72,
            backdrop_blur: true,
            shadow_enabled: true,
            transition_ms: 140,
            spinner_animations: true,
            dwm_bg_colorref: 0x00F5_EFEC,
        },
        ThemePreset::Paper => ShellThemeTokens {
            preset,
            is_dark: false,
            is_private: false,
            high_contrast: false,
            eco_reduced_motion: false,
            bg: Rgba8::rgb(0xF3, 0xED, 0xE0),
            surface: Rgba8::rgb(0xFD, 0xFA, 0xF3),
            input: Rgba8::rgb(0xEE, 0xE7, 0xD8),
            elevated: Rgba8::rgb(0xE8, 0xDF, 0xCC),
            hover: Rgba8::rgb(0xDF, 0xD3, 0xBC),
            text: Rgba8::rgb(0x1F, 0x1C, 0x18),
            text_secondary: Rgba8::rgb(0x3F, 0x38, 0x2F),
            text_muted: Rgba8::rgb(0x5C, 0x53, 0x46),
            border: Rgba8::rgba(31, 28, 24, 26),
            border_strong: Rgba8::rgba(31, 28, 24, 54),
            accent: Rgba8::rgb(0x63, 0x66, 0xF1),
            accent_hover: Rgba8::rgb(0x4F, 0x46, 0xE5),
            accent_fg: Rgba8::rgb(0xFF, 0xFF, 0xFF),
            danger_fg: Rgba8::rgb(0x99, 0x1B, 0x1B),
            warning_fg: Rgba8::rgb(0x85, 0x4D, 0x0E),
            success_fg: Rgba8::rgb(0x16, 0x65, 0x34),
            info_fg: Rgba8::rgb(0x37, 0x30, 0xA3),
            private_accent: Rgba8::rgb(0x6D, 0x28, 0xD9),
            border_width_px: 1.0,
            glass_opacity: 0.80,
            backdrop_blur: true,
            shadow_enabled: true,
            transition_ms: 140,
            spinner_animations: true,
            dwm_bg_colorref: 0x00E0_EDF3,
        },
        ThemePreset::Dark => ShellThemeTokens {
            preset,
            is_dark: true,
            is_private: false,
            high_contrast: false,
            eco_reduced_motion: false,
            bg: Rgba8::rgb(0x0E, 0x10, 0x16),
            surface: Rgba8::rgb(0x16, 0x1A, 0x24),
            input: Rgba8::rgb(0x0C, 0x0E, 0x14),
            elevated: Rgba8::rgb(0x1F, 0x24, 0x33),
            hover: Rgba8::rgb(0x27, 0x2D, 0x3F),
            text: Rgba8::rgb(0xF3, 0xF5, 0xF9),
            text_secondary: Rgba8::rgb(0xCB, 0xD5, 0xE1),
            text_muted: Rgba8::rgb(0x94, 0xA0, 0xB8),
            border: Rgba8::rgba(255, 255, 255, 20),
            border_strong: Rgba8::rgba(255, 255, 255, 41),
            accent: Rgba8::rgb(0x63, 0x66, 0xF1),
            accent_hover: Rgba8::rgb(0x81, 0x8C, 0xF8),
            accent_fg: Rgba8::rgb(0xFF, 0xFF, 0xFF),
            danger_fg: Rgba8::rgb(0xFD, 0xA4, 0xAF),
            warning_fg: Rgba8::rgb(0xFC, 0xD3, 0x4D),
            success_fg: Rgba8::rgb(0x6E, 0xE7, 0xB7),
            info_fg: Rgba8::rgb(0xC4, 0xB5, 0xFD),
            private_accent: Rgba8::rgb(0xA7, 0x8B, 0xFA),
            border_width_px: 1.0,
            glass_opacity: 0.64,
            backdrop_blur: true,
            shadow_enabled: true,
            transition_ms: 140,
            spinner_animations: true,
            dwm_bg_colorref: 0x0016_100E,
        },
        ThemePreset::Midnight => ShellThemeTokens {
            preset,
            is_dark: true,
            is_private: false,
            high_contrast: false,
            eco_reduced_motion: false,
            bg: Rgba8::rgb(0x00, 0x00, 0x00),
            surface: Rgba8::rgb(0x0B, 0x0D, 0x13),
            input: Rgba8::rgb(0x06, 0x07, 0x0B),
            elevated: Rgba8::rgb(0x14, 0x18, 0x22),
            hover: Rgba8::rgb(0x1D, 0x22, 0x30),
            text: Rgba8::rgb(0xF8, 0xFA, 0xFC),
            text_secondary: Rgba8::rgb(0xCB, 0xD5, 0xE1),
            text_muted: Rgba8::rgb(0x93, 0x9D, 0xB2),
            border: Rgba8::rgba(255, 255, 255, 22),
            border_strong: Rgba8::rgba(255, 255, 255, 43),
            accent: Rgba8::rgb(0x63, 0x66, 0xF1),
            accent_hover: Rgba8::rgb(0x81, 0x8C, 0xF8),
            accent_fg: Rgba8::rgb(0xFF, 0xFF, 0xFF),
            danger_fg: Rgba8::rgb(0xFD, 0xA4, 0xAF),
            warning_fg: Rgba8::rgb(0xFC, 0xD3, 0x4D),
            success_fg: Rgba8::rgb(0x6E, 0xE7, 0xB7),
            info_fg: Rgba8::rgb(0xC4, 0xB5, 0xFD),
            private_accent: Rgba8::rgb(0xA7, 0x8B, 0xFA),
            border_width_px: 1.0,
            glass_opacity: 0.78,
            backdrop_blur: true,
            shadow_enabled: true,
            transition_ms: 140,
            spinner_animations: true,
            dwm_bg_colorref: 0x0000_0000,
        },
        ThemePreset::Nord => ShellThemeTokens {
            preset,
            is_dark: true,
            is_private: false,
            high_contrast: false,
            eco_reduced_motion: false,
            bg: Rgba8::rgb(0x23, 0x28, 0x32),
            surface: Rgba8::rgb(0x2E, 0x34, 0x40),
            input: Rgba8::rgb(0x1F, 0x24, 0x2D),
            elevated: Rgba8::rgb(0x3B, 0x42, 0x52),
            hover: Rgba8::rgb(0x43, 0x4C, 0x5E),
            text: Rgba8::rgb(0xEC, 0xEF, 0xF4),
            text_secondary: Rgba8::rgb(0xD8, 0xDE, 0xE9),
            text_muted: Rgba8::rgb(0xB8, 0xC2, 0xD4),
            border: Rgba8::rgba(216, 222, 233, 28),
            border_strong: Rgba8::rgba(216, 222, 233, 56),
            accent: Rgba8::rgb(0x63, 0x66, 0xF1),
            accent_hover: Rgba8::rgb(0x81, 0x8C, 0xF8),
            accent_fg: Rgba8::rgb(0xFF, 0xFF, 0xFF),
            danger_fg: Rgba8::rgb(0xFC, 0xA5, 0xA5),
            warning_fg: Rgba8::rgb(0xFD, 0xE6, 0x8A),
            success_fg: Rgba8::rgb(0x86, 0xEF, 0xAC),
            info_fg: Rgba8::rgb(0xBA, 0xE6, 0xFD),
            private_accent: Rgba8::rgb(0xA7, 0x8B, 0xFA),
            border_width_px: 1.0,
            glass_opacity: 0.78,
            backdrop_blur: true,
            shadow_enabled: true,
            transition_ms: 140,
            spinner_animations: true,
            dwm_bg_colorref: 0x0032_2823,
        },
        ThemePreset::RosePine => ShellThemeTokens {
            preset,
            is_dark: true,
            is_private: false,
            high_contrast: false,
            eco_reduced_motion: false,
            bg: Rgba8::rgb(0x17, 0x15, 0x22),
            surface: Rgba8::rgb(0x1F, 0x1D, 0x2E),
            input: Rgba8::rgb(0x14, 0x12, 0x1E),
            elevated: Rgba8::rgb(0x28, 0x25, 0x3D),
            hover: Rgba8::rgb(0x33, 0x2F, 0x4C),
            text: Rgba8::rgb(0xE0, 0xDE, 0xF4),
            text_secondary: Rgba8::rgb(0xC9, 0xC5, 0xE3),
            text_muted: Rgba8::rgb(0xA8, 0xA3, 0xC7),
            border: Rgba8::rgba(224, 222, 244, 26),
            border_strong: Rgba8::rgba(224, 222, 244, 51),
            accent: Rgba8::rgb(0x63, 0x66, 0xF1),
            accent_hover: Rgba8::rgb(0x81, 0x8C, 0xF8),
            accent_fg: Rgba8::rgb(0xFF, 0xFF, 0xFF),
            danger_fg: Rgba8::rgb(0xFD, 0xA4, 0xAF),
            warning_fg: Rgba8::rgb(0xFC, 0xD3, 0x4D),
            success_fg: Rgba8::rgb(0x9C, 0xCF, 0xD8),
            info_fg: Rgba8::rgb(0xC4, 0xA7, 0xE7),
            private_accent: Rgba8::rgb(0xA7, 0x8B, 0xFA),
            border_width_px: 1.0,
            glass_opacity: 0.78,
            backdrop_blur: true,
            shadow_enabled: true,
            transition_ms: 140,
            spinner_animations: true,
            dwm_bg_colorref: 0x0022_1517,
        },
        ThemePreset::Forest => ShellThemeTokens {
            preset,
            is_dark: true,
            is_private: false,
            high_contrast: false,
            eco_reduced_motion: false,
            bg: Rgba8::rgb(0x0C, 0x15, 0x11),
            surface: Rgba8::rgb(0x12, 0x20, 0x19),
            input: Rgba8::rgb(0x09, 0x11, 0x0D),
            elevated: Rgba8::rgb(0x1A, 0x2D, 0x23),
            hover: Rgba8::rgb(0x23, 0x3B, 0x2E),
            text: Rgba8::rgb(0xEC, 0xFD, 0xF5),
            text_secondary: Rgba8::rgb(0xC8, 0xE7, 0xD9),
            text_muted: Rgba8::rgb(0x9D, 0xC4, 0xB2),
            border: Rgba8::rgba(209, 250, 229, 24),
            border_strong: Rgba8::rgba(209, 250, 229, 48),
            accent: Rgba8::rgb(0x63, 0x66, 0xF1),
            accent_hover: Rgba8::rgb(0x81, 0x8C, 0xF8),
            accent_fg: Rgba8::rgb(0xFF, 0xFF, 0xFF),
            danger_fg: Rgba8::rgb(0xFD, 0xA4, 0xAF),
            warning_fg: Rgba8::rgb(0xFC, 0xD3, 0x4D),
            success_fg: Rgba8::rgb(0x6E, 0xE7, 0xB7),
            info_fg: Rgba8::rgb(0x99, 0xF6, 0xE4),
            private_accent: Rgba8::rgb(0xA7, 0x8B, 0xFA),
            border_width_px: 1.0,
            glass_opacity: 0.78,
            backdrop_blur: true,
            shadow_enabled: true,
            transition_ms: 140,
            spinner_animations: true,
            dwm_bg_colorref: 0x0011_150C,
        },
    }
}

fn base_private_tokens(preset: ThemePreset) -> ShellThemeTokens {
    ShellThemeTokens {
        preset,
        is_dark: true,
        is_private: true,
        high_contrast: false,
        eco_reduced_motion: false,
        bg: Rgba8::rgb(0x12, 0x0F, 0x1C),
        surface: Rgba8::rgb(0x1B, 0x16, 0x2A),
        input: Rgba8::rgb(0x10, 0x0D, 0x1A),
        elevated: Rgba8::rgb(0x25, 0x1E, 0x3A),
        hover: Rgba8::rgb(0x31, 0x27, 0x4D),
        text: Rgba8::rgb(0xF3, 0xF0, 0xFF),
        text_secondary: Rgba8::rgb(0xD4, 0xCB, 0xF2),
        text_muted: Rgba8::rgb(0x9E, 0x93, 0xC4),
        border: Rgba8::rgba(167, 139, 250, 46),
        border_strong: Rgba8::rgba(167, 139, 250, 89),
        accent: Rgba8::rgb(0xA7, 0x8B, 0xFA),
        accent_hover: Rgba8::rgb(0x8B, 0x5C, 0xF6),
        accent_fg: Rgba8::rgb(0x0F, 0x0A, 0x1A),
        danger_fg: Rgba8::rgb(0xFD, 0xA4, 0xAF),
        warning_fg: Rgba8::rgb(0xFC, 0xD3, 0x4D),
        success_fg: Rgba8::rgb(0x6E, 0xE7, 0xB7),
        info_fg: Rgba8::rgb(0xC4, 0xB5, 0xFD),
        private_accent: Rgba8::rgb(0xA7, 0x8B, 0xFA),
        border_width_px: 1.0,
        glass_opacity: 0.74,
        backdrop_blur: true,
        shadow_enabled: true,
        transition_ms: 140,
        spinner_animations: true,
        dwm_bg_colorref: 0x001C_0F12,
    }
}

fn apply_high_contrast(tokens: &mut ShellThemeTokens) {
    tokens.border_width_px = 2.0;
    tokens.glass_opacity = 1.0;
    tokens.backdrop_blur = false;
    tokens.shadow_enabled = false;

    if tokens.is_private {
        tokens.bg = Rgba8::rgb(0x0C, 0x09, 0x14);
        tokens.surface = Rgba8::rgb(0x12, 0x0E, 0x1F);
        tokens.input = Rgba8::rgb(0x09, 0x06, 0x10);
        tokens.elevated = Rgba8::rgb(0x1C, 0x16, 0x30);
        tokens.hover = Rgba8::rgb(0x27, 0x1F, 0x42);
        tokens.border = Rgba8::rgba(221, 214, 254, 115);
        tokens.border_strong = Rgba8::rgba(221, 214, 254, 209);
        tokens.text = Rgba8::rgb(0xFF, 0xFF, 0xFF);
        tokens.text_secondary = Rgba8::rgb(0xF3, 0xF0, 0xFF);
        tokens.text_muted = Rgba8::rgb(0xDD, 0xD6, 0xFE);
        tokens.private_accent = Rgba8::rgb(0xC4, 0xB5, 0xFD);
        return;
    }

    if tokens.is_dark {
        tokens.bg = Rgba8::rgb(0x00, 0x00, 0x00);
        tokens.surface = Rgba8::rgb(0x05, 0x05, 0x08);
        tokens.input = Rgba8::rgb(0x00, 0x00, 0x00);
        tokens.elevated = Rgba8::rgb(0x11, 0x13, 0x1A);
        tokens.hover = Rgba8::rgb(0x1B, 0x1F, 0x2A);
        tokens.border = Rgba8::rgba(255, 255, 255, 107);
        tokens.border_strong = Rgba8::rgba(255, 255, 255, 199);
        tokens.text = Rgba8::rgb(0xFF, 0xFF, 0xFF);
        tokens.text_secondary = Rgba8::rgb(0xF1, 0xF5, 0xF9);
        tokens.text_muted = Rgba8::rgb(0xE2, 0xE8, 0xF0);
        tokens.danger_fg = Rgba8::rgb(0xFE, 0xCD, 0xD3);
        tokens.warning_fg = Rgba8::rgb(0xFE, 0xF0, 0x8A);
        tokens.success_fg = Rgba8::rgb(0xA7, 0xF3, 0xD0);
        tokens.info_fg = Rgba8::rgb(0xDD, 0xD6, 0xFE);
        tokens.private_accent = Rgba8::rgb(0xC4, 0xB5, 0xFD);
    } else {
        tokens.bg = Rgba8::rgb(0xFF, 0xFF, 0xFF);
        tokens.surface = Rgba8::rgb(0xFF, 0xFF, 0xFF);
        tokens.input = Rgba8::rgb(0xFF, 0xFF, 0xFF);
        tokens.elevated = Rgba8::rgb(0xF1, 0xF5, 0xF9);
        tokens.hover = Rgba8::rgb(0xE2, 0xE8, 0xF0);
        tokens.border = Rgba8::rgb(0x33, 0x41, 0x55);
        tokens.border_strong = Rgba8::rgb(0x0F, 0x17, 0x2A);
        tokens.text = Rgba8::rgb(0x00, 0x00, 0x00);
        tokens.text_secondary = Rgba8::rgb(0x0F, 0x17, 0x2A);
        tokens.text_muted = Rgba8::rgb(0x1E, 0x29, 0x3B);
        tokens.danger_fg = Rgba8::rgb(0x7F, 0x1D, 0x1D);
        tokens.warning_fg = Rgba8::rgb(0x71, 0x3F, 0x12);
        tokens.success_fg = Rgba8::rgb(0x06, 0x4E, 0x3B);
        tokens.info_fg = Rgba8::rgb(0x1E, 0x1B, 0x4B);
        tokens.private_accent = Rgba8::rgb(0x4C, 0x1D, 0x95);
    }
}

/// Default Cobalt accent on light polarity (`#2563eb`, matching `:root --aether-accent`).
pub const DEFAULT_LIGHT_ACCENT: Rgb8 = Rgb8::new(0x25, 0x63, 0xEB);
/// Default Cobalt accent on dark polarity (`#5b8def`, matching `.dark --aether-accent`).
pub const DEFAULT_DARK_ACCENT: Rgb8 = Rgb8::new(0x5B, 0x8D, 0xEF);
/// Private mode Graphite-Plum accent (`#a78bfa`, matching `html.aether-private-mode --aether-accent`).
pub const PRIVATE_ACCENT: Rgb8 = Rgb8::new(0xA7, 0x8B, 0xFA);
/// Private high-contrast accent (`#c4b5fd`, matching `html.aether-private-mode.high-contrast`).
pub const PRIVATE_HIGH_CONTRAST_ACCENT: Rgb8 = Rgb8::new(0xC4, 0xB5, 0xFD);

/// Resolved core shell palette synced 1:1 with `src/renderer/src/index.css`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThemePalette {
    pub is_dark: bool,
    pub bg: Rgb8,
    pub surface: Rgb8,
    pub text: Rgb8,
    pub accent: Rgb8,
    pub dwm_bg_colorref: u32,
}

impl ThemePalette {
    #[inline]
    const fn new(is_dark: bool, bg: Rgb8, surface: Rgb8, text: Rgb8, accent: Rgb8) -> Self {
        Self {
            is_dark,
            bg,
            surface,
            text,
            accent,
            dwm_bg_colorref: bg.to_colorref(),
        }
    }

    /// Resolves the synced palette for `(preset, modifiers)`.
    pub const fn resolve(preset: ThemePreset, modifiers: ThemeModifiers) -> Self {
        let is_private = modifiers.private_override.is_enabled();

        if is_private {
            return if modifiers.high_contrast {
                // `html.aether-private-mode.high-contrast` in src/renderer/src/index.css
                Self::new(
                    true,
                    Rgb8::new(0x0C, 0x09, 0x14),
                    Rgb8::new(0x12, 0x0E, 0x1F),
                    Rgb8::new(0xFF, 0xFF, 0xFF),
                    PRIVATE_HIGH_CONTRAST_ACCENT,
                )
            } else {
                // `html.aether-private-mode` in src/renderer/src/index.css
                Self::new(
                    true,
                    Rgb8::new(0x13, 0x11, 0x18),
                    Rgb8::new(0x1B, 0x18, 0x23),
                    Rgb8::new(0xF3, 0xF1, 0xF8),
                    PRIVATE_ACCENT,
                )
            };
        }

        if modifiers.high_contrast {
            return if preset.is_dark() {
                // `.dark.high-contrast` in src/renderer/src/index.css
                Self::new(
                    true,
                    Rgb8::new(0x00, 0x00, 0x00),
                    Rgb8::new(0x08, 0x08, 0x0A),
                    Rgb8::new(0xFF, 0xFF, 0xFF),
                    DEFAULT_DARK_ACCENT,
                )
            } else {
                // `.high-contrast:not(.dark)` in src/renderer/src/index.css
                Self::new(
                    false,
                    Rgb8::new(0xFF, 0xFF, 0xFF),
                    Rgb8::new(0xFF, 0xFF, 0xFF),
                    Rgb8::new(0x00, 0x00, 0x00),
                    DEFAULT_LIGHT_ACCENT,
                )
            };
        }

        match preset {
            // `:root` in src/renderer/src/index.css
            ThemePreset::Light => Self::new(
                false,
                Rgb8::new(0xF2, 0xF3, 0xF7),
                Rgb8::new(0xFF, 0xFF, 0xFF),
                Rgb8::new(0x19, 0x1C, 0x1F),
                DEFAULT_LIGHT_ACCENT,
            ),
            // `.theme-paper` in src/renderer/src/index.css
            ThemePreset::Paper => Self::new(
                false,
                Rgb8::new(0xF3, 0xED, 0xE0),
                Rgb8::new(0xFD, 0xFA, 0xF3),
                Rgb8::new(0x1F, 0x1C, 0x18),
                DEFAULT_LIGHT_ACCENT,
            ),
            // `.dark` in src/renderer/src/index.css
            ThemePreset::Dark => Self::new(
                true,
                Rgb8::new(0x11, 0x14, 0x16),
                Rgb8::new(0x19, 0x1C, 0x1F),
                Rgb8::new(0xE1, 0xE2, 0xE6),
                DEFAULT_DARK_ACCENT,
            ),
            // `.theme-midnight` in src/renderer/src/index.css
            ThemePreset::Midnight => Self::new(
                true,
                Rgb8::new(0x00, 0x00, 0x00),
                Rgb8::new(0x0B, 0x0D, 0x13),
                Rgb8::new(0xF8, 0xFA, 0xFC),
                DEFAULT_DARK_ACCENT,
            ),
            // `.theme-nord` in src/renderer/src/index.css
            ThemePreset::Nord => Self::new(
                true,
                Rgb8::new(0x23, 0x28, 0x32),
                Rgb8::new(0x2E, 0x34, 0x40),
                Rgb8::new(0xEC, 0xEF, 0xF4),
                DEFAULT_DARK_ACCENT,
            ),
            // `.theme-rose-pine` in src/renderer/src/index.css
            ThemePreset::RosePine => Self::new(
                true,
                Rgb8::new(0x17, 0x15, 0x22),
                Rgb8::new(0x1F, 0x1D, 0x2E),
                Rgb8::new(0xE0, 0xDE, 0xF4),
                DEFAULT_DARK_ACCENT,
            ),
            // `.theme-forest` in src/renderer/src/index.css
            ThemePreset::Forest => Self::new(
                true,
                Rgb8::new(0x0C, 0x15, 0x11),
                Rgb8::new(0x12, 0x20, 0x19),
                Rgb8::new(0xEC, 0xFD, 0xF5),
                DEFAULT_DARK_ACCENT,
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        wcag_contrast_ratio, ChromeStyle, PrivateOverride, Rgb8, ThemeModifiers, ThemePalette,
        ThemePreset, DEFAULT_DARK_ACCENT, DEFAULT_LIGHT_ACCENT, PRIVATE_ACCENT,
        PRIVATE_HIGH_CONTRAST_ACCENT,
    };

    #[test]
    fn theme_preset_parses_all_names_aliases_and_system_polarity() {
        assert_eq!(ThemePreset::from_name("light"), ThemePreset::Light);
        assert_eq!(ThemePreset::from_name("  LIGHT  "), ThemePreset::Light);
        assert_eq!(ThemePreset::from_name("paper"), ThemePreset::Paper);
        assert_eq!(ThemePreset::from_name("dark"), ThemePreset::Dark);
        assert_eq!(ThemePreset::from_name("midnight"), ThemePreset::Midnight);
        assert_eq!(ThemePreset::from_name("nord"), ThemePreset::Nord);
        assert_eq!(ThemePreset::from_name("rose-pine"), ThemePreset::RosePine);
        assert_eq!(ThemePreset::from_name("rosepine"), ThemePreset::RosePine);
        assert_eq!(ThemePreset::from_name("rose_pine"), ThemePreset::RosePine);
        assert_eq!(ThemePreset::from_name("forest"), ThemePreset::Forest);
        assert_eq!(ThemePreset::from_name("unknown"), ThemePreset::Dark);

        assert!(ThemePreset::is_system_name("auto"));
        assert!(ThemePreset::is_system_name(" SYSTEM "));
        assert!(!ThemePreset::is_system_name("dark"));
        assert!(!ThemePreset::is_system_name("light"));

        assert_eq!(
            ThemePreset::from_name_with_system("auto", true),
            ThemePreset::Dark
        );
        assert_eq!(
            ThemePreset::from_name_with_system("auto", false),
            ThemePreset::Light
        );
        assert_eq!(
            ThemePreset::from_name_with_system("system", true),
            ThemePreset::Dark
        );
        assert_eq!(
            ThemePreset::from_name_with_system("system", false),
            ThemePreset::Light
        );
        // Explicit themes ignore system polarity
        assert_eq!(
            ThemePreset::from_name_with_system("paper", true),
            ThemePreset::Paper
        );
        assert_eq!(
            ThemePreset::from_name_with_system("nord", false),
            ThemePreset::Nord
        );

        assert!(!ThemePreset::Light.is_dark());
        assert!(!ThemePreset::Paper.is_dark());
        assert!(ThemePreset::Dark.is_dark());
        assert!(ThemePreset::Midnight.is_dark());
        assert!(ThemePreset::Nord.is_dark());
        assert!(ThemePreset::RosePine.is_dark());
        assert!(ThemePreset::Forest.is_dark());
    }

    #[test]
    fn chrome_style_parses_settings_and_defaults_to_island() {
        assert_eq!(ChromeStyle::default(), ChromeStyle::Island);
        assert_eq!(ChromeStyle::from_setting("island"), ChromeStyle::Island);
        assert_eq!(ChromeStyle::from_setting(" SPATIAL "), ChromeStyle::Spatial);
        assert_eq!(ChromeStyle::from_setting("Classic"), ChromeStyle::Classic);
        assert_eq!(ChromeStyle::from_setting(""), ChromeStyle::Island);
        assert_eq!(ChromeStyle::from_setting("unknown"), ChromeStyle::Island);
    }

    #[test]
    fn palette_matches_renderer_index_css_hex_and_colorref_exactly() {
        let cases = [
            (
                ThemePreset::Light,
                false,
                Rgb8::new(0xF2, 0xF3, 0xF7),
                0x00F7_F3F2,
                DEFAULT_LIGHT_ACCENT,
            ),
            (
                ThemePreset::Paper,
                false,
                Rgb8::new(0xF3, 0xED, 0xE0),
                0x00E0_EDF3,
                DEFAULT_LIGHT_ACCENT,
            ),
            (
                ThemePreset::Dark,
                true,
                Rgb8::new(0x11, 0x14, 0x16),
                0x0016_1411,
                DEFAULT_DARK_ACCENT,
            ),
            (
                ThemePreset::Midnight,
                true,
                Rgb8::new(0x00, 0x00, 0x00),
                0x0000_0000,
                DEFAULT_DARK_ACCENT,
            ),
            (
                ThemePreset::Nord,
                true,
                Rgb8::new(0x23, 0x28, 0x32),
                0x0032_2823,
                DEFAULT_DARK_ACCENT,
            ),
            (
                ThemePreset::RosePine,
                true,
                Rgb8::new(0x17, 0x15, 0x22),
                0x0022_1517,
                DEFAULT_DARK_ACCENT,
            ),
            (
                ThemePreset::Forest,
                true,
                Rgb8::new(0x0C, 0x15, 0x11),
                0x0011_150C,
                DEFAULT_DARK_ACCENT,
            ),
        ];

        for (preset, is_dark, expected_bg, expected_colorref, expected_accent) in cases {
            let p = ThemePalette::resolve(preset, ThemeModifiers::default());
            assert_eq!(p.is_dark, is_dark, "preset={preset:?}");
            assert_eq!(p.bg, expected_bg, "preset={preset:?}");
            assert_eq!(p.dwm_bg_colorref, expected_colorref, "preset={preset:?}");
            assert_eq!(p.bg.to_colorref(), expected_colorref, "preset={preset:?}");
            assert_eq!(p.accent, expected_accent, "preset={preset:?}");
            assert!(
                wcag_contrast_ratio(p.text, p.bg) >= 7.0,
                "preset={preset:?} text/bg contrast"
            );
        }

        // Verify Cobalt default accents explicitly: Light #2563eb, Dark #5b8def
        assert_eq!(DEFAULT_LIGHT_ACCENT, Rgb8::new(0x25, 0x63, 0xEB));
        assert_eq!(DEFAULT_DARK_ACCENT, Rgb8::new(0x5B, 0x8D, 0xEF));
    }

    #[test]
    fn private_and_high_contrast_modifiers_match_index_css_and_wcag_aaa() {
        let private_over_light = ThemePalette::resolve(
            ThemePreset::Light,
            ThemeModifiers::new(PrivateOverride::Enabled, false, false),
        );
        assert!(private_over_light.is_dark);
        assert_eq!(private_over_light.bg, Rgb8::new(0x13, 0x11, 0x18));
        assert_eq!(private_over_light.dwm_bg_colorref, 0x0018_1113);
        assert_eq!(private_over_light.accent, PRIVATE_ACCENT);

        let private_hc = ThemePalette::resolve(
            ThemePreset::Light,
            ThemeModifiers::new(PrivateOverride::Enabled, true, false),
        );
        assert!(private_hc.is_dark);
        assert_eq!(private_hc.bg, Rgb8::new(0x0C, 0x09, 0x14));
        assert_eq!(private_hc.dwm_bg_colorref, 0x0014_090C);
        assert_eq!(private_hc.accent, PRIVATE_HIGH_CONTRAST_ACCENT);

        let hc_light = ThemePalette::resolve(
            ThemePreset::Paper,
            ThemeModifiers::new(PrivateOverride::Disabled, true, false),
        );
        assert!(!hc_light.is_dark);
        assert_eq!(hc_light.bg, Rgb8::new(0xFF, 0xFF, 0xFF));
        assert_eq!(hc_light.dwm_bg_colorref, 0x00FF_FFFF);
        assert_eq!(hc_light.text, Rgb8::new(0x00, 0x00, 0x00));
        assert_eq!(hc_light.accent, DEFAULT_LIGHT_ACCENT);

        let hc_dark = ThemePalette::resolve(
            ThemePreset::Nord,
            ThemeModifiers::new(PrivateOverride::Disabled, true, false),
        );
        assert!(hc_dark.is_dark);
        assert_eq!(hc_dark.bg, Rgb8::new(0x00, 0x00, 0x00));
        assert_eq!(hc_dark.dwm_bg_colorref, 0x0000_0000);
        assert_eq!(hc_dark.surface, Rgb8::new(0x08, 0x08, 0x0A));
        assert_eq!(hc_dark.text, Rgb8::new(0xFF, 0xFF, 0xFF));
        assert_eq!(hc_dark.accent, DEFAULT_DARK_ACCENT);

        // High-Contrast AAA >= 7:1 across every preset + private override combination
        let all_presets = [
            ThemePreset::Light,
            ThemePreset::Dark,
            ThemePreset::Paper,
            ThemePreset::Midnight,
            ThemePreset::Nord,
            ThemePreset::RosePine,
            ThemePreset::Forest,
        ];
        for preset in all_presets {
            for priv_ov in [PrivateOverride::Disabled, PrivateOverride::Enabled] {
                let p = ThemePalette::resolve(preset, ThemeModifiers::new(priv_ov, true, false));
                assert!(wcag_contrast_ratio(p.text, p.bg) >= 7.0);
                assert!(wcag_contrast_ratio(p.text, p.surface) >= 7.0);
            }
        }
    }

    #[test]
    fn wcag_contrast_ratio_handles_black_white_and_identical_colors() {
        let black = Rgb8::new(0, 0, 0);
        let white = Rgb8::new(255, 255, 255);
        assert!((wcag_contrast_ratio(white, black) - 21.0).abs() < 1e-6);
        assert!((wcag_contrast_ratio(black, white) - 21.0).abs() < 1e-6);
        assert!((wcag_contrast_ratio(white, white) - 1.0).abs() < 1e-6);
        assert!((wcag_contrast_ratio(black, black) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn theme_modifiers_from_browser_settings_maps_private_hc_and_ultra_eco() {
        let mut settings = aether_core::models::BrowserSettings::default();
        assert_eq!(
            ThemeModifiers::from_browser_settings(&settings, false),
            ThemeModifiers::default()
        );
        settings.high_contrast = true;
        settings.eco.mode = aether_core::models::EcoMode::UltraEco;
        assert_eq!(
            ThemeModifiers::from_browser_settings(&settings, true),
            ThemeModifiers::new(PrivateOverride::Enabled, true, true)
        );
    }
}
