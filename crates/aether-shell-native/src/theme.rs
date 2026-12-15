//! Pure-Rust shell theme tokens, Win32 `COLORREF` / Direct2D conversions,
//! WCAG 2.1 AAA contrast verification, and Eco reduced-motion overrides.
//!
//! All palette hex values align 1:1 with `src/renderer/src/index.css` and
//! `crates/aether-app/src/compositor.rs::resolve_theme_spec`.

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
    /// Parses a theme preset name (case-insensitive), falling back to [`Self::Dark`].
    pub fn from_name(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "light" => Self::Light,
            "paper" => Self::Paper,
            "midnight" => Self::Midnight,
            "nord" => Self::Nord,
            "rose-pine" | "rosepine" | "rose_pine" => Self::RosePine,
            "forest" => Self::Forest,
            _ => Self::Dark,
        }
    }

    /// Returns `true` for dark-polarity presets.
    #[inline]
    pub const fn is_dark(self) -> bool {
        !matches!(self, Self::Light | Self::Paper)
    }
}

/// Private / Incognito Obsidian-Violet theme override (`html.aether-private-mode`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum PrivateOverride {
    #[default]
    Disabled,
    Enabled,
}

impl PrivateOverride {
    /// Returns `true` when private Obsidian-Violet styling is active.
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
    pub fn wcag_contrast_ratio(self, other: Rgba8) -> f64 {
        let l1 = self.relative_luminance();
        let l2 = other.relative_luminance();
        let lighter = l1.max(l2);
        let darker = l1.min(l2);
        (lighter + 0.05) / (darker + 0.05)
    }
}

/// Computes the WCAG 2.1 contrast ratio (`1.0..=21.0`) between foreground and background colors.
#[inline]
pub fn wcag_contrast_ratio(fg: Rgba8, bg: Rgba8) -> f64 {
    fg.wcag_contrast_ratio(bg)
}

/// Resolved native chrome shell color and motion/surface tokens.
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
