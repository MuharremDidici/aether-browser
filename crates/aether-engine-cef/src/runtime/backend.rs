//! [`CefChromeBackend`] implementing [`BrowserEngineBackend`] and [`ExtensionHostBackend`].

use super::{
    build_anti_fingerprint_payload, AntiFingerprintInjectionDescriptor, CefRequestContextConfig,
    CefRuntimeConfig, CefSettingsSpec,
};
use crate::cws::{
    chromium_id_from_manifest_key, is_valid_chromium_id, parse_manifest_json,
    validate_extension_surface_path, AetherExtensionBridge, BridgeTabSnapshot, CwsError,
    ExtensionActionPopupHost, Mv2Policy, SidePanelRouter,
};
use aether_engine_api::{
    BrowserEngineBackend, ContainerId, ContainerSpec, EngineCapabilities, EngineError, EngineKind,
    ExtensionHostBackend, ExtensionInstallRequest, ExtensionSurfaceSpec, InstalledEngineExtension,
    NetworkInterceptDecision, NetworkInterceptor, NetworkRequestContext, PhysicalRect,
    TabCreateSpec, TabLifecycleState,
};
use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex, RwLock};

#[derive(Debug, Clone)]
struct CefTabEntry {
    spec: TabCreateSpec,
    state: TabLifecycleState,
}

/// CEF Chrome Runtime (`CEF_RUNTIME_STYLE_CHROME`) implementation of [`BrowserEngineBackend`]
/// and [`ExtensionHostBackend`].
pub struct CefChromeBackend {
    config: CefRuntimeConfig,
    containers: RwLock<HashMap<ContainerId, (ContainerSpec, CefRequestContextConfig)>>,
    tabs: Mutex<HashMap<String, CefTabEntry>>,
    extensions: Mutex<HashMap<ContainerId, Vec<InstalledEngineExtension>>>,
    interceptor: RwLock<Option<Arc<dyn NetworkInterceptor>>>,
    side_panel_router: Mutex<SidePanelRouter>,
    extension_bridge: Mutex<AetherExtensionBridge>,
    mv2_policy: RwLock<Mv2Policy>,
    low_memory_mode: Mutex<bool>,
}

impl CefChromeBackend {
    /// Creates a new [`CefChromeBackend`] with the supplied runtime configuration.
    pub fn new(config: CefRuntimeConfig) -> Self {
        let mv2_policy = Mv2Policy {
            enabled: config.enable_mv2_opt_in,
            allowlist_ids: Default::default(),
        };
        Self {
            config,
            containers: RwLock::new(HashMap::new()),
            tabs: Mutex::new(HashMap::new()),
            extensions: Mutex::new(HashMap::new()),
            interceptor: RwLock::new(None),
            side_panel_router: Mutex::new(SidePanelRouter::new()),
            extension_bridge: Mutex::new(AetherExtensionBridge::new()),
            mv2_policy: RwLock::new(mv2_policy),
            low_memory_mode: Mutex::new(false),
        }
    }

    /// Returns the runtime configuration.
    pub fn config(&self) -> &CefRuntimeConfig {
        &self.config
    }

    /// Builds `CefSettingsSpec` for initializing CEF with `CEF_RUNTIME_STYLE_CHROME`.
    pub fn build_cef_settings(&self) -> Result<CefSettingsSpec, EngineError> {
        self.config.build_cef_settings()
    }

    /// Validates container `proxy_policy` and builds CEF command-line arguments.
    pub fn try_build_command_line_args(
        &self,
        container_id: Option<&ContainerId>,
    ) -> Result<Vec<String>, EngineError> {
        let spec = match container_id {
            Some(cid) => {
                let guard = self
                    .containers
                    .read()
                    .map_err(|e| EngineError::BackendFailure(e.to_string()))?;
                guard.get(cid).map(|(s, _)| s.clone())
            }
            None => None,
        };
        self.config.try_build_command_line_args(spec.as_ref())
    }

