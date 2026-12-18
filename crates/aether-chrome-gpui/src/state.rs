//! Pure-Rust GPUI shell state model mirroring Aether v4+ tabs, Spaces v2,
//! 2–4 pane split views, `0px` auto-hide compact mode, Glance peek,
//! HITL Tier-3 checkpoints, biometric Space locking, extensions toolbar,
//! Omnibox classification, and `WebViewHostSlot` content rect emission.

use aether_core::models::{
    AiPosture, InstalledExtension, LiveFolderItem, PersonaPreset, SplitLayoutPreset, SplitPaneSlot,
    Tab, TabFolder, Workspace, default_workspaces,
};
use aether_core::omnibox::resolve_omnibox_input;
use aether_engine_api::{ContainerId, InstalledEngineExtension, PhysicalRect};
use aether_pilot::{ActionKind, CheckpointAuthority, CheckpointGrant, RiskTier, classify_action};
use aether_shell_native::layout::{
    SPLIT_DIVIDER_WIDTH, VERTICAL_RAIL_COLLAPSED_WIDTH, VERTICAL_RAIL_DEFAULT_WIDTH,
};
use aether_shell_native::{ChromeStyle, ShellLayout, ShellLayoutConfig, SplitBoundsN};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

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

    /// Computes exact split pane geometry using [`compute_split_bounds_n`].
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

/// `0px` Auto-Hide Compact Mode state (`Alt+S`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CompactAutoHideState {
    pub sidebar_auto_hide: bool,
    pub compact_top_bar_auto_hide: bool,
    pub sidebar_revealed: bool,
    pub top_bar_revealed: bool,
}

impl CompactAutoHideState {
    /// Returns `true` when the vertical sidebar currently occupies horizontal chrome width.
    #[inline]
    pub const fn sidebar_occupies_layout(&self) -> bool {
        !self.sidebar_auto_hide
    }

    /// Returns `true` when the vertical sidebar should be drawn (either pinned or hover-revealed).
    #[inline]
    pub const fn sidebar_visible(&self) -> bool {
        !self.sidebar_auto_hide || self.sidebar_revealed
    }

    /// Returns `true` when the top bar currently occupies vertical chrome height.
    #[inline]
    pub const fn top_bar_occupies_layout(&self) -> bool {
        !self.compact_top_bar_auto_hide
    }

    /// Returns `true` when the top bar should be drawn (either pinned or hover-revealed).
    #[inline]
    pub const fn top_bar_visible(&self) -> bool {
        !self.compact_top_bar_auto_hide || self.top_bar_revealed
    }
}

/// Glance / Peek ephemeral overlay bar state (`Alt+Click`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct GlanceBarState {
    pub is_open: bool,
    pub source_tab_id: Option<String>,
    pub url: String,
    pub title: String,
    pub is_loading: bool,
}

impl GlanceBarState {
    /// Opens Glance peek for `url` linked to `source_tab_id`.
    pub fn open(&mut self, source_tab_id: impl Into<String>, url: impl Into<String>) {
        let url_str = url.into();
        self.is_open = true;
        self.source_tab_id = Some(source_tab_id.into());
        self.title = url_str.clone();
        self.url = url_str;
        self.is_loading = true;
    }

    /// Closes Glance peek without modifying tabs.
    pub fn close(&mut self) {
        self.is_open = false;
        self.is_loading = false;
    }
}

/// Cryptographic HITL Tier-3 Checkpoint modal state rendered in privileged GPUI chrome.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckpointModalState {
    pub is_open: bool,
    pub tab_id: String,
    pub action_kind: ActionKind,
    pub risk_tier: RiskTier,
    pub origin: String,
    pub target_summary: String,
    pub dom_node_hash: [u8; 32],
    pub last_grant_id: Option<String>,
}

impl Default for CheckpointModalState {
    fn default() -> Self {
        Self {
            is_open: false,
            tab_id: String::new(),
            action_kind: ActionKind::FormSubmit,
            risk_tier: RiskTier::Tier3HardStop,
            origin: String::new(),
            target_summary: String::new(),
            dom_node_hash: [0u8; 32],
            last_grant_id: None,
        }
    }
}

impl CheckpointModalState {
    /// Opens a Tier-3 HITL checkpoint modal for a Pilot action.
    pub fn request(
        &mut self,
        tab_id: impl Into<String>,
        action_kind: ActionKind,
        origin: impl Into<String>,
        target_summary: impl Into<String>,
        dom_node_hash: [u8; 32],
    ) {
        self.is_open = true;
        self.tab_id = tab_id.into();
        self.action_kind = action_kind;
        self.risk_tier = classify_action(action_kind);
        self.origin = origin.into();
        self.target_summary = target_summary.into();
        self.dom_node_hash = dom_node_hash;
    }

    /// Issues a single-use HMAC [`CheckpointGrant`] and closes the modal.
    pub fn approve(
        &mut self,
        authority: &CheckpointAuthority,
        now_unix: u64,
        ttl_secs: u64,
    ) -> CheckpointGrant {
        let grant = authority.issue_grant(
            &self.tab_id,
            self.action_kind,
            self.dom_node_hash,
            now_unix,
            ttl_secs,
        );
        self.last_grant_id = Some(grant.grant_id.clone());
        self.is_open = false;
        grant
    }

    /// Denies the Pilot action and closes the modal.
    pub fn deny(&mut self) {
        self.is_open = false;
    }
}

