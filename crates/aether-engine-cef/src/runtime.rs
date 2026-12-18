//! CEF Chrome Runtime (`CEF_RUNTIME_STYLE_CHROME`) backend implementation.
//!
//! Implements [`BrowserEngineBackend`] and [`ExtensionHostBackend`] from
//! `aether-engine-api`, plus:
//! - `CEF_RUNTIME_STYLE_CHROME` command-line and `CefSettings` builder
//! - Per-container isolated `CefRequestContext` path resolver
//! - Per-container `proxy` preference serializer (enabling simultaneous Tor,
//!   DPI+ECH, and Direct routes in a single browser window)
//! - Lock-free / read-mostly `ShieldEngine` IO-thread network interceptor hook
//! - `scriptlets.rs` anti-fingerprinting injection descriptor for `OnContextCreated`

use crate::cws::{
    chromium_id_from_manifest_key, is_valid_chromium_id, parse_manifest_json,
    AetherExtensionBridge, BridgeTabSnapshot, ExtensionActionPopupHost, Mv2Policy, SidePanelRouter,
};
use aether_engine_api::{
    BrowserEngineBackend, ContainerId, ContainerProxyPolicy, ContainerSpec, EngineCapabilities,
    EngineError, EngineKind, ExtensionHostBackend, ExtensionInstallRequest, ExtensionSurfaceSpec,
    InstalledEngineExtension, NetworkInterceptDecision, NetworkInterceptor, NetworkRequestContext,
    NetworkResourceType, PhysicalRect, TabCreateSpec, TabLifecycleState,
};
use aether_shield::scriptlets::build_anti_fingerprint_script_with_exclusions;
use aether_shield::ShieldEngine;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};

/// Canonical CEF runtime style (`cef_runtime_style_t`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CefRuntimeStyle {
    /// `CEF_RUNTIME_STYLE_DEFAULT` (0)
    Default,
    /// `CEF_RUNTIME_STYLE_CHROME` (1) — full Chrome runtime, CWS extensions, MV2 opt-in.
    Chrome,
    /// `CEF_RUNTIME_STYLE_ALLOY` (2) — legacy content-layer Alloy style.
    Alloy,
}

impl CefRuntimeStyle {
    /// Raw CEF C enum integer value (`CEF_RUNTIME_STYLE_*`).
    pub const fn as_raw(self) -> u32 {
        match self {
            Self::Default => 0,
            Self::Chrome => 1,
            Self::Alloy => 2,
        }
    }
}

/// Top-level runtime configuration for [`CefChromeBackend`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CefRuntimeConfig {
    /// Root Aether user data directory (`<data_dir>/profiles/...`).
    pub data_dir: PathBuf,
    /// Active profile folder name (e.g. `"default"`).
    pub profile_name: String,
    /// Chromium version string advertised in CWS queries and UA (e.g. `"158.0.7390.0"`).
    pub chromium_version: String,
    /// Preferred UI locale (e.g. `"en-US"`).
    pub locale: String,
    /// Runtime style (always `Chrome` for full CWS parity).
    pub runtime_style: CefRuntimeStyle,
    /// Explicit opt-in for legacy Manifest V2 extensions (uBlock Origin, Tampermonkey).
    pub enable_mv2_opt_in: bool,
    /// Enables the `extension-views-excluded` 2s popup stall mitigation.
    pub extension_views_excluded_patch: bool,
    /// Enables windowless off-screen rendering (`OnAcceleratedPaint` DMA-BUF / shared texture).
    pub windowless_rendering_enabled: bool,
    /// Optional remote debugging port (`None` in production).
    pub remote_debugging_port: Option<u16>,
    /// Optional subprocess executable path (`aether-cef-helper`).
    pub subprocess_path: Option<PathBuf>,
    /// Optional global User-Agent override.
    pub user_agent: Option<String>,
}

