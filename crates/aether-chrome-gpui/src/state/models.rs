//! Core GPUI tab, workspace, folder, and multi-pane split state models.

use aether_core::models::{
    LiveFolderItem, SplitLayoutPreset, SplitPaneSlot, Tab, TabFolder, Workspace,
};
use aether_shell_native::{ShellLayout, SplitBoundsN};
use serde::{Deserialize, Serialize};

/// Tab strip scope controlling Workspace-only isolation vs Unified container strip.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TabStripScope {
    #[default]
    Workspace,
    Unified,
}

impl TabStripScope {
    /// Parses `"unified"` or `"workspace"` (defaults to [`Self::Workspace`]).
    pub fn from_setting(raw: &str) -> Self {
        if raw.trim().eq_ignore_ascii_case("unified") {
            Self::Unified
        } else {
            Self::Workspace
        }
    }
}

/// 3-tier Spaces v2 tab lifecycle placement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PinTier {
    #[default]
    Today,
    WorkspacePinned,
    Essentials,
}

impl PinTier {
    /// Parses `Tab::pin_tier` (`"essentials"`, `"pinned"` / `"workspace-pinned"`, `"none"`).
    pub fn from_raw(raw: &str, is_pinned: bool) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "essentials" => Self::Essentials,
            "pinned" | "workspace-pinned" => Self::WorkspacePinned,
            _ if is_pinned => Self::WorkspacePinned,
            _ => Self::Today,
        }
    }
}

/// GPUI tab presentation state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GpuiTab {
    pub id: String,
    pub title: String,
    pub url: String,
    pub favicon_label: String,
    pub workspace_id: String,
    pub container_color: String,
    pub is_private: bool,
    pub strict_isolation: bool,
    pub pin_tier: PinTier,
    pub folder_id: Option<String>,
    pub is_loading: bool,
    pub is_muted: bool,
    pub is_audible: bool,
    pub is_hibernated: bool,
    pub is_suspended: bool,
    pub is_pip: bool,
    pub blocked_count: u64,
    pub last_touched_at: u64,
}

impl GpuiTab {
    /// Builds a [`GpuiTab`] from [`aether_core::models::Tab`].
    pub fn from_core_tab(tab: &Tab, container_color: &str, strict_isolation: bool) -> Self {
        let pin_tier = PinTier::from_raw(&tab.pin_tier, tab.is_pinned);
        let favicon_label = derive_badge_char(&tab.title, &tab.url);
        Self {
            id: tab.id.clone(),
            title: tab.title.clone(),
            url: tab.url.clone(),
            favicon_label,
            workspace_id: tab.workspace_id.clone(),
            container_color: container_color.to_string(),
            is_private: tab.is_private,
            strict_isolation,
            pin_tier,
            folder_id: tab.folder_id.clone(),
            is_loading: tab.is_loading,
            is_muted: tab.is_muted,
            is_audible: tab.is_audible,
            is_hibernated: tab.is_hibernated,
            is_suspended: tab.is_suspended,
            is_pip: tab.is_pip,
            blocked_count: tab.blocked_count.unwrap_or(0),
            last_touched_at: tab.last_touched_at,
        }
    }
}

/// Visible projection of a tab after biometric Space redaction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RedactedTabView {
    pub id: String,
    pub title: String,
    pub url: String,
    pub workspace_id: String,
    pub container_color: String,
    pub is_redacted: bool,
}

/// GPUI Space / Container descriptor mirroring [`Workspace`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GpuiWorkspace {
    pub id: String,
    pub name: String,
    pub icon: String,
    pub color: String,
    pub route_mode: String,
    pub is_private: bool,
    pub strict_isolation: bool,
    pub locked_by_biometric: bool,
    pub biometric_lock_on_blur: bool,
}

impl GpuiWorkspace {
    /// Returns `true` when tabs in this workspace must never leak into the Unified strip.
    #[inline]
    pub const fn is_unified_hidden(&self) -> bool {
        self.is_private || self.strict_isolation || self.locked_by_biometric
    }

