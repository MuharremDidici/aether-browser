//! Declarative GPUI theme engine (`GpuiThemeEngine`).
//!
//! Maps [`aether_shell_native::ShellThemeTokens`] (all 8 theme presets including Private
//! Obsidian-Violet), Aether Studio OKLCH palette customization with WCAG AA/AAA contrast
//! protection, and declarative `mod.json` ([`AetherModManifest`]) overrides directly to
//! [`gpui::Rgba`] and layout metrics — with zero CSS parser, zero `backdrop-filter`, and
//! zero Win32 `SetWindowRgn` GDI cutouts.

use aether_core::models::{AetherModManifest, StudioPaletteConfig};
use aether_shell_native::layout::VERTICAL_RAIL_MAX_WIDTH;
use aether_shell_native::theme::{
    PrivateOverride, Rgba8, ShellThemeTokens, ThemeModifiers, ThemePreset, wcag_contrast_ratio,
};
use gpui::Rgba;
use serde::{Deserialize, Serialize};

/// All 8 canonical Aether themes (7 base presets + Obsidian-Violet Private mode).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum GpuiThemeId {
    Light,
    #[default]
    Dark,
    Paper,
    Midnight,
    Nord,
    RosePine,
    Forest,
    Private,
}

impl GpuiThemeId {
    /// All 8 supported theme identifiers in canonical order.
    pub const ALL: [Self; 8] = [
        Self::Light,
        Self::Dark,
        Self::Paper,
        Self::Midnight,
        Self::Nord,
        Self::RosePine,
        Self::Forest,
        Self::Private,
    ];

    /// Parses a theme name (case-insensitive), falling back to [`Self::Dark`].
    pub fn from_name(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "light" => Self::Light,
            "paper" => Self::Paper,
            "midnight" => Self::Midnight,
            "nord" => Self::Nord,
            "rose-pine" | "rosepine" | "rose_pine" => Self::RosePine,
            "forest" => Self::Forest,
            "private" | "incognito" | "obsidian-violet" => Self::Private,
            _ => Self::Dark,
        }
    }

    /// Canonical kebab-case identifier string.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
            Self::Paper => "paper",
            Self::Midnight => "midnight",
            Self::Nord => "nord",
            Self::RosePine => "rose-pine",
            Self::Forest => "forest",
            Self::Private => "private",
        }
    }

    /// Maps to `(ThemePreset, PrivateOverride)` for [`ShellThemeTokens::resolve`].
    pub const fn to_shell_preset(self) -> (ThemePreset, PrivateOverride) {
        match self {
            Self::Light => (ThemePreset::Light, PrivateOverride::Disabled),
            Self::Dark => (ThemePreset::Dark, PrivateOverride::Disabled),
            Self::Paper => (ThemePreset::Paper, PrivateOverride::Disabled),
            Self::Midnight => (ThemePreset::Midnight, PrivateOverride::Disabled),
            Self::Nord => (ThemePreset::Nord, PrivateOverride::Disabled),
            Self::RosePine => (ThemePreset::RosePine, PrivateOverride::Disabled),
            Self::Forest => (ThemePreset::Forest, PrivateOverride::Disabled),
            Self::Private => (ThemePreset::Dark, PrivateOverride::Enabled),
        }
    }
}

/// Cross-OS native zero-blur backdrop policy metadata.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum NativeBackdropKind {
    #[default]
    TonalSurface,
    WindowsMica,
    MacLiquidGlass,
}

/// Declarative layout and component-visibility tokens controllable via `mod.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GpuiLayoutTokens {
    pub radius_sm: f32,
    pub radius_md: f32,
    pub radius_lg: f32,
    pub tab_height: f32,
    pub sidebar_width: f32,
    pub border_width: f32,
    pub micro_grain: bool,
    pub hide_bookmarks_bar: bool,
    pub hide_extensions_strip: bool,
    pub hide_workspace_rail: bool,
}