impl Default for CefRuntimeConfig {
    fn default() -> Self {
        Self {
            data_dir: PathBuf::from("aether-data"),
            profile_name: "default".to_string(),
            chromium_version: "158.0.7390.0".to_string(),
            locale: "en-US".to_string(),
            runtime_style: CefRuntimeStyle::Chrome,
            enable_mv2_opt_in: false,
            extension_views_excluded_patch: true,
            windowless_rendering_enabled: false,
            remote_debugging_port: None,
            subprocess_path: None,
            user_agent: None,
        }
    }
}

/// Pure-Rust representation of `CefSettings` produced by [`CefRuntimeConfig::build_cef_settings`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CefSettingsSpec {
    pub runtime_style: CefRuntimeStyle,
    pub root_cache_path: PathBuf,
    pub cache_path: PathBuf,
    pub persist_session_cookies: bool,
    pub external_message_pump: bool,
    pub windowless_rendering_enabled: bool,
    pub no_sandbox: bool,
    pub use_views_default_popup: bool,
    pub locale: String,
    pub remote_debugging_port: u16,
    pub browser_subprocess_path: Option<PathBuf>,
    pub user_agent: Option<String>,
    pub command_line_switches: Vec<String>,
}

fn sanitize_path_segment(raw: &str, kind: &str) -> Result<String, EngineError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(EngineError::InvalidSpec(format!("{kind} cannot be empty")));
    }
    if trimmed == "."
        || trimmed == ".."
        || trimmed.contains("..")
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains(':')
        || trimmed.contains('\0')
    {
        return Err(EngineError::InvalidSpec(format!(
            "{kind} contains unsafe path characters: '{raw}'"
        )));
    }
    Ok(trimmed.to_string())
}

impl CefRuntimeConfig {
    /// Builds `CefSettingsSpec` + `CEF_RUNTIME_STYLE_CHROME` command-line switches.
    pub fn build_cef_settings(&self) -> Result<CefSettingsSpec, EngineError> {
        let profile = sanitize_path_segment(&self.profile_name, "profile_name")?;
        let profile_root = self.data_dir.join("profiles").join(profile);
        let command_line_switches = self.build_command_line_args(None);
        Ok(CefSettingsSpec {
            runtime_style: self.runtime_style,
            root_cache_path: profile_root.clone(),
            cache_path: profile_root,
            persist_session_cookies: true,
            external_message_pump: true,
            windowless_rendering_enabled: self.windowless_rendering_enabled,
            no_sandbox: false,
            use_views_default_popup: !self.extension_views_excluded_patch,
            locale: self.locale.clone(),
            remote_debugging_port: self.remote_debugging_port.unwrap_or(0),
            browser_subprocess_path: self.subprocess_path.clone(),
            user_agent: self.user_agent.clone(),
            command_line_switches,
        })
    }

    /// Builds Chromium/CEF command-line arguments for `OnBeforeCommandLineProcessing`.
    pub fn build_command_line_args(&self, container: Option<&ContainerSpec>) -> Vec<String> {
        let mut args = Vec::new();
        match self.runtime_style {
            CefRuntimeStyle::Chrome => {
                args.push("--enable-chrome-runtime".to_string());
                args.push("--runtime-style=chrome".to_string());
            }
            CefRuntimeStyle::Alloy => {
                args.push("--runtime-style=alloy".to_string());
            }
            CefRuntimeStyle::Default => {}
        }

        // Disable Chrome telemetry/UMA/field-trial pings by default.
        args.push("--no-pings".to_string());
        args.push("--disable-background-networking".to_string());
        args.push("--disable-breakpad".to_string());

        if self.extension_views_excluded_patch {
            args.push("--aether-extension-views-excluded-fix=1".to_string());
        }
        if !self.enable_mv2_opt_in {
            args.push("--disable-features=ExtensionsManifestV2Unsupported".to_string());
        } else {
            args.push("--allow-legacy-mv2-extensions".to_string());
        }
        if let Some(port) = self.remote_debugging_port {
            if port > 0 {
                args.push(format!("--remote-debugging-port={port}"));
            }
        }
        if let Some(spec) = container {
            if spec.webrtc_disable_non_proxied_udp {
                args.push("--webrtc-ip-handling-policy=disable_non_proxied_udp".to_string());
                args.push("--enforce-webrtc-ip-permission-check".to_string());
            }
            if let ContainerProxyPolicy::LoopbackHttp {
                host,
                port,
                bypass_list,
            } = &spec.proxy_policy
            {
                let formatted_host = if host.contains(':') && !host.starts_with('[') {
                    format!("[{host}]")
                } else {
                    host.clone()
                };
                args.push(format!("--proxy-server=http://{formatted_host}:{port}"));
                if !bypass_list.is_empty() {
                    args.push(format!("--proxy-bypass-list={}", bypass_list.join(";")));
                }
            }
        }
        args
    }
}

