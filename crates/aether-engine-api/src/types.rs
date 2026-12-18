use serde::{Deserialize, Serialize};
use std::fmt;

/// Errors returned by browser engine backends and the [`crate::CompositeEngineRouter`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum EngineError {
    /// Specified container ID was not registered on the backend.
    ContainerNotFound(String),
    /// Specified tab ID was not found on the backend.
    TabNotFound(String),
    /// Supplied URL, bounds, or proxy specification is invalid.
    InvalidSpec(String),
    /// Requested lifecycle transition is invalid for the tab's current state.
    InvalidLifecycleTransition {
        /// Current state before transition.
        from: TabLifecycleState,
        /// Target state requested.
        to: TabLifecycleState,
    },
    /// Operation is unsupported by this engine backend.
    Unsupported(String),
    /// Extension installation, activation, or removal failed.
    ExtensionError(String),
    /// Internal synchronization or backend failure.
    BackendFailure(String),
}

impl fmt::Display for EngineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ContainerNotFound(id) => write!(f, "container not found: {id}"),
            Self::TabNotFound(id) => write!(f, "tab not found: {id}"),
            Self::InvalidSpec(msg) => write!(f, "invalid engine spec: {msg}"),
            Self::InvalidLifecycleTransition { from, to } => {
                write!(
                    f,
                    "invalid tab lifecycle transition from {from:?} to {to:?}"
                )
            }
            Self::Unsupported(msg) => write!(f, "unsupported engine capability: {msg}"),
            Self::ExtensionError(msg) => write!(f, "extension error: {msg}"),
            Self::BackendFailure(msg) => write!(f, "engine backend failure: {msg}"),
        }
    }
}

impl std::error::Error for EngineError {}

/// Canonical identifier for an isolated browser storage/proxy container (Space / Workspace).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ContainerId(String);

impl ContainerId {
    /// Creates a validated [`ContainerId`], rejecting empty or whitespace-only values.
    pub fn new(id: impl Into<String>) -> Result<Self, EngineError> {
        let raw = id.into();
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(EngineError::InvalidSpec(
                "container id cannot be empty".to_string(),
            ));
        }
        if trimmed.len() > 128 {
            return Err(EngineError::InvalidSpec(
                "container id exceeds 128 characters".to_string(),
            ));
        }
        Ok(Self(trimmed.to_string()))
    }

    /// Returns the underlying container identifier string.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ContainerId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Network routing / proxy policy attached to a container.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ContainerProxyPolicy {
    /// Direct OS network stack (no local tunnel proxy).
    Direct,
    /// Route all container HTTP/HTTPS/DNS traffic through a local loopback tunnel listener.
    LoopbackHttp {
        /// Loopback host (`127.0.0.1`, `::1`, or `localhost`).
        host: String,
        /// Bound TCP port on loopback.
        port: u16,
        /// Hostnames or CIDR patterns bypassing the loopback proxy.
        bypass_list: Vec<String>,
    },
}

impl ContainerProxyPolicy {
    /// Validates that loopback proxy addresses are strictly bound to loopback.
    pub fn validate(&self) -> Result<(), EngineError> {
        if let Self::LoopbackHttp { host, port, .. } = self {
            if *port == 0 {
                return Err(EngineError::InvalidSpec(
                    "loopback proxy port must be non-zero".to_string(),
                ));
            }
            let lower = host.trim().to_ascii_lowercase();
            let is_loopback = lower == "127.0.0.1" || lower == "::1" || lower == "localhost";
            if !is_loopback {
                return Err(EngineError::InvalidSpec(format!(
                    "loopback proxy host must be local loopback, got '{host}'"
                )));
            }
        }
        Ok(())
    }
}

/// Creation and isolation specification for a browser container profile/partition.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContainerSpec {
    /// Unique container identifier.
    pub id: ContainerId,
    /// Display name of the workspace / container.
    pub name: String,
    /// Ephemeral private/incognito storage mode (zero persistent disk writes).
    pub is_private: bool,
    /// Strict isolation mode preventing cross-container extension or AI leakage.
    pub strict_isolation: bool,
    /// Per-container proxy policy (`Direct` or `LoopbackHttp`).
    pub proxy_policy: ContainerProxyPolicy,
    /// Logical storage partition key.
    pub storage_partition: String,
    /// Forces WebRTC `disable_non_proxied_udp` to prevent IP leaks under Tor/WireGuard.
    pub webrtc_disable_non_proxied_udp: bool,
}

/// Physical pixel rectangle in desktop screen/window coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PhysicalRect {
    /// Left offset in physical pixels.
    pub x: i32,
    /// Top offset in physical pixels.
    pub y: i32,
    /// Width in physical pixels.
    pub width: u32,
    /// Height in physical pixels.
    pub height: u32,
    /// DPI scale factor of the containing monitor (`1.0` = 96 DPI).
    pub scale_factor: f32,
}

/// Specification for creating a tab or WebUI view inside a [`crate::BrowserEngineBackend`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TabCreateSpec {
    /// Unique tab identifier assigned by `aether-host`.
    pub tab_id: String,
    /// Target isolation container.
    pub container_id: ContainerId,
    /// Initial URL to navigate to (`about:blank` or `https://...` or `aether://...`).
    pub initial_url: String,
    /// Initial physical bounds.
    pub bounds: PhysicalRect,
    /// Whether the tab starts in the background (hidden/unfocused).
    pub is_background: bool,
    /// Whether this view hosts a privileged `aether://` on-demand WebUI surface.
    pub is_webui: bool,
    /// Optional per-tab User-Agent override.
    pub user_agent_override: Option<String>,
}

