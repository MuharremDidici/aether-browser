mod appearance;
mod locale;
mod persona;
mod schedule;

#[cfg(test)]
mod tests;

pub use appearance::{
    default_sidebar_apps, AetherModManifest, CustomSearchEngine, NtpWidgetConfig, SidebarApp,
    SiteBoostConfig,
};
pub use locale::{
    detect_os_language, is_rtl_locale, map_win32_lang_id_to_locale,
    map_win32_lang_id_to_supported_locale, normalize_locale, SUPPORTED_LOCALES,
};
pub use persona::{AiPosture, FeatureCapabilities, PersonaPreset, StudioPaletteConfig};
pub use schedule::{effective_global_theme, parse_time_minutes, resolve_scheduled_theme_at};

use super::{
    default_true, EcoPolicy, ResourceLimiterConfig, ShieldConfig, TunnelConfig,
    INTERNAL_NEW_TAB_URL,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

fn default_new_tab_page() -> String {
    "aether".into()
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
    #[serde(default)]
    pub safe_mode: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feature_capabilities_override: Option<serde_json::Value>,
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
            safe_mode: false,
            feature_capabilities_override: None,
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
