//! Resolved native chrome shell color and motion/surface tokens (`ShellThemeTokens`).

use super::{Rgba8, ThemeModifiers, ThemePreset};
use serde::{Deserialize, Serialize};

/// Resolved native chrome shell color and motion/surface tokens (used by `aether-shell-native`).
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
            bg: Rgba8::rgb(0xF2, 0xF3, 0xF7),
            surface: Rgba8::rgb(0xFF, 0xFF, 0xFF),
            input: Rgba8::rgb(0xE7, 0xE8, 0xEC),
            elevated: Rgba8::rgb(0xFF, 0xFF, 0xFF),
            hover: Rgba8::rgb(0xE1, 0xE2, 0xE6),
            text: Rgba8::rgb(0x19, 0x1C, 0x1F),
            text_secondary: Rgba8::rgb(0x46, 0x46, 0x4F),
            text_muted: Rgba8::rgb(0x4D, 0x4D, 0x57),
            border: Rgba8::rgba(24, 28, 80, 20),
            border_strong: Rgba8::rgba(24, 28, 80, 38),
            accent: Rgba8::rgb(0x25, 0x63, 0xEB),
            accent_hover: Rgba8::rgb(0x1D, 0x4E, 0xD8),
            accent_fg: Rgba8::rgb(0xFF, 0xFF, 0xFF),
            danger_fg: Rgba8::rgb(0x99, 0x1B, 0x1B),
            warning_fg: Rgba8::rgb(0x78, 0x35, 0x0F),
            success_fg: Rgba8::rgb(0x06, 0x4E, 0x3B),
            info_fg: Rgba8::rgb(0x1E, 0x3A, 0x8A),
            private_accent: Rgba8::rgb(0x7C, 0x3A, 0xED),
            border_width_px: 1.0,
            glass_opacity: 0.86,
            backdrop_blur: false,
            shadow_enabled: true,
            transition_ms: 160,
            spinner_animations: true,
            dwm_bg_colorref: 0x00F7_F3F2,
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
            text_muted: Rgba8::rgb(0x52, 0x49, 0x3D),
            border: Rgba8::rgba(38, 30, 18, 24),
            border_strong: Rgba8::rgba(38, 30, 18, 48),
            accent: Rgba8::rgb(0x25, 0x63, 0xEB),
            accent_hover: Rgba8::rgb(0x1D, 0x4E, 0xD8),
            accent_fg: Rgba8::rgb(0xFF, 0xFF, 0xFF),
            danger_fg: Rgba8::rgb(0x7F, 0x1D, 0x1D),
            warning_fg: Rgba8::rgb(0x63, 0x35, 0x05),
            success_fg: Rgba8::rgb(0x14, 0x53, 0x2D),
            info_fg: Rgba8::rgb(0x1E, 0x3A, 0x8A),
            private_accent: Rgba8::rgb(0x7C, 0x3A, 0xED),
            border_width_px: 1.0,
            glass_opacity: 0.86,
            backdrop_blur: false,
            shadow_enabled: true,
            transition_ms: 160,
            spinner_animations: true,
            dwm_bg_colorref: 0x00E0_EDF3,
        },
        ThemePreset::Dark => ShellThemeTokens {
            preset,
            is_dark: true,
            is_private: false,
            high_contrast: false,
            eco_reduced_motion: false,
            bg: Rgba8::rgb(0x11, 0x14, 0x16),
            surface: Rgba8::rgb(0x19, 0x1C, 0x1F),
            input: Rgba8::rgb(0x14, 0x17, 0x1A),
            elevated: Rgba8::rgb(0x27, 0x2A, 0x2D),
            hover: Rgba8::rgb(0x32, 0x35, 0x38),
            text: Rgba8::rgb(0xE1, 0xE2, 0xE6),
            text_secondary: Rgba8::rgb(0xC7, 0xC5, 0xD1),
            text_muted: Rgba8::rgb(0xA3, 0xA1, 0xAD),
            border: Rgba8::rgba(255, 255, 255, 20),
            border_strong: Rgba8::rgba(255, 255, 255, 36),
            accent: Rgba8::rgb(0x5B, 0x8D, 0xEF),
            accent_hover: Rgba8::rgb(0x7C, 0xA5, 0xF5),
            accent_fg: Rgba8::rgb(0x0F, 0x17, 0x2A),
            danger_fg: Rgba8::rgb(0xFD, 0xA4, 0xAF),
            warning_fg: Rgba8::rgb(0xFC, 0xD3, 0x4D),
            success_fg: Rgba8::rgb(0x6E, 0xE7, 0xB7),
            info_fg: Rgba8::rgb(0x93, 0xC5, 0xFD),
            private_accent: Rgba8::rgb(0xA7, 0x8B, 0xFA),
            border_width_px: 1.0,
            glass_opacity: 0.88,
            backdrop_blur: false,
            shadow_enabled: true,
            transition_ms: 160,
            spinner_animations: true,
            dwm_bg_colorref: 0x0016_1411,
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
            accent: Rgba8::rgb(0x5B, 0x8D, 0xEF),
            accent_hover: Rgba8::rgb(0x7C, 0xA5, 0xF5),
            accent_fg: Rgba8::rgb(0x0F, 0x17, 0x2A),
            danger_fg: Rgba8::rgb(0xFD, 0xA4, 0xAF),
            warning_fg: Rgba8::rgb(0xFC, 0xD3, 0x4D),
            success_fg: Rgba8::rgb(0x6E, 0xE7, 0xB7),
            info_fg: Rgba8::rgb(0x93, 0xC5, 0xFD),
            private_accent: Rgba8::rgb(0xA7, 0x8B, 0xFA),
            border_width_px: 1.0,
            glass_opacity: 0.88,
            backdrop_blur: false,
            shadow_enabled: true,
            transition_ms: 160,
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
            accent: Rgba8::rgb(0x7A, 0xA2, 0xF7),
            accent_hover: Rgba8::rgb(0x94, 0xB8, 0xFF),
            accent_fg: Rgba8::rgb(0x0F, 0x17, 0x2A),
            danger_fg: Rgba8::rgb(0xFE, 0xCA, 0xCA),
            warning_fg: Rgba8::rgb(0xFD, 0xE6, 0x8A),
            success_fg: Rgba8::rgb(0x86, 0xEF, 0xAC),
            info_fg: Rgba8::rgb(0xBA, 0xE6, 0xFD),
            private_accent: Rgba8::rgb(0xA7, 0x8B, 0xFA),
            border_width_px: 1.0,
            glass_opacity: 0.88,
            backdrop_blur: false,
            shadow_enabled: true,
            transition_ms: 160,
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
            accent: Rgba8::rgb(0x5B, 0x8D, 0xEF),
            accent_hover: Rgba8::rgb(0x7C, 0xA5, 0xF5),
            accent_fg: Rgba8::rgb(0x0F, 0x17, 0x2A),
            danger_fg: Rgba8::rgb(0xFD, 0xA4, 0xAF),
            warning_fg: Rgba8::rgb(0xFC, 0xD3, 0x4D),
            success_fg: Rgba8::rgb(0x9C, 0xCF, 0xD8),
            info_fg: Rgba8::rgb(0xD5, 0xC1, 0xF5),
            private_accent: Rgba8::rgb(0xA7, 0x8B, 0xFA),
            border_width_px: 1.0,
            glass_opacity: 0.88,
            backdrop_blur: false,
            shadow_enabled: true,
            transition_ms: 160,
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
            accent: Rgba8::rgb(0x5B, 0x8D, 0xEF),
            accent_hover: Rgba8::rgb(0x7C, 0xA5, 0xF5),
            accent_fg: Rgba8::rgb(0x0F, 0x17, 0x2A),
            danger_fg: Rgba8::rgb(0xFD, 0xA4, 0xAF),
            warning_fg: Rgba8::rgb(0xFC, 0xD3, 0x4D),
            success_fg: Rgba8::rgb(0x6E, 0xE7, 0xB7),
            info_fg: Rgba8::rgb(0x99, 0xF6, 0xE4),
            private_accent: Rgba8::rgb(0xA7, 0x8B, 0xFA),
            border_width_px: 1.0,
            glass_opacity: 0.88,
            backdrop_blur: false,
            shadow_enabled: true,
            transition_ms: 160,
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
        bg: Rgba8::rgb(0x13, 0x11, 0x18),
        surface: Rgba8::rgb(0x1B, 0x18, 0x23),
        input: Rgba8::rgb(0x15, 0x12, 0x1D),
        elevated: Rgba8::rgb(0x28, 0x23, 0x34),
        hover: Rgba8::rgb(0x32, 0x2C, 0x42),
        text: Rgba8::rgb(0xF3, 0xF1, 0xF8),
        text_secondary: Rgba8::rgb(0xC7, 0xC0, 0xD8),
        text_muted: Rgba8::rgb(0xA6, 0x9D, 0xBA),
        border: Rgba8::rgba(216, 204, 245, 31),
        border_strong: Rgba8::rgba(216, 204, 245, 61),
        accent: Rgba8::rgb(0xA7, 0x8B, 0xFA),
        accent_hover: Rgba8::rgb(0xC4, 0xB5, 0xFD),
        accent_fg: Rgba8::rgb(0x0F, 0x0A, 0x1A),
        danger_fg: Rgba8::rgb(0xFD, 0xA4, 0xAF),
        warning_fg: Rgba8::rgb(0xFC, 0xD3, 0x4D),
        success_fg: Rgba8::rgb(0x6E, 0xE7, 0xB7),
        info_fg: Rgba8::rgb(0xDD, 0xD6, 0xFE),
        private_accent: Rgba8::rgb(0xA7, 0x8B, 0xFA),
        border_width_px: 1.0,
        glass_opacity: 0.88,
        backdrop_blur: false,
        shadow_enabled: true,
        transition_ms: 160,
        spinner_animations: true,
        dwm_bg_colorref: 0x0018_1113,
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
        tokens.border = Rgba8::rgba(221, 214, 254, 128);
        tokens.border_strong = Rgba8::rgba(221, 214, 254, 217);
        tokens.text = Rgba8::rgb(0xFF, 0xFF, 0xFF);
        tokens.text_secondary = Rgba8::rgb(0xF3, 0xF0, 0xFF);
        tokens.text_muted = Rgba8::rgb(0xE2, 0xDC, 0xFB);
        tokens.accent = Rgba8::rgb(0xC4, 0xB5, 0xFD);
        tokens.accent_hover = Rgba8::rgb(0xDD, 0xD6, 0xFE);
        tokens.accent_fg = Rgba8::rgb(0x00, 0x00, 0x00);
        tokens.danger_fg = Rgba8::rgb(0xFF, 0xD6, 0xDC);
        tokens.warning_fg = Rgba8::rgb(0xFE, 0xF0, 0x8A);
        tokens.success_fg = Rgba8::rgb(0xBB, 0xF7, 0xD0);
        tokens.info_fg = Rgba8::rgb(0xF3, 0xF0, 0xFF);
        tokens.private_accent = Rgba8::rgb(0xC4, 0xB5, 0xFD);
        return;
    }

    if tokens.is_dark {
        tokens.bg = Rgba8::rgb(0x00, 0x00, 0x00);
        tokens.surface = Rgba8::rgb(0x08, 0x08, 0x0A);
        tokens.input = Rgba8::rgb(0x00, 0x00, 0x00);
        tokens.elevated = Rgba8::rgb(0x14, 0x16, 0x1F);
        tokens.hover = Rgba8::rgb(0x1F, 0x24, 0x30);
        tokens.border = Rgba8::rgba(255, 255, 255, 128);
        tokens.border_strong = Rgba8::rgba(255, 255, 255, 217);
        tokens.text = Rgba8::rgb(0xFF, 0xFF, 0xFF);
        tokens.text_secondary = Rgba8::rgb(0xF1, 0xF5, 0xF9);
        tokens.text_muted = Rgba8::rgb(0xE2, 0xE8, 0xF0);
        tokens.accent = Rgba8::rgb(0x93, 0xC5, 0xFD);
        tokens.accent_hover = Rgba8::rgb(0xBF, 0xDB, 0xFE);
        tokens.accent_fg = Rgba8::rgb(0x00, 0x00, 0x00);
        tokens.danger_fg = Rgba8::rgb(0xFE, 0xCD, 0xD3);
        tokens.warning_fg = Rgba8::rgb(0xFE, 0xF0, 0x8A);
        tokens.success_fg = Rgba8::rgb(0xBB, 0xF7, 0xD0);
        tokens.info_fg = Rgba8::rgb(0xDB, 0xEA, 0xFE);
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
        tokens.accent = Rgba8::rgb(0x12, 0x31, 0x80);
        tokens.accent_hover = Rgba8::rgb(0x0C, 0x22, 0x5A);
        tokens.accent_fg = Rgba8::rgb(0xFF, 0xFF, 0xFF);
        tokens.danger_fg = Rgba8::rgb(0x45, 0x0A, 0x0A);
        tokens.warning_fg = Rgba8::rgb(0x3B, 0x1C, 0x03);
        tokens.success_fg = Rgba8::rgb(0x02, 0x2C, 0x22);
        tokens.info_fg = Rgba8::rgb(0x0F, 0x25, 0x63);
        tokens.private_accent = Rgba8::rgb(0x4C, 0x1D, 0x95);
    }
}
