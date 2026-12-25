//! Extension UI/API bridges (`chrome.action`, `chrome.sidePanel`, `chrome.tabs`,
//! `contextMenus`, `commands`, `omnibox`) with container isolation enforcement.

use super::{validate_zip_entry_path, CwsError, ACTION_POPUP_LATENCY_BUDGET_MS};
use aether_engine_api::{
    ContainerId, ContainerSpec, ExtensionSurfaceSpec, InstalledEngineExtension,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Validates an extension-relative HTML surface path (popup or side panel), rejecting
/// traversal segments (`..`), backslashes, NUL bytes, absolute paths, and unsafe URL schemes.
pub fn validate_extension_surface_path(raw: &str) -> Result<String, CwsError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(CwsError::InvalidUrl(
            "extension surface path cannot be empty".to_string(),
        ));
    }
    if trimmed.contains('\0') || trimmed.contains('\\') || trimmed.contains(':') {
        return Err(CwsError::InvalidUrl(format!(
            "extension surface path contains unsafe characters or scheme: '{raw}'"
        )));
    }
    if trimmed.starts_with('/') || trimmed.starts_with("//") {
        // Allow single leading `/` inside `chrome-extension://<id>/...`, reject protocol-relative `//`.
        if trimmed.starts_with("//") {
            return Err(CwsError::InvalidUrl(format!(
                "extension surface path cannot be protocol-relative: '{raw}'"
            )));
        }
    }
    let normalized = trimmed.trim_start_matches('/');
    let path_only = normalized
        .split(['?', '#'])
        .next()
        .unwrap_or(normalized);
    if path_only.is_empty() {
        return Err(CwsError::InvalidUrl(format!(
            "extension surface path missing file component: '{raw}'"
        )));
    }
    let (_, is_dir) = validate_zip_entry_path(path_only)?;
    if is_dir {
        return Err(CwsError::InvalidUrl(format!(
            "extension surface path must refer to a file, not directory: '{raw}'"
        )));
    }
    Ok(normalized.to_string())
}

/// Host descriptor for `chrome.action` popups with `extension-views-excluded` 2s stall mitigation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtensionActionPopupHost {
    /// Owning 32-char Chromium extension ID.
    pub chromium_id: String,
    /// Target container ID.
    pub container_id: ContainerId,
    /// Resolved `chrome-extension://<id>/<default_popup>` URL.
    pub popup_url: String,
    /// Suggested initial width (logical px).
    pub preferred_width: u32,
    /// Suggested initial height (logical px).
    pub preferred_height: u32,
    /// Opens inside a native tool/panel window (`WS_EX_TOOLWINDOW` / `NSPanel` / `xdg_popup`).
    pub use_native_tool_window: bool,
    /// Enables the `extension-views-excluded` CEF patch eliminating the 2,000 ms popup open stall.
    pub extension_views_excluded_fix: bool,
    /// Target open latency budget (`<= 35 ms`).
    pub max_open_latency_budget_ms: u32,
}

impl ExtensionActionPopupHost {
    /// Builds a popup host descriptor for `ext` inside `container_id`.
    pub fn for_extension(
        container_id: &ContainerId,
        ext: &InstalledEngineExtension,
        extension_views_excluded_fix: bool,
    ) -> Result<Self, CwsError> {
        let popup = ext.popup_path.as_deref().ok_or_else(|| {
            CwsError::NotFound(format!(
                "extension '{}' defines no action default_popup",
                ext.chromium_id
            ))
        })?;
        let trimmed = validate_extension_surface_path(popup)?;
        Ok(Self {
            chromium_id: ext.chromium_id.clone(),
            container_id: container_id.clone(),
            popup_url: format!("chrome-extension://{}/{trimmed}", ext.chromium_id),
            preferred_width: 380,
            preferred_height: 520,
            use_native_tool_window: true,
            extension_views_excluded_fix,
            max_open_latency_budget_ms: ACTION_POPUP_LATENCY_BUDGET_MS,
        })
    }

    /// Converts this descriptor into the canonical [`ExtensionSurfaceSpec`].
    pub fn to_surface_spec(&self) -> ExtensionSurfaceSpec {
        ExtensionSurfaceSpec {
            chromium_id: self.chromium_id.clone(),
            surface_url: self.popup_url.clone(),
            preferred_width: self.preferred_width,
            preferred_height: self.preferred_height,
        }
    }
}

/// Resolved `chrome.sidePanel` route for a container/extension/tab tuple.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SidePanelRoute {
    pub container_id: ContainerId,
    pub chromium_id: String,
    pub tab_id: String,
    pub surface_url: String,
    pub enabled: bool,
}

/// Per-extension/tab `chrome.sidePanel` options override.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct SidePanelOverride {
    path: Option<String>,
    enabled: bool,
}

