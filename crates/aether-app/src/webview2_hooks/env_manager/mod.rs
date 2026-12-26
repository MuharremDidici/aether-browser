//! Shared WebView2 environment & profile manager (`SharedTabEnvManager`) and `AetherWebView`.
//!
//! Collapses per-workspace `ICoreWebView2Environment` spawns into:
//! - ONE isolated **Chrome UI Environment** (`chrome-ui`, registers `aether-chrome://` only)
//! - ONE shared **Direct Environment** (`--enable-quic`, zero `--proxy-server`)
//! - ONE lazy **Tunneled Environment** (created ONLY when tunnel mode != `Off` or Private Tor
//!   is active, pointing `--proxy-server=http://127.0.0.1:<port>` with `--disable-quic`)
//!
//! Workspaces are isolated inside the shared environment via
//! `ICoreWebView2ControllerOptions::SetProfileName("ws-<id>")`, and Private tabs via
//! `SetIsInPrivateModeEnabled(true)`.

mod config;
mod profile;

#[cfg(target_os = "windows")]
mod win_chrome;
#[cfg(target_os = "windows")]
mod win_lifecycle;
#[cfg(target_os = "windows")]
mod win_manager;
#[cfg(all(target_os = "windows", test))]
mod win_manager_sync;
#[cfg(target_os = "windows")]
mod win_tab;
#[cfg(target_os = "windows")]
mod win_unlocked;
#[cfg(target_os = "windows")]
mod win_webview;

#[cfg(not(target_os = "windows"))]
mod stub;

#[cfg(test)]
mod tests;

#[cfg(test)]
pub(crate) use config::{
    classify_managed_env_exit_without_pid_probe, env_custom_schemes, resolve_com_completion,
    should_release_managed_env, should_retry_stale_cached_env, ManagedEnvKind, CHROME_PROFILE_NAME,
    MAX_PUMP_MSGS_PER_SLICE,
};
pub use config::{
    ChromeWebViewSpec, CustomSchemeConfig, TabEnvConfig, TabWebViewSpec,
    DEFAULT_ENV_SHUTDOWN_TIMEOUT,
};
#[cfg(test)]
pub(crate) use profile::{
    build_direct_env_args, build_tunneled_env_args, controller_profile_name_for_options,
    profile_name_for_tab, resolve_shared_tab_storage_layout, sanitize_profile_name,
};

#[cfg(target_os = "windows")]
pub use win_lifecycle::wait_for_browser_pid_exit;
#[cfg(target_os = "windows")]
pub use win_manager::{wait_for_envs_shutdown, SharedTabEnvManager};
#[cfg(target_os = "windows")]
pub use win_unlocked::{
    create_chrome_webview_unlocked, take_or_create_tab_webview_unlocked,
    warm_spare_if_idle_unlocked,
};
#[cfg(target_os = "windows")]
pub use win_webview::{set_webview_transparent_background, AetherWebView};

#[cfg(not(target_os = "windows"))]
pub use stub::{
    set_webview_transparent_background, wait_for_browser_pid_exit, AetherWebView,
    SharedTabEnvManager,
};
