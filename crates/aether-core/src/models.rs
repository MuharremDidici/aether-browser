use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub const APP_NAME: &str = "Aether Browser";
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const INTERNAL_NEW_TAB_URL: &str = "aether://newtab";
pub const INTERNAL_PROTOCOL: &str = "aether:";

fn default_true() -> bool {
    true
}

fn default_cpu_limit_percent() -> u32 {
    100
}

fn default_ram_limit_mb() -> u64 {
    4096
}

fn default_doh_provider() -> String {
    "cloudflare".into()
}

fn default_new_tab_page() -> String {
    "aether".into()
}

fn default_language() -> String {
    "tr".into()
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
    1.0
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum EcoMode {
    Performance,
    Balanced,
    #[default]
    Eco,
    UltraEco,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResourceLimiterConfig {
    #[serde(default)]
    pub cpu_limit_enabled: bool,
    #[serde(default = "default_cpu_limit_percent")]
    pub cpu_limit_percent: u32,
    #[serde(default)]
    pub ram_limit_enabled: bool,
    #[serde(default = "default_ram_limit_mb")]
    pub ram_limit_mb: u64,
    #[serde(default)]
    pub ram_hard_limit: bool,
    #[serde(default)]
    pub network_limit_enabled: bool,
    #[serde(default)]
    pub network_download_kbps: u64,
    #[serde(default)]
    pub network_upload_kbps: u64,
}

impl Default for ResourceLimiterConfig {
    fn default() -> Self {
        Self {
            cpu_limit_enabled: false,
            cpu_limit_percent: default_cpu_limit_percent(),
            ram_limit_enabled: false,
            ram_limit_mb: default_ram_limit_mb(),
            ram_hard_limit: false,
            network_limit_enabled: false,
            network_download_kbps: 0,
            network_upload_kbps: 0,
        }
    }
}

impl ResourceLimiterConfig {
    pub fn clamped(mut self) -> Self {
        self.cpu_limit_percent = self.cpu_limit_percent.clamp(10, 100);
        self.ram_limit_mb = self.ram_limit_mb.clamp(256, 16_384);
        self
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EcoPolicy {
    pub mode: EcoMode,
    pub hibernate_after_minutes: u32,
    pub throttle_background_tabs: bool,
    pub background_frame_rate: u32,
    pub block_heavy_media: bool,
    pub hardware_acceleration: bool,
    pub aggressive_gc: bool,
    pub suspend_audioless_background_media: bool,
    #[serde(default)]
    pub try_suspend_delay_secs: u64,
    #[serde(default)]
    pub memory_trim_enabled: bool,
    #[serde(default)]
    pub memory_usage_target_low: bool,
}

impl EcoPolicy {
    pub fn for_mode(mode: EcoMode) -> Self {
        match mode {
            EcoMode::Performance => Self {
                mode,
                hibernate_after_minutes: 0,
                throttle_background_tabs: false,
                background_frame_rate: 60,
                block_heavy_media: false,
                hardware_acceleration: true,
                aggressive_gc: false,
                suspend_audioless_background_media: false,
                try_suspend_delay_secs: 0,
                memory_trim_enabled: false,
                memory_usage_target_low: false,
            },
            EcoMode::Balanced => Self {
                mode,
                hibernate_after_minutes: 15,
                throttle_background_tabs: true,
                background_frame_rate: 15,
                block_heavy_media: false,
                hardware_acceleration: true,
                aggressive_gc: false,
                suspend_audioless_background_media: true,
                try_suspend_delay_secs: 30,
                memory_trim_enabled: true,
                memory_usage_target_low: false,
            },
            EcoMode::Eco => Self {
                mode,
                hibernate_after_minutes: 5,
                throttle_background_tabs: true,
                background_frame_rate: 5,
                block_heavy_media: false,
                hardware_acceleration: true,
                aggressive_gc: true,
                suspend_audioless_background_media: true,
                try_suspend_delay_secs: 10,
                memory_trim_enabled: true,
                memory_usage_target_low: true,
            },
            EcoMode::UltraEco => Self {
                mode,
                hibernate_after_minutes: 2,
                throttle_background_tabs: true,
                background_frame_rate: 1,
                block_heavy_media: true,
                hardware_acceleration: false,
                aggressive_gc: true,
                suspend_audioless_background_media: true,
                try_suspend_delay_secs: 0,
                memory_trim_enabled: true,
                memory_usage_target_low: true,
            },
        }
    }
}

impl Default for EcoPolicy {
    fn default() -> Self {
        Self::for_mode(EcoMode::Eco)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tab {
    pub id: String,
    pub url: String,
    pub title: String,
    pub favicon: String,
    pub is_loading: bool,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    pub is_pinned: bool,
    pub is_muted: bool,
    pub is_audible: bool,
    pub is_hibernated: bool,
    pub group_id: Option<String>,
    pub workspace_id: String,
    pub memory_kb: u64,
    pub cpu_percent: f32,
    pub last_active_at: u64,
    pub is_private: bool,
    pub zoom_factor: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scroll_y: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blocked_count: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_tab_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub island_id: Option<String>,
    #[serde(default)]
    pub is_suspended: bool,
    #[serde(default)]
    pub media_paused: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClosedTabEntry {
    pub url: String,
    pub title: String,
    pub favicon: String,
    pub workspace_id: String,
    pub group_id: Option<String>,
    pub is_pinned: bool,
    pub closed_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TabGroup {
    pub id: String,
    pub name: String,
    pub color: String,
    pub collapsed: bool,
    pub workspace_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Workspace {
    pub id: String,
    pub name: String,
    pub icon: String,
    pub color: String,
    pub partition: String,
    pub is_private: bool,
    #[serde(default)]
    pub strict_isolation: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceUpdate {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strict_isolation: Option<bool>,
}

pub fn default_workspaces() -> Vec<Workspace> {
    vec![
        Workspace {
            id: "ws-default".into(),
            name: "Personal".into(),
            icon: "globe".into(),
            color: "indigo".into(),
            partition: "persist:personal".into(),
            is_private: false,
            strict_isolation: false,
        },
        Workspace {
            id: "ws-work".into(),
            name: "Work".into(),
            icon: "briefcase".into(),
            color: "emerald".into(),
            partition: "persist:work".into(),
            is_private: false,
            strict_isolation: false,
        },
        Workspace {
            id: "ws-research".into(),
            name: "Research".into(),
            icon: "book-open".into(),
            color: "amber".into(),
            partition: "persist:research".into(),
            is_private: false,
            strict_isolation: false,
        },
        Workspace {
            id: "ws-private".into(),
            name: "Private".into(),
            icon: "shield".into(),
            color: "violet".into(),
            partition: "private:ephemeral".into(),
            is_private: true,
            strict_isolation: false,
        },
    ]
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SplitViewState {
    pub enabled: bool,
    pub left_tab_id: Option<String>,
    pub right_tab_id: Option<String>,
    pub active_pane: String,
    pub ratio: f64,
}

impl Default for SplitViewState {
    fn default() -> Self {
        Self {
            enabled: false,
            left_tab_id: None,
            right_tab_id: None,
            active_pane: "left".into(),
            ratio: 0.5,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChromeLayoutInsets {
    pub top: i32,
    pub left: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Default for ChromeLayoutInsets {
    fn default() -> Self {
        Self {
            top: 84,
            left: 0,
            right: 0,
            bottom: 0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessMetric {
    pub pid: u32,
    #[serde(rename = "type")]
    pub proc_type: String,
    pub name: String,
    pub cpu_percent: f32,
    pub memory_kb: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tab_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tab_title: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemMetrics {
    pub timestamp: u64,
    pub total_cpu_percent: f32,
    pub total_memory_mb: u64,
    pub gpu_memory_mb: u64,
    pub gpu_cpu_percent: f32,
    pub active_tab_count: usize,
    pub hibernated_tab_count: usize,
    pub estimated_memory_saved_mb: u64,
    pub estimated_cpu_saved_percent: f32,
    pub eco_mode: EcoMode,
    pub processes: Vec<ProcessMetric>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Bookmark {
    pub id: String,
    pub title: String,
    pub url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub favicon: Option<String>,
    pub folder: String,
    pub created_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryEntry {
    pub id: String,
    pub url: String,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub favicon: Option<String>,
    pub visit_count: u32,
    pub last_visited_at: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workspace_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadItem {
    pub id: String,
    pub filename: String,
    pub url: String,
    pub save_path: String,
    pub mime_type: String,
    pub total_bytes: u64,
    pub received_bytes: u64,
    pub speed_bytes_per_sec: u64,
    pub state: String,
    pub started_at: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub completed_at: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    pub is_dangerous: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub danger_reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SiteShieldOverride {
    pub host: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_true")]
    pub block_ads: bool,
    #[serde(default = "default_true")]
    pub block_trackers: bool,
    #[serde(default)]
    pub block_scripts: bool,
    #[serde(default = "default_true")]
    pub anti_fingerprint: bool,
    #[serde(default = "default_true")]
    pub block_third_party_cookies: bool,
    #[serde(default = "default_true")]
    pub https_only: bool,
}

impl SiteShieldOverride {
    pub fn for_host(host: impl Into<String>) -> Self {
        Self {
            host: host.into(),
            enabled: true,
            block_ads: true,
            block_trackers: true,
            block_scripts: false,
            anti_fingerprint: true,
            block_third_party_cookies: true,
            https_only: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShieldConfig {
    pub enabled: bool,
    pub block_ads: bool,
    pub block_trackers: bool,
    pub block_cryptominers: bool,
    pub block_malware: bool,
    pub https_only: bool,
    #[serde(default = "default_true")]
    pub anti_fingerprint: bool,
    pub block_third_party_cookies: bool,
    pub strip_tracking_params: bool,
    pub custom_whitelist: Vec<String>,
    pub custom_blocklist: Vec<String>,
    #[serde(default = "default_true")]
    pub block_annoyances: bool,
    #[serde(default = "default_true")]
    pub block_cookie_banners: bool,
    #[serde(default = "default_true")]
    pub safe_browsing: bool,
    #[serde(default = "default_true")]
    pub block_popups: bool,
    #[serde(default = "default_true")]
    pub doh_enabled: bool,
    #[serde(default = "default_doh_provider")]
    pub doh_provider: String,
    #[serde(default)]
    pub doh_custom_url: String,
    #[serde(default)]
    pub site_overrides: HashMap<String, SiteShieldOverride>,
    #[serde(default)]
    pub forgetful_domains: Vec<String>,
}

impl Default for ShieldConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            block_ads: true,
            block_trackers: true,
            block_cryptominers: true,
            block_malware: true,
            https_only: true,
            anti_fingerprint: true,
            block_third_party_cookies: true,
            strip_tracking_params: true,
            custom_whitelist: Vec::new(),
            custom_blocklist: Vec::new(),
            block_annoyances: true,
            block_cookie_banners: true,
            safe_browsing: true,
            block_popups: true,
            doh_enabled: true,
            doh_provider: default_doh_provider(),
            doh_custom_url: String::new(),
            site_overrides: HashMap::new(),
            forgetful_domains: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShieldStats {
    pub total_blocked: u64,
    pub ad_block_count: u64,
    pub tracker_block_count: u64,
    pub cryptominer_block_count: u64,
    pub malware_block_count: u64,
    pub https_upgrades: u64,
    #[serde(default)]
    pub tracking_params_stripped: u64,
    #[serde(default)]
    pub popups_blocked: u64,
    #[serde(default)]
    pub cookie_banners_blocked: u64,
    pub estimated_bytes_saved: u64,
    pub estimated_time_saved_ms: u64,
    pub per_tab_blocked: HashMap<String, u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SitePermissionRecord {
    pub origin: String,
    pub permission: String,
    pub decision: String,
    pub updated_at: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SitePermissionEntry {
    pub origin: String,
    pub permission: String,
    pub setting: String,
    pub updated_at: u64,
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
    #[serde(default = "default_font_scale")]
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
            font_scale: 1.0,
            sepia_tint: false,
            grayscale: false,
            hide_images: false,
            reader_tint: String::new(),
            custom_css: String::new(),
            css: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClearBrowsingDataOptions {
    #[serde(default)]
    pub history: bool,
    #[serde(default)]
    pub cookies: bool,
    #[serde(default)]
    pub cache: bool,
    #[serde(default)]
    pub downloads: bool,
    #[serde(default)]
    pub local_storage: bool,
    #[serde(default)]
    pub closed_tabs: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub range_ms: Option<u64>,
}

impl Default for ClearBrowsingDataOptions {
    fn default() -> Self {
        Self {
            history: true,
            cookies: true,
            cache: true,
            downloads: false,
            local_storage: false,
            closed_tabs: false,
            range_ms: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CertificateSummary {
    pub subject_name: String,
    pub issuer_name: String,
    pub valid_start: u64,
    pub valid_expiry: u64,
    pub fingerprint: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub protocol: Option<String>,
    #[serde(default = "default_true")]
    pub is_verified: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cert_error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SiteSecurityInfo {
    pub url: String,
    pub origin: String,
    pub state: String,
    pub is_https: bool,
    pub is_whitelisted: bool,
    pub blocked_on_page: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub certificate: Option<CertificateSummary>,
    pub permissions: Vec<SitePermissionRecord>,
    pub mixed_content: bool,
}

impl SiteSecurityInfo {
    pub fn from_url(raw_url: &str) -> Self {
        let parsed = url::Url::parse(raw_url).ok();
        let scheme = parsed.as_ref().map(|u| u.scheme()).unwrap_or("");
        let host = parsed
            .as_ref()
            .and_then(|u| u.host_str())
            .map(|h| h.to_ascii_lowercase());
        let origin = parsed
            .as_ref()
            .map(|u| u.origin().ascii_serialization())
            .unwrap_or_else(|| raw_url.to_string());
        let is_https = scheme == "https";
        let is_local = matches!(
            host.as_deref(),
            Some("localhost" | "127.0.0.1" | "::1" | "[::1]")
        );
        let state = if scheme == "aether" {
            "internal"
        } else if is_https {
            "secure"
        } else if is_local {
            "local"
        } else {
            "insecure"
        };
        Self {
            url: raw_url.to_string(),
            origin,
            state: state.into(),
            is_https,
            is_whitelisted: false,
            blocked_on_page: 0,
            certificate: None,
            permissions: Vec::new(),
            mixed_content: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultEntry {
    pub id: String,
    pub title: String,
    pub origin: String,
    pub username: String,
    pub password: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    pub created_at: u64,
    pub updated_at: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_used_at: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub totp_secret: Option<String>,
    #[serde(default)]
    pub password_updated_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultEntrySummary {
    pub id: String,
    pub title: String,
    pub origin: String,
    pub username: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    pub created_at: u64,
    pub updated_at: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_used_at: Option<u64>,
    #[serde(default)]
    pub has_totp: bool,
    #[serde(default)]
    pub password_updated_at: u64,
}

impl From<&VaultEntry> for VaultEntrySummary {
    fn from(e: &VaultEntry) -> Self {
        Self {
            id: e.id.clone(),
            title: e.title.clone(),
            origin: e.origin.clone(),
            username: e.username.clone(),
            notes: e.notes.clone(),
            created_at: e.created_at,
            updated_at: e.updated_at,
            last_used_at: e.last_used_at,
            has_totp: e
                .totp_secret
                .as_deref()
                .map(|s| !s.trim().is_empty())
                .unwrap_or(false),
            password_updated_at: e.password_updated_at,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultStatus {
    pub initialized: bool,
    pub unlocked: bool,
    pub entry_count: usize,
    pub uses_safe_storage: bool,
    pub auto_lock_minutes: u32,
    #[serde(default)]
    pub failed_attempts: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locked_until: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TotpCode {
    pub code: String,
    pub remaining_secs: u64,
    pub period: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultHealthReport {
    pub score: u8,
    pub total_entries: usize,
    pub weak_count: usize,
    pub short_count: usize,
    pub reused_count: usize,
    pub old_count: usize,
    pub missing_totp_count: usize,
    pub weak_ids: Vec<String>,
    pub reused_ids: Vec<String>,
    pub old_ids: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SecurityAuditSummary {
    pub csp_enforced: bool,
    pub sandbox_enabled: bool,
    pub context_isolation: bool,
    pub node_integration_disabled: bool,
    pub https_only: bool,
    pub anti_fingerprint: bool,
    pub shield_enabled: bool,
    pub vault_status: VaultStatus,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OmniboxSuggestion {
    #[serde(rename = "type")]
    pub kind: String,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subtitle: Option<String>,
    pub url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub favicon: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tab_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workspace_id: Option<String>,
    pub score: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomSearchEngine {
    pub id: String,
    pub name: String,
    pub keyword: String,
    pub search_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadingListItem {
    pub id: String,
    pub url: String,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub favicon: Option<String>,
    pub added_at: u64,
    pub is_read: bool,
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DetectedBrowser {
    pub id: String,
    pub name: String,
    pub profile_path: String,
    pub has_bookmarks: bool,
    pub bookmark_count_estimate: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportResult {
    pub browser_id: String,
    pub bookmarks_imported: usize,
    pub skipped_duplicates: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserSettings {
    pub theme: String,
    pub tab_layout: String,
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
    #[serde(default = "default_sidebar_apps")]
    pub sidebar_apps: Vec<SidebarApp>,
    #[serde(default)]
    pub ntp_widgets: NtpWidgetConfig,
    #[serde(default)]
    pub resource_limiter: ResourceLimiterConfig,
    #[serde(default = "default_true")]
    pub auto_check_updates: bool,
}

impl Default for BrowserSettings {
    fn default() -> Self {
        Self {
            theme: "dark".into(),
            tab_layout: "horizontal".into(),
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
            mouse_gestures_enabled: false,
            auto_tab_islands: true,
            ai_provider: default_ai_provider(),
            ai_endpoint: default_ai_endpoint(),
            ai_model: default_ai_model(),
            ai_api_key: String::new(),
            sidebar_apps: default_sidebar_apps(),
            ntp_widgets: NtpWidgetConfig::default(),
            resource_limiter: ResourceLimiterConfig::default(),
            auto_check_updates: true,
        }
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
            checked_at: None,
            error: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowState {
    pub is_maximized: bool,
    pub is_full_screen: bool,
    pub is_focused: bool,
    pub width: u32,
    pub height: u32,
}

impl Default for WindowState {
    fn default() -> Self {
        Self {
            is_maximized: false,
            is_full_screen: false,
            is_focused: true,
            width: 1400,
            height: 900,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedTab {
    pub id: String,
    pub url: String,
    pub title: String,
    pub favicon: String,
    pub is_pinned: bool,
    pub is_muted: bool,
    pub group_id: Option<String>,
    pub workspace_id: String,
    pub zoom_factor: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scroll_y: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionSnapshot {
    pub id: String,
    pub name: String,
    pub created_at: u64,
    pub tabs: Vec<SavedTab>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionData {
    pub version: u32,
    pub saved_at: u64,
    pub active_workspace_id: String,
    pub active_tab_id: Option<String>,
    pub split_view: SplitViewState,
    pub workspaces: Vec<Workspace>,
    pub tab_groups: Vec<TabGroup>,
    pub tabs: Vec<SavedTab>,
    #[serde(default)]
    pub closed_tabs: Vec<Tab>,
    #[serde(default)]
    pub unclean_shutdown: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserSnapshot {
    pub tabs: Vec<Tab>,
    pub active_tab_id: Option<String>,
    pub tab_groups: Vec<TabGroup>,
    pub workspaces: Vec<Workspace>,
    pub active_workspace_id: String,
    pub split_view: SplitViewState,
    pub settings: BrowserSettings,
    pub window_state: WindowState,
    pub shield_stats: ShieldStats,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_site_security: Option<SiteSecurityInfo>,
}

pub fn now_millis() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn site_security_info_uses_strict_localhost_host_match() {
        let ok_local = SiteSecurityInfo::from_url("http://localhost:3000/app");
        assert_eq!(ok_local.state, "local");

        let ok_loopback = SiteSecurityInfo::from_url("http://127.0.0.1:8080");
        assert_eq!(ok_loopback.state, "local");

        let spoofed_path = SiteSecurityInfo::from_url("http://evil.com/localhost/login");
        assert_eq!(spoofed_path.state, "insecure");

        let spoofed_host = SiteSecurityInfo::from_url("http://localhost.evil.com");
        assert_eq!(spoofed_host.state, "insecure");
    }

    #[test]
    fn defaults_and_legacy_json_deserialization() {
        let cfg = ShieldConfig::default();
        assert!(cfg.anti_fingerprint);
        assert!(cfg.block_annoyances);
        assert!(cfg.block_cookie_banners);
        assert!(cfg.safe_browsing);
        assert!(cfg.block_popups);
        assert!(cfg.doh_enabled);
        assert_eq!(cfg.doh_provider, "cloudflare");
        assert!(cfg.forgetful_domains.is_empty());

        let workspaces = default_workspaces();
        assert_eq!(workspaces.len(), 4);
        assert_eq!(workspaces[0].partition, "persist:personal");
        assert_eq!(workspaces[1].partition, "persist:work");
        assert_eq!(workspaces[2].partition, "persist:research");
        assert_eq!(workspaces[3].partition, "private:ephemeral");

        // Verify legacy ShieldConfig JSON without new fields still deserializes with defaults
        let legacy_json = r#"{
            "enabled": true,
            "blockAds": true,
            "blockTrackers": true,
            "blockCryptominers": true,
            "blockMalware": true,
            "httpsOnly": true,
            "antiFingerprint": false,
            "blockThirdPartyCookies": true,
            "stripTrackingParams": true,
            "customWhitelist": [],
            "customBlocklist": []
        }"#;
        let parsed: ShieldConfig = serde_json::from_str(legacy_json).unwrap();
        assert!(!parsed.anti_fingerprint);
        assert!(parsed.block_annoyances);
        assert!(parsed.doh_enabled);
        assert_eq!(parsed.doh_provider, "cloudflare");
        assert!(parsed.forgetful_domains.is_empty());

        let with_forgetful = r#"{
            "enabled": true,
            "blockAds": true,
            "blockTrackers": true,
            "blockCryptominers": true,
            "blockMalware": true,
            "httpsOnly": true,
            "blockThirdPartyCookies": true,
            "stripTrackingParams": true,
            "customWhitelist": [],
            "customBlocklist": [],
            "forgetfulDomains": ["bank.example", "news.example"]
        }"#;
        let parsed_forgetful: ShieldConfig = serde_json::from_str(with_forgetful).unwrap();
        assert_eq!(
            parsed_forgetful.forgetful_domains,
            vec!["bank.example".to_string(), "news.example".to_string()]
        );
    }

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
    }
}
