use serde::{Deserialize, Serialize};

use super::{default_true, BrowserSettings, ShieldStats, SiteSecurityInfo};

fn default_pin_tier() -> String {
    "none".into()
}

fn default_route_mode() -> String {
    "direct".into()
}

fn default_external_agent_policy() -> String {
    "read-only".into()
}

fn default_half_ratio() -> f64 {
    0.5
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
    #[serde(rename = "memoryKB", alias = "memoryKb")]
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
    #[serde(default)]
    pub is_pip: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thumbnail_url: Option<String>,
    #[serde(default = "default_pin_tier")]
    pub pin_tier: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub essential_container_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder_id: Option<String>,
    #[serde(default)]
    pub last_touched_at: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TabMediaInfo {
    pub tab_id: String,
    pub title: String,
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub favicon: Option<String>,
    pub is_audible: bool,
    pub is_muted: bool,
    pub is_paused: bool,
    #[serde(default)]
    pub is_pip: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace_id: Option<String>,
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveFolderConfig {
    pub source_type: String,
    pub feed_url: String,
    #[serde(default = "default_live_poll_interval")]
    pub poll_interval_secs: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub etag: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_modified: Option<String>,
    #[serde(default)]
    pub last_polled_at: u64,
    #[serde(default = "default_live_max_items")]
    pub max_items: usize,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

fn default_live_poll_interval() -> u64 {
    300
}

fn default_live_max_items() -> usize {
    25
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveFolderItem {
    pub id: String,
    pub folder_id: String,
    pub title: String,
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(default)]
    pub published_at: u64,
    #[serde(default)]
    pub unread: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TabFolder {
    pub id: String,
    pub name: String,
    pub workspace_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_folder_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default)]
    pub collapsed: bool,
    #[serde(default)]
    pub order: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub live_config: Option<LiveFolderConfig>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SpaceRouteMatchType {
    #[default]
    Domain,
    Glob,
    Regex,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SpaceRouteBehavior {
    #[default]
    SwitchAndOpen,
    OpenInBackground,
    Ask,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpaceRoutingRule {
    pub id: String,
    pub target_workspace_id: String,
    #[serde(default)]
    pub match_type: SpaceRouteMatchType,
    pub pattern: String,
    #[serde(default)]
    pub behavior: SpaceRouteBehavior,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub priority: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SplitLayoutPreset {
    #[default]
    Cols2,
    Rows2,
    Cols3,
    Rows3,
    MainLeft3,
    MainTop3,
    Grid4,
}

impl SplitLayoutPreset {
    /// Returns the number of visible panes required by this split preset (`2..=4`).
    pub const fn pane_count(self) -> usize {
        match self {
            Self::Cols2 | Self::Rows2 => 2,
            Self::Cols3 | Self::Rows3 | Self::MainLeft3 | Self::MainTop3 => 3,
            Self::Grid4 => 4,
        }
    }

    /// Parses a preset string (`"cols-2"`, `"rows-2"`, `"cols-3"`, `"rows-3"`,
    /// `"main-left-3"`, `"main-top-3"`, `"grid-4"`), defaulting to `Cols2`.
    pub fn from_setting(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "rows-2" | "rows2" => Self::Rows2,
            "cols-3" | "cols3" => Self::Cols3,
            "rows-3" | "rows3" => Self::Rows3,
            "main-left-3" | "mainleft3" => Self::MainLeft3,
            "main-top-3" | "maintop3" => Self::MainTop3,
            "grid-4" | "grid4" => Self::Grid4,
            _ => Self::Cols2,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SplitPaneSlot {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tab_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace_id: Option<String>,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme_override: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accent_override: Option<String>,
    #[serde(default = "default_route_mode")]
    pub route_mode: String,
    #[serde(default)]
    pub locked_by_biometric: bool,
    #[serde(default)]
    pub biometric_auto_lock_minutes: u32,
    #[serde(default)]
    pub biometric_lock_on_blur: bool,
    #[serde(default = "default_external_agent_policy")]
    pub external_agent_policy: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub routing_rules: Vec<SpaceRoutingRule>,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme_override: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accent_override: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub route_mode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locked_by_biometric: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub biometric_auto_lock_minutes: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub biometric_lock_on_blur: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub external_agent_policy: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub routing_rules: Option<Vec<SpaceRoutingRule>>,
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
            theme_override: None,
            accent_override: None,
            route_mode: default_route_mode(),
            locked_by_biometric: false,
            biometric_auto_lock_minutes: 0,
            biometric_lock_on_blur: false,
            external_agent_policy: default_external_agent_policy(),
            routing_rules: Vec::new(),
        },
        Workspace {
            id: "ws-work".into(),
            name: "Work".into(),
            icon: "briefcase".into(),
            color: "emerald".into(),
            partition: "persist:work".into(),
            is_private: false,
            strict_isolation: false,
            theme_override: None,
            accent_override: None,
            route_mode: default_route_mode(),
            locked_by_biometric: false,
            biometric_auto_lock_minutes: 0,
            biometric_lock_on_blur: false,
            external_agent_policy: default_external_agent_policy(),
            routing_rules: Vec::new(),
        },
        Workspace {
            id: "ws-research".into(),
            name: "Research".into(),
            icon: "book-open".into(),
            color: "amber".into(),
            partition: "persist:research".into(),
            is_private: false,
            strict_isolation: false,
            theme_override: None,
            accent_override: None,
            route_mode: default_route_mode(),
            locked_by_biometric: false,
            biometric_auto_lock_minutes: 0,
            biometric_lock_on_blur: false,
            external_agent_policy: default_external_agent_policy(),
            routing_rules: Vec::new(),
        },
        Workspace {
            id: "ws-private".into(),
            name: "Private".into(),
            icon: "shield".into(),
            color: "violet".into(),
            partition: "private:ephemeral".into(),
            is_private: true,
            strict_isolation: false,
            theme_override: None,
            accent_override: None,
            route_mode: default_route_mode(),
            locked_by_biometric: false,
            biometric_auto_lock_minutes: 0,
            biometric_lock_on_blur: false,
            external_agent_policy: "blocked".into(),
            routing_rules: Vec::new(),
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
    #[serde(default)]
    pub layout: SplitLayoutPreset,
    #[serde(default)]
    pub panes: Vec<SplitPaneSlot>,
    #[serde(default)]
    pub active_pane_index: usize,
    #[serde(default = "default_half_ratio")]
    pub secondary_ratio: f64,
    #[serde(default = "default_half_ratio")]
    pub cross_ratio: f64,
}

impl Default for SplitViewState {
    fn default() -> Self {
        Self {
            enabled: false,
            left_tab_id: None,
            right_tab_id: None,
            active_pane: "left".into(),
            ratio: 0.5,
            layout: SplitLayoutPreset::Cols2,
            panes: Vec::new(),
            active_pane_index: 0,
            secondary_ratio: 0.5,
            cross_ratio: 0.5,
        }
    }
}

fn deserialize_round_i32<'de, D>(deserializer: D) -> Result<i32, D::Error>
where
    D: serde::Deserializer<'de>,
{
    struct RoundI32Visitor;

    impl serde::de::Visitor<'_> for RoundI32Visitor {
        type Value = i32;

        fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
            formatter.write_str("a finite integer or floating-point number")
        }

        fn visit_i64<E>(self, v: i64) -> Result<Self::Value, E> {
            Ok(v.clamp(i32::MIN as i64, i32::MAX as i64) as i32)
        }

        fn visit_u64<E>(self, v: u64) -> Result<Self::Value, E> {
            Ok(v.min(i32::MAX as u64) as i32)
        }

        fn visit_f64<E>(self, v: f64) -> Result<Self::Value, E>
        where
            E: serde::de::Error,
        {
            if !v.is_finite() {
                return Err(E::custom("expected finite number"));
            }
            Ok(v.round().clamp(i32::MIN as f64, i32::MAX as f64) as i32)
        }
    }

    deserializer.deserialize_any(RoundI32Visitor)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SidebarStageRect {
    #[serde(deserialize_with = "deserialize_round_i32")]
    pub x: i32,
    #[serde(deserialize_with = "deserialize_round_i32")]
    pub y: i32,
    #[serde(deserialize_with = "deserialize_round_i32")]
    pub width: i32,
    #[serde(deserialize_with = "deserialize_round_i32")]
    pub height: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChromeLayoutInsets {
    #[serde(deserialize_with = "deserialize_round_i32")]
    pub top: i32,
    #[serde(deserialize_with = "deserialize_round_i32")]
    pub left: i32,
    #[serde(deserialize_with = "deserialize_round_i32")]
    pub right: i32,
    #[serde(deserialize_with = "deserialize_round_i32")]
    pub bottom: i32,
    #[serde(
        rename = "sidebarStageRect",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub sidebar_stage_rect: Option<SidebarStageRect>,
    #[serde(
        rename = "glanceStageRect",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub glance_stage_rect: Option<SidebarStageRect>,
}

impl Default for ChromeLayoutInsets {
    fn default() -> Self {
        Self {
            top: 84,
            left: 0,
            right: 0,
            bottom: 0,
            sidebar_stage_rect: None,
            glance_stage_rect: None,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale_factor: Option<f64>,
}

impl Default for WindowState {
    fn default() -> Self {
        Self {
            is_maximized: false,
            is_full_screen: false,
            is_focused: true,
            width: 1400,
            height: 900,
            scale_factor: None,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub island_id: Option<String>,
    #[serde(default = "default_pin_tier")]
    pub pin_tier: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub essential_container_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder_id: Option<String>,
    #[serde(default)]
    pub last_touched_at: u64,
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
    #[serde(default)]
    pub tab_folders: Vec<TabFolder>,
    pub workspaces: Vec<Workspace>,
    pub active_workspace_id: String,
    pub split_view: SplitViewState,
    pub settings: BrowserSettings,
    pub window_state: WindowState,
    pub shield_stats: ShieldStats,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_site_security: Option<SiteSecurityInfo>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspace_and_update_override_fields_backwards_compatible() {
        let legacy_ws = r#"{
            "id": "ws-1",
            "name": "Legacy",
            "icon": "globe",
            "color": "indigo",
            "partition": "persist:legacy",
            "isPrivate": false
        }"#;
        let ws: Workspace = serde_json::from_str(legacy_ws).unwrap();
        assert!(!ws.strict_isolation);
        assert_eq!(ws.theme_override, None);
        assert_eq!(ws.accent_override, None);

        let override_ws = r#"{
            "id": "ws-2",
            "name": "Focus",
            "icon": "moon",
            "color": "emerald",
            "partition": "persist:focus",
            "isPrivate": false,
            "strictIsolation": true,
            "themeOverride": "nord",
            "accentOverride": "emerald"
        }"#;
        let ws2: Workspace = serde_json::from_str(override_ws).unwrap();
        assert_eq!(ws2.theme_override.as_deref(), Some("nord"));
        assert_eq!(ws2.accent_override.as_deref(), Some("emerald"));

        let legacy_upd: WorkspaceUpdate = serde_json::from_str(r#"{"id":"ws-1"}"#).unwrap();
        assert_eq!(legacy_upd.theme_override, None);
        assert_eq!(legacy_upd.accent_override, None);

        let upd: WorkspaceUpdate = serde_json::from_str(
            r#"{"id":"ws-1","themeOverride":"paper","accentOverride":"amber"}"#,
        )
        .unwrap();
        assert_eq!(upd.theme_override.as_deref(), Some("paper"));
        assert_eq!(upd.accent_override.as_deref(), Some("amber"));
    }

    #[test]
    fn tab_media_info_defaults_is_pip_false() {
        let json = r#"{
            "tabId": "t1",
            "title": "Video",
            "url": "https://example.com/watch",
            "isAudible": true,
            "isMuted": false,
            "isPaused": false
        }"#;
        let info: TabMediaInfo = serde_json::from_str(json).unwrap();
        assert!(!info.is_pip);
    }

    #[test]
    fn tab_serializes_memory_kb_uppercase_and_accepts_legacy_alias() {
        let json = r#"{
            "id": "t1",
            "url": "https://example.com",
            "title": "Ex",
            "favicon": "",
            "isLoading": false,
            "canGoBack": false,
            "canGoForward": false,
            "isPinned": false,
            "isMuted": false,
            "isAudible": false,
            "isHibernated": false,
            "groupId": null,
            "workspaceId": "ws-default",
            "memoryKb": 4096,
            "cpuPercent": 1.5,
            "lastActiveAt": 1000,
            "isPrivate": false,
            "zoomFactor": 1.0
        }"#;
        let tab: Tab = serde_json::from_str(json).unwrap();
        assert_eq!(tab.memory_kb, 4096);
        assert!(!tab.is_pip);
        assert_eq!(tab.pin_tier, "none");
        assert_eq!(tab.essential_container_id, None);
        assert_eq!(tab.folder_id, None);
        assert_eq!(tab.last_touched_at, 0);
        let serialized = serde_json::to_string(&tab).unwrap();
        assert!(serialized.contains("\"memoryKB\":4096"));
        assert!(!serialized.contains("\"memoryKb\""));
    }

    #[test]
    fn split_view_state_v2_and_workspace_v2_backward_compat() {
        let legacy_split = r#"{"enabled":true,"leftTabId":"t1","rightTabId":"t2","activePane":"left","ratio":0.6}"#;
        let split: SplitViewState = serde_json::from_str(legacy_split).unwrap();
        assert_eq!(split.layout, SplitLayoutPreset::Cols2);
        assert!(split.panes.is_empty());
        assert_eq!(split.active_pane_index, 0);
        assert_eq!(split.secondary_ratio, 0.5);
        assert_eq!(split.cross_ratio, 0.5);

        assert_eq!(SplitLayoutPreset::Grid4.pane_count(), 4);
        assert_eq!(
            SplitLayoutPreset::from_setting("main-left-3"),
            SplitLayoutPreset::MainLeft3
        );

        let ws: Workspace = serde_json::from_str(
            r#"{"id":"ws-1","name":"Work","icon":"b","color":"c","partition":"p","isPrivate":false}"#,
        )
        .unwrap();
        assert_eq!(ws.route_mode, "direct");
        assert!(!ws.locked_by_biometric);
        assert_eq!(ws.biometric_auto_lock_minutes, 0);
        assert!(!ws.biometric_lock_on_blur);
        assert_eq!(ws.external_agent_policy, "read-only");
        assert!(ws.routing_rules.is_empty());
    }

    #[test]
    fn saved_tab_and_browser_snapshot_default_v4_fields() {
        let legacy_saved = r#"{
            "id": "st-1",
            "url": "https://example.com",
            "title": "Ex",
            "favicon": "",
            "isPinned": false,
            "isMuted": false,
            "groupId": null,
            "workspaceId": "ws-default",
            "zoomFactor": 1.0
        }"#;
        let saved: SavedTab = serde_json::from_str(legacy_saved).unwrap();
        assert_eq!(saved.pin_tier, "none");
        assert_eq!(saved.essential_container_id, None);
        assert_eq!(saved.folder_id, None);
        assert_eq!(saved.last_touched_at, 0);

        let snap_json = serde_json::json!({
            "tabs": [],
            "activeTabId": null,
            "tabGroups": [],
            "workspaces": [],
            "activeWorkspaceId": "ws-default",
            "splitView": SplitViewState::default(),
            "settings": BrowserSettings::default(),
            "windowState": WindowState::default(),
            "shieldStats": ShieldStats::default(),
        });
        let snap: BrowserSnapshot = serde_json::from_value(snap_json).unwrap();
        assert!(snap.tab_folders.is_empty());
    }

    #[test]
    fn chrome_layout_insets_and_stage_rects_accept_float_and_int_json_numbers() {
        let float_payload = serde_json::json!({
            "top": 38.4,
            "left": 244.6,
            "right": 0.0,
            "bottom": 8.2,
            "cornerRadius": 12.0,
            "devicePixelRatio": 1.2,
            "viewportWidth": 1600.0,
            "viewportHeight": 900.0,
            "sidebarStageRect": {
                "x": 864.6,
                "y": 91.8,
                "width": 355.4,
                "height": 692.2
            },
            "glanceStageRect": {
                "x": 120.2,
                "y": 60.5,
                "width": 960.4,
                "height": 639.7
            }
        });
        let insets: ChromeLayoutInsets = serde_json::from_value(float_payload).unwrap();
        assert_eq!(insets.top, 38);
        assert_eq!(insets.left, 245);
        assert_eq!(insets.right, 0);
        assert_eq!(insets.bottom, 8);
        assert_eq!(
            insets.sidebar_stage_rect,
            Some(SidebarStageRect {
                x: 865,
                y: 92,
                width: 355,
                height: 692,
            })
        );
        assert_eq!(
            insets.glance_stage_rect,
            Some(SidebarStageRect {
                x: 120,
                y: 61,
                width: 960,
                height: 640,
            })
        );

        let legacy_int = serde_json::json!({
            "top": 38,
            "left": 244,
            "right": 0,
            "bottom": 0
        });
        let parsed_legacy: ChromeLayoutInsets = serde_json::from_value(legacy_int).unwrap();
        assert_eq!(parsed_legacy.top, 38);
        assert_eq!(parsed_legacy.left, 244);
        assert_eq!(parsed_legacy.sidebar_stage_rect, None);
        assert_eq!(parsed_legacy.glance_stage_rect, None);
    }

    #[test]
    fn window_state_scale_factor_is_optional_and_backwards_compatible() {
        let legacy = r#"{"isMaximized":true,"isFullScreen":false,"isFocused":true,"width":1920,"height":1080}"#;
        let parsed: WindowState = serde_json::from_str(legacy).unwrap();
        assert!(parsed.is_maximized);
        assert_eq!(parsed.scale_factor, None);
        let ser_none = serde_json::to_string(&parsed).unwrap();
        assert!(!ser_none.contains("scaleFactor"));

        let with_scale = WindowState {
            scale_factor: Some(1.2),
            ..parsed
        };
        let ser_some = serde_json::to_string(&with_scale).unwrap();
        assert!(ser_some.contains("\"scaleFactor\":1.2"));
        let roundtrip: WindowState = serde_json::from_str(&ser_some).unwrap();
        assert_eq!(roundtrip.scale_factor, Some(1.2));
    }
}
