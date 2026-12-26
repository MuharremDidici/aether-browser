//! Pure-Rust GPUI shell state model mirroring Aether v4+ tabs, Spaces v2,
//! 2–4 pane split views, `0px` auto-hide compact mode, Glance peek,
//! HITL Tier-3 checkpoints, biometric Space locking, extensions toolbar,
//! Omnibox classification, and `WebViewHostSlot` content rect emission.

mod demo;
mod models;
mod omnibox_palette;
mod overlays;

pub use models::{
    GpuiTab, GpuiTabFolder, GpuiWorkspace, PinTier, RedactedTabView, SplitViewState, TabStripScope,
};
pub use omnibox_palette::{
    CommandPaletteItem, CommandPaletteState, OmniboxClassification, OmniboxInputKind, OmniboxState,
    PaletteFilter, classify_omnibox_input,
};
pub use overlays::{
    CheckpointModalState, CompactAutoHideState, ExtensionToolbarItem, GlanceBarState,
    LockedSpaceState, WebViewHostSlot, WebViewPaneSlot,
};

use aether_core::models::{AiPosture, PersonaPreset, SplitLayoutPreset, SplitPaneSlot};
use aether_engine_api::{ContainerId, PhysicalRect};
use aether_shell_native::layout::{
    SPLIT_DIVIDER_WIDTH, VERTICAL_RAIL_COLLAPSED_WIDTH, VERTICAL_RAIL_MAX_WIDTH,
};
use aether_shell_native::{ChromeStyle, ShellLayout, ShellLayoutConfig};
use models::derive_badge_char;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_TAB_SEQ: AtomicU64 = AtomicU64::new(1);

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
                self.vertical_rail_width
                    .clamp(180.0, VERTICAL_RAIL_MAX_WIDTH)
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

    fn sync_omnibox_security(&mut self, url: &str) {
        self.omnibox.is_https = url.trim().to_ascii_lowercase().starts_with("https://");
    }

    /// Switches active workspace and updates `active_tab_id` + omnibox URL, HTTPS flag & route mode.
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
                self.sync_omnibox_security(&first_tab.url);
                self.omnibox.input = first_tab.url;
            } else {
                self.omnibox.is_https = false;
            }
        } else {
            self.active_tab_id = None;
            self.omnibox.input.clear();
            self.omnibox.is_https = false;
        }
    }

    /// Activates a tab by ID and synchronizes omnibox URL, HTTPS flag & route mode (redacted if locked).
    pub fn select_tab(&mut self, tab_id: &str) {
        if let Some(tab) = self.tabs.iter().find(|t| t.id == tab_id).cloned() {
            self.active_tab_id = Some(tab.id.clone());
            self.active_workspace_id = tab.workspace_id.clone();
            if let Some(ws) = self
                .workspaces
                .iter()
                .find(|w| w.id == tab.workspace_id)
                .cloned()
            {
                self.omnibox.route_mode = ws.route_mode;
            }
            let redacted = self.locked_spaces.redact_tab(&tab);
            self.sync_omnibox_security(&redacted.url);
            self.omnibox.input = redacted.url;
        }
    }

    /// Opens a new tab in the active workspace and focuses it using a monotonic tab ID.
    pub fn open_new_tab(&mut self, raw_url: &str) -> String {
        let classification = self.omnibox.classify(raw_url);
        let ws = self.active_workspace().cloned();
        let (color, is_private, strict) = ws
            .map(|w| (w.color, w.is_private, w.strict_isolation))
            .unwrap_or_else(|| ("indigo".into(), false, false));

        let seq = NEXT_TAB_SEQ.fetch_add(1, Ordering::Relaxed);
        let id = format!("tab-gpui-{seq}");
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
        self.sync_omnibox_security(&classification.resolved_url);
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
