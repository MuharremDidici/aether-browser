use serde::{Deserialize, Serialize};
use std::fmt;

use super::default_true;

fn default_manifest_version() -> u8 {
    3
}

/// Extension permission entry compatible with Chrome MV2/MV3 permission strings and host patterns.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ExtensionPermission {
    Tabs,
    ActiveTab,
    Storage,
    Scripting,
    WebRequest,
    Cookies,
    Bookmarks,
    History,
    Downloads,
    ContextMenus,
    Notifications,
    ClipboardRead,
    ClipboardWrite,
    Alarms,
    DeclarativeNetRequest,
    SidePanel,
    Offscreen,
    #[serde(rename = "<all_urls>")]
    AllUrls,
    #[serde(untagged)]
    Custom(String),
}

impl ExtensionPermission {
    pub fn as_str(&self) -> &str {
        match self {
            Self::Tabs => "tabs",
            Self::ActiveTab => "activeTab",
            Self::Storage => "storage",
            Self::Scripting => "scripting",
            Self::WebRequest => "webRequest",
            Self::Cookies => "cookies",
            Self::Bookmarks => "bookmarks",
            Self::History => "history",
            Self::Downloads => "downloads",
            Self::ContextMenus => "contextMenus",
            Self::Notifications => "notifications",
            Self::ClipboardRead => "clipboardRead",
            Self::ClipboardWrite => "clipboardWrite",
            Self::Alarms => "alarms",
            Self::DeclarativeNetRequest => "declarativeNetRequest",
            Self::SidePanel => "sidePanel",
            Self::Offscreen => "offscreen",
            Self::AllUrls => "<all_urls>",
            Self::Custom(s) => s.as_str(),
        }
    }
}

impl From<&str> for ExtensionPermission {
    fn from(s: &str) -> Self {
        match s {
            "tabs" => Self::Tabs,
            "activeTab" => Self::ActiveTab,
            "storage" => Self::Storage,
            "scripting" => Self::Scripting,
            "webRequest" => Self::WebRequest,
            "cookies" => Self::Cookies,
            "bookmarks" => Self::Bookmarks,
            "history" => Self::History,
            "downloads" => Self::Downloads,
            "contextMenus" => Self::ContextMenus,
            "notifications" => Self::Notifications,
            "clipboardRead" => Self::ClipboardRead,
            "clipboardWrite" => Self::ClipboardWrite,
            "alarms" => Self::Alarms,
            "declarativeNetRequest" => Self::DeclarativeNetRequest,
            "sidePanel" => Self::SidePanel,
            "offscreen" => Self::Offscreen,
            "<all_urls>" => Self::AllUrls,
            other => Self::Custom(other.to_string()),
        }
    }
}

impl fmt::Display for ExtensionPermission {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Metadata for an installed browser extension persisted in `extensions.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct InstalledExtension {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_manifest_version")]
    pub manifest_version: u8,
    #[serde(default)]
    pub permissions: Vec<ExtensionPermission>,
    pub install_path: String,
    pub installed_at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon_url: Option<String>,
}

impl Default for InstalledExtension {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            version: String::new(),
            description: String::new(),
            enabled: true,
            manifest_version: default_manifest_version(),
            permissions: Vec::new(),
            install_path: String::new(),
            installed_at: 0,
            icon_url: None,
        }
    }
}

/// Top-level manifest persisted in `extensions.json` tracking installed extensions.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ExtensionsManifest {
    #[serde(default)]
    pub extensions: Vec<InstalledExtension>,
}

impl ExtensionsManifest {
    pub fn get(&self, id: &str) -> Option<&InstalledExtension> {
        self.extensions.iter().find(|e| e.id == id)
    }

    pub fn upsert(&mut self, ext: InstalledExtension) {
        if let Some(existing) = self.extensions.iter_mut().find(|e| e.id == ext.id) {
            *existing = ext;
        } else {
            self.extensions.push(ext);
        }
    }

    pub fn set_enabled(&mut self, id: &str, enabled: bool) -> bool {
        if let Some(existing) = self.extensions.iter_mut().find(|e| e.id == id) {
            existing.enabled = enabled;
            true
        } else {
            false
        }
    }

    pub fn remove(&mut self, id: &str) -> bool {
        let before = self.extensions.len();
        self.extensions.retain(|e| e.id != id);
        self.extensions.len() < before
    }
}