/// Routes `chrome.sidePanel` requests across containers and per-tab overrides.
#[derive(Debug, Default)]
pub struct SidePanelRouter {
    tab_overrides: HashMap<(ContainerId, String, String), SidePanelOverride>,
    global_overrides: HashMap<(ContainerId, String), SidePanelOverride>,
}

impl SidePanelRouter {
    pub fn new() -> Self {
        Self::default()
    }

    /// Applies `chrome.sidePanel.setOptions(...)` either globally for the container or for `tab_id`,
    /// rejecting unsafe or traversing extension surface paths.
    pub fn set_options(
        &mut self,
        container_id: &ContainerId,
        chromium_id: &str,
        tab_id: Option<&str>,
        path: Option<String>,
        enabled: bool,
    ) -> Result<(), CwsError> {
        let normalized_path = match path {
            Some(p) => Some(validate_extension_surface_path(&p)?),
            None => None,
        };
        let entry = SidePanelOverride {
            path: normalized_path,
            enabled,
        };
        if let Some(tid) = tab_id {
            self.tab_overrides.insert(
                (
                    container_id.clone(),
                    chromium_id.to_string(),
                    tid.to_string(),
                ),
                entry,
            );
        } else {
            self.global_overrides
                .insert((container_id.clone(), chromium_id.to_string()), entry);
        }
        Ok(())
    }

    /// Removes all global and per-tab side-panel overrides for an unloaded extension.
    pub fn remove_extension(&mut self, container_id: &ContainerId, chromium_id: &str) {
        self.global_overrides
            .remove(&(container_id.clone(), chromium_id.to_string()));
        self.tab_overrides
            .retain(|(cid, eid, _), _| !(cid == container_id && eid == chromium_id));
    }

    /// Removes all side-panel overrides belonging to a destroyed container.
    pub fn remove_container(&mut self, container_id: &ContainerId) {
        self.global_overrides
            .retain(|(cid, _), _| cid != container_id);
        self.tab_overrides
            .retain(|(cid, _, _), _| cid != container_id);
    }

    /// Resolves the side panel surface for `(container_id, ext, tab_id)`.
    pub fn resolve(
        &self,
        container_id: &ContainerId,
        ext: &InstalledEngineExtension,
        tab_id: &str,
    ) -> Result<SidePanelRoute, CwsError> {
        let tab_ov = self.tab_overrides.get(&(
            container_id.clone(),
            ext.chromium_id.clone(),
            tab_id.to_string(),
        ));
        let global_ov = self
            .global_overrides
            .get(&(container_id.clone(), ext.chromium_id.clone()));

        let enabled = tab_ov
            .map(|o| o.enabled)
            .or_else(|| global_ov.map(|o| o.enabled))
            .unwrap_or(true);
        if !enabled {
            return Err(CwsError::NotFound(format!(
                "sidePanel disabled for '{}' on tab '{tab_id}'",
                ext.chromium_id
            )));
        }

        let path = tab_ov
            .and_then(|o| o.path.as_deref())
            .or_else(|| global_ov.and_then(|o| o.path.as_deref()))
            .or(ext.side_panel_path.as_deref())
            .ok_or_else(|| {
                CwsError::NotFound(format!(
                    "extension '{}' defines no side_panel path",
                    ext.chromium_id
                ))
            })?;

        let trimmed = validate_extension_surface_path(path)?;
        Ok(SidePanelRoute {
            container_id: container_id.clone(),
            chromium_id: ext.chromium_id.clone(),
            tab_id: tab_id.to_string(),
            surface_url: format!("chrome-extension://{}/{trimmed}", ext.chromium_id),
            enabled: true,
        })
    }
}

/// Tab state exposed to `chrome.tabs` via [`AetherExtensionBridge`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BridgeTabSnapshot {
    pub tab_id: String,
    pub container_id: ContainerId,
    pub url: String,
    pub title: String,
    pub active: bool,
}

/// Registered `chrome.contextMenus` entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BridgeContextMenuItem {
    pub extension_id: String,
    pub menu_id: String,
    pub title: String,
    pub contexts: Vec<String>,
}

/// Registered `chrome.commands` shortcut binding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BridgeCommandBinding {
    pub extension_id: String,
    pub command_name: String,
    pub shortcut: String,
}

/// Registered `chrome.omnibox` keyword handler.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BridgeOmniboxHandler {
    pub extension_id: String,
    pub keyword: String,
}

/// Extension API bridge (`chrome.tabs`, `contextMenus`, `commands`, `omnibox`)
/// strictly enforcing container `strict_isolation` and `is_private` boundaries.
#[derive(Debug, Default)]
pub struct AetherExtensionBridge {
    context_menus: Vec<BridgeContextMenuItem>,
    commands: Vec<BridgeCommandBinding>,
    omnibox_handlers: HashMap<String, BridgeOmniboxHandler>,
}

