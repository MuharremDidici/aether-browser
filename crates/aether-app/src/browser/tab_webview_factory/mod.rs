//! Tab WebView2 creation via shared [`webview2_hooks::SharedTabEnvManager`] (`AetherWebView`),
//! live Direct HTTP/3 QUIC <-> Tunneled migration, URL sanitization, and per-tab teardown.

mod create;
mod env_lifecycle;
mod events;
mod helpers;
mod webview;

#[cfg(test)]
mod tests;

#[cfg(test)]
pub(super) use helpers::should_warm_spare_tab;
pub(super) use helpers::{
    resolve_tunnel_env_target, tab_needs_env_migration, window_raw_hwnd, TunnelEnvTarget,
};
pub use webview::TabWebView;
