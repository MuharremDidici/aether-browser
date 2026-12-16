use serde::{Deserialize, Serialize};

use super::{BrowserSettings, ShieldStats, SiteSecurityInfo};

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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub island_id: Option<String>,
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
        let serialized = serde_json::to_string(&tab).unwrap();
        assert!(serialized.contains("\"memoryKB\":4096"));
        assert!(!serialized.contains("\"memoryKb\""));
    }
}