/// Biometric Space lock overlay & redaction state (`biometricLockOnBlur`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct LockedSpaceState {
    pub locked_workspace_ids: HashSet<String>,
    pub blur_lock_enabled_ids: HashSet<String>,
    pub prompt_active_workspace_id: Option<String>,
}

impl LockedSpaceState {
    /// Synchronizes lock tracking from the workspace list.
    pub fn sync_from_workspaces(&mut self, workspaces: &[GpuiWorkspace]) {
        self.locked_workspace_ids.clear();
        self.blur_lock_enabled_ids.clear();
        for ws in workspaces {
            if ws.locked_by_biometric {
                self.locked_workspace_ids.insert(ws.id.clone());
            }
            if ws.biometric_lock_on_blur {
                self.blur_lock_enabled_ids.insert(ws.id.clone());
            }
        }
    }

    /// Returns `true` when `workspace_id` is currently locked.
    pub fn is_locked(&self, workspace_id: &str) -> bool {
        self.locked_workspace_ids.contains(workspace_id)
    }

    /// Locks all workspaces configured with `biometric_lock_on_blur` on window blur.
    pub fn lock_on_window_blur(&mut self, workspaces: &mut [GpuiWorkspace]) -> usize {
        let mut locked = 0usize;
        for ws in workspaces.iter_mut() {
            if ws.biometric_lock_on_blur && !ws.locked_by_biometric {
                ws.locked_by_biometric = true;
                self.locked_workspace_ids.insert(ws.id.clone());
                locked += 1;
            }
        }
        locked
    }

    /// Unlocks a biometric Space after authentication succeeds.
    pub fn unlock(&mut self, workspace_id: &str, workspaces: &mut [GpuiWorkspace]) -> bool {
        self.locked_workspace_ids.remove(workspace_id);
        if self.prompt_active_workspace_id.as_deref() == Some(workspace_id) {
            self.prompt_active_workspace_id = None;
        }
        for ws in workspaces.iter_mut() {
            if ws.id == workspace_id {
                ws.locked_by_biometric = false;
                return true;
            }
        }
        false
    }

    /// Returns redacted tab presentation metadata when the owning workspace is locked.
    pub fn redact_tab(&self, tab: &GpuiTab) -> RedactedTabView {
        if self.is_locked(&tab.workspace_id) {
            RedactedTabView {
                id: tab.id.clone(),
                title: "Locked Space".to_string(),
                url: "aether://locked".to_string(),
                workspace_id: tab.workspace_id.clone(),
                container_color: tab.container_color.clone(),
                is_redacted: true,
            }
        } else {
            RedactedTabView {
                id: tab.id.clone(),
                title: tab.title.clone(),
                url: tab.url.clone(),
                workspace_id: tab.workspace_id.clone(),
                container_color: tab.container_color.clone(),
                is_redacted: false,
            }
        }
    }
}

/// Extension toolbar button descriptor mirroring `InstalledExtension` / `InstalledEngineExtension`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtensionToolbarItem {
    pub id: String,
    pub chromium_id: Option<String>,
    pub name: String,
    pub icon_text: String,
    pub icon_url: Option<String>,
    pub enabled: bool,
    pub pinned_to_toolbar: bool,
    pub has_popup: bool,
    pub has_side_panel: bool,
    pub badge_text: Option<String>,
}

impl From<&InstalledExtension> for ExtensionToolbarItem {
    fn from(ext: &InstalledExtension) -> Self {
        Self {
            id: ext.id.clone(),
            chromium_id: ext.chromium_id.clone(),
            name: ext.name.clone(),
            icon_text: ext
                .name
                .chars()
                .next()
                .map(|c| c.to_ascii_uppercase().to_string())
                .unwrap_or_else(|| "E".to_string()),
            icon_url: ext.icon_url.clone(),
            enabled: ext.enabled,
            pinned_to_toolbar: ext.pinned_to_toolbar,
            has_popup: true,
            has_side_panel: false,
            badge_text: None,
        }
    }
}

impl From<&InstalledEngineExtension> for ExtensionToolbarItem {
    fn from(ext: &InstalledEngineExtension) -> Self {
        Self {
            id: ext.chromium_id.clone(),
            chromium_id: Some(ext.chromium_id.clone()),
            name: ext.name.clone(),
            icon_text: ext
                .name
                .chars()
                .next()
                .map(|c| c.to_ascii_uppercase().to_string())
                .unwrap_or_else(|| "E".to_string()),
            icon_url: None,
            enabled: ext.enabled,
            pinned_to_toolbar: true,
            has_popup: ext.popup_path.is_some(),
            has_side_panel: ext.side_panel_path.is_some(),
            badge_text: None,
        }
    }
}

/// Classification of the current Omnibox input text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum OmniboxInputKind {
    Empty,
    InternalPage,
    Bang,
    LocalhostOrIp,
    Url,
    Search,
}

/// Classified Omnibox result with pill metadata and resolved target URL.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OmniboxClassification {
    pub kind: OmniboxInputKind,
    pub resolved_url: String,
    pub pill_label: &'static str,
}

const fn default_shield_enabled() -> bool {
    true
}

/// Interactive Omnibox state and status pills.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OmniboxState {
    pub input: String,
    pub focused: bool,
    pub default_search_engine_id: String,
    #[serde(default = "default_shield_enabled")]
    pub shield_enabled: bool,
    pub shield_blocked_count: u64,
    pub route_mode: String,
    pub zoom_percent: u16,
    pub is_https: bool,
}

