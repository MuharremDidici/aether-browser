//! Configuration structs, callback aliases, constants, and pure helpers for [`super::SharedTabEnvManager`].

use aether_core::models::ShieldConfig;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

/// Default bounded wait for a WebView2 browser process (`msedgewebview2.exe`) to flush
/// SQLite cookies/storage and exit cleanly during app shutdown or Direct <-> Tunneled switch.
pub const DEFAULT_ENV_SHUTDOWN_TIMEOUT: Duration = Duration::from_millis(2500);

/// Strict finite cap on Win32 messages drained per slice in `pump_pending_messages`.
/// Prevents nested message-pump livelocks (such as `tao`'s `WM_PAINT` <-> `RDW_INTERNALPAINT`
/// re-arming cycle during `WindowEvent::CloseRequested`).
pub(crate) const MAX_PUMP_MSGS_PER_SLICE: usize = 64;

/// Maps an asynchronous WebView2 COM completion callback `(error_code, value)` into a single
/// `Result` so callers never early-return before sending on their `mpsc::Sender` (which would
/// deadlock `wait_with_pump`).
pub(crate) fn resolve_com_completion<T, E>(
    error_code: Result<(), E>,
    value: Option<T>,
    null_err: E,
) -> Result<T, E> {
    error_code.and_then(|()| value.ok_or(null_err))
}

/// Returns `true` only when a managed WebView2 environment handle exists and has zero live
/// controllers remaining on it.
pub(crate) fn should_release_managed_env(has_env: bool, live_controllers: usize) -> bool {
    has_env && live_controllers == 0
}

/// Classifies whether a cached `ManagedEnv` can be determined exited without probing an OS PID:
/// - `Some(true)` if `exited_flag` is already set, or if `browser_pid == 0 && live_controllers == 0`
///   (no controller ever recorded a valid PID on this environment, so it cannot be verified live).
/// - `Some(false)` if `browser_pid == 0 && live_controllers > 0` (active controllers still live).
/// - `None` if `browser_pid != 0` and the caller must probe OS process liveness.
pub(crate) fn classify_managed_env_exit_without_pid_probe(
    exited_flag: bool,
    browser_pid: u32,
    live_controllers: usize,
) -> Option<bool> {
    if exited_flag {
        return Some(true);
    }
    if browser_pid == 0 {
        return Some(live_controllers == 0);
    }
    None
}

/// Returns `true` when controller creation failed on a reused cached environment with zero live
/// controllers, meaning the caller should invalidate that environment and retry once cleanly.
pub(crate) fn should_retry_stale_cached_env(
    reused_cached_env: bool,
    live_controllers: usize,
) -> bool {
    reused_cached_env && live_controllers == 0
}

/// Custom scheme registration descriptor for `ICoreWebView2EnvironmentOptions4`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CustomSchemeConfig {
    pub scheme_name: String,
    pub treat_as_secure: bool,
    pub has_authority_component: bool,
    pub allowed_origins: Vec<String>,
}

/// Configuration for [`super::SharedTabEnvManager`].
#[derive(Debug, Clone)]
pub struct TabEnvConfig {
    pub data_root: PathBuf,
    pub shield_config: ShieldConfig,
    pub hardware_acceleration: bool,
    pub external_args: Option<String>,
    pub enable_browser_extensions: bool,
    pub fluent_overlay_scrollbars: bool,
    pub custom_schemes: Vec<CustomSchemeConfig>,
}

impl Default for TabEnvConfig {
    fn default() -> Self {
        Self {
            data_root: PathBuf::from("."),
            shield_config: ShieldConfig::default(),
            hardware_acceleration: true,
            external_args: None,
            enable_browser_extensions: true,
            fluent_overlay_scrollbars: false,
            custom_schemes: Vec::new(),
        }
    }
}

pub type CustomProtocolHandler = Arc<
    dyn Fn(&str, http::Request<Vec<u8>>) -> http::Response<std::borrow::Cow<'static, [u8]>>
        + Send
        + Sync,
>;
pub type ChromeProtocolHandler =
    Arc<dyn Fn(&str) -> http::Response<std::borrow::Cow<'static, [u8]>> + Send + Sync>;
