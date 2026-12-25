use crate::traits::{BrowserEngineBackend, ExtensionHostBackend};
use crate::types::{
    ContainerId, ContainerSpec, EngineCapabilities, EngineError, EngineKind,
    ExtensionInstallRequest, ExtensionSurfaceSpec, InstalledEngineExtension, NetworkInterceptor,
    PhysicalRect, TabCreateSpec, TabLifecycleState,
};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone)]
struct MockTabEntry {
    spec: TabCreateSpec,
    state: TabLifecycleState,
}

/// Portable in-memory mock implementation of [`BrowserEngineBackend`] and [`ExtensionHostBackend`].
pub struct MockEngineBackend {
    kind: EngineKind,
    capabilities: EngineCapabilities,
    containers: Mutex<HashMap<ContainerId, ContainerSpec>>,
    tabs: Mutex<HashMap<String, MockTabEntry>>,
    extensions: Mutex<HashMap<ContainerId, Vec<InstalledEngineExtension>>>,
    interceptor: Mutex<Option<Arc<dyn NetworkInterceptor>>>,
    low_memory_mode: Mutex<bool>,
}

impl MockEngineBackend {
    /// Creates a mock backend configured with realistic defaults for `kind`.
    pub fn for_kind(kind: EngineKind) -> Self {
        let capabilities = match kind {
            EngineKind::CefChromeRuntime => EngineCapabilities {
                engine: kind,
                supports_cws_extensions: true,
                supports_mv2_opt_in: true,
                supports_widevine_vmp: false,
                supports_network_interception: true,
                supports_osr_paint: true,
                supports_per_container_proxy: true,
                supports_suspend: true,
            },
            EngineKind::WebView2 => EngineCapabilities {
                engine: kind,
                supports_cws_extensions: false,
                supports_mv2_opt_in: false,
                supports_widevine_vmp: true,
                supports_network_interception: true,
                supports_osr_paint: false,
                supports_per_container_proxy: true,
                supports_suspend: true,
            },
            EngineKind::WebKit => EngineCapabilities {
                engine: kind,
                supports_cws_extensions: false,
                supports_mv2_opt_in: false,
                supports_widevine_vmp: true,
                supports_network_interception: true,
                supports_osr_paint: false,
                supports_per_container_proxy: true,
                supports_suspend: true,
            },
        };
        Self::with_capabilities(kind, capabilities)
    }

    /// Creates a mock backend with explicit capability flags.
    pub fn with_capabilities(kind: EngineKind, capabilities: EngineCapabilities) -> Self {
        Self {
            kind,
            capabilities,
            containers: Mutex::new(HashMap::new()),
            tabs: Mutex::new(HashMap::new()),
            extensions: Mutex::new(HashMap::new()),
            interceptor: Mutex::new(None),
            low_memory_mode: Mutex::new(false),
        }
    }

    /// Returns whether low-memory mode was toggled.
    pub fn is_low_memory_mode(&self) -> bool {
        *self
            .low_memory_mode
            .lock()
            .unwrap_or_else(|e| e.into_inner())
    }

    /// Returns the number of tabs currently open on this backend.
    pub fn tab_count(&self) -> usize {
        self.tabs.lock().unwrap_or_else(|e| e.into_inner()).len()
    }

    /// Returns the active URL for `tab_id` if present.
    pub fn tab_url(&self, tab_id: &str) -> Option<String> {
        self.tabs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(tab_id)
            .map(|entry| entry.spec.initial_url.clone())
    }

    /// Returns the installed network interceptor if any.
    pub fn interceptor(&self) -> Option<Arc<dyn NetworkInterceptor>> {
        self.interceptor
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
}

impl ExtensionHostBackend for MockEngineBackend {
    fn supports_mv2(&self) -> bool {
        self.capabilities.supports_mv2_opt_in
    }