impl Default for OmniboxState {
    fn default() -> Self {
        Self {
            input: "https://aetherbrowser.dev".to_string(),
            focused: false,
            default_search_engine_id: "duckduckgo".to_string(),
            shield_enabled: true,
            shield_blocked_count: 14,
            route_mode: "direct".to_string(),
            zoom_percent: 100,
            is_https: true,
        }
    }
}

impl OmniboxState {
    /// Classifies `raw` into [`OmniboxInputKind`] and resolves the navigable URL.
    pub fn classify(&self, raw: &str) -> OmniboxClassification {
        classify_omnibox_input(raw, &self.default_search_engine_id)
    }

    /// Classifies the current omnibox input buffer.
    pub fn current_classification(&self) -> OmniboxClassification {
        self.classify(&self.input)
    }
}

/// Pure function classifying Omnibox input as URL, internal page, bang, localhost/IP, or Search.
pub fn classify_omnibox_input(
    raw_input: &str,
    default_search_engine_id: &str,
) -> OmniboxClassification {
    let trimmed = raw_input.trim();
    if trimmed.is_empty() {
        return OmniboxClassification {
            kind: OmniboxInputKind::Empty,
            resolved_url: resolve_omnibox_input("", default_search_engine_id),
            pill_label: "New Tab",
        };
    }

    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("aether://") || lower == "about:blank" {
        return OmniboxClassification {
            kind: OmniboxInputKind::InternalPage,
            resolved_url: resolve_omnibox_input(trimmed, default_search_engine_id),
            pill_label: "Aether",
        };
    }

    let resolved = resolve_omnibox_input(trimmed, default_search_engine_id);

    if trimmed.starts_with('!') && trimmed.split_once(char::is_whitespace).is_some() {
        // Check if resolve_omnibox_input matched a bang rather than falling back to default search
        let default_search = resolve_omnibox_input(
            trimmed.split_once(char::is_whitespace).map_or("", |x| x.1),
            default_search_engine_id,
        );
        if resolved != default_search && !resolved.contains(&url_encode_bang_probe(trimmed)) {
            return OmniboxClassification {
                kind: OmniboxInputKind::Bang,
                resolved_url: resolved,
                pill_label: "Bang",
            };
        }
    }

    if lower.starts_with("http://") || lower.starts_with("https://") {
        let is_local = lower.starts_with("http://localhost")
            || lower.starts_with("http://127.0.0.1")
            || lower.starts_with("http://[::1]");
        return OmniboxClassification {
            kind: if is_local {
                OmniboxInputKind::LocalhostOrIp
            } else {
                OmniboxInputKind::Url
            },
            resolved_url: resolved,
            pill_label: if is_local { "Local" } else { "URL" },
        };
    }

    if resolved == format!("http://{trimmed}") {
        return OmniboxClassification {
            kind: OmniboxInputKind::LocalhostOrIp,
            resolved_url: resolved,
            pill_label: "Local",
        };
    }

    if resolved == format!("https://{trimmed}") {
        return OmniboxClassification {
            kind: OmniboxInputKind::Url,
            resolved_url: resolved,
            pill_label: "URL",
        };
    }

    OmniboxClassification {
        kind: OmniboxInputKind::Search,
        resolved_url: resolved,
        pill_label: "Search",
    }
}

fn url_encode_bang_probe(raw: &str) -> String {
    raw.replace(' ', "+")
}

/// Filter category for Command Palette (`Ctrl+K` / `Ctrl+Shift+Space`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum PaletteFilter {
    #[default]
    All,
    Tabs,
    Spaces,
    Actions,
    Pilot,
}

/// Single entry inside the Command Palette.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandPaletteItem {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub category: PaletteFilter,
    pub shortcut: Option<String>,
}

/// Command Palette overlay state respecting `AiPosture::Pure`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CommandPaletteState {
    pub is_open: bool,
    pub query: String,
    pub filter: PaletteFilter,
    pub selected_index: usize,
}

impl CommandPaletteState {
    /// Returns visible filter tabs, hiding `PaletteFilter::Pilot` when `ai_posture == AiPosture::Pure`.
    pub fn available_filters(ai_posture: AiPosture) -> Vec<PaletteFilter> {
        let mut filters = vec![
            PaletteFilter::All,
            PaletteFilter::Tabs,
            PaletteFilter::Spaces,
            PaletteFilter::Actions,
        ];
        if !matches!(ai_posture, AiPosture::Pure) {
            filters.push(PaletteFilter::Pilot);
        }
        filters
    }