/// Resolves the isolated `CefRequestContext` `cache_path` for `spec`.
///
/// - Persistent containers resolve to `<data_dir>/profiles/<profile>/containers/<ws_id>`.
/// - Private / ephemeral containers (`spec.is_private` or `ws-private`) resolve to `""`
///   (empty string = CEF in-memory incognito `CefRequestContext` with zero disk writes).
pub fn resolve_request_context_path(
    data_dir: &Path,
    profile: &str,
    spec: &ContainerSpec,
) -> Result<String, EngineError> {
    if spec.is_private || spec.id.as_str() == "ws-private" {
        return Ok(String::new());
    }
    let clean_profile = sanitize_path_segment(profile, "profile_name")?;
    let clean_ws = sanitize_path_segment(spec.id.as_str(), "container_id")?;
    let path = data_dir
        .join("profiles")
        .join(clean_profile)
        .join("containers")
        .join(clean_ws);
    Ok(path.to_string_lossy().into_owned())
}

/// Serializes a [`ContainerProxyPolicy`] into Chromium's `CefRequestContext::SetPreference("proxy", ...)`
/// JSON dictionary so multiple containers (e.g., Personal=Direct, Research=DPI+ECH, Private=Tor)
/// run simultaneously in one browser window.
pub fn serialize_proxy_preference(policy: &ContainerProxyPolicy) -> Result<Value, EngineError> {
    policy.validate()?;
    match policy {
        ContainerProxyPolicy::Direct => Ok(json!({
            "mode": "direct"
        })),
        ContainerProxyPolicy::LoopbackHttp {
            host,
            port,
            bypass_list,
        } => {
            let trimmed_host = host.trim();
            let formatted_host = if trimmed_host.contains(':') && !trimmed_host.starts_with('[') {
                format!("[{trimmed_host}]")
            } else {
                trimmed_host.to_string()
            };
            let server = format!("http={formatted_host}:{port};https={formatted_host}:{port}");
            let bypass = bypass_list
                .iter()
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(";");
            Ok(json!({
                "mode": "fixed_servers",
                "server": server,
                "bypass_list": bypass,
            }))
        }
    }
}

/// Serializes WebRTC IP handling policy preference for `CefRequestContext`.
pub fn serialize_webrtc_preference(disable_non_proxied_udp: bool) -> Value {
    if disable_non_proxied_udp {
        Value::String("disable_non_proxied_udp".to_string())
    } else {
        Value::String("default".to_string())
    }
}

/// Per-container resolved `CefRequestContext` configuration snapshot.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CefRequestContextConfig {
    pub container_id: ContainerId,
    /// Empty string `""` for `ws-private` / ephemeral contexts; otherwise `<data_dir>/profiles/<profile>/containers/<ws_id>`.
    pub cache_path: String,
    pub persist_session_cookies: bool,
    pub strict_isolation: bool,
    pub is_private: bool,
    /// Chromium `"proxy"` preference dictionary (`CefRequestContext::SetPreference("proxy", ...)`).
    pub proxy_preference: Value,
    /// Chromium `"webrtc.ip_handling_policy"` preference value.
    pub webrtc_ip_handling_policy: Value,
}