    /// Builds CEF command-line arguments optionally scoped to a container's proxy/WebRTC policy.
    pub fn build_command_line_args(&self, container_id: Option<&ContainerId>) -> Vec<String> {
        let spec = container_id.and_then(|cid| {
            self.containers
                .read()
                .ok()
                .and_then(|g| g.get(cid).map(|(s, _)| s.clone()))
        });
        self.config.build_command_line_args(spec.as_ref())
    }

    /// Returns the resolved [`CefRequestContextConfig`] for a registered container.
    pub fn request_context_config(
        &self,
        container_id: &ContainerId,
    ) -> Result<CefRequestContextConfig, EngineError> {
        self.containers
            .read()
            .map_err(|e| EngineError::BackendFailure(e.to_string()))?
            .get(container_id)
            .map(|(_, ctx)| ctx.clone())
            .ok_or_else(|| EngineError::ContainerNotFound(container_id.to_string()))
    }

    /// Toggles explicit Manifest V2 opt-in support at runtime.
    pub fn set_mv2_opt_in(&self, enabled: bool) -> Result<(), EngineError> {
        let mut guard = self
            .mv2_policy
            .write()
            .map_err(|e| EngineError::BackendFailure(e.to_string()))?;
        guard.enabled = enabled;
        Ok(())
    }

    /// Evaluates an outbound network request using the installed [`NetworkInterceptor`].
    /// Fails closed if the interceptor `RwLock` is poisoned.
    pub fn evaluate_network_request(
        &self,
        request: &NetworkRequestContext,
    ) -> NetworkInterceptDecision {
        let Ok(guard) = self.interceptor.read() else {
            return NetworkInterceptDecision::Block {
                rule: Some("interceptor-lock-poisoned".to_string()),
            };
        };
        match guard.as_ref() {
            Some(interceptor) => interceptor.evaluate(request),
            None => NetworkInterceptDecision::Allow,
        }
    }

    /// Builds the `OnContextCreated` anti-fingerprinting injection descriptor for a frame.
    pub fn on_context_created_payload(
        &self,
        container_id: &ContainerId,
        frame_url: &str,
        is_main_frame: bool,
        session_seed: u64,
        excluded_hosts: &[String],
    ) -> Result<Option<AntiFingerprintInjectionDescriptor>, EngineError> {
        let containers = self
            .containers
            .read()
            .map_err(|e| EngineError::BackendFailure(e.to_string()))?;
        if !containers.contains_key(container_id) {
            return Err(EngineError::ContainerNotFound(container_id.to_string()));
        }
        Ok(build_anti_fingerprint_payload(
            session_seed,
            excluded_hosts,
            frame_url,
            is_main_frame,
        ))
    }

    /// Returns the `chrome.action` popup host descriptor (including `extension-views-excluded` fix).
    pub fn build_action_popup_host(
        &self,
        container_id: &ContainerId,
        chromium_id: &str,
    ) -> Result<ExtensionActionPopupHost, EngineError> {
        let list = self.list_extensions(container_id)?;
        let ext = list
            .into_iter()
            .find(|e| e.chromium_id == chromium_id)
            .ok_or_else(|| {
                EngineError::ExtensionError(format!("extension '{chromium_id}' not found"))
            })?;
        ExtensionActionPopupHost::for_extension(
            container_id,
            &ext,
            self.config.extension_views_excluded_patch,
        )
        .map_err(EngineError::from)
    }

    /// Configures `chrome.sidePanel` options for an extension/tab.
    pub fn set_side_panel_options(
        &self,
        container_id: &ContainerId,
        chromium_id: &str,
        tab_id: Option<&str>,
        path: Option<String>,
        enabled: bool,
    ) -> Result<(), EngineError> {
        self.side_panel_router
            .lock()
            .map_err(|e| EngineError::BackendFailure(e.to_string()))?
            .set_options(container_id, chromium_id, tab_id, path, enabled)
            .map_err(EngineError::from)
    }