/// 4-tier lifecycle state of a browser tab across engine implementations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TabLifecycleState {
    /// Foreground visible tab receiving input and compositor frames.
    Active,
    /// Loaded background tab (may have EcoQoS applied).
    Background,
    /// Tier-1 suspended tab (timers throttled / page frozen / memory trimmed).
    Suspended,
    /// Tier-2 hibernated/discarded tab (renderer torn down; URL/history preserved for instant reload).
    Hibernated,
}

/// Underlying browser engine implementation family.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum EngineKind {
    /// Windows Edge WebView2 (Chromium Evergreen + OS-managed Widevine VMP).
    WebView2,
    /// Embedded CEF Chrome Runtime (`CEF_RUNTIME_STYLE_CHROME` — full CWS + MV2 opt-in).
    CefChromeRuntime,
    /// Apple `WKWebView` / Linux `WebKitGTK` ultra-lite engine.
    WebKit,
}

/// Feature capability matrix advertised by a [`crate::BrowserEngineBackend`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EngineCapabilities {
    /// Engine family.
    pub engine: EngineKind,
    /// Supports Chrome Web Store MV3 extensions (`chrome.action`, `sidePanel`, etc.).
    pub supports_cws_extensions: bool,
    /// Supports opt-in Manifest V2 extensions (e.g. uBlock Origin).
    pub supports_mv2_opt_in: bool,
    /// Supports hardware-backed Widevine Verified Media Path (VMP) DRM playback.
    pub supports_widevine_vmp: bool,
    /// Supports synchronous IO-thread request interception.
    pub supports_network_interception: bool,
    /// Supports off-screen rendering / accelerated texture capture.
    pub supports_osr_paint: bool,
    /// Supports independent per-container loopback proxy preferences.
    pub supports_per_container_proxy: bool,
    /// Supports Tier-1 tab suspension without destroying navigation history.
    pub supports_suspend: bool,
}

/// Resource category for network request interception.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum NetworkResourceType {
    /// Top-level document navigation.
    Document,
    /// Nested iframe document.
    SubFrame,
    /// JavaScript module or classic script.
    Script,
    /// Stylesheet.
    Stylesheet,
    /// Image or tracking pixel.
    Image,
    /// XHR / Fetch request.
    Fetch,
    /// WebSocket upgrade.
    WebSocket,
    /// Any other subresource.
    Other,
}

/// Metadata passed to a [`NetworkInterceptor`] on each browser network request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetworkRequestContext {
    /// Target request URL.
    pub url: String,
    /// First-party page URL initiating the request.
    pub first_party_url: String,
    /// Resource type.
    pub resource_type: NetworkResourceType,
    /// Owning container ID.
    pub container_id: ContainerId,
    /// Owning tab ID.
    pub tab_id: String,
}

/// Decision returned by a [`NetworkInterceptor`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum NetworkInterceptDecision {
    /// Allow request to proceed unmodified.
    Allow,
    /// Block request (e.g. ad/tracker/CNAME rule match).
    Block {
        /// Optional matched filter rule for diagnostics.
        rule: Option<String>,
    },
    /// Redirect request (e.g. ClearURLs tracking parameter stripping).
    Redirect {
        /// Rewritten destination URL.
        target_url: String,
    },
    /// Allow request while stripping specified headers (e.g. bounce-tracking `Set-Cookie`).
    StripHeaders {
        /// Header names to strip.
        remove: Vec<String>,
    },
}

/// Lock-free / thread-safe network interceptor hook (typically backed by `aether-shield`).
pub trait NetworkInterceptor: Send + Sync {
    /// Evaluates a single network request before it leaves the engine.
    fn evaluate(&self, request: &NetworkRequestContext) -> NetworkInterceptDecision;
}

/// Request to install or load an unpacked/CRX browser extension.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtensionInstallRequest {
    /// Local filesystem directory containing extracted `manifest.json`.
    pub unpacked_dir: String,
    /// Expected 32-character Chromium extension ID if known.
    pub expected_chromium_id: Option<String>,
    /// Target container ID (non-private containers share profiles unless isolated).
    pub container_id: ContainerId,
    /// Manifest version (`2` or `3`).
    pub manifest_version: u8,
}

/// Extension state reported by an [`crate::ExtensionHostBackend`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstalledEngineExtension {
    /// 32-character Chromium extension ID.
    pub chromium_id: String,
    /// Display name from `manifest.json`.
    pub name: String,
    /// Semantic version string.
    pub version: String,
    /// Manifest version (`2` or `3`).
    pub manifest_version: u8,
    /// Whether the extension is currently enabled.
    pub enabled: bool,
    /// Optional action popup path (`default_popup`).
    pub popup_path: Option<String>,
    /// Optional side panel path (`side_panel.default_path`).
    pub side_panel_path: Option<String>,
}

/// Descriptor returned when opening an extension `chrome.action` popup or side panel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtensionSurfaceSpec {
    /// Owning Chromium extension ID.
    pub chromium_id: String,
    /// Resolved `chrome-extension://<id>/...` URL.
    pub surface_url: String,
    /// Suggested initial width in logical pixels.
    pub preferred_width: u32,
    /// Suggested initial height in logical pixels.
    pub preferred_height: u32,
}