impl CefRequestContextConfig {
    /// Resolves a complete `CefRequestContextConfig` from `runtime` + `spec`.
    pub fn from_container(
        runtime: &CefRuntimeConfig,
        spec: &ContainerSpec,
    ) -> Result<Self, EngineError> {
        let cache_path =
            resolve_request_context_path(&runtime.data_dir, &runtime.profile_name, spec)?;
        let proxy_preference = serialize_proxy_preference(&spec.proxy_policy)?;
        let webrtc_ip_handling_policy =
            serialize_webrtc_preference(spec.webrtc_disable_non_proxied_udp);
        Ok(Self {
            container_id: spec.id.clone(),
            cache_path,
            persist_session_cookies: !(spec.is_private || spec.id.as_str() == "ws-private"),
            strict_isolation: spec.strict_isolation,
            is_private: spec.is_private || spec.id.as_str() == "ws-private",
            proxy_preference,
            webrtc_ip_handling_policy,
        })
    }
}

/// Extended CEF IO-thread network interception decision including optional `$redirect` surrogate bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CefInterceptOutcome {
    /// Canonical `aether-engine-api` decision (`Allow` / `Block` / `Redirect` / `StripHeaders`).
    pub decision: NetworkInterceptDecision,
    /// Optional matched category (`ad`, `tracker`, `malware`, `cryptominer`, `cookie`).
    pub category: Option<String>,
    /// Optional surrogate MIME type (from `adblock` `$redirect`).
    pub surrogate_mime: Option<String>,
    /// Optional surrogate response body bytes (from `adblock` `$redirect`).
    pub surrogate_bytes: Option<Vec<u8>>,
}

/// Thread-safe, hot-swappable `ShieldEngine` IO-thread interceptor hook for CEF's
/// `CefResourceRequestHandler::OnBeforeResourceLoad`.
pub struct CefNetworkInterceptor {
    engine: RwLock<Arc<ShieldEngine>>,
}

impl CefNetworkInterceptor {
    /// Wraps an existing `Arc<ShieldEngine>`.
    pub fn new(engine: Arc<ShieldEngine>) -> Self {
        Self {
            engine: RwLock::new(engine),
        }
    }

    /// Atomically replaces the active `ShieldEngine` snapshot (e.g., after filter update or config change).
    pub fn swap_engine(&self, next: Arc<ShieldEngine>) -> Result<(), EngineError> {
        let mut guard = self
            .engine
            .write()
            .map_err(|e| EngineError::BackendFailure(format!("shield RwLock poisoned: {e}")))?;
        *guard = next;
        Ok(())
    }

    /// Returns a cloned handle to the current `ShieldEngine` snapshot.
    pub fn current_engine(&self) -> Result<Arc<ShieldEngine>, EngineError> {
        self.engine
            .read()
            .map(|g| Arc::clone(&g))
            .map_err(|e| EngineError::BackendFailure(format!("shield RwLock poisoned: {e}")))
    }

    /// Evaluates a request and also returns any `$redirect` surrogate payload for CEF `ResourceHandler`.
    pub fn evaluate_cef(&self, request: &NetworkRequestContext) -> CefInterceptOutcome {
        let Ok(shield) = self.current_engine() else {
            return CefInterceptOutcome {
                decision: NetworkInterceptDecision::Allow,
                category: None,
                surrogate_mime: None,
                surrogate_bytes: None,
            };
        };

        let (resource_str, is_main_frame) = map_resource_type(request.resource_type);
        let block = shield.check_request_with_frame(
            &request.url,
            resource_str,
            &request.first_party_url,
            Some(&request.tab_id),
            is_main_frame,
        );

        if !block.blocked {
            return CefInterceptOutcome {
                decision: NetworkInterceptDecision::Allow,
                category: None,
                surrogate_mime: None,
                surrogate_bytes: None,
            };
        }

        let surrogate_bytes = block.redirect_bytes();
        CefInterceptOutcome {
            decision: NetworkInterceptDecision::Block { rule: block.rule },
            category: block.category,
            surrogate_mime: block.redirect_mime,
            surrogate_bytes,
        }
    }
}