    /// Executes a `chrome.tabs.query` via [`AetherExtensionBridge`], filtering out
    /// any `strict_isolation` or `is_private` container tabs that the caller may not observe.
    pub fn bridge_query_tabs(
        &self,
        caller_container_id: &ContainerId,
    ) -> Result<Vec<BridgeTabSnapshot>, EngineError> {
        let containers_guard = self
            .containers
            .read()
            .map_err(|e| EngineError::BackendFailure(e.to_string()))?;
        let (caller_spec, _) = containers_guard
            .get(caller_container_id)
            .ok_or_else(|| EngineError::ContainerNotFound(caller_container_id.to_string()))?;
        let container_specs: HashMap<ContainerId, ContainerSpec> = containers_guard
            .iter()
            .map(|(k, (s, _))| (k.clone(), s.clone()))
            .collect();
        let tabs_guard = self
            .tabs
            .lock()
            .map_err(|e| EngineError::BackendFailure(e.to_string()))?;
        let snapshots: Vec<BridgeTabSnapshot> = tabs_guard
            .values()
            .map(|entry| BridgeTabSnapshot {
                tab_id: entry.spec.tab_id.clone(),
                container_id: entry.spec.container_id.clone(),
                url: entry.spec.initial_url.clone(),
                title: entry.spec.initial_url.clone(),
                active: entry.state == TabLifecycleState::Active,
            })
            .collect();
        let bridge = self
            .extension_bridge
            .lock()
            .map_err(|e| EngineError::BackendFailure(e.to_string()))?;
        Ok(bridge.query_tabs(caller_spec, &container_specs, snapshots.iter()))
    }

    /// Returns whether low-memory target mode is currently enabled.
    pub fn is_low_memory_mode(&self) -> bool {
        self.low_memory_mode.lock().map(|g| *g).unwrap_or(false)
    }

    /// Returns the number of tabs currently tracked by this backend.
    pub fn tab_count(&self) -> usize {
        self.tabs.lock().map(|g| g.len()).unwrap_or(0)
    }
}

impl ExtensionHostBackend for CefChromeBackend {
    fn supports_mv2(&self) -> bool {
        self.mv2_policy.read().map(|p| p.enabled).unwrap_or(false)
    }

    fn load_extension(
        &self,
        request: ExtensionInstallRequest,
    ) -> Result<InstalledEngineExtension, EngineError> {
        {
            let containers = self
                .containers
                .read()
                .map_err(|e| EngineError::BackendFailure(e.to_string()))?;
            if !containers.contains_key(&request.container_id) {
                return Err(EngineError::ContainerNotFound(
                    request.container_id.to_string(),
                ));
            }
        }

        let dir = Path::new(&request.unpacked_dir);
        let manifest_path = dir.join("manifest.json");
        let parsed = if manifest_path.is_file() {
            let raw = fs::read_to_string(&manifest_path).map_err(|e| {
                EngineError::ExtensionError(format!(
                    "failed to read {}: {e}",
                    manifest_path.display()
                ))
            })?;
            parse_manifest_json(&raw).map_err(EngineError::from)?
        } else {
            return Err(EngineError::ExtensionError(format!(
                "manifest.json not found in '{}'",
                dir.display()
            )));
        };

        let chromium_id = match request.expected_chromium_id {
            Some(ref id) => {
                let norm = id.trim().to_ascii_lowercase();
                if !is_valid_chromium_id(&norm) {
                    return Err(EngineError::InvalidSpec(format!(
                        "invalid 32-char Chromium extension ID '{id}'"
                    )));
                }
                norm
            }
            None => parsed
                .key
                .as_deref()
                .and_then(chromium_id_from_manifest_key)
                .unwrap_or_else(|| deterministic_id_from_dir(&request.unpacked_dir)),
        };

        {
            let policy = self
                .mv2_policy
                .read()
                .map_err(|e| EngineError::BackendFailure(e.to_string()))?;
            policy
                .validate(parsed.manifest_version, &chromium_id)
                .map_err(|msg| {
                    if parsed.manifest_version == 2 {
                        CwsError::Mv2Disabled(msg)
                    } else {
                        CwsError::InvalidManifest(msg)
                    }
                })
                .map_err(EngineError::from)?;
        }

        let popup_path = match parsed.default_popup {
            Some(p) => Some(validate_extension_surface_path(&p).map_err(EngineError::from)?),
            None => None,
        };
        let side_panel_path = match parsed.side_panel_path {
            Some(p) => Some(validate_extension_surface_path(&p).map_err(EngineError::from)?),
            None => None,
        };

        let ext = InstalledEngineExtension {
            chromium_id: chromium_id.clone(),
            name: parsed.name,
            version: parsed.version,
            manifest_version: parsed.manifest_version,
            enabled: true,
            popup_path,
            side_panel_path,
        };

        let mut guard = self
            .extensions
            .lock()
            .map_err(|e| EngineError::BackendFailure(e.to_string()))?;
        let list = guard.entry(request.container_id).or_default();
        list.retain(|existing| existing.chromium_id != chromium_id);
        list.push(ext.clone());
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
        drop(guard);
        self.side_panel_router
            .lock()
            .map_err(|e| EngineError::BackendFailure(e.to_string()))?
            .remove_extension(container_id, chromium_id);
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
        let host = self.build_action_popup_host(container_id, chromium_id)?;
        Ok(host.to_surface_spec())
    }

