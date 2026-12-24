//! Unit tests for theme preset parsing, palette parity, contrast ratios, and tokens.

use super::{
    wcag_contrast_ratio, ChromeStyle, PrivateOverride, Rgb8, ShellThemeTokens, ThemeModifiers,
    ThemePalette, ThemePreset, DEFAULT_DARK_ACCENT, DEFAULT_LIGHT_ACCENT, PRIVATE_ACCENT,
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
            Rgb8::new(0x7A, 0xA2, 0xF7),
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
    assert_eq!(hc_light.accent, Rgb8::new(0x12, 0x31, 0x80));
    assert!(wcag_contrast_ratio(hc_light.accent, hc_light.bg) >= 11.0);

    let hc_dark = ThemePalette::resolve(
        ThemePreset::Nord,
        ThemeModifiers::new(PrivateOverride::Disabled, true, false),
    );
    assert!(hc_dark.is_dark);
    assert_eq!(hc_dark.bg, Rgb8::new(0x00, 0x00, 0x00));
    assert_eq!(hc_dark.dwm_bg_colorref, 0x0000_0000);
    assert_eq!(hc_dark.surface, Rgb8::new(0x08, 0x08, 0x0A));
    assert_eq!(hc_dark.text, Rgb8::new(0xFF, 0xFF, 0xFF));
    assert_eq!(hc_dark.accent, Rgb8::new(0x93, 0xC5, 0xFD));
    assert!(wcag_contrast_ratio(hc_dark.accent, hc_dark.bg) >= 11.0);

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
            assert!(
                wcag_contrast_ratio(p.accent, p.bg) >= 7.0,
                "preset={preset:?} priv={priv_ov:?} high-contrast accent/bg must pass AAA >= 7:1"
            );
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

#[test]
fn shell_theme_tokens_match_palette_and_index_css_zero_blur() {
    let presets = [
        ThemePreset::Light,
        ThemePreset::Dark,
        ThemePreset::Paper,
        ThemePreset::Midnight,
        ThemePreset::Nord,
        ThemePreset::RosePine,
        ThemePreset::Forest,
    ];
    for preset in presets {
        for priv_ov in [PrivateOverride::Disabled, PrivateOverride::Enabled] {
            for high_contrast in [false, true] {
                let mods = ThemeModifiers::new(priv_ov, high_contrast, false);
                let tokens = ShellThemeTokens::resolve(preset, mods);
                let palette = ThemePalette::resolve(preset, mods);
                assert!(
                    !tokens.backdrop_blur,
                    "preset={preset:?} priv={priv_ov:?} hc={high_contrast}"
                );
                assert_eq!(
                    Rgb8::from(tokens.bg),
                    palette.bg,
                    "bg mismatch preset={preset:?} priv={priv_ov:?} hc={high_contrast}"
                );
                assert_eq!(
                    Rgb8::from(tokens.surface),
                    palette.surface,
                    "surface mismatch preset={preset:?} priv={priv_ov:?} hc={high_contrast}"
                );
                assert_eq!(
                    Rgb8::from(tokens.text),
                    palette.text,
                    "text mismatch preset={preset:?} priv={priv_ov:?} hc={high_contrast}"
                );
                assert_eq!(
                    Rgb8::from(tokens.accent),
                    palette.accent,
                    "accent mismatch preset={preset:?} priv={priv_ov:?} hc={high_contrast}"
                );
                assert_eq!(tokens.dwm_bg_colorref, palette.dwm_bg_colorref);
                assert!(wcag_contrast_ratio(tokens.accent_fg, tokens.accent) >= 4.5);
                if high_contrast {
                    assert!(
                        wcag_contrast_ratio(tokens.accent, tokens.bg) >= 7.0,
                        "hc accent/bg AAA preset={preset:?} priv={priv_ov:?}"
                    );
                }
            }
        }
    }
    let hc_light = ShellThemeTokens::resolve(
        ThemePreset::Light,
        ThemeModifiers::new(PrivateOverride::Disabled, true, false),
    );
    assert_eq!(Rgb8::from(hc_light.warning_fg), Rgb8::new(0x5C, 0x2D, 0x08));
    assert!(wcag_contrast_ratio(hc_light.warning_fg, hc_light.bg) >= 7.5);

    let private_hc = ShellThemeTokens::resolve(
        ThemePreset::Dark,
        ThemeModifiers::new(PrivateOverride::Enabled, true, false),
    );
    assert_eq!(private_hc.border, super::Rgba8::rgba(221, 214, 254, 128));
    assert_eq!(
        private_hc.border_strong,
        super::Rgba8::rgba(221, 214, 254, 217)
    );
    assert_eq!(
        Rgb8::from(private_hc.danger_fg),
        Rgb8::new(0xFE, 0xCD, 0xD3)
    );
    assert_eq!(
        Rgb8::from(private_hc.warning_fg),
        Rgb8::new(0xFE, 0xF0, 0x8A)
    );
    assert_eq!(
        Rgb8::from(private_hc.success_fg),
        Rgb8::new(0xA7, 0xF3, 0xD0)
    );
    assert_eq!(Rgb8::from(private_hc.info_fg), Rgb8::new(0xED, 0xE9, 0xFE));

    let nord = ShellThemeTokens::resolve(ThemePreset::Nord, ThemeModifiers::default());
    assert_eq!(Rgb8::from(nord.accent), Rgb8::new(0x7A, 0xA2, 0xF7));
    assert_eq!(Rgb8::from(nord.accent_hover), Rgb8::new(0x94, 0xB8, 0xFF));
    assert_eq!(nord.transition_ms, 160);

    let paper = ShellThemeTokens::resolve(ThemePreset::Paper, ThemeModifiers::default());
    assert_eq!(Rgb8::from(paper.text_muted), Rgb8::new(0x52, 0x49, 0x3D));
    assert_eq!(paper.border, super::Rgba8::rgba(38, 30, 18, 24));
    assert_eq!(paper.border_strong, super::Rgba8::rgba(38, 30, 18, 48));
    assert_eq!(paper.transition_ms, 160);

    assert_eq!(crate::layout::VERTICAL_RAIL_COLLAPSED_WIDTH, 56.0);
    assert_eq!(crate::layout::OMNIBOX_MAX_WIDTH, 560.0);
}
