//! Synced native shell theme palette and Win32 `COLORREF` resolution.
//!
//! Every hex value in this module matches `src/renderer/src/index.css` 1:1 so
//! Win32 GDI `WM_ERASEBKGND` brushes, WebView2 default backgrounds, DWM dark mode,
//! and CSS custom properties never drift.

mod color;
mod palette;
mod tokens;

#[cfg(test)]
mod tests;

pub use self::color::{wcag_contrast_ratio, Rgb8, Rgba8};
pub use self::palette::{
    ThemePalette, DEFAULT_DARK_ACCENT, DEFAULT_LIGHT_ACCENT, PRIVATE_ACCENT,
    PRIVATE_HIGH_CONTRAST_ACCENT,
};
pub use self::tokens::ShellThemeTokens;
pub use crate::layout::ChromeStyle;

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
            settings.eco.reduce_motion || matches!(settings.eco.mode, EcoMode::UltraEco),
        )
    }
}

#[cfg(test)]
mod reduce_motion_tests {
    use super::*;

    #[test]
    fn theme_modifiers_honors_eco_reduce_motion_flag() {
        let mut settings = BrowserSettings::default();
        settings.eco.mode = EcoMode::Balanced;
        settings.eco.reduce_motion = false;
        assert!(!ThemeModifiers::from_browser_settings(&settings, false).eco_reduced_motion);

        settings.eco.reduce_motion = true;
        assert!(ThemeModifiers::from_browser_settings(&settings, false).eco_reduced_motion);

        settings.eco.reduce_motion = false;
        settings.eco.mode = EcoMode::UltraEco;
        assert!(ThemeModifiers::from_browser_settings(&settings, false).eco_reduced_motion);
    }
}
