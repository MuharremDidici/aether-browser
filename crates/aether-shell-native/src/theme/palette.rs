//! Core accent constants and [`ThemePalette`] synced 1:1 with `src/renderer/src/index.css`.

use super::{Rgb8, ThemeModifiers, ThemePreset};
use serde::{Deserialize, Serialize};

/// Default Cobalt accent on light polarity (`#2563eb`, matching `:root --aether-accent`).
pub const DEFAULT_LIGHT_ACCENT: Rgb8 = Rgb8::new(0x25, 0x63, 0xEB);
/// Default Cobalt accent on dark polarity (`#5b8def`, matching `.dark --aether-accent`).
pub const DEFAULT_DARK_ACCENT: Rgb8 = Rgb8::new(0x5B, 0x8D, 0xEF);
/// Nord theme accent (`#7aa2f7`, matching `design-tokens.json` `themes.nord.accent`).
pub const NORD_DARK_ACCENT: Rgb8 = Rgb8::new(0x7A, 0xA2, 0xF7);
/// Rosé Pine theme iris accent (`#c4a7e7`, matching `design-tokens.json` `themes.rose-pine.accent`).
pub const ROSE_PINE_ACCENT: Rgb8 = Rgb8::new(0xC4, 0xA7, 0xE7);
/// Forest theme mint accent (`#6ee7b7`, matching `design-tokens.json` `themes.forest.accent`).
pub const FOREST_ACCENT: Rgb8 = Rgb8::new(0x6E, 0xE7, 0xB7);
/// Private mode Graphite-Plum accent (`#a78bfa`, matching `html.aether-private-mode --aether-accent`).
pub const PRIVATE_ACCENT: Rgb8 = Rgb8::new(0xA7, 0x8B, 0xFA);
/// Private high-contrast accent (`#c4b5fd`, matching `html.aether-private-mode.high-contrast`).
pub const PRIVATE_HIGH_CONTRAST_ACCENT: Rgb8 = Rgb8::new(0xC4, 0xB5, 0xFD);
/// High-contrast dark accent (`#93c5fd`, 11.10:1 on `#000000` — WCAG AAA PASS).
pub const HIGH_CONTRAST_DARK_ACCENT: Rgb8 = Rgb8::new(0x93, 0xC5, 0xFD);
/// High-contrast light accent (`#123180`, 11.82:1 on `#ffffff` — WCAG AAA PASS).
pub const HIGH_CONTRAST_LIGHT_ACCENT: Rgb8 = Rgb8::new(0x12, 0x31, 0x80);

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
                // `.dark.high-contrast` in src/renderer/src/index.css & design-tokens.json
                Self::new(
                    true,
                    Rgb8::new(0x00, 0x00, 0x00),
                    Rgb8::new(0x08, 0x08, 0x0A),
                    Rgb8::new(0xFF, 0xFF, 0xFF),
                    HIGH_CONTRAST_DARK_ACCENT,
                )
            } else {
                // `.high-contrast:not(.dark)` in src/renderer/src/index.css & design-tokens.json
                Self::new(
                    false,
                    Rgb8::new(0xFF, 0xFF, 0xFF),
                    Rgb8::new(0xFF, 0xFF, 0xFF),
                    Rgb8::new(0x00, 0x00, 0x00),
                    HIGH_CONTRAST_LIGHT_ACCENT,
                )
            };
        }

        match preset {
            // `:root` in src/renderer/src/index.css
            ThemePreset::Light => Self::new(
                false,
                Rgb8::new(0xF2, 0xF3, 0xF7),
                Rgb8::new(0xF8, 0xF9, 0xFC),
                Rgb8::new(0x19, 0x1C, 0x1F),
                DEFAULT_LIGHT_ACCENT,
            ),
            // `.theme-paper` in src/renderer/src/index.css
            ThemePreset::Paper => Self::new(
                false,
                Rgb8::new(0xF3, 0xED, 0xE0),
                Rgb8::new(0xF8, 0xF3, 0xE8),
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
                NORD_DARK_ACCENT,
            ),
            // `.theme-rose-pine` in src/renderer/src/index.css
            ThemePreset::RosePine => Self::new(
                true,
                Rgb8::new(0x17, 0x15, 0x22),
                Rgb8::new(0x1F, 0x1D, 0x2E),
                Rgb8::new(0xE0, 0xDE, 0xF4),
                ROSE_PINE_ACCENT,
            ),
            // `.theme-forest` in src/renderer/src/index.css
            ThemePreset::Forest => Self::new(
                true,
                Rgb8::new(0x0C, 0x15, 0x11),
                Rgb8::new(0x12, 0x20, 0x19),
                Rgb8::new(0xEC, 0xFD, 0xF5),
                FOREST_ACCENT,
            ),
        }
    }
}