    /// Converts from [`aether_core::models::Workspace`].
    pub fn from_core(ws: &Workspace) -> Self {
        Self {
            id: ws.id.clone(),
            name: ws.name.clone(),
            icon: ws.icon.clone(),
            color: ws.color.clone(),
            route_mode: ws.route_mode.clone(),
            is_private: ws.is_private,
            strict_isolation: ws.strict_isolation,
            locked_by_biometric: ws.locked_by_biometric,
            biometric_lock_on_blur: ws.biometric_lock_on_blur,
        }
    }
}

/// Nested or Live folder entry rendered inside the Spaces v2 sidebar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GpuiTabFolder {
    pub id: String,
    pub name: String,
    pub workspace_id: String,
    pub parent_folder_id: Option<String>,
    pub color: Option<String>,
    pub collapsed: bool,
    pub is_live: bool,
    pub live_source_label: Option<String>,
    pub live_items: Vec<LiveFolderItem>,
}

impl GpuiTabFolder {
    /// Converts from [`TabFolder`] and attaches cached [`LiveFolderItem`]s.
    pub fn from_core(folder: &TabFolder, live_items: Vec<LiveFolderItem>) -> Self {
        Self {
            id: folder.id.clone(),
            name: folder.name.clone(),
            workspace_id: folder.workspace_id.clone(),
            parent_folder_id: folder.parent_folder_id.clone(),
            color: folder.color.clone(),
            collapsed: folder.collapsed,
            is_live: folder.live_config.is_some(),
            live_source_label: folder.live_config.as_ref().map(|c| c.source_type.clone()),
            live_items,
        }
    }
}

/// 2–4 pane split state backed by [`aether_shell_native::compute_split_bounds_n`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SplitViewState {
    pub enabled: bool,
    pub layout: SplitLayoutPreset,
    pub panes: Vec<SplitPaneSlot>,
    pub active_pane_index: usize,
    pub ratio: f64,
    pub secondary_ratio: f64,
    pub cross_ratio: f64,
}

impl Default for SplitViewState {
    fn default() -> Self {
        Self {
            enabled: false,
            layout: SplitLayoutPreset::Cols2,
            panes: Vec::new(),
            active_pane_index: 0,
            ratio: 0.5,
            secondary_ratio: 0.5,
            cross_ratio: 0.5,
        }
    }
}

impl SplitViewState {
    /// Returns the active pane count (`2..=4`) when enabled, else `1`.
    pub fn visible_pane_count(&self) -> usize {
        if self.enabled {
            self.layout.pane_count()
        } else {
            1
        }
    }

    /// Computes exact split pane geometry using [`ShellLayout::compute_split_bounds_n`].
    pub fn compute_bounds(&self, shell_layout: &ShellLayout) -> SplitBoundsN {
        shell_layout.compute_split_bounds_n(
            self.layout,
            self.ratio,
            self.secondary_ratio,
            self.cross_ratio,
        )
    }

    /// Returns `true` if any pane in the split belongs to a private or strict-isolated workspace.
    pub fn contains_restricted_workspace(&self, workspaces: &[GpuiWorkspace]) -> bool {
        self.panes
            .iter()
            .take(self.visible_pane_count())
            .any(|slot| {
                slot.workspace_id.as_ref().is_some_and(|ws_id| {
                    workspaces
                        .iter()
                        .any(|w| &w.id == ws_id && (w.is_private || w.strict_isolation))
                })
            })
    }
}

pub(super) fn derive_badge_char(title: &str, url: &str) -> String {
    let source = if !title.trim().is_empty() {
        title.trim()
    } else {
        url.trim()
            .trim_start_matches("https://")
            .trim_start_matches("http://")
            .trim_start_matches("aether://")
    };
    source
        .chars()
        .next()
        .map(|c| c.to_ascii_uppercase().to_string())
        .unwrap_or_else(|| "A".to_string())
}