    /// Collects matching items across open tabs, spaces, chrome actions, and (when active) Pilot.
    pub fn matching_items(&self, shell: &GpuiShellState) -> Vec<CommandPaletteItem> {
        let mut items = Vec::new();
        let q = self.query.trim().to_ascii_lowercase();

        if matches!(self.filter, PaletteFilter::All | PaletteFilter::Tabs) {
            for tab in &shell.tabs {
                let redacted = shell.locked_spaces.redact_tab(tab);
                items.push(CommandPaletteItem {
                    id: format!("tab:{}", tab.id),
                    title: redacted.title,
                    subtitle: redacted.url,
                    category: PaletteFilter::Tabs,
                    shortcut: None,
                });
            }
        }

        if matches!(self.filter, PaletteFilter::All | PaletteFilter::Spaces) {
            for (idx, ws) in shell.workspaces.iter().enumerate() {
                items.push(CommandPaletteItem {
                    id: format!("space:{}", ws.id),
                    title: format!("Switch Space: {}", ws.name),
                    subtitle: format!("Route: {}", ws.route_mode),
                    category: PaletteFilter::Spaces,
                    shortcut: (idx < 9).then(|| format!("Alt+{}", idx + 1)),
                });
            }
        }

        if matches!(self.filter, PaletteFilter::All | PaletteFilter::Actions) {
            items.extend([
                CommandPaletteItem {
                    id: "action:toggle-compact".into(),
                    title: "Toggle 0px Auto-Hide Compact Mode".into(),
                    subtitle: "Hide sidebar & top chrome to 0px".into(),
                    category: PaletteFilter::Actions,
                    shortcut: Some("Alt+S".into()),
                },
                CommandPaletteItem {
                    id: "action:toggle-strip-scope".into(),
                    title: "Switch Tab Strip Scope (Workspace / Unified)".into(),
                    subtitle: "Show active Space or Unified multi-container strip".into(),
                    category: PaletteFilter::Actions,
                    shortcut: None,
                },
                CommandPaletteItem {
                    id: "action:split-grid4".into(),
                    title: "Toggle 4-Pane Grid Split".into(),
                    subtitle: "Cross-workspace 2x2 Grid4 split view".into(),
                    category: PaletteFilter::Actions,
                    shortcut: None,
                },
                CommandPaletteItem {
                    id: "action:cycle-theme".into(),
                    title: "Cycle Theme Preset".into(),
                    subtitle: "Switch across all 8 native GPUI themes".into(),
                    category: PaletteFilter::Actions,
                    shortcut: None,
                },
                CommandPaletteItem {
                    id: "action:cycle-chrome-style".into(),
                    title: "Cycle Chrome Layout (Spatial / Classic / Island)".into(),
                    subtitle: "Toggle vertical Spaces sidebar vs horizontal tab strip".into(),
                    category: PaletteFilter::Actions,
                    shortcut: None,
                },
                CommandPaletteItem {
                    id: "action:cycle-route".into(),
                    title: "Cycle Tunnel Route (Direct / DoH3 / DPI+ECH / Tor / WG)".into(),
                    subtitle: "Change active Space network route mode".into(),
                    category: PaletteFilter::Actions,
                    shortcut: None,
                },
            ]);
        }

        if !matches!(shell.ai_posture, AiPosture::Pure)
            && matches!(self.filter, PaletteFilter::All | PaletteFilter::Pilot)
        {
            items.push(CommandPaletteItem {
                id: "pilot:work-canvas".into(),
                title: "Open Aether Work Canvas".into(),
                subtitle: "aether://work multi-tab synthesis".into(),
                category: PaletteFilter::Pilot,
                shortcut: None,
            });
        }

        items
            .into_iter()
            .filter(|item| {
                q.is_empty()
                    || item.title.to_ascii_lowercase().contains(&q)
                    || item.subtitle.to_ascii_lowercase().contains(&q)
            })
            .collect()
    }
}

/// Geometry descriptor for a single child WebView2/CEF pane inside [`WebViewHostSlot`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WebViewPaneSlot {
    pub pane_index: usize,
    pub tab_id: Option<String>,
    pub workspace_id: Option<String>,
    pub rect: PhysicalRect,
    pub is_active: bool,
}

/// Deterministic content rect emitter docking child WebView2/CEF views cleanly
/// without Win32 `SetWindowRgn` GDI cutouts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WebViewHostSlot {
    pub container_id: ContainerId,
    pub primary_rect: PhysicalRect,
    pub split_panes: Vec<WebViewPaneSlot>,
    pub glance_rect: Option<PhysicalRect>,
    pub overlay_popup_active: bool,
    pub uses_gdi_cutouts: bool,
}

/// Complete GPUI outer shell state model.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GpuiShellState {
    pub viewport_width: f32,
    pub viewport_height: f32,
    pub dpi_scale: f32,
    pub chrome_style: ChromeStyle,
    pub compact_mode: bool,
    pub vertical_tabs: bool,
    pub vertical_collapsed: bool,
    pub vertical_rail_width: f32,
    pub bookmarks_bar_visible: bool,
    pub is_maximized: bool,
    pub is_fullscreen: bool,
    pub is_rtl: bool,
    pub persona: PersonaPreset,
    pub ai_posture: AiPosture,
    pub tab_strip_scope: TabStripScope,
    pub active_workspace_id: String,
    pub active_tab_id: Option<String>,
    pub workspaces: Vec<GpuiWorkspace>,
    pub tabs: Vec<GpuiTab>,
    pub folders: Vec<GpuiTabFolder>,
    pub split_view: SplitViewState,
    pub compact_auto_hide: CompactAutoHideState,
    pub glance: GlanceBarState,
    pub checkpoint_modal: CheckpointModalState,
    pub locked_spaces: LockedSpaceState,
    pub extensions: Vec<ExtensionToolbarItem>,
    pub omnibox: OmniboxState,
    pub command_palette: CommandPaletteState,
}

impl Default for GpuiShellState {
    fn default() -> Self {
        Self::demo_default()
    }
}