    fn load_extension(
        &self,
        request: ExtensionInstallRequest,
    ) -> Result<InstalledEngineExtension, EngineError> {
        if !self.capabilities.supports_cws_extensions {
            return Err(EngineError::Unsupported(format!(
                "{:?} does not support CWS extensions",
                self.kind
            )));
        }
        if request.manifest_version == 2 && !self.capabilities.supports_mv2_opt_in {
            return Err(EngineError::Unsupported(
                "Manifest V2 opt-in is disabled".to_string(),
            ));
        }
        let chromium_id = request
            .expected_chromium_id
            .unwrap_or_else(|| "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".to_string());
        let ext = InstalledEngineExtension {
            chromium_id,
            name: format!("MockExt({})", request.unpacked_dir),
            version: "1.0.0".to_string(),
            manifest_version: request.manifest_version,
            enabled: true,
            popup_path: Some("popup.html".to_string()),
            side_panel_path: Some("sidepanel.html".to_string()),
        };
        self.extensions
            .lock()
            .map_err(|e| EngineError::BackendFailure(e.to_string()))?
            .entry(request.container_id)
            .or_default()
            .push(ext.clone());
        Ok(ext)
    }

    fn unload_extension(
        &self,
        container_id: &ContainerId,
        chromium_id: &str,
    ) -> Result<(), EngineError> {
        let mut guard = self
            .extensions
            .lock()
            .map_err(|e| EngineError::BackendFailure(e.to_string()))?;
        let list = guard
            .get_mut(container_id)
            .ok_or_else(|| EngineError::ContainerNotFound(container_id.to_string()))?;
        let before = list.len();
        list.retain(|e| e.chromium_id != chromium_id);
        if list.len() == before {
            return Err(EngineError::ExtensionError(format!(
                "extension '{chromium_id}' not found"
            )));
        }
        Ok(())
    }

    fn set_extension_enabled(
        &self,
        container_id: &ContainerId,
        chromium_id: &str,
        enabled: bool,
    ) -> Result<(), EngineError> {
        let mut guard = self
            .extensions
            .lock()
            .map_err(|e| EngineError::BackendFailure(e.to_string()))?;
        let list = guard
            .get_mut(container_id)
            .ok_or_else(|| EngineError::ContainerNotFound(container_id.to_string()))?;
        let ext = list
            .iter_mut()
            .find(|e| e.chromium_id == chromium_id)
            .ok_or_else(|| {
                EngineError::ExtensionError(format!("extension '{chromium_id}' not found"))
            })?;
        ext.enabled = enabled;
        Ok(())
    }

    fn list_extensions(
        &self,
        container_id: &ContainerId,
    ) -> Result<Vec<InstalledEngineExtension>, EngineError> {
        Ok(self
            .extensions
            .lock()
            .map_err(|e| EngineError::BackendFailure(e.to_string()))?
            .get(container_id)
            .cloned()
            .unwrap_or_default())
    }

    fn open_action_popup(
        &self,
        container_id: &ContainerId,
        chromium_id: &str,
    ) -> Result<ExtensionSurfaceSpec, EngineError> {
        let list = self.list_extensions(container_id)?;
        let ext = list
            .into_iter()
            .find(|e| e.chromium_id == chromium_id)
            .ok_or_else(|| {
                EngineError::ExtensionError(format!("extension '{chromium_id}' not found"))
            })?;
        let popup = ext.popup_path.ok_or_else(|| {
            EngineError::ExtensionError("extension defines no default_popup".to_string())
        })?;
        Ok(ExtensionSurfaceSpec {
            chromium_id: chromium_id.to_string(),
            surface_url: format!("chrome-extension://{chromium_id}/{popup}"),
            preferred_width: 380,
            preferred_height: 520,
        })
    }

