//! Typed FFI bridge wrapping `cef` crate structs (`cef::BrowserSettings`,
//! `cef::RequestContextSettings`, `cef::RuntimeStyle`, `cef::Settings`, `cef::WindowInfo`).
//!
//! Strictly gated behind `#[cfg(feature = "cef-native")]` so local pure-Rust builds
//! compile without Ninja/CMake/CEF binaries.

use crate::runtime::{CefRequestContextConfig, CefRuntimeStyle, CefSettingsSpec};
use aether_engine_api::PhysicalRect;
use cef::{
    BrowserSettings, CefString, Rect, RequestContextSettings, RuntimeStyle, Settings, State,
    WindowInfo,
};
use std::ffi::c_int;

/// Converts [`CefRuntimeStyle`] to [`cef::RuntimeStyle`].
pub fn to_cef_runtime_style(style: CefRuntimeStyle) -> RuntimeStyle {
    match style {
        CefRuntimeStyle::Default => RuntimeStyle::DEFAULT,
        CefRuntimeStyle::Chrome => RuntimeStyle::CHROME,
        CefRuntimeStyle::Alloy => RuntimeStyle::ALLOY,
    }
}

/// Converts [`CefSettingsSpec`] into a native [`cef::Settings`] struct configured
/// for `CEF_RUNTIME_STYLE_CHROME`.
pub fn to_cef_settings(spec: &CefSettingsSpec) -> Settings {
    let root_cache = spec.root_cache_path.to_string_lossy();
    let cache = spec.cache_path.to_string_lossy();
    let subprocess = spec
        .browser_subprocess_path
        .as_ref()
        .map(|p| CefString::from(p.to_string_lossy().as_ref()))
        .unwrap_or_default();
    let user_agent = spec
        .user_agent
        .as_deref()
        .map(CefString::from)
        .unwrap_or_default();

    Settings {
        size: std::mem::size_of::<Settings>(),
        no_sandbox: c_int::from(spec.no_sandbox),
        browser_subprocess_path: subprocess,
        external_message_pump: c_int::from(spec.external_message_pump),
        windowless_rendering_enabled: c_int::from(spec.windowless_rendering_enabled),
        cache_path: CefString::from(cache.as_ref()),
        root_cache_path: CefString::from(root_cache.as_ref()),
        persist_session_cookies: c_int::from(spec.persist_session_cookies),
        user_agent,
        locale: CefString::from(spec.locale.as_str()),
        remote_debugging_port: c_int::from(spec.remote_debugging_port),
        use_views_default_popup: c_int::from(spec.use_views_default_popup),
        ..Default::default()
    }
}

/// Converts [`CefRequestContextConfig`] into a native [`cef::RequestContextSettings`] struct.
///
/// For `ws-private` / ephemeral containers, `cache_path` is empty (`""`) so CEF creates
/// an in-memory request context with zero disk persistence.
pub fn to_cef_request_context_settings(cfg: &CefRequestContextConfig) -> RequestContextSettings {
    let cache_path = if cfg.cache_path.is_empty() {
        CefString::default()
    } else {
        CefString::from(cfg.cache_path.as_str())
    };
    RequestContextSettings {
        size: std::mem::size_of::<RequestContextSettings>(),
        cache_path,
        persist_session_cookies: c_int::from(cfg.persist_session_cookies),
        ..Default::default()
    }
}

/// Builds a native [`cef::BrowserSettings`] instance with Aether security defaults.
pub fn build_cef_browser_settings(
    enable_javascript: bool,
    enable_webgl: bool,
    enable_local_storage: bool,
) -> BrowserSettings {
    let state = |enabled: bool| -> State {
        if enabled {
            State::ENABLED
        } else {
            State::DISABLED
        }
    };
    BrowserSettings {
        size: std::mem::size_of::<BrowserSettings>(),
        javascript: state(enable_javascript),
        webgl: state(enable_webgl),
        local_storage: state(enable_local_storage),
        ..Default::default()
    }
}

/// Builds a native [`cef::WindowInfo`] configured with [`cef::RuntimeStyle`] and physical bounds.
pub fn to_cef_window_info(
    style: CefRuntimeStyle,
    bounds: PhysicalRect,
    windowless: bool,
) -> WindowInfo {
    WindowInfo {
        size: std::mem::size_of::<WindowInfo>(),
        bounds: Rect {
            x: bounds.x,
            y: bounds.y,
            width: i32::try_from(bounds.width).unwrap_or(i32::MAX),
            height: i32::try_from(bounds.height).unwrap_or(i32::MAX),
        },
        windowless_rendering_enabled: c_int::from(windowless),
        runtime_style: to_cef_runtime_style(style),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::{CefRequestContextConfig, CefRuntimeConfig};
    use aether_engine_api::{ContainerId, ContainerProxyPolicy, ContainerSpec};

    #[test]
    fn native_bridge_maps_runtime_style_and_browser_settings() {
        assert_eq!(
            to_cef_runtime_style(CefRuntimeStyle::Chrome).get_raw(),
            RuntimeStyle::CHROME.get_raw()
        );
        assert_eq!(
            to_cef_runtime_style(CefRuntimeStyle::Alloy).get_raw(),
            RuntimeStyle::ALLOY.get_raw()
        );
        let browser = build_cef_browser_settings(true, false, true);
        assert_eq!(browser.size, std::mem::size_of::<BrowserSettings>());
        assert_eq!(browser.javascript.get_raw(), State::ENABLED.get_raw());
        assert_eq!(browser.webgl.get_raw(), State::DISABLED.get_raw());
        assert_eq!(browser.local_storage.get_raw(), State::ENABLED.get_raw());

        let win = to_cef_window_info(
            CefRuntimeStyle::Chrome,
            PhysicalRect {
                x: 10,
                y: 20,
                width: 1280,
                height: 720,
                scale_factor: 1.0,
            },
            true,
        );
        assert_eq!(win.runtime_style.get_raw(), RuntimeStyle::CHROME.get_raw());
        assert_eq!(win.bounds.width, 1280);
        assert_eq!(win.bounds.height, 720);
        assert_eq!(win.windowless_rendering_enabled, 1);
    }

    #[test]
    fn native_bridge_maps_settings_and_request_context() {
        let rt = CefRuntimeConfig::default();
        let settings_spec = rt.build_cef_settings().expect("settings spec");
        let native_settings = to_cef_settings(&settings_spec);
        assert_eq!(native_settings.size, std::mem::size_of::<Settings>());
        assert_eq!(native_settings.external_message_pump, 1);

        let priv_spec = ContainerSpec {
            id: ContainerId::new("ws-private").unwrap(),
            name: "Private".to_string(),
            is_private: true,
            strict_isolation: true,
            proxy_policy: ContainerProxyPolicy::Direct,
            storage_partition: "ws-private".to_string(),
            webrtc_disable_non_proxied_udp: true,
        };
        let ctx_cfg = CefRequestContextConfig::from_container(&rt, &priv_spec).unwrap();
        let native_ctx = to_cef_request_context_settings(&ctx_cfg);
        assert_eq!(
            native_ctx.size,
            std::mem::size_of::<RequestContextSettings>()
        );
        assert_eq!(native_ctx.persist_session_cookies, 0);
        assert!(native_ctx.cache_path.as_slice().is_none());
    }
}
