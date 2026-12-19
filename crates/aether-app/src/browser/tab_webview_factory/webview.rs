//! Unified `TabWebView` handle wrapper implementing `AsWebViewRef`.

use crate::webview2_hooks::{AetherWebView, AsWebViewRef};

/// Unified tab WebView handle backing `BrowserEngine` (shared-env [`AetherWebView`]).
pub enum TabWebView {
    Aether(AetherWebView),
}

impl AsWebViewRef for TabWebView {
    #[cfg(target_os = "windows")]
    fn wv_controller(
        &self,
    ) -> Option<webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Controller> {
        match self {
            Self::Aether(awv) => awv.wv_controller(),
        }
    }

    fn wv_eval(&self, js: &str) -> Result<(), String> {
        match self {
            Self::Aether(awv) => awv.wv_eval(js),
        }
    }

    #[cfg(target_os = "windows")]
    fn wv_core(&self) -> Option<webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2> {
        match self {
            Self::Aether(awv) => awv.wv_core(),
        }
    }

    #[cfg(target_os = "windows")]
    fn wv_hwnd(&self) -> Option<windows::Win32::Foundation::HWND> {
        match self {
            Self::Aether(awv) => awv.wv_hwnd(),
        }
    }

    #[cfg(target_os = "windows")]
    fn wv_on_reparented(&self, new_parent: windows::Win32::Foundation::HWND) {
        match self {
            Self::Aether(awv) => awv.wv_on_reparented(new_parent),
        }
    }

    fn wv_close(&self) {
        match self {
            Self::Aether(awv) => awv.wv_close(),
        }
    }
}

impl TabWebView {
    pub fn load_url(&self, url: &str) -> Result<(), String> {
        match self {
            #[cfg(target_os = "windows")]
            Self::Aether(awv) => awv.load_url(url),
            #[cfg(not(target_os = "windows"))]
            Self::Aether(_) => {
                let _ = url;
                Err("WebView2 unsupported on non-Windows".to_string())
            }
        }
    }

    pub fn evaluate_script(&self, js: &str) -> Result<(), String> {
        match self {
            Self::Aether(awv) => awv.evaluate_script(js),
        }
    }

    pub fn set_visible(&self, visible: bool) -> Result<(), String> {
        match self {
            #[cfg(target_os = "windows")]
            Self::Aether(awv) => awv.set_visible(visible),
            #[cfg(not(target_os = "windows"))]
            Self::Aether(_) => {
                let _ = visible;
                Ok(())
            }
        }
    }

    pub fn is_tunneled(&self) -> bool {
        match self {
            #[cfg(target_os = "windows")]
            Self::Aether(awv) => awv.is_tunneled(),
            #[cfg(not(target_os = "windows"))]
            Self::Aether(_) => false,
        }
    }

    pub fn is_private(&self) -> bool {
        match self {
            #[cfg(target_os = "windows")]
            Self::Aether(awv) => awv.is_private(),
            #[cfg(not(target_os = "windows"))]
            Self::Aether(_) => false,
        }
    }

    pub fn profile_name(&self) -> &str {
        match self {
            #[cfg(target_os = "windows")]
            Self::Aether(awv) => awv.profile_name(),
            #[cfg(not(target_os = "windows"))]
            Self::Aether(_) => "default",
        }
    }
}