    fn open_side_panel(
        &self,
        container_id: &ContainerId,
        chromium_id: &str,
        _tab_id: &str,
    ) -> Result<ExtensionSurfaceSpec, EngineError> {
        let list = self.list_extensions(container_id)?;
        let ext = list
            .into_iter()
            .find(|e| e.chromium_id == chromium_id)
            .ok_or_else(|| {
                EngineError::ExtensionError(format!("extension '{chromium_id}' not found"))
            })?;
        let panel = ext.side_panel_path.ok_or_else(|| {
            EngineError::ExtensionError("extension defines no side_panel".to_string())
        })?;
        Ok(ExtensionSurfaceSpec {
            chromium_id: chromium_id.to_string(),
            surface_url: format!("chrome-extension://{chromium_id}/{panel}"),
            preferred_width: 360,
            preferred_height: 760,
        })
    }
}

impl BrowserEngineBackend for MockEngineBackend {
    fn engine_kind(&self) -> EngineKind {
        self.kind
    }

    fn capabilities(&self) -> EngineCapabilities {
        self.capabilities.clone()
    }

    fn ensure_container(&self, spec: &ContainerSpec) -> Result<(), EngineError> {
        spec.proxy_policy.validate()?;
        self.containers
            .lock()
            .map_err(|e| EngineError::BackendFailure(e.to_string()))?
            .insert(spec.id.clone(), spec.clone());
        Ok(())
    }

    fn destroy_container(&self, container_id: &ContainerId) -> Result<(), EngineError> {
        self.containers
            .lock()
            .map_err(|e| EngineError::BackendFailure(e.to_string()))?
            .remove(container_id);
        Ok(())
    }

    fn create_tab(&self, spec: TabCreateSpec) -> Result<(), EngineError> {
        if spec.tab_id.trim().is_empty() {
            return Err(EngineError::InvalidSpec(
                "tab_id cannot be empty".to_string(),
            ));
        }
        if !self
            .containers
            .lock()
            .map_err(|e| EngineError::BackendFailure(e.to_string()))?
            .contains_key(&spec.container_id)
        {
            return Err(EngineError::ContainerNotFound(
                spec.container_id.to_string(),
            ));
        }
        let state = if spec.is_background {
            TabLifecycleState::Background
        } else {
            TabLifecycleState::Active
        };
        self.tabs
            .lock()
            .map_err(|e| EngineError::BackendFailure(e.to_string()))?
            .insert(spec.tab_id.clone(), MockTabEntry { spec, state });
        Ok(())
    }

    fn create_webui_view(&self, mut spec: TabCreateSpec) -> Result<(), EngineError> {
        spec.is_webui = true;
        self.create_tab(spec)
    }

    fn destroy_tab(&self, tab_id: &str) -> Result<(), EngineError> {
        self.tabs
            .lock()
            .map_err(|e| EngineError::BackendFailure(e.to_string()))?
            .remove(tab_id)
            .ok_or_else(|| EngineError::TabNotFound(tab_id.to_string()))?;
        Ok(())
    }

    fn suspend_tab(&self, tab_id: &str) -> Result<TabLifecycleState, EngineError> {
        let mut guard = self
            .tabs
            .lock()
            .map_err(|e| EngineError::BackendFailure(e.to_string()))?;
        let entry = guard
            .get_mut(tab_id)
            .ok_or_else(|| EngineError::TabNotFound(tab_id.to_string()))?;
        if entry.state == TabLifecycleState::Hibernated {
            return Err(EngineError::InvalidLifecycleTransition {
                from: TabLifecycleState::Hibernated,
                to: TabLifecycleState::Suspended,
            });
        }
        entry.state = TabLifecycleState::Suspended;
        Ok(entry.state)
    }

    fn hibernate_tab(&self, tab_id: &str) -> Result<TabLifecycleState, EngineError> {
        let mut guard = self
            .tabs
            .lock()
            .map_err(|e| EngineError::BackendFailure(e.to_string()))?;
        let entry = guard
            .get_mut(tab_id)
            .ok_or_else(|| EngineError::TabNotFound(tab_id.to_string()))?;
        entry.state = TabLifecycleState::Hibernated;
        Ok(entry.state)
    }

    fn resume_tab(&self, tab_id: &str) -> Result<TabLifecycleState, EngineError> {
        let mut guard = self
            .tabs
            .lock()
            .map_err(|e| EngineError::BackendFailure(e.to_string()))?;
        let entry = guard
            .get_mut(tab_id)
            .ok_or_else(|| EngineError::TabNotFound(tab_id.to_string()))?;
        entry.state = TabLifecycleState::Active;
        Ok(entry.state)
    }

