//! Chrome / MV3 WebExtensions loader for Aether Browser.
//!
//! Packaging, CRX2/CRX3 verification, bounded ZIP extraction, and `manifest.json` parsing are
//! delegated to `aether_core::extensions_pkg` (feature `extensions-pkg`).
//! WebView2 COM wrappers live in `webview2_win.rs` / `webview2_stub.rs`.

use serde::{Deserialize, Serialize};

#[cfg(not(target_os = "windows"))]
mod webview2_stub;
#[cfg(target_os = "windows")]
mod webview2_win;

#[cfg(test)]
mod tests;

pub use aether_core::extensions_pkg::{
    chromium_id_from_manifest_key, extract_crx_chromium_id, extract_extension_archive,
    parse_crx_header, parse_manifest_json, select_best_extension_icon, verify_crx_signature,
    CrxFormat, ExtensionManifest,
};
#[cfg(test)]
pub use aether_core::extensions_pkg::{
    chromium_id_from_public_key, strip_crx_header, MAX_EXTENSION_FILES,
    MAX_EXTENSION_UNCOMPRESSED_BYTES,
};

/// Live WebView2 extension descriptor queried from `ICoreWebView2Profile7`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrowserExtensionInfo {
    pub id: String,
    pub name: String,
    pub enabled: bool,
}

#[allow(unused_imports)]
#[cfg(not(target_os = "windows"))]
pub use webview2_stub::{
    add_browser_extension, remove_browser_extension, remove_browser_extension_matching,
    set_browser_extension_enabled, set_browser_extension_enabled_matching,
};
#[allow(unused_imports)]
#[cfg(target_os = "windows")]
pub use webview2_win::{
    add_browser_extension, add_browser_extension_on_profile, get_browser_extensions_on_profile,
    remove_browser_extension, remove_browser_extension_matching,
    remove_browser_extension_on_profile, set_browser_extension_enabled,
    set_browser_extension_enabled_matching, set_browser_extension_enabled_on_profile,
};
