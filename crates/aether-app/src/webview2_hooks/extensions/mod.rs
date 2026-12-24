//! Chrome / MV3 WebExtensions loader for Aether Browser.
//!
//! Includes:
//! - Pure-Rust CRX2/CRX3 (`Cr24`) + ZIP (Store / Deflate via `flate2`) extractor with strict
//!   zip-slip, symlink, file-count (2,048), and uncompressed-size (64 MB) bounds.
//! - `manifest.json` parser (`ExtensionManifest`) supporting MV2 & MV3.
//! - WebView2 COM wrappers for `ICoreWebView2Profile7::{AddBrowserExtension, GetBrowserExtensions}`
//!   and `ICoreWebView2BrowserExtension::{Enable, Remove}`.

use serde::{Deserialize, Serialize};

mod archive;
mod crx;
mod manifest;
#[cfg(not(target_os = "windows"))]
mod webview2_stub;
#[cfg(target_os = "windows")]
mod webview2_win;

#[cfg(test)]
mod tests;

/// Maximum cumulative uncompressed size allowed for a single extension archive (64 MB).
pub const MAX_EXTENSION_UNCOMPRESSED_BYTES: usize = 64 * 1024 * 1024;

/// Maximum number of entries allowed inside a single extension archive.
pub const MAX_EXTENSION_FILES: usize = 2_048;

/// Parsed Chrome WebExtension `manifest.json` metadata (MV2 / MV3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtensionManifest {
    pub name: String,
    pub version: String,
    pub manifest_version: u8,
    pub description: String,
    pub permissions: Vec<String>,
    pub host_permissions: Vec<String>,
    #[serde(default)]
    pub icons: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    pub update_url: Option<String>,
    #[serde(default)]
    pub key: Option<String>,
}

/// Live WebView2 extension descriptor queried from `ICoreWebView2Profile7`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrowserExtensionInfo {
    pub id: String,
    pub name: String,
    pub enabled: bool,
}

pub use archive::extract_extension_archive;
pub use crx::{
    chromium_id_from_manifest_key, extract_crx_chromium_id, parse_crx_header, verify_crx_signature,
    CrxFormat,
};
#[cfg(test)]
pub use crx::{chromium_id_from_public_key, strip_crx_header};
#[allow(unused_imports)]
pub use crx::{verify_crx_publisher_signature, PublisherKeyPin};
pub use manifest::{parse_manifest_json, select_best_extension_icon};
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