    fn reparent_tab(
        &self,
        tab_id: &str,
        new_container: Option<&ContainerId>,
        new_bounds: PhysicalRect,
    ) -> Result<(), EngineError> {
        if let Some(cid) = new_container {
            if !self
                .containers
                .lock()
                .map_err(|e| EngineError::BackendFailure(e.to_string()))?
                .contains_key(cid)
            {
                return Err(EngineError::ContainerNotFound(cid.to_string()));
            }
        }
        let mut guard = self
            .tabs
            .lock()
            .map_err(|e| EngineError::BackendFailure(e.to_string()))?;
        let entry = guard
            .get_mut(tab_id)
            .ok_or_else(|| EngineError::TabNotFound(tab_id.to_string()))?;
        if let Some(cid) = new_container {
            entry.spec.container_id = cid.clone();
        }
        entry.spec.bounds = new_bounds;
        Ok(())
    }

    fn navigate(&self, tab_id: &str, url: &str) -> Result<(), EngineError> {
        let mut guard = self
            .tabs
            .lock()
            .map_err(|e| EngineError::BackendFailure(e.to_string()))?;
        let entry = guard
            .get_mut(tab_id)
            .ok_or_else(|| EngineError::TabNotFound(tab_id.to_string()))?;
        entry.spec.initial_url = url.to_string();
        Ok(())
    }

    fn set_bounds(&self, tab_id: &str, bounds: PhysicalRect) -> Result<(), EngineError> {
        let mut guard = self
            .tabs
            .lock()
            .map_err(|e| EngineError::BackendFailure(e.to_string()))?;
        let entry = guard
            .get_mut(tab_id)
            .ok_or_else(|| EngineError::TabNotFound(tab_id.to_string()))?;
        entry.spec.bounds = bounds;
        Ok(())
    }

    fn set_network_interceptor(
        &self,
        interceptor: Option<Arc<dyn NetworkInterceptor>>,
    ) -> Result<(), EngineError> {
        *self
            .interceptor
            .lock()
            .map_err(|e| EngineError::BackendFailure(e.to_string()))? = interceptor;
        Ok(())
    }

    fn set_memory_target_low(&self, low_memory: bool) -> Result<(), EngineError> {
        *self
            .low_memory_mode
            .lock()
            .map_err(|e| EngineError::BackendFailure(e.to_string()))? = low_memory;
        Ok(())
    }

    fn capture_preview_png(
        &self,
        tab_id: &str,
        max_width: u32,
        max_height: u32,
    ) -> Result<Vec<u8>, EngineError> {
        let guard = self
            .tabs
            .lock()
            .map_err(|e| EngineError::BackendFailure(e.to_string()))?;
        let entry = guard
            .get(tab_id)
            .ok_or_else(|| EngineError::TabNotFound(tab_id.to_string()))?;
        if entry.state == TabLifecycleState::Hibernated {
            return Err(EngineError::InvalidLifecycleTransition {
                from: TabLifecycleState::Hibernated,
                to: TabLifecycleState::Active,
            });
        }
        if max_width == 0 || max_height == 0 {
            return Err(EngineError::InvalidSpec(
                "preview dimensions must be non-zero".to_string(),
            ));
        }
        // Return valid PNG signature header bytes for deterministic unit tests.
        Ok(vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A])
    }

    fn tab_state(&self, tab_id: &str) -> Result<TabLifecycleState, EngineError> {
        self.tabs
            .lock()
            .map_err(|e| EngineError::BackendFailure(e.to_string()))?
            .get(tab_id)
            .map(|entry| entry.state)
            .ok_or_else(|| EngineError::TabNotFound(tab_id.to_string()))
    }

    fn extension_host(&self) -> Option<&dyn ExtensionHostBackend> {
        if self.capabilities.supports_cws_extensions {
            Some(self)
        } else {
            None
        }
    }
}