impl Default for GpuiLayoutTokens {
    fn default() -> Self {
        Self {
            radius_sm: 6.0,
            radius_md: 8.0,
            radius_lg: 12.0,
            tab_height: 34.0,
            sidebar_width: 244.0,
            border_width: 1.0,
            micro_grain: false,
            hide_bookmarks_bar: false,
            hide_extensions_strip: false,
            hide_workspace_rail: false,
        }
    }
}

/// Fully resolved GPUI theme ready for 120Hz DX11/Metal/Vulkan rendering.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedGpuiTheme {
    pub theme_id: GpuiThemeId,
    pub shell: ShellThemeTokens,
    pub bg: Rgba,
    pub surface: Rgba,
    pub input: Rgba,
    pub elevated: Rgba,
    pub hover: Rgba,
    pub text: Rgba,
    pub text_secondary: Rgba,
    pub text_muted: Rgba,
    pub border: Rgba,
    pub border_strong: Rgba,
    pub accent: Rgba,
    pub accent_hover: Rgba,
    pub accent_fg: Rgba,
    pub danger_fg: Rgba,
    pub warning_fg: Rgba,
    pub success_fg: Rgba,
    pub info_fg: Rgba,
    pub private_accent: Rgba,
    pub layout: GpuiLayoutTokens,
    pub backdrop: NativeBackdropKind,
    pub applied_mod_ids: Vec<String>,
    pub skipped_mod_ids: Vec<String>,
}

impl ResolvedGpuiTheme {
    /// Maps a workspace/container color token (name or `#RRGGBB`) to a [`gpui::Rgba`].
    pub fn container_color(&self, color_name: &str) -> Rgba {
        if let Some(parsed) = parse_color_token(color_name) {
            return rgba8_to_gpui(parsed);
        }
        match color_name.trim().to_ascii_lowercase().as_str() {
            "indigo" => rgba8_to_gpui(Rgba8::rgb(0x63, 0x66, 0xF1)),
            "emerald" => rgba8_to_gpui(Rgba8::rgb(0x10, 0xB9, 0x81)),
            "amber" => rgba8_to_gpui(Rgba8::rgb(0xF5, 0x9E, 0x0B)),
            "violet" => self.private_accent,
            "rose" => rgba8_to_gpui(Rgba8::rgb(0xF4, 0x3F, 0x5E)),
            "sky" => rgba8_to_gpui(Rgba8::rgb(0x0E, 0xA5, 0xE9)),
            "cyan" => rgba8_to_gpui(Rgba8::rgb(0x06, 0xB6, 0xD4)),
            "orange" => rgba8_to_gpui(Rgba8::rgb(0xF9, 0x73, 0x16)),
            _ => self.accent,
        }
    }

    /// Recomputes GPUI `Rgba` fields from `self.shell`.
    fn sync_gpui_colors(&mut self) {
        self.bg = rgba8_to_gpui(self.shell.bg);
        self.surface = rgba8_to_gpui(self.shell.surface);
        self.input = rgba8_to_gpui(self.shell.input);
        self.elevated = rgba8_to_gpui(self.shell.elevated);
        self.hover = rgba8_to_gpui(self.shell.hover);
        self.text = rgba8_to_gpui(self.shell.text);
        self.text_secondary = rgba8_to_gpui(self.shell.text_secondary);
        self.text_muted = rgba8_to_gpui(self.shell.text_muted);
        self.border = rgba8_to_gpui(self.shell.border);
        self.border_strong = rgba8_to_gpui(self.shell.border_strong);
        self.accent = rgba8_to_gpui(self.shell.accent);
        self.accent_hover = rgba8_to_gpui(self.shell.accent_hover);
        self.accent_fg = rgba8_to_gpui(self.shell.accent_fg);
        self.danger_fg = rgba8_to_gpui(self.shell.danger_fg);
        self.warning_fg = rgba8_to_gpui(self.shell.warning_fg);
        self.success_fg = rgba8_to_gpui(self.shell.success_fg);
        self.info_fg = rgba8_to_gpui(self.shell.info_fg);
        self.private_accent = rgba8_to_gpui(self.shell.private_accent);
    }
}