impl GpuiShellState {
    /// Creates a realistic default GPUI shell state with Spaces v2 workspaces, sample tabs,
    /// nested/live folders, and pinned extensions.
    pub fn demo_default() -> Self {
        let workspaces: Vec<GpuiWorkspace> = default_workspaces()
            .iter()
            .map(GpuiWorkspace::from_core)
            .collect();

        let tabs = vec![
            GpuiTab {
                id: "tab-ess-1".into(),
                title: "GitHub".into(),
                url: "https://github.com".into(),
                favicon_label: "G".into(),
                workspace_id: "ws-default".into(),
                container_color: "indigo".into(),
                is_private: false,
                strict_isolation: false,
                pin_tier: PinTier::Essentials,
                folder_id: None,
                is_loading: false,
                is_muted: false,
                is_audible: false,
                is_hibernated: false,
                is_suspended: false,
                is_pip: false,
                blocked_count: 3,
                last_touched_at: 100,
            },
            GpuiTab {
                id: "tab-ess-2".into(),
                title: "Linear".into(),
                url: "https://linear.app".into(),
                favicon_label: "L".into(),
                workspace_id: "ws-work".into(),
                container_color: "emerald".into(),
                is_private: false,
                strict_isolation: false,
                pin_tier: PinTier::Essentials,
                folder_id: None,
                is_loading: false,
                is_muted: false,
                is_audible: false,
                is_hibernated: false,
                is_suspended: false,
                is_pip: false,
                blocked_count: 0,
                last_touched_at: 99,
            },
            GpuiTab {
                id: "tab-ess-3".into(),
                title: "Docs".into(),
                url: "https://docs.rs".into(),
                favicon_label: "D".into(),
                workspace_id: "ws-research".into(),
                container_color: "amber".into(),
                is_private: false,
                strict_isolation: false,
                pin_tier: PinTier::Essentials,
                folder_id: None,
                is_loading: false,
                is_muted: false,
                is_audible: false,
                is_hibernated: false,
                is_suspended: false,
                is_pip: false,
                blocked_count: 1,
                last_touched_at: 98,
            },
            GpuiTab {
                id: "tab-ess-4".into(),
                title: "Mail".into(),
                url: "https://mail.proton.me".into(),
                favicon_label: "M".into(),
                workspace_id: "ws-default".into(),
                container_color: "indigo".into(),
                is_private: false,
                strict_isolation: false,
                pin_tier: PinTier::Essentials,
                folder_id: None,
                is_loading: false,
                is_muted: false,
                is_audible: false,
                is_hibernated: false,
                is_suspended: false,
                is_pip: false,
                blocked_count: 2,
                last_touched_at: 97,
            },
            GpuiTab {
                id: "tab-pin-1".into(),
                title: "Aether Architecture".into(),
                url: "https://aetherbrowser.dev/roadmap".into(),
                favicon_label: "A".into(),
                workspace_id: "ws-default".into(),
                container_color: "indigo".into(),
                is_private: false,
                strict_isolation: false,
                pin_tier: PinTier::WorkspacePinned,
                folder_id: None,
                is_loading: false,
                is_muted: false,
                is_audible: false,
                is_hibernated: false,
                is_suspended: false,
                is_pip: false,
                blocked_count: 5,
                last_touched_at: 96,
            },
            GpuiTab {
                id: "tab-folder-1".into(),
                title: "GPUI 0.3 Docs".into(),
                url: "https://gpui.rs/docs".into(),
                favicon_label: "G".into(),
                workspace_id: "ws-default".into(),
                container_color: "indigo".into(),
                is_private: false,
                strict_isolation: false,
                pin_tier: PinTier::WorkspacePinned,
                folder_id: Some("folder-rust".into()),
                is_loading: false,
                is_muted: false,
                is_audible: false,
                is_hibernated: false,
                is_suspended: false,
                is_pip: false,
                blocked_count: 0,
                last_touched_at: 95,
            },
            GpuiTab {
                id: "tab-today-1".into(),
                title: "Rust Language".into(),
                url: "https://www.rust-lang.org".into(),
                favicon_label: "R".into(),
                workspace_id: "ws-default".into(),
                container_color: "indigo".into(),
                is_private: false,
                strict_isolation: false,
                pin_tier: PinTier::Today,
                folder_id: None,
                is_loading: false,
                is_muted: false,
                is_audible: false,
                is_hibernated: false,
                is_suspended: false,
                is_pip: false,
                blocked_count: 4,
                last_touched_at: 94,
            },
            GpuiTab {
                id: "tab-work-1".into(),
                title: "Sprint Board".into(),
                url: "https://linear.app/aether/active".into(),
                favicon_label: "S".into(),
                workspace_id: "ws-work".into(),
                container_color: "emerald".into(),
                is_private: false,
                strict_isolation: false,
                pin_tier: PinTier::Today,
                folder_id: None,
                is_loading: false,
                is_muted: false,
                is_audible: true,
                is_hibernated: false,
                is_suspended: false,
                is_pip: false,
                blocked_count: 1,
                last_touched_at: 93,
            },
            GpuiTab {
                id: "tab-priv-1".into(),
                title: "Tor Check".into(),
                url: "https://check.torproject.org".into(),
                favicon_label: "T".into(),
                workspace_id: "ws-private".into(),
                container_color: "violet".into(),
                is_private: true,
                strict_isolation: true,
                pin_tier: PinTier::Today,
                folder_id: None,
                is_loading: false,
                is_muted: false,
                is_audible: false,
                is_hibernated: false,
                is_suspended: false,
                is_pip: false,
                blocked_count: 9,
                last_touched_at: 92,
            },
        ];

        let folders = vec![
            GpuiTabFolder {
                id: "folder-rust".into(),
                name: "Rust & GPUI".into(),
                workspace_id: "ws-default".into(),
                parent_folder_id: None,
                color: Some("indigo".into()),
                collapsed: false,
                is_live: false,
                live_source_label: None,
                live_items: Vec::new(),
            },
            GpuiTabFolder {
                id: "folder-gh-pr".into(),
                name: "GitHub PRs (Live)".into(),
                workspace_id: "ws-default".into(),
                parent_folder_id: Some("folder-rust".into()),
                color: Some("emerald".into()),
                collapsed: false,
                is_live: true,
                live_source_label: Some("github-pr".into()),
                live_items: vec![LiveFolderItem {
                    id: "lf-1".into(),
                    folder_id: "folder-gh-pr".into(),
                    title: "feat(gpui): native outer chrome".into(),
                    url: "https://github.com/aether/browser/pull/401".into(),
                    summary: Some("0px compact + WebViewHostSlot".into()),
                    published_at: 1000,
                    unread: true,
                }],
            },
        ];

        let extensions = vec![ExtensionToolbarItem {
            id: "ext-ubo".into(),
            chromium_id: Some("cjpalhdlnbpafiamejdnhcphjbkeiagm".into()),
            name: "uBlock Origin".into(),
            icon_text: "U".into(),
            icon_url: None,
            enabled: true,
            pinned_to_toolbar: true,
            has_popup: true,
            has_side_panel: false,
            badge_text: Some("14".into()),
        }];

        let mut state = Self {
            viewport_width: 1400.0,
            viewport_height: 900.0,
            dpi_scale: 1.0,
            chrome_style: ChromeStyle::Spatial,
            compact_mode: false,
            vertical_tabs: true,
            vertical_collapsed: false,
            vertical_rail_width: VERTICAL_RAIL_DEFAULT_WIDTH,
            bookmarks_bar_visible: false,
            is_maximized: false,
            is_fullscreen: false,
            is_rtl: false,
            persona: PersonaPreset::Spatial,
            ai_posture: AiPosture::Assist,
            tab_strip_scope: TabStripScope::Workspace,
            active_workspace_id: "ws-default".into(),
            active_tab_id: Some("tab-pin-1".into()),
            workspaces,
            tabs,
            folders,
            split_view: SplitViewState::default(),
            compact_auto_hide: CompactAutoHideState::default(),
            glance: GlanceBarState::default(),
            checkpoint_modal: CheckpointModalState::default(),
            locked_spaces: LockedSpaceState::default(),
            extensions,
            omnibox: OmniboxState::default(),
            command_palette: CommandPaletteState::default(),
        };
        state.locked_spaces.sync_from_workspaces(&state.workspaces);
        state
    }

