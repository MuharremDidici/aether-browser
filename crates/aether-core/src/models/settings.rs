use serde::{Deserialize, Serialize};
use std::collections::HashMap;

use super::{
    default_true, EcoPolicy, ResourceLimiterConfig, ShieldConfig, TunnelConfig,
    INTERNAL_NEW_TAB_URL,
};

fn default_new_tab_page() -> String {
    "aether".into()
}

/// All 15 supported Aether Browser UI locales (`en`, `tr`, `de`, `fr`, `es`,
/// RTL `ar`, `he`, `fa`, CJK `ja`, `zh-CN`, `zh-TW`, `ko`, and Slavic `ru`, `uk`, `pl`).
pub const SUPPORTED_LOCALES: &[&str] = &[
    "en", "tr", "de", "fr", "es", "ar", "he", "fa", "ja", "zh-CN", "zh-TW", "ko", "ru", "uk", "pl",
];

/// Returns `true` when the locale code represents a Right-to-Left script (`ar`, `he`, `fa`).
pub fn is_rtl_locale(locale: &str) -> bool {
    let primary = locale
        .trim()
        .split(['-', '_'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    matches!(primary.as_str(), "ar" | "he" | "fa" | "iw")
}

/// Normalizes a BCP-47 locale tag (e.g. `"zh-Hans-CN"`, `"ar-SA"`, `"iw"`, `"en_US"`)
/// to one of the 15 canonical entries in [`SUPPORTED_LOCALES`], defaulting to `"en"`.
pub fn normalize_locale(raw: &str) -> &'static str {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return "en";
    }
    let normalized = trimmed.replace('_', "-").to_ascii_lowercase();
    if normalized == "zh-tw"
        || normalized == "zh-hk"
        || normalized == "zh-mo"
        || normalized.starts_with("zh-hant")
    {
        return "zh-TW";
    }
    if normalized == "zh"
        || normalized == "zh-cn"
        || normalized == "zh-sg"
        || normalized.starts_with("zh-hans")
    {
        return "zh-CN";
    }
    let primary = normalized.split('-').next().unwrap_or("");
    match primary {
        "tr" => "tr",
        "de" => "de",
        "fr" => "fr",
        "es" => "es",
        "ar" => "ar",
        "he" | "iw" => "he",
        "fa" => "fa",
        "ja" => "ja",
        "ko" => "ko",
        "ru" => "ru",
        "uk" => "uk",
        "pl" => "pl",
        _ => "en",
    }
}

/// Maps a Windows Win32 `LANGID` primary language identifier (`lang_id & 0x03FF`)
/// to the legacy 5-locale set (`"tr"`, `"de"`, `"fr"`, `"es"`, or `"en"`).
pub fn map_win32_lang_id_to_locale(lang_id: u16) -> &'static str {
    match lang_id & 0x03FF {
        0x1F => "tr",
        0x07 => "de",
        0x0C => "fr",
        0x0A => "es",
        _ => "en",
    }
}

/// Maps a Windows Win32 `LANGID` (primary + sublanguage) to all 15 supported
/// Aether Browser v4+ locales (`en`, `tr`, `de`, `fr`, `es`, `ar`, `he`, `fa`, `ja`,
/// `zh-CN`, `zh-TW`, `ko`, `ru`, `uk`, `pl`).
pub fn map_win32_lang_id_to_supported_locale(lang_id: u16) -> &'static str {
    let primary = lang_id & 0x03FF;
    let sub = (lang_id >> 10) & 0x3F;
    match primary {
        0x1F => "tr",
        0x07 => "de",
        0x0C => "fr",
        0x0A => "es",
        0x01 => "ar",
        0x0D => "he",
        0x29 => "fa",
        0x11 => "ja",
        0x04 => match sub {
            0x01 | 0x03 | 0x05 => "zh-TW",
            _ => "zh-CN",
        },
        0x12 => "ko",
        0x19 => "ru",
        0x22 => "uk",
        0x15 => "pl",
        _ => "en",
    }
}

/// Detects the current OS user UI language for initial browser defaults.
///
/// On Windows, queries `GetUserDefaultUILanguage`; on non-Windows platforms returns `"en"`.
pub fn detect_os_language() -> String {
    #[cfg(windows)]
    {
        // SAFETY: `GetUserDefaultUILanguage` takes no pointers and returns the user UI LANGID.
        let lang_id = unsafe { windows::Win32::Globalization::GetUserDefaultUILanguage() };
        map_win32_lang_id_to_locale(lang_id).to_string()
    }
    #[cfg(not(windows))]
    {
        "en".to_string()
    }
}