impl AetherExtensionBridge {
    pub fn new() -> Self {
        Self::default()
    }

    /// Queries visible tabs for an extension running in `caller_container`.
    ///
    /// **Security invariant:** Tabs belonging to any `strict_isolation` or `is_private`
    /// container OTHER than `caller_container` (and ANY `strict_isolation` / `is_private`
    /// container when `caller_container` is not strictly identical and permitted) are
    /// filtered out so private/strict workspace URLs and titles never leak across extensions.
    pub fn query_tabs<'a>(
        &self,
        caller_container: &ContainerSpec,
        containers: &HashMap<ContainerId, ContainerSpec>,
        tabs: impl IntoIterator<Item = &'a BridgeTabSnapshot>,
    ) -> Vec<BridgeTabSnapshot> {
        let mut out = Vec::new();
        for tab in tabs {
            let Some(tab_container) = containers.get(&tab.container_id) else {
                continue;
            };
            if !can_extension_observe_container(caller_container, tab_container) {
                continue;
            }
            out.push(tab.clone());
        }
        out
    }

    /// Authorizes `chrome.tabs.update` / `chrome.tabs.remove` / scripting access
    /// from `caller_container` onto `target_container`.
    pub fn authorize_tab_mutation(
        &self,
        caller_container: &ContainerSpec,
        target_container: &ContainerSpec,
    ) -> Result<(), CwsError> {
        if can_extension_observe_container(caller_container, target_container) {
            Ok(())
        } else {
            Err(CwsError::IsolationViolation(format!(
                "extension in container '{}' cannot access strict/private container '{}'",
                caller_container.id, target_container.id
            )))
        }
    }

    /// Registers a `chrome.contextMenus.create` entry for `extension_id`.
    pub fn register_context_menu(&mut self, item: BridgeContextMenuItem) {
        self.context_menus
            .retain(|m| !(m.extension_id == item.extension_id && m.menu_id == item.menu_id));
        self.context_menus.push(item);
    }

    /// Lists context menu items belonging to `extension_id`.
    pub fn context_menus_for(&self, extension_id: &str) -> Vec<&BridgeContextMenuItem> {
        self.context_menus
            .iter()
            .filter(|m| m.extension_id == extension_id)
            .collect()
    }

    /// Registers a `chrome.commands` keyboard shortcut for `extension_id`.
    pub fn register_command(
        &mut self,
        extension_id: impl Into<String>,
        command_name: impl Into<String>,
        shortcut: impl Into<String>,
    ) {
        let sc = shortcut.into().trim().to_string();
        if sc.is_empty() {
            return;
        }
        let ext = extension_id.into();
        let cmd = command_name.into();
        self.commands
            .retain(|c| !(c.extension_id == ext && c.command_name == cmd));
        self.commands.push(BridgeCommandBinding {
            extension_id: ext,
            command_name: cmd,
            shortcut: sc,
        });
    }

    /// Resolves which extension owns a registered `chrome.commands` shortcut.
    pub fn resolve_command_by_shortcut(&self, shortcut: &str) -> Option<&BridgeCommandBinding> {
        let norm = shortcut.trim();
        if norm.is_empty() {
            return None;
        }
        self.commands
            .iter()
            .find(|c| c.shortcut.eq_ignore_ascii_case(norm))
    }

    /// Registers a `chrome.omnibox` keyword trigger for `extension_id`.
    pub fn register_omnibox_keyword(
        &mut self,
        extension_id: impl Into<String>,
        keyword: impl Into<String>,
    ) {
        let kw = keyword.into().trim().to_ascii_lowercase();
        if kw.is_empty() {
            return;
        }
        self.omnibox_handlers.insert(
            kw.clone(),
            BridgeOmniboxHandler {
                extension_id: extension_id.into(),
                keyword: kw,
            },
        );
    }

    /// Matches an omnibox input string (`"<keyword> <query>"`) to an extension omnibox handler.
    pub fn match_omnibox_input<'a>(
        &self,
        input: &'a str,
    ) -> Option<(&BridgeOmniboxHandler, &'a str)> {
        let trimmed = input.trim_start();
        if trimmed.is_empty() {
            return None;
        }
        let (kw, rest) = match trimmed.split_once(char::is_whitespace) {
            Some((k, r)) => (k, r.trim_start()),
            None => (trimmed, ""),
        };
        let handler = self.omnibox_handlers.get(&kw.to_ascii_lowercase())?;
        Some((handler, rest))
    }
}

/// Returns `true` iff an extension loaded in `caller` may observe/mutate tabs in `target`.
pub fn can_extension_observe_container(caller: &ContainerSpec, target: &ContainerSpec) -> bool {
    if caller.id == target.id {
        return true;
    }
    // Never cross into or out of private or strict_isolation containers.
    !(caller.is_private || caller.strict_isolation || target.is_private || target.strict_isolation)
}
