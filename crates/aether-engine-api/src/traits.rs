use crate::types::{
    ContainerId, ContainerSpec, EngineCapabilities, EngineError, EngineKind,
    ExtensionInstallRequest, ExtensionSurfaceSpec, InstalledEngineExtension, NetworkInterceptor,
    PhysicalRect, TabCreateSpec, TabLifecycleState,
};
use std::sync::Arc;

/// Extension host contract exposed by engines that support WebExtensions / CWS parity.
pub trait ExtensionHostBackend: Send + Sync {
    /// Returns `true` if Manifest V2 opt-in extensions are supported by this host.
    fn supports_mv2(&self) -> bool;

    /// Loads an unpacked extension into the specified container profile.
    fn load_extension(
        &self,
        request: ExtensionInstallRequest,
    ) -> Result<InstalledEngineExtension, EngineError>;

    /// Unloads and removes an extension by its 32-character Chromium ID.
    fn unload_extension(
        &self,
        container_id: &ContainerId,
        chromium_id: &str,
    ) -> Result<(), EngineError>;

    /// Enables or disables a loaded extension without deleting its data.
    fn set_extension_enabled(
        &self,
        container_id: &ContainerId,
        chromium_id: &str,
        enabled: bool,
    ) -> Result<(), EngineError>;

    /// Lists all extensions loaded in `container_id`.
    fn list_extensions(
        &self,
        container_id: &ContainerId,
    ) -> Result<Vec<InstalledEngineExtension>, EngineError>;

    /// Opens or resolves an extension `chrome.action` popup surface.
    fn open_action_popup(
        &self,
        container_id: &ContainerId,
        chromium_id: &str,
    ) -> Result<ExtensionSurfaceSpec, EngineError>;

    /// Opens or resolves an extension `chrome.sidePanel` surface.
    fn open_side_panel(
        &self,
        container_id: &ContainerId,
        chromium_id: &str,
        tab_id: &str,
    ) -> Result<ExtensionSurfaceSpec, EngineError>;
}

/// Canonical browser engine backend trait (`CEF Chrome Runtime`, `WebView2`, or `WebKit`).
pub trait BrowserEngineBackend: Send + Sync {
    /// Returns the engine implementation kind.
    fn engine_kind(&self) -> EngineKind;

    /// Returns static capabilities supported by this engine.
    fn capabilities(&self) -> EngineCapabilities;

    /// Creates or updates an isolated container / request context.
    fn ensure_container(&self, spec: &ContainerSpec) -> Result<(), EngineError>;

    /// Destroys a container and releases its ephemeral state.
    fn destroy_container(&self, container_id: &ContainerId) -> Result<(), EngineError>;

    /// Creates a new browser tab inside the target container.
    fn create_tab(&self, spec: TabCreateSpec) -> Result<(), EngineError>;

    /// Creates an on-demand `aether://` WebUI view (0 MB RAM once closed).
    fn create_webui_view(&self, spec: TabCreateSpec) -> Result<(), EngineError>;

    /// Tier-2 tab destruction: tears down renderer processes and releases tab handles.
    fn destroy_tab(&self, tab_id: &str) -> Result<(), EngineError>;

    /// Tier-1 tab suspension: throttles/freezes background page while preserving DOM state.
    fn suspend_tab(&self, tab_id: &str) -> Result<TabLifecycleState, EngineError>;

    /// Transitions a tab to [`TabLifecycleState::Hibernated`] (renderer discarded, URL kept).
    fn hibernate_tab(&self, tab_id: &str) -> Result<TabLifecycleState, EngineError>;

    /// Wakes a suspended or hibernated tab back to [`TabLifecycleState::Active`].
    fn resume_tab(&self, tab_id: &str) -> Result<TabLifecycleState, EngineError>;

    /// Reparents an existing tab to a new container/host window and updates its bounds.
    fn reparent_tab(
        &self,
        tab_id: &str,
        new_container: Option<&ContainerId>,
        new_bounds: PhysicalRect,
    ) -> Result<(), EngineError>;

    /// Navigates an existing tab to `url`.
    fn navigate(&self, tab_id: &str, url: &str) -> Result<(), EngineError>;

    /// Updates physical pixel bounds for a tab (e.g. split view resize or compact mode toggle).
    fn set_bounds(&self, tab_id: &str, bounds: PhysicalRect) -> Result<(), EngineError>;

    /// Installs or clears the synchronous network request interceptor.
    fn set_network_interceptor(
        &self,
        interceptor: Option<Arc<dyn NetworkInterceptor>>,
    ) -> Result<(), EngineError>;

    /// Hints the engine to enter or exit low-memory pressure mode.
    fn set_memory_target_low(&self, low_memory: bool) -> Result<(), EngineError>;

    /// Captures a scaled PNG thumbnail preview of the tab viewport.
    fn capture_preview_png(
        &self,
        tab_id: &str,
        max_width: u32,
        max_height: u32,
    ) -> Result<Vec<u8>, EngineError>;

    /// Queries the current lifecycle state of `tab_id`.
    fn tab_state(&self, tab_id: &str) -> Result<TabLifecycleState, EngineError>;

    /// Returns the optional extension host backend if the engine supports extensions.
    fn extension_host(&self) -> Option<&dyn ExtensionHostBackend>;
}
