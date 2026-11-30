use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub const APP_NAME: &str = "Aether Browser";
pub const APP_VERSION: &str = "2.0.0";
pub const INTERNAL_NEW_TAB_URL: &str = "aether://newtab";
pub const INTERNAL_PROTOCOL: &str = "aether:";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum EcoMode {
    Performance,
    Balanced,
    Eco,
    UltraEco,
}

impl Default for EcoMode {
    fn default() -> Self {
        Self::Eco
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
}

pub fn default_workspaces() -> Vec<Workspace> {
    vec![
        Workspace {
            id: "ws-default".into(),
            name: "Personal".into(),
            icon: "globe".into(),
            color: "indigo".into(),
            partition: "persist:ws-default".into(),
            is_private: false,
        },
        Workspace {
            id: "ws-work".into(),
            name: "Work".into(),
            icon: "briefcase".into(),
            color: "emerald".into(),
            partition: "persist:ws-work".into(),
            is_private: false,
        },
        Workspace {
            id: "ws-private".into(),
            name: "Private".into(),
            icon: "shield".into(),
            color: "violet".into(),
            partition: "aether-private".into(),
            is_private: true,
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

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShieldConfig {
    pub enabled: bool,
    pub block_ads: bool,
    pub block_trackers: bool,
    pub block_cryptominers: bool,
    pub block_malware: bool,
    pub https_only: bool,
    pub anti_fingerprint: bool,
    pub block_third_party_cookies: bool,
    pub strip_tracking_params: bool,
    pub custom_whitelist: Vec<String>,
    pub custom_blocklist: Vec<String>,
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
            anti_fingerprint: false,
            block_third_party_cookies: true,
            strip_tracking_params: true,
            custom_whitelist: Vec::new(),
            custom_blocklist: Vec::new(),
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
    pub tracking_params_stripped: u64,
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
        let origin = parsed
            .as_ref()
            .map(|u| u.origin().ascii_serialization())
            .unwrap_or_else(|| raw_url.to_string());
        let is_https = scheme == "https";
        let state = if scheme == "aether" {
            "internal"
        } else if is_https {
            "secure"
        } else if raw_url.contains("localhost") || raw_url.contains("127.0.0.1") {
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

fn default_language() -> String {
    "tr".into()
}

fn default_user_agent_preset() -> String {
    "default".into()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserSettings {
    pub theme: String,
    pub tab_layout: String,
    pub default_search_engine_id: String,
    pub homepage_url: String,
    pub new_tab_page: String,
    pub restore_session_on_startup: bool,
    pub show_bookmarks_bar: bool,
    pub compact_mode: bool,
    pub default_zoom_factor: f64,
    pub download_directory: String,
    pub ask_where_to_save: bool,
    #[serde(default = "default_language")]
    pub language: String,
    #[serde(default)]
    pub custom_search_engines: Vec<CustomSearchEngine>,
    #[serde(default = "default_user_agent_preset")]
    pub user_agent_preset: String,
    pub eco: EcoPolicy,
    pub shield: ShieldConfig,
}

impl Default for BrowserSettings {
    fn default() -> Self {
        Self {
            theme: "dark".into(),
            tab_layout: "horizontal".into(),
            default_search_engine_id: "duckduckgo".into(),
            homepage_url: INTERNAL_NEW_TAB_URL.into(),
            new_tab_page: "aether".into(),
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
