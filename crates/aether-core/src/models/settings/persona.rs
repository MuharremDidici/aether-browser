use serde::{Deserialize, Serialize};

fn default_wcag_level() -> String {
    "AA".into()
}

fn default_grain_intensity() -> u8 {
    35
}

fn deserialize_grain_intensity<'de, D>(deserializer: D) -> Result<u8, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let raw = u64::deserialize(deserializer)?;
    Ok(raw.min(100) as u8)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum PersonaPreset {
    #[default]
    #[serde(rename = "minimal")]
    Minimal,
    #[serde(rename = "spatial")]
    Spatial,
    #[serde(rename = "privacy")]
    Privacy,
    #[serde(rename = "gamer", alias = "performance")]
    Gamer,
    #[serde(rename = "ai-studio", alias = "research")]
    AiStudio,
    #[serde(rename = "custom")]
    Custom,
}

impl PersonaPreset {
    pub fn from_str_name(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "spatial" | "productivity" => Self::Spatial,
            "privacy" | "freedom" => Self::Privacy,
            "gamer" | "gaming" | "performance" => Self::Gamer,
            "ai-studio" | "research" | "studio" | "ai" => Self::AiStudio,
            "custom" => Self::Custom,
            _ => Self::Minimal,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Minimal => "minimal",
            Self::Spatial => "spatial",
            Self::Privacy => "privacy",
            Self::Gamer => "gamer",
            Self::AiStudio => "ai-studio",
            Self::Custom => "custom",
        }
    }

    /// Applies the Shield defaults implied by this persona (for example, `privacy` enables
    /// aggressive Shield defaults including strict origin isolation and strict tracking prevention).
    pub fn apply_to_shield(self, shield: &mut crate::models::ShieldConfig) {
        FeatureCapabilities::for_persona(self).apply_shield_defaults(shield);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AiPosture {
    #[default]
    Pure,
    Assist,
    Pilot,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct FeatureCapabilities {
    pub persona: PersonaPreset,
    pub chrome_style: String,
    pub spaces_enabled: bool,
    pub space_router_enabled: bool,
    pub essentials_and_today_enabled: bool,
    pub glance_enabled: bool,
    pub split_max_panes: u8,
    pub nested_and_live_folders_enabled: bool,
    pub tunnel_ui_enabled: bool,
    pub aggressive_shield_default: bool,
    pub eco_hud_enabled: bool,
    pub game_detection_enabled: bool,
    pub work_canvas_enabled: bool,
    pub biometric_space_lock_enabled: bool,
    pub ai_posture: AiPosture,
}

impl Default for FeatureCapabilities {
    fn default() -> Self {
        Self::for_persona(PersonaPreset::Minimal)
    }
}

impl FeatureCapabilities {
    pub fn for_preset(preset: &str) -> Self {
        Self::for_persona(PersonaPreset::from_str_name(preset))
    }

    pub fn for_persona(persona: PersonaPreset) -> Self {
        match persona {
            PersonaPreset::Minimal => Self {
                persona,
                chrome_style: "island".into(),
                spaces_enabled: false,
                space_router_enabled: false,
                essentials_and_today_enabled: false,
                glance_enabled: false,
                split_max_panes: 2,
                nested_and_live_folders_enabled: false,
                tunnel_ui_enabled: false,
                aggressive_shield_default: false,
                eco_hud_enabled: false,
                game_detection_enabled: false,
                work_canvas_enabled: false,
                biometric_space_lock_enabled: false,
                ai_posture: AiPosture::Pure,
            },
            PersonaPreset::Spatial => Self {
                persona,
                chrome_style: "spatial".into(),
                spaces_enabled: true,
                space_router_enabled: true,
                essentials_and_today_enabled: true,
                glance_enabled: true,
                split_max_panes: 4,
                nested_and_live_folders_enabled: true,
                tunnel_ui_enabled: false,
                aggressive_shield_default: false,
                eco_hud_enabled: false,
                game_detection_enabled: false,
                work_canvas_enabled: false,
                biometric_space_lock_enabled: true,
                ai_posture: AiPosture::Assist,
            },
            PersonaPreset::Privacy => Self {
                persona,
                chrome_style: "island".into(),
                spaces_enabled: true,
                space_router_enabled: false,
                essentials_and_today_enabled: false,
                glance_enabled: true,
                split_max_panes: 2,
                nested_and_live_folders_enabled: false,
                tunnel_ui_enabled: true,
                aggressive_shield_default: true,
                eco_hud_enabled: false,
                game_detection_enabled: false,
                work_canvas_enabled: false,
                biometric_space_lock_enabled: true,
                ai_posture: AiPosture::Pure,
            },
            PersonaPreset::Gamer => Self {
                persona,
                chrome_style: "island".into(),
                spaces_enabled: true,
                space_router_enabled: false,
                essentials_and_today_enabled: false,
                glance_enabled: false,
                split_max_panes: 2,
                nested_and_live_folders_enabled: false,
                tunnel_ui_enabled: false,
                aggressive_shield_default: false,
                eco_hud_enabled: true,
                game_detection_enabled: true,
                work_canvas_enabled: false,
                biometric_space_lock_enabled: false,
                ai_posture: AiPosture::Pure,
            },
            PersonaPreset::AiStudio => Self {
                persona,
                chrome_style: "spatial".into(),
                spaces_enabled: true,
                space_router_enabled: true,
                essentials_and_today_enabled: true,
                glance_enabled: true,
                split_max_panes: 4,
                nested_and_live_folders_enabled: true,
                tunnel_ui_enabled: false,
                aggressive_shield_default: false,
                eco_hud_enabled: false,
                game_detection_enabled: false,
                work_canvas_enabled: true,
                biometric_space_lock_enabled: true,
                ai_posture: AiPosture::Pilot,
            },
            PersonaPreset::Custom => Self {
                persona,
                chrome_style: "spatial".into(),
                spaces_enabled: true,
                space_router_enabled: true,
                essentials_and_today_enabled: true,
                glance_enabled: true,
                split_max_panes: 4,
                nested_and_live_folders_enabled: true,
                tunnel_ui_enabled: true,
                aggressive_shield_default: false,
                eco_hud_enabled: true,
                game_detection_enabled: false,
                work_canvas_enabled: true,
                biometric_space_lock_enabled: true,
                ai_posture: AiPosture::Assist,
            },
        }
    }

    /// Returns the default `ShieldConfig` for this persona capability profile.
    /// When `aggressive_shield_default` is `true` (e.g. `privacy`), enables aggressive Shield
    /// defaults including strict origin isolation and strict tracking prevention.
    pub fn default_shield_config(&self) -> crate::models::ShieldConfig {
        let mut cfg = crate::models::ShieldConfig::default();
        self.apply_shield_defaults(&mut cfg);
        cfg
    }

    /// Applies aggressive Shield defaults onto `shield` when `aggressive_shield_default` is
    /// `true`, leaving existing user lists, overrides, and DoH settings intact.
    pub fn apply_shield_defaults(&self, shield: &mut crate::models::ShieldConfig) {
        if self.aggressive_shield_default {
            shield.apply_aggressive_defaults();
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct StudioPaletteConfig {
    pub custom_oklch: bool,
    pub hue: f32,
    pub chroma: f32,
    pub luminance: f32,
    pub micro_grain: bool,
    #[serde(
        default = "default_grain_intensity",
        deserialize_with = "deserialize_grain_intensity"
    )]
    pub grain_intensity: u8,
    #[serde(default = "default_wcag_level")]
    pub wcag_level: String,
}

impl Default for StudioPaletteConfig {
    fn default() -> Self {
        Self {
            custom_oklch: false,
            hue: 260.0,
            chroma: 0.14,
            luminance: 0.58,
            micro_grain: false,
            grain_intensity: default_grain_intensity(),
            wcag_level: default_wcag_level(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn privacy_persona_applies_aggressive_shield_defaults() {
        let privacy_caps = FeatureCapabilities::for_persona(PersonaPreset::Privacy);
        assert!(privacy_caps.aggressive_shield_default);
        let privacy_shield = privacy_caps.default_shield_config();
        assert!(privacy_shield.strict_origin_isolation);
        assert!(privacy_shield.strict_tracking_prevention);
        assert!(privacy_shield.https_only);
        assert!(privacy_shield.block_third_party_cookies);

        let minimal_caps = FeatureCapabilities::for_persona(PersonaPreset::Minimal);
        assert!(!minimal_caps.aggressive_shield_default);
        let minimal_shield = minimal_caps.default_shield_config();
        assert!(!minimal_shield.strict_origin_isolation);
        assert!(!minimal_shield.strict_tracking_prevention);

        let mut existing = crate::models::ShieldConfig {
            custom_whitelist: vec!["safe.example".into()],
            strict_origin_isolation: false,
            strict_tracking_prevention: false,
            ..crate::models::ShieldConfig::default()
        };
        PersonaPreset::Minimal.apply_to_shield(&mut existing);
        assert!(!existing.strict_origin_isolation);
        PersonaPreset::Privacy.apply_to_shield(&mut existing);
        assert!(existing.strict_origin_isolation);
        assert!(existing.strict_tracking_prevention);
        assert_eq!(existing.custom_whitelist, vec!["safe.example".to_string()]);
    }
}
