//! Compact auto-hide, Glance, checkpoint modal, biometric lock, extension toolbar, and host slot types.

use super::{GpuiTab, GpuiWorkspace, RedactedTabView};
use aether_core::models::InstalledExtension;
use aether_engine_api::{ContainerId, InstalledEngineExtension, PhysicalRect};
use aether_pilot::{ActionKind, CheckpointAuthority, CheckpointGrant, RiskTier, classify_action};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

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

    /// Issues a single-use origin-bound HMAC [`CheckpointGrant`] and closes the modal.
    pub fn approve(
        &mut self,
        authority: &CheckpointAuthority,
        now_unix: u64,
        ttl_secs: u64,
    ) -> CheckpointGrant {
        let grant = authority.issue_grant_for_origin(
            &self.tab_id,
            &self.origin,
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