fn default_language() -> String {
    detect_os_language()
}

fn default_user_agent_preset() -> String {
    "default".into()
}

fn default_ai_provider() -> String {
    "ollama".into()
}

fn default_ai_endpoint() -> String {
    "http://127.0.0.1:11434".into()
}

fn default_ai_model() -> String {
    "llama3.2".into()
}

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

fn default_accent_id() -> String {
    "indigo".into()
}

fn default_theme_schedule_light_start() -> String {
    "07:00".into()
}

fn default_theme_schedule_dark_start() -> String {
    "20:00".into()
}

fn default_theme_schedule_light_theme() -> String {
    "light".into()
}

fn default_theme_schedule_dark_theme() -> String {
    "dark".into()
}

fn default_vault_auto_lock_minutes() -> u32 {
    15
}

fn default_chrome_style() -> String {
    "island".into()
}

fn default_tab_strip_scope() -> String {
    "workspace".into()
}

fn default_today_auto_archive_hours() -> u32 {
    24
}

fn default_wcag_level() -> String {
    "AA".into()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PersonaPreset {
    #[default]
    Minimal,
    Spatial,
    Privacy,
    Performance,
    Research,
}

impl PersonaPreset {
    pub fn from_str_name(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "spatial" | "productivity" => Self::Spatial,
            "privacy" | "freedom" => Self::Privacy,
            "performance" | "gamer" | "gaming" => Self::Performance,
            "research" | "studio" | "ai" => Self::Research,
            _ => Self::Minimal,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Minimal => "minimal",
            Self::Spatial => "spatial",
            Self::Privacy => "privacy",
            Self::Performance => "performance",
            Self::Research => "research",
        }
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
            PersonaPreset::Performance => Self {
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
            PersonaPreset::Research => Self {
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
            wcag_level: default_wcag_level(),
        }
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

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct BrowserSettings {
    pub theme: String,
    #[serde(default = "default_accent_id")]
    pub accent_id: String,
    #[serde(default)]
    pub custom_accent_hex: String,
    pub tab_layout: String,
    #[serde(default = "default_chrome_style")]
    pub chrome_style: String,
    #[serde(default = "default_true")]
    pub framed_canvas: bool,
    pub default_search_engine_id: String,
    pub homepage_url: String,
    #[serde(default = "default_new_tab_page")]
    pub new_tab_page: String,
    pub restore_session_on_startup: bool,
    pub show_bookmarks_bar: bool,
    #[serde(default)]
    pub compact_mode: bool,
    pub default_zoom_factor: f64,
    pub download_directory: String,
    #[serde(default)]
    pub ask_where_to_save: bool,
    #[serde(default = "default_language")]
    pub language: String,
    #[serde(default)]
    pub custom_search_engines: Vec<CustomSearchEngine>,
    #[serde(default = "default_user_agent_preset")]
    pub user_agent_preset: String,
    pub eco: EcoPolicy,
    pub shield: ShieldConfig,
    #[serde(default)]
    pub tunnel: TunnelConfig,
    #[serde(default)]
    pub mouse_gestures_enabled: bool,
    #[serde(default = "default_true")]
    pub auto_tab_islands: bool,
    #[serde(default = "default_ai_provider")]
    pub ai_provider: String,
    #[serde(default = "default_ai_endpoint")]
    pub ai_endpoint: String,
    #[serde(default = "default_ai_model")]
    pub ai_model: String,
    #[serde(default)]
    pub ai_api_key: String,
    #[serde(default)]
    pub ai_api_key_configured: bool,
    #[serde(default = "default_sidebar_apps")]
    pub sidebar_apps: Vec<SidebarApp>,
    #[serde(default)]
    pub ntp_widgets: NtpWidgetConfig,
    #[serde(default)]
    pub resource_limiter: ResourceLimiterConfig,
    #[serde(default = "default_true")]
    pub auto_check_updates: bool,
    #[serde(default)]
    pub high_contrast: bool,
    #[serde(default)]
    pub theme_schedule_enabled: bool,
    #[serde(default = "default_theme_schedule_light_start")]
    pub theme_schedule_light_start: String,
    #[serde(default = "default_theme_schedule_dark_start")]
    pub theme_schedule_dark_start: String,
    #[serde(default = "default_theme_schedule_light_theme")]
    pub theme_schedule_light_theme: String,
    #[serde(default = "default_theme_schedule_dark_theme")]
    pub theme_schedule_dark_theme: String,
    #[serde(default = "default_true")]
    pub strict_update_signature: bool,
    #[serde(default = "default_vault_auto_lock_minutes")]
    pub vault_auto_lock_minutes: u32,
    #[serde(default)]
    pub shortcut_overrides: HashMap<String, String>,
    #[serde(default)]
    pub onboarding_completed: bool,
    #[serde(default)]
    pub mica_backdrop: bool,
    #[serde(default = "default_true")]
    pub extensions_enabled: bool,
    #[serde(default)]
    pub persona_preset: PersonaPreset,
    #[serde(default)]
    pub ai_posture: AiPosture,
    #[serde(default)]
    pub studio_palette: StudioPaletteConfig,
    #[serde(default = "default_tab_strip_scope")]
    pub tab_strip_scope: String,
    #[serde(default = "default_true")]
    pub unified_group_by_space: bool,
    #[serde(default)]
    pub sidebar_auto_hide: bool,
    #[serde(default)]
    pub compact_top_bar_auto_hide: bool,
    #[serde(default = "default_today_auto_archive_hours")]
    pub today_auto_archive_hours: u32,
    #[serde(default = "default_true")]
    pub little_aether_enabled: bool,
    #[serde(default = "default_true")]
    pub global_launcher_enabled: bool,
    #[serde(default)]
    pub toolbar_slots: Vec<String>,
    #[serde(default)]
    pub gesture_bindings: HashMap<String, String>,
    #[serde(default)]
    pub aether_mods: Vec<AetherModManifest>,
}

impl Default for BrowserSettings {
    fn default() -> Self {
        Self {
            theme: "dark".into(),
            accent_id: default_accent_id(),
            custom_accent_hex: String::new(),
            tab_layout: "horizontal".into(),
            chrome_style: default_chrome_style(),
            framed_canvas: true,
            default_search_engine_id: "duckduckgo".into(),
            homepage_url: INTERNAL_NEW_TAB_URL.into(),
            new_tab_page: default_new_tab_page(),
            restore_session_on_startup: true,
            show_bookmarks_bar: false,
            compact_mode: false,
            default_zoom_factor: 1.0,
            download_directory: String::new(),
            ask_where_to_save: false,
            language: default_language(),
            custom_search_engines: Vec::new(),
            user_agent_preset: default_user_agent_preset(),
            eco: EcoPolicy::default(),
            shield: ShieldConfig::default(),
            tunnel: TunnelConfig::default(),
            mouse_gestures_enabled: false,
            auto_tab_islands: true,
            ai_provider: default_ai_provider(),
            ai_endpoint: default_ai_endpoint(),
            ai_model: default_ai_model(),
            ai_api_key: String::new(),
            ai_api_key_configured: false,
            sidebar_apps: default_sidebar_apps(),
            ntp_widgets: NtpWidgetConfig::default(),
            resource_limiter: ResourceLimiterConfig::default(),
            auto_check_updates: true,
            high_contrast: false,
            theme_schedule_enabled: false,
            theme_schedule_light_start: default_theme_schedule_light_start(),
            theme_schedule_dark_start: default_theme_schedule_dark_start(),
            theme_schedule_light_theme: default_theme_schedule_light_theme(),
            theme_schedule_dark_theme: default_theme_schedule_dark_theme(),
            strict_update_signature: true,
            vault_auto_lock_minutes: default_vault_auto_lock_minutes(),
            shortcut_overrides: HashMap::new(),
            onboarding_completed: false,
            mica_backdrop: false,
            extensions_enabled: true,
            persona_preset: PersonaPreset::Minimal,
            ai_posture: AiPosture::Pure,
            studio_palette: StudioPaletteConfig::default(),
            tab_strip_scope: default_tab_strip_scope(),
            unified_group_by_space: true,
            sidebar_auto_hide: false,
            compact_top_bar_auto_hide: false,
            today_auto_archive_hours: default_today_auto_archive_hours(),
            little_aether_enabled: true,
            global_launcher_enabled: true,
            toolbar_slots: Vec::new(),
            gesture_bindings: HashMap::new(),
            aether_mods: Vec::new(),
        }
    }
}

pub(crate) fn redact_proxy_url_credentials(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() || crate::secrets::is_encrypted_secret(trimmed) {
        return String::new();
    }
    let Ok(mut parsed) = url::Url::parse(trimmed) else {
        return if trimmed.contains('@') {
            String::new()
        } else {
            trimmed.to_string()
        };
    };
    let has_user = !parsed.username().is_empty();
    let has_pass = parsed.password().is_some();
    if !has_user && !has_pass {
        return trimmed.to_string();
    }
    if has_user {
        let _ = parsed.set_username("***");
    }
    if has_pass {
        let _ = parsed.set_password(Some("***"));
    }
    parsed.into()
}

impl BrowserSettings {
    /// Zeroizes sensitive credential fields (`ai_api_key`, `tunnel.custom_proxy_url`,
    /// `shield.doh_custom_url`, `ai_endpoint`) in place.
    pub fn zeroize_secrets(&mut self) {
        use zeroize::Zeroize;
        self.ai_api_key.zeroize();
        self.ai_endpoint.zeroize();
        self.tunnel.zeroize_secrets();
        self.shield.doh_custom_url.zeroize();
    }

    /// Returns a clone safe for renderer IPC: never exposes raw AI API keys or proxy credentials over IPC.
    pub fn redacted_for_ipc(&self) -> Self {
        use zeroize::Zeroize;
        let mut out = self.clone();
        out.ai_api_key_configured = out.ai_api_key_configured || !self.ai_api_key.is_empty();
        out.ai_api_key.zeroize();
        let redacted_proxy = redact_proxy_url_credentials(&out.tunnel.custom_proxy_url);
        out.tunnel.custom_proxy_url.zeroize();
        out.tunnel.custom_proxy_url = redacted_proxy;
        out
    }
}

impl zeroize::Zeroize for BrowserSettings {
    fn zeroize(&mut self) {
        self.zeroize_secrets();
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppUpdateState {
    pub status: String,
    pub current_version: String,
    pub latest_version: Option<String>,
    pub release_name: Option<String>,
    pub release_notes: Option<String>,
    pub release_url: Option<String>,
    pub published_at: Option<String>,
    pub asset_name: Option<String>,
    pub download_url: Option<String>,
    pub sha256_url: Option<String>,
    pub asset_size: Option<u64>,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub percent: u8,
    pub sha256_verified: bool,
    pub staged_path: Option<String>,
    #[serde(default, skip_serializing)]
    pub staged_sha256: Option<String>,
    pub checked_at: Option<u64>,
    pub error: Option<String>,
}

impl AppUpdateState {
    pub fn idle(current_version: &str) -> Self {
        Self {
            status: "idle".into(),
            current_version: current_version.to_string(),
            latest_version: None,
            release_name: None,
            release_notes: None,
            release_url: None,
            published_at: None,
            asset_name: None,
            download_url: None,
            sha256_url: None,
            asset_size: None,
            downloaded_bytes: 0,
            total_bytes: 0,
            percent: 0,
            sha256_verified: false,
            staged_path: None,
            staged_sha256: None,
            checked_at: None,
            error: None,
        }
    }
}

/// Parses an `"HH:MM"` 24-hour time string into minutes since midnight (`0..1440`),
/// clamping hours to `0..=23` and minutes to `0..=59`, or returning `fallback` on invalid input.
pub fn parse_time_minutes(hhmm: &str, fallback: u16) -> u16 {
    let Some((h_str, m_str)) = hhmm.trim().split_once(':') else {
        return fallback;
    };
    let h_str = h_str.trim();
    let m_str = m_str.trim();
    if h_str.is_empty()
        || m_str.is_empty()
        || !h_str.bytes().all(|b| b.is_ascii_digit())
        || !m_str.bytes().all(|b| b.is_ascii_digit())
    {
        return fallback;
    }
    let (Ok(hours), Ok(mins)) = (h_str.parse::<u16>(), m_str.parse::<u16>()) else {
        return fallback;
    };
    hours.min(23) * 60 + mins.min(59)
}

/// Resolves the effective global theme for a specific minute of the day (`0..1440`),
/// matching frontend `resolveScheduledTheme` for both normal and overnight schedules.
pub fn resolve_scheduled_theme_at(settings: &BrowserSettings, minutes_of_day: u16) -> String {
    if !settings.theme_schedule_enabled {
        return settings.theme.clone();
    }
    let light_start = parse_time_minutes(&settings.theme_schedule_light_start, 7 * 60);
    let dark_start = parse_time_minutes(&settings.theme_schedule_dark_start, 20 * 60);

    let light_theme = if settings.theme_schedule_light_theme.trim().is_empty() {
        "light".to_string()
    } else {
        settings.theme_schedule_light_theme.clone()
    };
    let dark_theme = if settings.theme_schedule_dark_theme.trim().is_empty() {
        "dark".to_string()
    } else {
        settings.theme_schedule_dark_theme.clone()
    };

    if light_start == dark_start {
        return light_theme;
    }

    let current = minutes_of_day % (24 * 60);
    let is_daytime = if light_start < dark_start {
        current >= light_start && current < dark_start
    } else {
        current >= light_start || current < dark_start
    };

    if is_daytime {
        light_theme
    } else {
        dark_theme
    }
}

#[cfg(windows)]
fn local_minutes_of_day() -> u16 {
    #[repr(C)]
    #[derive(Default)]
    struct SystemTime {
        year: u16,
        month: u16,
        day_of_week: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
        milliseconds: u16,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetLocalTime(lpSystemTime: *mut SystemTime);
    }
    let mut st = SystemTime::default();
    // SAFETY: `st` is a valid stack-allocated `SYSTEMTIME` struct passed to Win32 `GetLocalTime`.
    unsafe { GetLocalTime(&mut st) };
    (st.hour % 24) * 60 + (st.minute % 60)
}

#[cfg(not(windows))]
fn local_minutes_of_day() -> u16 {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    ((secs % 86_400) / 60) as u16
}

/// Resolves the active global theme for `settings`, evaluating the day/night schedule
/// against the current local time when `theme_schedule_enabled` is true.
pub fn effective_global_theme(settings: &BrowserSettings) -> String {
    if !settings.theme_schedule_enabled {
        return settings.theme.clone();
    }
    resolve_scheduled_theme_at(settings, local_minutes_of_day())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::EcoMode;

    #[test]
    fn site_boost_config_supports_both_custom_css_and_css_without_duplicate_error() {
        let dual_json = r#"{
            "host": "https://news.ycombinator.com",
            "enabled": true,
            "forceDark": true,
            "fontScale": 110,
            "sepiaTint": true,
            "grayscale": true,
            "hideImages": true,
            "readerTint": "sepia",
            "customCss": "body { font-family: serif; }",
            "css": "html { filter: invert(0.92); }"
        }"#;
        let mut cfg: SiteBoostConfig = serde_json::from_str(dual_json).unwrap();
        cfg.normalize_legacy_css(true);
        assert!(cfg.force_dark);
        assert!(cfg.sepia_tint);
        assert!(cfg.grayscale);
        assert!(cfg.hide_images);
        assert_eq!(cfg.custom_css, "body { font-family: serif; }");
        assert_eq!(cfg.css.as_deref(), Some("html { filter: invert(0.92); }"));

        let legacy_json = r#"{"css": "body { color: teal; }"}"#;
        let mut legacy: SiteBoostConfig = serde_json::from_str(legacy_json).unwrap();
        legacy.normalize_legacy_css(false);
        assert_eq!(legacy.custom_css, "body { color: teal; }");
        assert_eq!(legacy.font_scale, 100.0);
        assert_eq!(SiteBoostConfig::default().font_scale, 100.0);

        let migrated_scale: SiteBoostConfig =
            serde_json::from_str(r#"{"fontScale": 1.15}"#).unwrap();
        assert_eq!(migrated_scale.font_scale, 115.0);

        let migrated_one: SiteBoostConfig = serde_json::from_str(r#"{"fontScale": 1.0}"#).unwrap();
        assert_eq!(migrated_one.font_scale, 100.0);

        let kept_pct: SiteBoostConfig = serde_json::from_str(r#"{"fontScale": 125}"#).unwrap();
        assert_eq!(kept_pct.font_scale, 125.0);
    }

    #[test]
    fn browser_settings_partial_and_legacy_json_preserves_existing_and_defaults() {
        let partial_json = r##"{
            "theme": "nord",
            "accentId": "emerald",
            "customAccentHex": "#10b981",
            "compactMode": true,
            "eco": { "mode": "ultra-eco" },
            "shield": { "enabled": false }
        }"##;
        let parsed: BrowserSettings = serde_json::from_str(partial_json).unwrap();
        assert_eq!(parsed.theme, "nord");
        assert_eq!(parsed.accent_id, "emerald");
        assert_eq!(parsed.custom_accent_hex, "#10b981");
        assert!(parsed.compact_mode);
        assert_eq!(parsed.tab_layout, "horizontal");
        assert_eq!(parsed.chrome_style, "island");
        assert!(parsed.framed_canvas);
        assert_eq!(parsed.default_search_engine_id, "duckduckgo");
        assert!(parsed.restore_session_on_startup);
        assert_eq!(parsed.eco.mode, EcoMode::UltraEco);
        assert!(!parsed.shield.enabled);
        assert!(parsed.shield.block_ads);
        assert_eq!(parsed.vault_auto_lock_minutes, 15);
        assert!(parsed.shortcut_overrides.is_empty());
        assert_eq!(parsed.tunnel.mode, "off");
        assert!(!parsed.tunnel.auto_connect_on_start);
        assert!(parsed.tunnel.dpi_split_sni);
        assert_eq!(parsed.tunnel.dpi_chunk_size, 2);
        assert!(parsed.tunnel.block_lan_in_tor);

        let minimal: BrowserSettings =
            serde_json::from_str(r#"{"showBookmarksBar": true}"#).unwrap();
        assert!(minimal.show_bookmarks_bar);
        assert_eq!(minimal.chrome_style, "island");
        assert!(minimal.framed_canvas);
        assert_eq!(minimal.theme, "dark");
        assert_eq!(minimal.accent_id, "indigo");
        assert_eq!(minimal.custom_accent_hex, "");
        assert!(!minimal.high_contrast);
        assert!(!minimal.theme_schedule_enabled);
        assert_eq!(minimal.theme_schedule_light_start, "07:00");
        assert_eq!(minimal.theme_schedule_dark_start, "20:00");
        assert_eq!(minimal.theme_schedule_light_theme, "light");
        assert_eq!(minimal.theme_schedule_dark_theme, "dark");
        assert!(minimal.strict_update_signature);
        assert_eq!(minimal.vault_auto_lock_minutes, 15);
        assert!(minimal.shortcut_overrides.is_empty());

        let scheduled_json = r#"{
            "chromeStyle": "spatial",
            "framedCanvas": false,
            "highContrast": true,
            "themeScheduleEnabled": true,
            "themeScheduleLightStart": "06:30",
            "themeScheduleDarkStart": "21:15",
            "themeScheduleLightTheme": "paper",
            "themeScheduleDarkTheme": "midnight",
            "strictUpdateSignature": false,
            "vaultAutoLockMinutes": 0,
            "shortcutOverrides": { "tab.new": "Ctrl+Shift+N" }
        }"#;
        let scheduled: BrowserSettings = serde_json::from_str(scheduled_json).unwrap();
        assert_eq!(scheduled.chrome_style, "spatial");
        assert!(!scheduled.framed_canvas);
        assert!(scheduled.high_contrast);
        assert!(scheduled.theme_schedule_enabled);
        assert_eq!(scheduled.theme_schedule_light_start, "06:30");
        assert_eq!(scheduled.theme_schedule_dark_start, "21:15");
        assert_eq!(scheduled.theme_schedule_light_theme, "paper");
        assert_eq!(scheduled.theme_schedule_dark_theme, "midnight");
        assert!(!scheduled.strict_update_signature);
        assert_eq!(scheduled.vault_auto_lock_minutes, 0);
        assert_eq!(
            scheduled
                .shortcut_overrides
                .get("tab.new")
                .map(String::as_str),
            Some("Ctrl+Shift+N")
        );
    }

    #[test]
    fn parse_time_minutes_parses_clamps_and_falls_back() {
        assert_eq!(parse_time_minutes("07:00", 999), 420);
        assert_eq!(parse_time_minutes(" 20:15 ", 999), 1215);
        assert_eq!(parse_time_minutes("0:05", 999), 5);
        assert_eq!(parse_time_minutes("25:75", 999), 23 * 60 + 59);
        assert_eq!(parse_time_minutes("24:00", 999), 23 * 60);
        assert_eq!(parse_time_minutes("", 420), 420);
        assert_eq!(parse_time_minutes("invalid", 420), 420);
        assert_eq!(parse_time_minutes("12", 420), 420);
        assert_eq!(parse_time_minutes("-1:30", 420), 420);
        assert_eq!(parse_time_minutes("+1:30", 420), 420);
    }

    #[test]
    fn resolve_scheduled_theme_handles_disabled_normal_boundary_and_overnight() {
        let mut settings = BrowserSettings {
            theme: "nord".into(),
            theme_schedule_enabled: false,
            theme_schedule_light_start: "07:00".into(),
            theme_schedule_dark_start: "20:00".into(),
            theme_schedule_light_theme: "paper".into(),
            theme_schedule_dark_theme: "midnight".into(),
            ..BrowserSettings::default()
        };

        assert_eq!(resolve_scheduled_theme_at(&settings, 12 * 60), "nord");
        assert_eq!(effective_global_theme(&settings), "nord");

        settings.theme_schedule_enabled = true;
        assert_eq!(
            resolve_scheduled_theme_at(&settings, 6 * 60 + 59),
            "midnight"
        );
        assert_eq!(resolve_scheduled_theme_at(&settings, 7 * 60), "paper");
        assert_eq!(resolve_scheduled_theme_at(&settings, 12 * 60), "paper");
        assert_eq!(resolve_scheduled_theme_at(&settings, 19 * 60 + 59), "paper");
        assert_eq!(resolve_scheduled_theme_at(&settings, 20 * 60), "midnight");
        assert_eq!(
            resolve_scheduled_theme_at(&settings, 23 * 60 + 59),
            "midnight"
        );
        assert_eq!(resolve_scheduled_theme_at(&settings, 0), "midnight");

        settings.theme_schedule_light_start = "21:00".into();
        settings.theme_schedule_dark_start = "06:00".into();
        assert_eq!(
            resolve_scheduled_theme_at(&settings, 20 * 60 + 59),
            "midnight"
        );
        assert_eq!(resolve_scheduled_theme_at(&settings, 21 * 60), "paper");
        assert_eq!(resolve_scheduled_theme_at(&settings, 23 * 60 + 59), "paper");
        assert_eq!(resolve_scheduled_theme_at(&settings, 0), "paper");
        assert_eq!(resolve_scheduled_theme_at(&settings, 5 * 60 + 59), "paper");
        assert_eq!(resolve_scheduled_theme_at(&settings, 6 * 60), "midnight");
        assert_eq!(resolve_scheduled_theme_at(&settings, 14 * 60), "midnight");

        settings.theme_schedule_light_start = "08:00".into();
        settings.theme_schedule_dark_start = "08:00".into();
        settings.theme_schedule_light_theme = "  ".into();
        settings.theme_schedule_dark_theme = "".into();
        assert_eq!(resolve_scheduled_theme_at(&settings, 10 * 60), "light");

        settings.theme_schedule_light_start = "07:00".into();
        settings.theme_schedule_dark_start = "20:00".into();
        assert_eq!(resolve_scheduled_theme_at(&settings, 22 * 60), "dark");

        let active = effective_global_theme(&settings);
        assert!(active == "light" || active == "dark");
    }

    #[test]
    fn redacted_for_ipc_strips_ai_key_and_embedded_proxy_credentials() {
        let mut settings = BrowserSettings {
            ai_api_key: "sk-live-secret".into(),
            ..Default::default()
        };
        settings.tunnel.custom_proxy_url =
            "socks5://alice:supersecret@proxy.example.com:1080".into();

        let safe = settings.redacted_for_ipc();
        assert!(safe.ai_api_key.is_empty());
        assert!(safe.ai_api_key_configured);
        assert_eq!(
            safe.tunnel.custom_proxy_url,
            "socks5://***:***@proxy.example.com:1080"
        );
        assert!(!safe.tunnel.custom_proxy_url.contains("alice"));
        assert!(!safe.tunnel.custom_proxy_url.contains("supersecret"));

        // Username-only or password-only URLs are also redacted
        settings.tunnel.custom_proxy_url = "http://secret-token@proxy.example.com:8080".into();
        let token_only = settings.redacted_for_ipc();
        assert!(!token_only.tunnel.custom_proxy_url.contains("secret-token"));
        assert!(token_only.tunnel.custom_proxy_url.contains("***@"));

        settings.tunnel.custom_proxy_url = "socks5://:onlypass@proxy.example.com:1080".into();
        let pass_only = settings.redacted_for_ipc();
        assert!(!pass_only.tunnel.custom_proxy_url.contains("onlypass"));
        assert!(pass_only.tunnel.custom_proxy_url.contains(":***@"));

        // Credential-free proxy URLs remain intact
        settings.tunnel.custom_proxy_url = "socks5://127.0.0.1:1080".into();
        assert_eq!(
            settings.redacted_for_ipc().tunnel.custom_proxy_url,
            "socks5://127.0.0.1:1080"
        );

        // Un-decrypted DPAPI blob is never leaked over IPC
        settings.tunnel.custom_proxy_url = "dpapi:v1:opaque".into();
        assert_eq!(settings.redacted_for_ipc().tunnel.custom_proxy_url, "");
    }

    #[test]
    fn win32_lang_id_mapping_and_os_locale_detection_work() {
        assert_eq!(map_win32_lang_id_to_locale(0x041F), "tr");
        assert_eq!(map_win32_lang_id_to_locale(0x0407), "de");
        assert_eq!(map_win32_lang_id_to_locale(0x040C), "fr");
        assert_eq!(map_win32_lang_id_to_locale(0x0C0A), "es");
        assert_eq!(map_win32_lang_id_to_locale(0x0409), "en");
        assert_eq!(map_win32_lang_id_to_locale(0x0411), "en");

        let detected = detect_os_language();
        assert!(matches!(
            detected.as_str(),
            "tr" | "de" | "fr" | "es" | "en"
        ));
        assert!(!BrowserSettings::default().onboarding_completed);
    }

    #[test]
    fn legacy_shell_engine_native_d2d_json_deserializes_cleanly_without_error() {
        let legacy_native_d2d_json = r#"{
            "theme": "nord",
            "micaBackdrop": true,
            "shellEngine": "native-d2d",
            "extensionsEnabled": false
        }"#;
        let parsed: BrowserSettings = serde_json::from_str(legacy_native_d2d_json)
            .expect("settings.json with legacy shellEngine=native-d2d must deserialize cleanly");
        assert_eq!(parsed.theme, "nord");
        assert!(parsed.mica_backdrop);
        assert!(!parsed.extensions_enabled);

        let reserialized = serde_json::to_string(&parsed).unwrap();
        assert!(
            !reserialized.contains("shellEngine"),
            "removed shellEngine key should not be re-emitted on save"
        );
    }

    #[test]
    fn persona_capabilities_rtl_locales_and_v4_settings_defaults() {
        let min = FeatureCapabilities::for_preset("minimal");
        assert_eq!(min.persona, PersonaPreset::Minimal);
        assert_eq!(min.ai_posture, AiPosture::Pure);
        assert!(!min.spaces_enabled);

        let spa = FeatureCapabilities::for_preset("spatial");
        assert_eq!(spa.persona, PersonaPreset::Spatial);
        assert_eq!(spa.ai_posture, AiPosture::Assist);
        assert_eq!(spa.split_max_panes, 4);
        assert!(spa.space_router_enabled);

        let priv_cap = FeatureCapabilities::for_preset("privacy");
        assert_eq!(priv_cap.ai_posture, AiPosture::Pure);
        assert!(priv_cap.tunnel_ui_enabled);
        assert!(priv_cap.aggressive_shield_default);

        let perf = FeatureCapabilities::for_preset("performance");
        assert_eq!(perf.ai_posture, AiPosture::Pure);
        assert!(perf.eco_hud_enabled);
        assert!(perf.game_detection_enabled);

        let res = FeatureCapabilities::for_preset("research");
        assert_eq!(res.ai_posture, AiPosture::Pilot);
        assert!(res.work_canvas_enabled);

        assert!(is_rtl_locale("ar"));
        assert!(is_rtl_locale("ar-SA"));
        assert!(is_rtl_locale("he"));
        assert!(is_rtl_locale("fa-IR"));
        assert!(!is_rtl_locale("en"));
        assert!(!is_rtl_locale("ja"));
        assert!(!is_rtl_locale("zh-CN"));

        assert_eq!(SUPPORTED_LOCALES.len(), 15);
        assert_eq!(normalize_locale("zh_TW"), "zh-TW");
        assert_eq!(normalize_locale("zh-Hans-CN"), "zh-CN");
        assert_eq!(normalize_locale("uk-UA"), "uk");
        assert_eq!(normalize_locale("pl"), "pl");
        assert_eq!(normalize_locale("ko-KR"), "ko");
        assert_eq!(normalize_locale("ru-RU"), "ru");

        assert_eq!(map_win32_lang_id_to_supported_locale(0x0411), "ja");
        assert_eq!(map_win32_lang_id_to_supported_locale(0x0804), "zh-CN");
        assert_eq!(map_win32_lang_id_to_supported_locale(0x0404), "zh-TW");
        assert_eq!(map_win32_lang_id_to_supported_locale(0x0401), "ar");
        assert_eq!(map_win32_lang_id_to_supported_locale(0x040D), "he");
        assert_eq!(map_win32_lang_id_to_supported_locale(0x0429), "fa");

        let boost_v2: SiteBoostConfig = serde_json::from_str(
            r#"{"host":"example.com","hiddenSelectors":[".ad-banner"],"fontFamily":"Space Grotesk"}"#,
        )
        .unwrap();
        assert_eq!(boost_v2.hidden_selectors, vec![".ad-banner"]);
        assert_eq!(boost_v2.font_family.as_deref(), Some("Space Grotesk"));
    }
}