/// Declarative theme resolver with Studio OKLCH support and `mod.json` crash/safe-mode guards.
#[derive(Debug, Clone, Default)]
pub struct GpuiThemeEngine {
    pub safe_mode: bool,
    pub backdrop: NativeBackdropKind,
}

impl GpuiThemeEngine {
    /// Creates a new declarative [`GpuiThemeEngine`].
    pub fn new(safe_mode: bool) -> Self {
        let backdrop = if cfg!(target_os = "windows") {
            NativeBackdropKind::WindowsMica
        } else if cfg!(target_os = "macos") {
            NativeBackdropKind::MacLiquidGlass
        } else {
            NativeBackdropKind::TonalSurface
        };
        Self {
            safe_mode,
            backdrop,
        }
    }

    /// Resolves a complete [`ResolvedGpuiTheme`] from preset, modifiers, Studio OKLCH palette,
    /// and declarative `mod.json` ([`AetherModManifest`]) overrides.
    pub fn resolve(
        &self,
        theme_id: GpuiThemeId,
        high_contrast: bool,
        eco_reduced_motion: bool,
        studio_palette: Option<&StudioPaletteConfig>,
        mods: &[AetherModManifest],
    ) -> ResolvedGpuiTheme {
        let (preset, private_override) = theme_id.to_shell_preset();
        let modifiers = ThemeModifiers::new(private_override, high_contrast, eco_reduced_motion);
        let mut shell = ShellThemeTokens::resolve(preset, modifiers);
        let mut layout = GpuiLayoutTokens {
            border_width: shell.border_width_px,
            ..GpuiLayoutTokens::default()
        };

        if let Some(studio) = studio_palette {
            layout.micro_grain = studio.micro_grain;
            if studio.custom_oklch && !matches!(theme_id, GpuiThemeId::Private) {
                apply_studio_oklch(&mut shell, studio);
            }
        }

        let mut applied_mod_ids = Vec::new();
        let mut skipped_mod_ids = Vec::new();

        for mod_manifest in mods {
            if !mod_manifest.enabled
                || mod_manifest.crash_count >= 2
                || (self.safe_mode && mod_manifest.safe_mode_disabled)
            {
                skipped_mod_ids.push(mod_manifest.id.clone());
                continue;
            }
            apply_mod_tokens(&mut shell, &mut layout, mod_manifest);
            applied_mod_ids.push(mod_manifest.id.clone());
        }

        if high_contrast {
            ensure_contrast_pair(&mut shell.text, shell.bg, 7.0);
        }

        shell.dwm_bg_colorref = shell.bg.to_colorref();

        let mut resolved = ResolvedGpuiTheme {
            theme_id,
            shell,
            bg: Rgba::default(),
            surface: Rgba::default(),
            input: Rgba::default(),
            elevated: Rgba::default(),
            hover: Rgba::default(),
            text: Rgba::default(),
            text_secondary: Rgba::default(),
            text_muted: Rgba::default(),
            border: Rgba::default(),
            border_strong: Rgba::default(),
            accent: Rgba::default(),
            accent_hover: Rgba::default(),
            accent_fg: Rgba::default(),
            danger_fg: Rgba::default(),
            warning_fg: Rgba::default(),
            success_fg: Rgba::default(),
            info_fg: Rgba::default(),
            private_accent: Rgba::default(),
            layout,
            backdrop: self.backdrop,
            applied_mod_ids,
            skipped_mod_ids,
        };
        resolved.sync_gpui_colors();
        resolved
    }
}