pub type IpcMessageHandler = Arc<dyn Fn(&str, &str) + Send + Sync>;
pub type IpcOriginVerifier = Arc<dyn Fn(&str) -> bool + Send + Sync>;

/// Dedicated non-tab profile name for the privileged Chrome UI inside the isolated `chrome_env`.
/// Never prefixed with `"ws-"` and never falls back to the user's `Default` profile.
pub const CHROME_PROFILE_NAME: &str = "aether-chrome";

/// Identifies which managed WebView2 environment is being initialized.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ManagedEnvKind {
    Chrome,
    Direct,
    Tunneled,
}

/// Returns custom schemes to register on an environment: only the isolated Chrome UI
/// environment receives `configured` (`aether-chrome`), while Direct and Tunneled tab
/// environments always get `&[]`.
pub(crate) fn env_custom_schemes(
    kind: ManagedEnvKind,
    configured: &[CustomSchemeConfig],
) -> &[CustomSchemeConfig] {
    match kind {
        ManagedEnvKind::Chrome => configured,
        ManagedEnvKind::Direct | ManagedEnvKind::Tunneled => &[],
    }
}

/// Privileged Chrome UI WebView2 creation specification inside the isolated `chrome_env`.
pub struct ChromeWebViewSpec {
    pub bounds: (i32, i32, i32, i32),
    pub visible: bool,
    pub z_order_bottom: bool,
    pub transparent_background: bool,
    pub devtools_enabled: bool,
    pub disable_reputation_checking: bool,
    pub initial_url: String,
    pub boot_script: Option<String>,
    pub expose_window_ipc: bool,
    pub ipc_handler: Option<IpcMessageHandler>,
    pub ipc_origin_verifier: Option<IpcOriginVerifier>,
    pub protocol_handler: Option<ChromeProtocolHandler>,
}

impl Default for ChromeWebViewSpec {
    fn default() -> Self {
        Self {
            bounds: (0, 0, 1, 1),
            visible: true,
            z_order_bottom: true,
            transparent_background: false,
            devtools_enabled: cfg!(debug_assertions),
            disable_reputation_checking: true,
            initial_url: "aether-chrome://localhost/index.html".to_string(),
            boot_script: None,
            expose_window_ipc: true,
            ipc_handler: None,
            ipc_origin_verifier: None,
            protocol_handler: None,
        }
    }
}

/// Per-tab WebView2 creation specification.
pub struct TabWebViewSpec {
    pub tab_id: String,
    pub workspace_id: String,
    pub is_private: bool,
    pub use_tunneled_env: bool,
    pub proxy_port: u16,
    pub bounds: (i32, i32, i32, i32),
    pub visible: bool,
    pub transparent_background: bool,
    pub devtools_enabled: bool,
    pub zoom_hotkeys_enabled: bool,
    pub default_context_menus: bool,
    pub browser_accelerator_keys: bool,
    pub swipe_navigation: bool,
    pub user_agent: Option<String>,
    pub init_scripts: Vec<String>,
    pub custom_protocols: Vec<(String, CustomProtocolHandler)>,
    pub use_https_custom_scheme: bool,
    pub expose_window_ipc: bool,
    pub ipc_handler: Option<IpcMessageHandler>,
    pub ipc_origin_verifier: Option<IpcOriginVerifier>,
    pub initial_url: Option<String>,
}

impl TabWebViewSpec {
    pub fn new(tab_id: impl Into<String>, workspace_id: impl Into<String>) -> Self {
        Self {
            tab_id: tab_id.into(),
            workspace_id: workspace_id.into(),
            is_private: false,
            use_tunneled_env: false,
            proxy_port: 0,
            bounds: (0, 0, 1, 1),
            visible: false,
            transparent_background: false,
            devtools_enabled: true,
            zoom_hotkeys_enabled: true,
            default_context_menus: true,
            browser_accelerator_keys: true,
            swipe_navigation: false,
            user_agent: None,
            init_scripts: Vec::new(),
            custom_protocols: Vec::new(),
            use_https_custom_scheme: false,
            expose_window_ipc: false,
            ipc_handler: None,
            ipc_origin_verifier: None,
            initial_url: None,
        }
    }
}