    /// Returns the currently active workspace, if found.
    pub fn active_workspace(&self) -> Option<&GpuiWorkspace> {
        self.workspaces
            .iter()
            .find(|w| w.id == self.active_workspace_id)
    }

    /// Returns the currently active tab, if found.
    pub fn active_tab(&self) -> Option<&GpuiTab> {
        self.active_tab_id
            .as_ref()
            .and_then(|id| self.tabs.iter().find(|t| &t.id == id))
    }

    /// Filters tabs according to `tab_strip_scope`, strictly hiding Private, Strict-Isolation,
    /// and Biometric-Locked tabs from the Unified strip.
    pub fn visible_strip_tabs(&self) -> Vec<&GpuiTab> {
        let ws_map: HashMap<&str, &GpuiWorkspace> =
            self.workspaces.iter().map(|w| (w.id.as_str(), w)).collect();

        match self.tab_strip_scope {
            TabStripScope::Workspace => self
                .tabs
                .iter()
                .filter(|t| t.workspace_id == self.active_workspace_id)
                .collect(),
            TabStripScope::Unified => self
                .tabs
                .iter()
                .filter(|t| {
                    if t.is_private || t.strict_isolation {
                        return false;
                    }
                    if self.locked_spaces.is_locked(&t.workspace_id) {
                        return false;
                    }
                    ws_map
                        .get(t.workspace_id.as_str())
                        .is_none_or(|w| !w.is_unified_hidden())
                })
                .collect(),
        }
    }

    /// Global Essentials tabs (up to 4 top tiles shared across non-private Spaces).
    pub fn essentials_tabs(&self) -> Vec<&GpuiTab> {
        if self.active_workspace().is_some_and(|w| w.is_private) {
            return Vec::new();
        }
        self.tabs
            .iter()
            .filter(|t| t.pin_tier == PinTier::Essentials && !t.is_private && !t.strict_isolation)
            .take(4)
            .collect()
    }

    /// Workspace Pinned tabs visible in the current strip scope (excluding Essentials & folded).
    pub fn pinned_tabs(&self) -> Vec<&GpuiTab> {
        self.visible_strip_tabs()
            .into_iter()
            .filter(|t| t.pin_tier == PinTier::WorkspacePinned && t.folder_id.is_none())
            .collect()
    }

    /// Today (unpinned ephemeral) tabs visible in the current strip scope.
    pub fn today_tabs(&self) -> Vec<&GpuiTab> {
        self.visible_strip_tabs()
            .into_iter()
            .filter(|t| t.pin_tier == PinTier::Today && t.folder_id.is_none())
            .collect()
    }