/// Converts an 8-bit [`Rgba8`] token into a normalized [`gpui::Rgba`].
#[inline]
pub fn rgba8_to_gpui(c: Rgba8) -> Rgba {
    Rgba {
        r: f32::from(c.r) / 255.0,
        g: f32::from(c.g) / 255.0,
        b: f32::from(c.b) / 255.0,
        a: f32::from(c.a) / 255.0,
    }
}

/// Converts OKLCH `(l in 0..=1, c in 0..=0.4, h_deg in 0..=360)` to gamut-clamped [`Rgba8`].
pub fn oklch_to_rgba8(l: f32, c: f32, h_deg: f32) -> Rgba8 {
    let l = l.clamp(0.0, 1.0) as f64;
    let c = c.clamp(0.0, 0.45) as f64;
    let h_rad = (h_deg.rem_euclid(360.0) as f64).to_radians();
    let a_ok = c * h_rad.cos();
    let b_ok = c * h_rad.sin();

    let l_ = l + 0.396_337_777_4 * a_ok + 0.215_803_757_3 * b_ok;
    let m_ = l - 0.105_561_345_8 * a_ok - 0.063_854_172_8 * b_ok;
    let s_ = l - 0.089_484_177_5 * a_ok - 1.291_485_548_0 * b_ok;

    let l_cubed = l_ * l_ * l_;
    let m_cubed = m_ * m_ * m_;
    let s_cubed = s_ * s_ * s_;

    let r_lin = 4.076_741_662_1 * l_cubed - 3.307_711_591_3 * m_cubed + 0.230_969_929_2 * s_cubed;
    let g_lin = -1.268_438_004_6 * l_cubed + 2.609_757_401_1 * m_cubed - 0.341_319_396_5 * s_cubed;
    let b_lin = -0.004_196_086_3 * l_cubed - 0.703_418_614_7 * m_cubed + 1.707_614_701_0 * s_cubed;

    Rgba8::rgb(
        linear_to_srgb_u8(r_lin),
        linear_to_srgb_u8(g_lin),
        linear_to_srgb_u8(b_lin),
    )
}

#[inline]
fn linear_to_srgb_u8(v: f64) -> u8 {
    let clamped = v.clamp(0.0, 1.0);
    let srgb = if clamped <= 0.003_130_8 {
        12.92 * clamped
    } else {
        1.055 * clamped.powf(1.0 / 2.4) - 0.055
    };
    (srgb * 255.0).round().clamp(0.0, 255.0) as u8
}

fn apply_studio_oklch(tokens: &mut ShellThemeTokens, studio: &StudioPaletteConfig) {
    let min_ratio = if studio.wcag_level.eq_ignore_ascii_case("AAA") {
        7.0
    } else {
        4.5
    };

    let accent = oklch_to_rgba8(studio.luminance, studio.chroma, studio.hue);
    let hover_l = if tokens.is_dark {
        (studio.luminance + 0.08).min(0.92)
    } else {
        (studio.luminance - 0.08).max(0.12)
    };
    let accent_hover = oklch_to_rgba8(hover_l, studio.chroma, studio.hue);

    tokens.accent = accent;
    tokens.accent_hover = accent_hover;
    ensure_accent_contrast(tokens, min_ratio);
}

fn pick_contrasting_fg(bg: Rgba8, min_ratio: f64) -> Rgba8 {
    let white = Rgba8::rgb(0xFF, 0xFF, 0xFF);
    let dark = Rgba8::rgb(0x0F, 0x17, 0x2A);
    let black = Rgba8::rgb(0x00, 0x00, 0x00);

    let white_ratio = wcag_contrast_ratio(white, bg);
    let dark_ratio = wcag_contrast_ratio(dark, bg);

    if white_ratio >= min_ratio && white_ratio >= dark_ratio {
        return white;
    }
    if dark_ratio >= min_ratio {
        return dark;
    }

    // Escalate to pure black when dark slate (#0F172A) falls short of requested AA/AAA ratio.
    let black_ratio = wcag_contrast_ratio(black, bg);
    if white_ratio >= black_ratio {
        white
    } else {
        black
    }
}