    fn open_side_panel(
        &self,
        container_id: &ContainerId,
        chromium_id: &str,
        tab_id: &str,
    ) -> Result<ExtensionSurfaceSpec, EngineError> {
        let list = self.list_extensions(container_id)?;
        let ext = list
            .into_iter()
            .find(|e| e.chromium_id == chromium_id)
            .ok_or_else(|| {
                EngineError::ExtensionError(format!("extension '{chromium_id}' not found"))
            })?;
        let route = self
            .side_panel_router
            .lock()
            .map_err(|e| EngineError::BackendFailure(e.to_string()))?
            .resolve(container_id, &ext, tab_id)
            .map_err(EngineError::from)?;
        Ok(ExtensionSurfaceSpec {
            chromium_id: route.chromium_id,
            surface_url: route.surface_url,
            preferred_width: 360,
            preferred_height: 760,
        })
    }
}

fn deterministic_id_from_dir(dir: &str) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(dir.as_bytes());
    crate::cws::chromium_id_from_raw_bytes(&digest[..16])
        .unwrap_or_else(|| "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".to_string())
}

impl BrowserEngineBackend for CefChromeBackend {
    fn engine_kind(&self) -> EngineKind {
        EngineKind::CefChromeRuntime
    }

    fn capabilities(&self) -> EngineCapabilities {
        EngineCapabilities {
            engine: EngineKind::CefChromeRuntime,
            supports_cws_extensions: true,
            supports_mv2_opt_in: self.supports_mv2(),
            supports_widevine_vmp: false,
            supports_network_interception: true,
            supports_osr_paint: true,
            supports_per_container_proxy: true,
            supports_suspend: true,
        }
    }

    fn ensure_container(&self, spec: &ContainerSpec) -> Result<(), EngineError> {
        let ctx_cfg = CefRequestContextConfig::from_container(&self.config, spec)?;
        self.containers
            .write()
            .map_err(|e| EngineError::BackendFailure(e.to_string()))?
            .insert(spec.id.clone(), (spec.clone(), ctx_cfg));
        Ok(())
    }

    fn destroy_container(&self, container_id: &ContainerId) -> Result<(), EngineError> {
        self.containers
            .write()
            .map_err(|e| EngineError::BackendFailure(e.to_string()))?
            .remove(container_id);
        self.extensions
            .lock()
            .map_err(|e| EngineError::BackendFailure(e.to_string()))?
            .remove(container_id);
        self.side_panel_router
            .lock()
            .map_err(|e| EngineError::BackendFailure(e.to_string()))?
            .remove_container(container_id);
        self.tabs
            .lock()
            .map_err(|e| EngineError::BackendFailure(e.to_string()))?
            .retain(|_, entry| &entry.spec.container_id != container_id);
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
            .read()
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
            .insert(spec.tab_id.clone(), CefTabEntry { spec, state });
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
                .read()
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
            .write()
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
        Err(EngineError::Unsupported(
            "CEF off-screen preview capture is not implemented in this runtime backend".to_string(),
        ))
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
        Some(self)
    }
}