    /// Folders belonging to the active workspace (or all non-restricted workspaces in Unified mode),
    /// with computed visual nesting depth clamped to `<= 3` (4 levels: `0..=3`).
    pub fn visible_folders_with_depth(&self) -> Vec<(&GpuiTabFolder, usize)> {
        let folder_map: HashMap<&str, &GpuiTabFolder> =
            self.folders.iter().map(|f| (f.id.as_str(), f)).collect();
        let ws_map: HashMap<&str, &GpuiWorkspace> =
            self.workspaces.iter().map(|w| (w.id.as_str(), w)).collect();

        let mut out = Vec::new();
        for folder in &self.folders {
            let visible = match self.tab_strip_scope {
                TabStripScope::Workspace => folder.workspace_id == self.active_workspace_id,
                TabStripScope::Unified => {
                    !self.locked_spaces.is_locked(&folder.workspace_id)
                        && ws_map
                            .get(folder.workspace_id.as_str())
                            .is_none_or(|w| !w.is_unified_hidden())
                }
            };
            if !visible {
                continue;
            }
            let mut depth = 0usize;
            let mut cursor = folder.parent_folder_id.as_deref();
            let mut seen = HashSet::new();
            while let Some(pid) = cursor {
                if !seen.insert(pid) || depth >= 3 {
                    break;
                }
                depth += 1;
                cursor = folder_map
                    .get(pid)
                    .and_then(|parent| parent.parent_folder_id.as_deref());
            }
            out.push((folder, depth.min(3)));
        }
        out
    }

    /// Solves [`ShellLayout`] honoring `0px` auto-hide compact mode (`sidebar_auto_hide` and
    /// `compact_top_bar_auto_hide`).
    pub fn solve_shell_layout(&self) -> ShellLayout {
        let top_hidden = !self.compact_auto_hide.top_bar_occupies_layout();
        let sidebar_hidden = !self.compact_auto_hide.sidebar_occupies_layout();

        let config = ShellLayoutConfig {
            viewport_width: self.viewport_width,
            viewport_height: self.viewport_height,
            dpi_scale: self.dpi_scale,
            chrome_style: self.chrome_style,
            compact_mode: self.compact_mode,
            zen_mode: self.is_fullscreen || top_hidden,
            is_maximized: self.is_maximized,
            is_fullscreen: self.is_fullscreen,
            vertical_tabs: self.vertical_tabs && !sidebar_hidden,
            vertical_collapsed: self.vertical_collapsed,
            vertical_rail_width: self.vertical_rail_width,
            bookmarks_bar_visible: self.bookmarks_bar_visible && !top_hidden,
            split_enabled: self.split_view.enabled,
            split_ratio: self.split_view.ratio as f32,
            tab_count: self.visible_strip_tabs().len().max(1),
            pinned_count: self.pinned_tabs().len(),
            modal_overlay_active: self.command_palette.is_open || self.checkpoint_modal.is_open,
            is_rtl: self.is_rtl,
        };
        let mut layout = config.solve();

        // When only the sidebar is 0px-hidden while top bar stays visible, zero out left inset
        // (already handled by `vertical_tabs: self.vertical_tabs && !sidebar_hidden`).
        // When top bar is 0px-hidden (`zen_mode = true`) while vertical sidebar is still pinned,
        // reserve the vertical rail on the left edge so WebViewHostSlot does not overlap it!
        if top_hidden
            && !self.is_fullscreen
            && !sidebar_hidden
            && (self.vertical_tabs || matches!(self.chrome_style, ChromeStyle::Spatial))
        {
            let rail_w = if self.vertical_collapsed {
                VERTICAL_RAIL_COLLAPSED_WIDTH
            } else {
                self.vertical_rail_width.clamp(180.0, 360.0)
            }
            .min(self.viewport_width.max(0.0));
            if self.is_rtl {
                layout.content_insets.right = rail_w.round() as i32;
            } else {
                layout.content_insets.left = rail_w.round() as i32;
            }
        }
        layout
    }

    /// Emits exact [`WebViewHostSlot`] bounds for docking WebView2/CEF child views cleanly
    /// without Win32 `SetWindowRgn` GDI cutouts.
    pub fn compute_webview_host_slot(&self) -> WebViewHostSlot {
        let layout = self.solve_shell_layout();
        let scale = if self.dpi_scale.is_finite() && self.dpi_scale > 0.0 {
            self.dpi_scale.clamp(0.5, 4.0)
        } else {
            1.0
        };

        let single = layout.compute_single_bounds();
        let primary_rect = to_physical_rect(single, scale);

        let split_panes = if self.split_view.enabled {
            let bounds = self.split_view.compute_bounds(&layout);
            bounds
                .panes
                .into_iter()
                .enumerate()
                .map(|(idx, rect)| {
                    let slot = self.split_view.panes.get(idx);
                    WebViewPaneSlot {
                        pane_index: idx,
                        tab_id: slot.and_then(|s| s.tab_id.clone()),
                        workspace_id: slot.and_then(|s| s.workspace_id.clone()),
                        rect: to_physical_rect(rect, scale),
                        is_active: idx == self.split_view.active_pane_index,
                    }
                })
                .collect()
        } else {
            vec![WebViewPaneSlot {
                pane_index: 0,
                tab_id: self.active_tab_id.clone(),
                workspace_id: Some(self.active_workspace_id.clone()),
                rect: primary_rect,
                is_active: true,
            }]
        };

        let glance_rect = if self.glance.is_open {
            let pad_x = (single.width as f32 * 0.08).round() as i32;
            let pad_y = (single.height as f32 * 0.07).round() as i32;
            let w = (single.width - pad_x * 2).max(320.min(single.width));
            let h = (single.height - pad_y * 2).max(240.min(single.height));
            Some(to_physical_rect(
                aether_core::layout::Rect {
                    x: single.x + pad_x,
                    y: single.y + pad_y,
                    width: w,
                    height: h,
                },
                scale,
            ))
        } else {
            None
        };

        let container_id = ContainerId::new(&self.active_workspace_id)
            .unwrap_or_else(|_| ContainerId::new("ws-default").expect("valid container id"));

        WebViewHostSlot {
            container_id,
            primary_rect,
            split_panes,
            glance_rect,
            overlay_popup_active: self.command_palette.is_open || self.checkpoint_modal.is_open,
            uses_gdi_cutouts: false,
        }
    }