fn ensure_accent_contrast(tokens: &mut ShellThemeTokens, min_ratio: f64) {
    let mut fg = pick_contrasting_fg(tokens.accent, min_ratio);
    if wcag_contrast_ratio(fg, tokens.accent) >= min_ratio {
        tokens.accent_fg = fg;
        return;
    }

    // Adjust accent lightness minimally if neither pure white nor pure black meets `min_ratio` (e.g. AAA).
    let darken = wcag_contrast_ratio(Rgba8::rgb(0xFF, 0xFF, 0xFF), tokens.accent)
        >= wcag_contrast_ratio(Rgba8::rgb(0x00, 0x00, 0x00), tokens.accent);
    let mut candidate = tokens.accent;
    for _ in 0..24 {
        let step = |ch: u8| -> u8 {
            if darken {
                ch.saturating_sub(10)
            } else {
                ch.saturating_add(10)
            }
        };
        candidate = Rgba8::rgb(step(candidate.r), step(candidate.g), step(candidate.b));
        fg = pick_contrasting_fg(candidate, min_ratio);
        if wcag_contrast_ratio(fg, candidate) >= min_ratio {
            tokens.accent = candidate;
            tokens.accent_fg = fg;
            return;
        }
    }
    tokens.accent_fg = fg;
}

fn ensure_contrast_pair(fg: &mut Rgba8, bg: Rgba8, min_ratio: f64) {
    if wcag_contrast_ratio(*fg, bg) >= min_ratio {
        return;
    }
    let white = Rgba8::rgb(0xFF, 0xFF, 0xFF);
    let black = Rgba8::rgb(0x00, 0x00, 0x00);
    *fg = if wcag_contrast_ratio(white, bg) >= wcag_contrast_ratio(black, bg) {
        white
    } else {
        black
    };
}