impl NetworkInterceptor for CefNetworkInterceptor {
    fn evaluate(&self, request: &NetworkRequestContext) -> NetworkInterceptDecision {
        self.evaluate_cef(request).decision
    }
}

fn map_resource_type(rt: NetworkResourceType) -> (&'static str, bool) {
    match rt {
        NetworkResourceType::Document => ("document", true),
        NetworkResourceType::SubFrame => ("subdocument", false),
        NetworkResourceType::Script => ("script", false),
        NetworkResourceType::Stylesheet => ("stylesheet", false),
        NetworkResourceType::Image => ("image", false),
        NetworkResourceType::Fetch => ("xhr", false),
        NetworkResourceType::WebSocket => ("websocket", false),
        NetworkResourceType::Other => ("other", false),
    }
}

/// Injection timing inside CEF's renderer `OnContextCreated`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ScriptRunAt {
    /// Inject immediately on `CefRenderProcessHandler::OnContextCreated` before page scripts run.
    DocumentStart,
}

/// Payload descriptor for injecting `aether-shield::scriptlets` anti-fingerprinting
/// into `CefRenderProcessHandler::OnContextCreated` (both main frame and iframes).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AntiFingerprintInjectionDescriptor {
    /// Session farbling seed from `ShieldEngine`.
    pub session_seed: u64,
    /// Hostnames excluded from prototype wrapping (whitelisted / auth / CAPTCHA).
    pub excluded_hosts: Vec<String>,
    /// Always `true` so cross-origin & nested iframes are also protected.
    pub inject_in_all_frames: bool,
    /// Timing in frame lifecycle.
    pub run_at: ScriptRunAt,
    /// Target frame URL evaluated.
    pub frame_url: String,
    /// Whether the target frame is the top-level main frame.
    pub is_main_frame: bool,
    /// JavaScript payload generated by `aether_shield::scriptlets`.
    pub script_source: String,
}

/// Builds the anti-fingerprinting injection descriptor for `OnContextCreated`,
/// returning `None` for privileged `aether://` or `chrome-extension://` frames.
pub fn build_anti_fingerprint_payload(
    session_seed: u64,
    excluded_hosts: &[String],
    frame_url: &str,
    is_main_frame: bool,
) -> Option<AntiFingerprintInjectionDescriptor> {
    let trimmed = frame_url.trim();
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("aether://")
        || lower.starts_with("chrome-extension://")
        || lower.starts_with("devtools://")
    {
        return None;
    }
    let script_source = build_anti_fingerprint_script_with_exclusions(session_seed, excluded_hosts);
    Some(AntiFingerprintInjectionDescriptor {
        session_seed,
        excluded_hosts: excluded_hosts.to_vec(),
        inject_in_all_frames: true,
        run_at: ScriptRunAt::DocumentStart,
        frame_url: trimmed.to_string(),
        is_main_frame,
        script_source,
    })
}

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
    pub fn evaluate_network_request(
        &self,
        request: &NetworkRequestContext,
    ) -> NetworkInterceptDecision {
        let Ok(guard) = self.interceptor.read() else {
            return NetworkInterceptDecision::Allow;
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
            .set_options(container_id, chromium_id, tab_id, path, enabled);
        Ok(())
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
                .map_err(EngineError::from)?;
        }

        let ext = InstalledEngineExtension {
            chromium_id: chromium_id.clone(),
            name: parsed.name,
            version: parsed.version,
            manifest_version: parsed.manifest_version,
            enabled: true,
            popup_path: parsed.default_popup,
            side_panel_path: parsed.side_panel_path,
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
        Some(self)
    }
}