    /// Switches active workspace and updates `active_tab_id` + omnibox URL & route mode.
    pub fn select_workspace(&mut self, workspace_id: &str) {
        let Some(ws) = self
            .workspaces
            .iter()
            .find(|w| w.id == workspace_id)
            .cloned()
        else {
            return;
        };
        self.active_workspace_id = workspace_id.to_string();
        self.omnibox.route_mode = ws.route_mode;
        if let Some(first_tab) = self
            .tabs
            .iter()
            .find(|t| t.workspace_id == workspace_id)
            .cloned()
        {
            self.active_tab_id = Some(first_tab.id);
            if !self.locked_spaces.is_locked(workspace_id) {
                self.omnibox.input = first_tab.url;
            }
        }
    }

    /// Activates a tab by ID and synchronizes omnibox URL (redacted if locked).
    pub fn select_tab(&mut self, tab_id: &str) {
        if let Some(tab) = self.tabs.iter().find(|t| t.id == tab_id).cloned() {
            self.active_tab_id = Some(tab.id.clone());
            self.active_workspace_id = tab.workspace_id.clone();
            let redacted = self.locked_spaces.redact_tab(&tab);
            self.omnibox.input = redacted.url;
        }
    }

    /// Opens a new tab in the active workspace and focuses it.
    pub fn open_new_tab(&mut self, raw_url: &str) -> String {
        let classification = self.omnibox.classify(raw_url);
        let ws = self.active_workspace().cloned();
        let (color, is_private, strict) = ws
            .map(|w| (w.color, w.is_private, w.strict_isolation))
            .unwrap_or_else(|| ("indigo".into(), false, false));

        let id = format!("tab-{}", self.tabs.len() + 1);
        let title = if classification.resolved_url == "aether://newtab" {
            "New Tab".to_string()
        } else {
            classification.resolved_url.clone()
        };
        let favicon_label = derive_badge_char(&title, &classification.resolved_url);
        self.tabs.push(GpuiTab {
            id: id.clone(),
            title,
            url: classification.resolved_url.clone(),
            favicon_label,
            workspace_id: self.active_workspace_id.clone(),
            container_color: color,
            is_private,
            strict_isolation: strict,
            pin_tier: PinTier::Today,
            folder_id: None,
            is_loading: false,
            is_muted: false,
            is_audible: false,
            is_hibernated: false,
            is_suspended: false,
            is_pip: false,
            blocked_count: 0,
            last_touched_at: 200,
        });
        self.active_tab_id = Some(id.clone());
        self.omnibox.input = classification.resolved_url;
        id
    }

    /// Toggles `0px` Auto-Hide Compact Mode (`Alt+S`) across sidebar & top bar.
    pub fn toggle_compact_auto_hide(&mut self) {
        let next = !(self.compact_auto_hide.sidebar_auto_hide
            || self.compact_auto_hide.compact_top_bar_auto_hide);
        self.compact_auto_hide.sidebar_auto_hide = next;
        self.compact_auto_hide.compact_top_bar_auto_hide = next;
        self.compact_auto_hide.sidebar_revealed = false;
        self.compact_auto_hide.top_bar_revealed = false;
    }

    /// Toggles between `TabStripScope::Workspace` and `TabStripScope::Unified`.
    pub fn toggle_tab_strip_scope(&mut self) {
        self.tab_strip_scope = match self.tab_strip_scope {
            TabStripScope::Workspace => TabStripScope::Unified,
            TabStripScope::Unified => TabStripScope::Workspace,
        };
    }

    /// Expands the active Glance peek into a real tab (`0ms` WebView handoff semantics).
    pub fn expand_glance_to_tab(&mut self) -> Option<String> {
        if !self.glance.is_open {
            return None;
        }
        let url = self.glance.url.clone();
        self.glance.close();
        Some(self.open_new_tab(&url))
    }

    /// Opens the active Glance peek alongside the current tab in 2-pane split view.
    pub fn open_glance_in_split(&mut self) -> Option<String> {
        let source_tab = self
            .glance
            .source_tab_id
            .clone()
            .or_else(|| self.active_tab_id.clone());
        let source_ws = self.active_workspace_id.clone();
        let new_tab_id = self.expand_glance_to_tab()?;
        self.split_view.enabled = true;
        self.split_view.layout = SplitLayoutPreset::Cols2;
        self.split_view.panes = vec![
            SplitPaneSlot {
                tab_id: source_tab,
                workspace_id: Some(source_ws.clone()),
            },
            SplitPaneSlot {
                tab_id: Some(new_tab_id.clone()),
                workspace_id: Some(source_ws),
            },
        ];
        self.split_view.active_pane_index = 1;
        Some(new_tab_id)
    }

    /// Applies split divider width constant consistently.
    pub const fn split_divider_width() -> f32 {
        SPLIT_DIVIDER_WIDTH
    }
}

fn to_physical_rect(rect: aether_core::layout::Rect, scale: f32) -> PhysicalRect {
    PhysicalRect {
        x: (rect.x as f32 * scale).round() as i32,
        y: (rect.y as f32 * scale).round() as i32,
        width: ((rect.width.max(0) as f32) * scale).round().max(0.0) as u32,
        height: ((rect.height.max(0) as f32) * scale).round().max(0.0) as u32,
        scale_factor: scale,
    }
}

fn derive_badge_char(title: &str, url: &str) -> String {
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