fn apply_mod_tokens(
    shell: &mut ShellThemeTokens,
    layout: &mut GpuiLayoutTokens,
    mod_manifest: &AetherModManifest,
) {
    for (raw_key, raw_value) in &mod_manifest.tokens {
        let normalized = raw_key.trim().to_ascii_lowercase().replace('_', "-");
        let key = normalized.strip_prefix("--mod-").unwrap_or(&normalized);
        let val = raw_value.trim();

        match key {
            "bg" => {
                if let Some(c) = parse_color_token(val) {
                    shell.bg = c;
                }
            }
            "surface" => {
                if let Some(c) = parse_color_token(val) {
                    shell.surface = c;
                }
            }
            "surface-tint" | "surfacetint" => {
                if let Some(c) = parse_color_token(val) {
                    if c.a > 0 {
                        let alpha = if c.a == 255 {
                            0.12_f32
                        } else {
                            f32::from(c.a) / 255.0
                        };
                        shell.surface = blend_surface_tint(shell.surface, c, alpha);
                    }
                }
            }
            "input" => {
                if let Some(c) = parse_color_token(val) {
                    shell.input = c;
                }
            }
            "elevated" => {
                if let Some(c) = parse_color_token(val) {
                    shell.elevated = c;
                }
            }
            "hover" => {
                if let Some(c) = parse_color_token(val) {
                    shell.hover = c;
                }
            }
            "text" => {
                if let Some(c) = parse_color_token(val) {
                    shell.text = c;
                }
            }
            "text-secondary" | "textsecondary" => {
                if let Some(c) = parse_color_token(val) {
                    shell.text_secondary = c;
                }
            }
            "text-muted" | "textmuted" => {
                if let Some(c) = parse_color_token(val) {
                    shell.text_muted = c;
                }
            }
            "border" => {
                if let Some(c) = parse_color_token(val) {
                    shell.border = c;
                }
            }
            "border-strong" | "borderstrong" => {
                if let Some(c) = parse_color_token(val) {
                    shell.border_strong = c;
                }
            }
            "accent" => {
                if let Some(c) = parse_color_token(val) {
                    shell.accent = c;
                    shell.accent_fg = pick_contrasting_fg(c, 4.5);
                }
            }
            "accent-hover" | "accenthover" => {
                if let Some(c) = parse_color_token(val) {
                    shell.accent_hover = c;
                }
            }
            "accent-fg" | "accentfg" => {
                if let Some(c) = parse_color_token(val) {
                    shell.accent_fg = c;
                }
            }
            "danger-fg" | "dangerfg" => {
                if let Some(c) = parse_color_token(val) {
                    shell.danger_fg = c;
                }
            }
            "warning-fg" | "warningfg" => {
                if let Some(c) = parse_color_token(val) {
                    shell.warning_fg = c;
                }
            }
            "success-fg" | "successfg" => {
                if let Some(c) = parse_color_token(val) {
                    shell.success_fg = c;
                }
            }
            "info-fg" | "infofg" => {
                if let Some(c) = parse_color_token(val) {
                    shell.info_fg = c;
                }
            }
            "radius" => {
                if let Some(v) = parse_px_f32(val, 0.0, 32.0) {
                    layout.radius_md = v;
                    layout.radius_sm = (v * 0.75).clamp(0.0, 24.0);
                    layout.radius_lg = (v * 1.5).clamp(0.0, 40.0);
                }
            }
            "radius-scale" | "radiusscale" => {
                if let Ok(scale) = val.parse::<f32>()
                    && scale.is_finite()
                {
                    let clamped = scale.clamp(0.5, 2.0);
                    layout.radius_sm = (layout.radius_sm * clamped).clamp(0.0, 24.0);
                    layout.radius_md = (layout.radius_md * clamped).clamp(0.0, 32.0);
                    layout.radius_lg = (layout.radius_lg * clamped).clamp(0.0, 40.0);
                }
            }
            "radius-sm" | "radiussm" => {
                if let Some(v) = parse_px_f32(val, 0.0, 24.0) {
                    layout.radius_sm = v;
                }
            }
            "radius-md" | "radiusmd" => {
                if let Some(v) = parse_px_f32(val, 0.0, 32.0) {
                    layout.radius_md = v;
                }
            }
            "radius-lg" | "radiuslg" => {
                if let Some(v) = parse_px_f32(val, 0.0, 40.0) {
                    layout.radius_lg = v;
                }
            }
            "tab-height" | "tabheight" => {
                if let Some(v) = parse_px_f32(val, 24.0, 52.0) {
                    layout.tab_height = v;
                }
            }
            "sidebar-width" | "sidebarwidth" => {
                if let Some(v) = parse_px_f32(val, 180.0, VERTICAL_RAIL_MAX_WIDTH) {
                    layout.sidebar_width = v;
                }
            }
            "border-width" | "borderwidth" => {
                if let Some(v) = parse_px_f32(val, 0.0, 4.0) {
                    layout.border_width = v;
                    shell.border_width_px = v;
                }
            }
            "chrome-density" | "chromedensity" => match val.to_ascii_lowercase().as_str() {
                "compact" => layout.tab_height = 28.0,
                "comfortable" => layout.tab_height = 34.0,
                "cozy" => layout.tab_height = 40.0,
                _ => {}
            },
            "micro-grain" | "micrograin" => {
                if let Some(b) = parse_bool_token(val) {
                    layout.micro_grain = b;
                }
            }
            "hide-bookmarks-bar" | "hidebookmarksbar" => {
                if let Some(b) = parse_bool_token(val) {
                    layout.hide_bookmarks_bar = b;
                }
            }
            "hide-extensions-strip" | "hideextensionsstrip" => {
                if let Some(b) = parse_bool_token(val) {
                    layout.hide_extensions_strip = b;
                }
            }
            "hide-workspace-rail" | "hideworkspacerail" => {
                if let Some(b) = parse_bool_token(val) {
                    layout.hide_workspace_rail = b;
                }
            }
            _ => {}
        }
    }
}

