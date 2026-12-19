use super::super::default_true;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

fn default_font_scale() -> f32 {
    100.0
}

fn deserialize_font_scale<'de, D>(deserializer: D) -> Result<f32, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let Some(v) = Option::<f32>::deserialize(deserializer)? else {
        return Ok(default_font_scale());
    };
    if !v.is_finite() {
        Ok(default_font_scale())
    } else if v > 0.0 && v <= 4.0 {
        Ok((v * 100.0).round().clamp(50.0, 300.0))
    } else {
        Ok(v.clamp(50.0, 300.0))
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AetherModManifest {
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub safe_mode_disabled: bool,
    #[serde(default)]
    pub tokens: HashMap<String, String>,
    #[serde(default)]
    pub crash_count: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SiteBoostConfig {
    #[serde(default)]
    pub host: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub force_dark: bool,
    #[serde(
        default = "default_font_scale",
        deserialize_with = "deserialize_font_scale"
    )]
    pub font_scale: f32,
    #[serde(default)]
    pub sepia_tint: bool,
    #[serde(default)]
    pub grayscale: bool,
    #[serde(default)]
    pub hide_images: bool,
    #[serde(default)]
    pub reader_tint: String,
    #[serde(default)]
    pub custom_css: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub css: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hidden_selectors: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_family: Option<String>,
}

impl SiteBoostConfig {
    /// Normalizes legacy `"css"`-only payloads into `custom_css` without clobbering
    /// an explicitly supplied `customCss` field or compiled toggle snapshots.
    pub fn normalize_legacy_css(&mut self, has_explicit_custom_css: bool) {
        if self.custom_css.is_empty() && !has_explicit_custom_css {
            if let Some(ref legacy) = self.css {
                if !legacy.trim().is_empty()
                    && !self.force_dark
                    && !self.sepia_tint
                    && !self.grayscale
                    && !self.hide_images
                    && self.reader_tint.is_empty()
                {
                    self.custom_css = legacy.clone();
                }
            }
        }
    }
}

impl Default for SiteBoostConfig {
    fn default() -> Self {
        Self {
            host: String::new(),
            enabled: true,
            force_dark: false,
            font_scale: default_font_scale(),
            sepia_tint: false,
            grayscale: false,
            hide_images: false,
            reader_tint: String::new(),
            custom_css: String::new(),
            css: None,
            hidden_selectors: Vec::new(),
            font_family: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomSearchEngine {
    pub id: String,
    pub name: String,
    pub keyword: String,
    pub search_url: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SidebarApp {
    pub id: String,
    pub name: String,
    pub url: String,
    pub icon: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

pub fn default_sidebar_apps() -> Vec<SidebarApp> {
    vec![
        SidebarApp {
            id: "whatsapp".into(),
            name: "WhatsApp".into(),
            url: "https://web.whatsapp.com".into(),
            icon: "message-circle".into(),
            enabled: false,
        },
        SidebarApp {
            id: "telegram".into(),
            name: "Telegram".into(),
            url: "https://web.telegram.org".into(),
            icon: "send".into(),
            enabled: false,
        },
        SidebarApp {
            id: "discord".into(),
            name: "Discord".into(),
            url: "https://discord.com/app".into(),
            icon: "headphones".into(),
            enabled: false,
        },
        SidebarApp {
            id: "chatgpt".into(),
            name: "ChatGPT".into(),
            url: "https://chatgpt.com".into(),
            icon: "sparkles".into(),
            enabled: false,
        },
    ]
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NtpWidgetConfig {
    #[serde(default = "default_true")]
    pub show_clock: bool,
    #[serde(default = "default_true")]
    pub show_eco_stats: bool,
    #[serde(default = "default_true")]
    pub show_shield_stats: bool,
    #[serde(default = "default_true")]
    pub show_speed_dial: bool,
    #[serde(default)]
    pub show_notes: bool,
    #[serde(default)]
    pub custom_wallpaper_url: String,
}

impl Default for NtpWidgetConfig {
    fn default() -> Self {
        Self {
            show_clock: true,
            show_eco_stats: true,
            show_shield_stats: true,
            show_speed_dial: true,
            show_notes: false,
            custom_wallpaper_url: String::new(),
        }
    }
}
