//! Non-Windows stub implementations for `env_manager`.

use super::config::{ChromeWebViewSpec, TabEnvConfig, TabWebViewSpec};
use super::profile::{resolve_shared_tab_storage_layout, SharedTabStorageLayout};
use std::time::Duration;

pub fn wait_for_browser_pid_exit(_pid: u32, _timeout: Duration) -> bool {
    true
}

pub struct AetherWebView {
    id: String,
}

impl AetherWebView {
    pub fn id(&self) -> &str {
        &self.id
    }
    pub fn evaluate_script(&self, _js: &str) -> Result<(), String> {
        Err("WebView2 unsupported on non-Windows".to_string())
    }
    pub fn close(&self) {}
}

pub fn set_webview_transparent_background<W: super::super::AsWebViewRef + ?Sized>(
    _webview: &W,
    _transparent: bool,
) -> Result<(), String> {
    Err("WebView2 unsupported on non-Windows".to_string())
}

pub struct SharedTabEnvManager {
    config: TabEnvConfig,
    storage_layout: SharedTabStorageLayout,
}

impl SharedTabEnvManager {
    pub fn new(config: TabEnvConfig) -> Self {
        let storage_layout = resolve_shared_tab_storage_layout(&config.data_root);
        Self {
            config,
            storage_layout,
        }
    }
    pub fn config(&self) -> &TabEnvConfig {
        &self.config
    }
    pub fn storage_layout(&self) -> &SharedTabStorageLayout {
        &self.storage_layout
    }
    pub fn update_config(&mut self, config: TabEnvConfig) {
        if config.data_root != self.config.data_root {
            self.storage_layout = resolve_shared_tab_storage_layout(&config.data_root);
        }
        self.config = config;
    }
    pub fn has_chrome_env(&self) -> bool {
        false
    }
    pub fn has_direct_env(&self) -> bool {
        false
    }
    pub fn has_tunneled_env(&self) -> bool {
        false
    }
    pub fn tunneled_proxy_port(&self) -> Option<u16> {
        None
    }
    pub fn live_chrome_controller_count(&self) -> usize {
        0
    }
    pub fn live_direct_controller_count(&self) -> usize {
        0
    }
    pub fn live_tunneled_controller_count(&self) -> usize {
        0
    }
    pub fn has_spare(&self) -> bool {
        false
    }
    pub(crate) fn take_spare_webview(&mut self) -> Option<AetherWebView> {
        None
    }
    pub(crate) fn take_spare_for_env(&mut self, _use_tunneled: bool) -> Option<AetherWebView> {
        None
    }
    pub fn invalidate_chrome_env(&mut self) {}
    pub fn invalidate_chrome_env_if_exited(&mut self) -> bool {
        false
    }
    pub fn invalidate_direct_env(&mut self) -> Option<AetherWebView> {
        None
    }
    pub fn invalidate_direct_env_if_exited(&mut self) -> (bool, Option<AetherWebView>) {
        (false, None)
    }
    pub fn invalidate_tunneled_env(&mut self) -> Option<AetherWebView> {
        None
    }
    pub fn invalidate_tunneled_env_if_exited(&mut self) -> (bool, Option<AetherWebView>) {
        (false, None)
    }
    pub fn shutdown_direct_env_and_wait(&mut self, _timeout: Duration) -> bool {
        true
    }
    pub fn shutdown_tunneled_env_and_wait(&mut self, _timeout: Duration) -> bool {
        true
    }
    pub fn shutdown_all_and_wait(&mut self, _timeout: Duration) {}
    pub fn create_tab_webview(
        &mut self,
        _parent_hwnd: isize,
        _spec: TabWebViewSpec,
    ) -> Result<AetherWebView, String> {
        Err("WebView2 unsupported on non-Windows".to_string())
    }
    pub fn take_or_create_tab_webview(
        &mut self,
        _parent_hwnd: isize,
        _spec: TabWebViewSpec,
    ) -> Result<AetherWebView, String> {
        Err("WebView2 unsupported on non-Windows".to_string())
    }
    pub fn warm_spare_if_idle(
        &mut self,
        _parent_hwnd: isize,
        _workspace_id: &str,
        _is_private: bool,
        _use_tunneled_env: bool,
        _proxy_port: u16,
    ) -> bool {
        false
    }
    pub fn create_chrome_webview(
        &mut self,
        _parent_hwnd: isize,
        _spec: ChromeWebViewSpec,
    ) -> Result<AetherWebView, String> {
        Err("WebView2 unsupported on non-Windows".to_string())
    }
}