/// Parses `#RRGGBB`, `#RRGGBBAA`, or `oklch(L C H)` into an [`Rgba8`].
pub fn parse_color_token(raw: &str) -> Option<Rgba8> {
    let trimmed = raw.trim();
    if let Some(hex) = trimmed.strip_prefix('#') {
        return match hex.len() {
            6 => {
                let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
                let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
                let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
                Some(Rgba8::rgb(r, g, b))
            }
            8 => {
                let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
                let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
                let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
                let a = u8::from_str_radix(&hex[6..8], 16).ok()?;
                Some(Rgba8::rgba(r, g, b, a))
            }
            _ => None,
        };
    }

    let lower = trimmed.to_ascii_lowercase();
    if let Some(inner) = lower
        .strip_prefix("oklch(")
        .and_then(|rest| rest.strip_suffix(')'))
    {
        let parts: Vec<&str> = inner
            .split(|c: char| c.is_whitespace() || c == ',')
            .filter(|s| !s.is_empty())
            .collect();
        if parts.len() >= 3 {
            let l = if let Some(pct) = parts[0].strip_suffix('%') {
                pct.parse::<f32>().ok()? / 100.0
            } else {
                parts[0].parse::<f32>().ok()?
            };
            let c = parts[1].parse::<f32>().ok()?;
            let h = parts[2].trim_end_matches("deg").parse::<f32>().ok()?;
            return Some(oklch_to_rgba8(l, c, h));
        }
    }

    None
}

fn parse_px_f32(raw: &str, min: f32, max: f32) -> Option<f32> {
    let cleaned = raw.trim().trim_end_matches("px").trim();
    let v = cleaned.parse::<f32>().ok()?;
    if v.is_finite() {
        Some(v.clamp(min, max))
    } else {
        None
    }
}

fn blend_surface_tint(base: Rgba8, tint: Rgba8, alpha: f32) -> Rgba8 {
    let a = alpha.clamp(0.0, 1.0);
    let inv = 1.0 - a;
    let mix = |b: u8, t: u8| -> u8 { (f32::from(b) * inv + f32::from(t) * a).round().clamp(0.0, 255.0) as u8 };
    Rgba8::rgba(
        mix(base.r, tint.r),
        mix(base.g, tint.g),
        mix(base.b, tint.b),
        base.a,
    )
}

fn parse_bool_token(raw: &str) -> Option<bool> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" => Some(true),
        "false" | "0" | "no" => Some(false),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{GpuiLayoutTokens, apply_mod_tokens};
    use aether_core::models::AetherModManifest;
    use aether_shell_native::theme::{PrivateOverride, ShellThemeTokens, ThemeModifiers, ThemePreset};

    #[test]
    fn default_layout_radii_match_design_tokens_json() {
        let layout = GpuiLayoutTokens::default();
        assert_eq!(layout.radius_sm, 6.0);
        assert_eq!(layout.radius_md, 8.0);
        assert_eq!(layout.radius_lg, 12.0);
    }

    #[test]
    fn mod_surface_tint_blends_onto_shell_surface() {
        let base = ShellThemeTokens::resolve(
            ThemePreset::Dark,
            ThemeModifiers::new(PrivateOverride::Disabled, false, false),
        );
        let mut tinted = base;
        let mut layout = GpuiLayoutTokens::default();
        let mut mod_manifest = AetherModManifest::default();
        mod_manifest
            .tokens
            .insert("--mod-surface-tint".to_string(), "#3B82F640".to_string());
        apply_mod_tokens(&mut tinted, &mut layout, &mod_manifest);
        assert_ne!(tinted.surface, base.surface);
        assert_eq!(tinted.surface.a, base.surface.a);
    }
}
