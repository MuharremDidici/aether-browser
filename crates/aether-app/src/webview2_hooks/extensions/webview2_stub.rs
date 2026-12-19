use super::super::AsWebViewRef;
use super::BrowserExtensionInfo;
use std::path::Path;

pub fn add_browser_extension<W: AsWebViewRef + ?Sized, F>(
    _webview: &W,
    _unpacked_dir: &Path,
    on_done: F,
) where
    F: FnOnce(Result<BrowserExtensionInfo, String>) + Send + 'static,
{
    on_done(Err("WebView2 extensions unsupported on non-Windows".into()));
}

#[allow(dead_code)]
pub fn set_browser_extension_enabled<W: AsWebViewRef + ?Sized, F>(
    _webview: &W,
    _extension_id: &str,
    _enabled: bool,
    on_done: F,
) where
    F: FnOnce(Result<(), String>) + Send + 'static,
{
    on_done(Err("WebView2 extensions unsupported on non-Windows".into()));
}

#[allow(dead_code)]
pub fn remove_browser_extension<W: AsWebViewRef + ?Sized, F>(
    _webview: &W,
    _extension_id: &str,
    on_done: F,
) where
    F: FnOnce(Result<(), String>) + Send + 'static,
{
    on_done(Err("WebView2 extensions unsupported on non-Windows".into()));
}

pub fn set_browser_extension_enabled_matching<W: AsWebViewRef + ?Sized, F>(
    _webview: &W,
    _extension_id: &str,
    _fallback_name: Option<&str>,
    _enabled: bool,
    on_done: F,
) where
    F: FnOnce(Result<(), String>) + Send + 'static,
{
    on_done(Err("WebView2 extensions unsupported on non-Windows".into()));
}

pub fn remove_browser_extension_matching<W: AsWebViewRef + ?Sized, F>(
    _webview: &W,
    _extension_id: &str,
    _fallback_name: Option<&str>,
    on_done: F,
) where
    F: FnOnce(Result<(), String>) + Send + 'static,
{
    on_done(Err("WebView2 extensions unsupported on non-Windows".into()));
}
