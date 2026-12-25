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

mod backend;
mod intercept;

pub use self::backend::CefChromeBackend;
pub use self::intercept::{
    build_anti_fingerprint_payload, AntiFingerprintInjectionDescriptor, CefInterceptOutcome,
    CefNetworkInterceptor, ScriptRunAt,
};

use aether_engine_api::{ContainerId, ContainerProxyPolicy, ContainerSpec, EngineError};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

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
        let command_line_switches = self.try_build_command_line_args(None)?;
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

    /// Validates container `proxy_policy` and builds Chromium/CEF command-line arguments
    /// for `OnBeforeCommandLineProcessing`.
    pub fn try_build_command_line_args(
        &self,
        container: Option<&ContainerSpec>,
    ) -> Result<Vec<String>, EngineError> {
        if let Some(spec) = container {
            spec.proxy_policy.validate()?;
        }
        Ok(self.build_command_line_args_inner(container, true))
    }

    /// Builds Chromium/CEF command-line arguments for `OnBeforeCommandLineProcessing`,
    /// omitting proxy flags if `container.proxy_policy.validate()` fails.
    pub fn build_command_line_args(&self, container: Option<&ContainerSpec>) -> Vec<String> {
        let proxy_valid = container.is_none_or(|spec| spec.proxy_policy.validate().is_ok());
        self.build_command_line_args_inner(container, proxy_valid)
    }

    fn build_command_line_args_inner(
        &self,
        container: Option<&ContainerSpec>,
        emit_proxy: bool,
    ) -> Vec<String> {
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
        if self.enable_mv2_opt_in {
            args.push("--disable-features=ExtensionsManifestV2Unsupported".to_string());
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
            if emit_proxy {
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
