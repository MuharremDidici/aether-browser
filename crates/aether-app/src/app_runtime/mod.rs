mod extensions;
mod helpers;
mod init;
mod profiles;
mod runtime_ops;

#[cfg(test)]
mod tests;

pub use crate::locale_strings::{current_global_locale, LocaleStrings};
#[cfg(test)]
pub use helpers::default_chrome_custom_schemes;
#[cfg(test)]
pub(crate) use helpers::{notify_ticker_pair, schedule_coalesced_origin_zoom_save};
pub use profiles::sanitize_profile_id;
#[cfg(test)]
pub(crate) use profiles::{build_launch_profile_args, should_persist_profiles_on_startup};

use crate::browser::{PendingPartitionWipe, TelemetryJob};
use crate::limiter::CpuLimiter;
use crate::webview2_hooks::{
    DownloadSettings, PermissionsStore, SharedTabEnvManager, ShortcutMap, TabEnvConfig,
};
use aether_core::hibernation::HibernationEngine;
use aether_core::models::{
    DownloadItem, ExtensionsManifest, LiveFolderItem, ProfilesManifest, SavedTab, TabFolder,
};
use aether_core::pwa::InstalledWebApp;
use aether_core::storage::StorageManager;
use aether_shield::ShieldEngine;
use aether_tunnel::TunnelManager;
use aether_vault::PasswordVault;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU64};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Condvar, LockResult, Mutex, RwLock, RwLockReadGuard, RwLockWriteGuard};

/// Concurrent read-mostly wrapper around `ShieldEngine` exposing `.read()`, `.write()`,
/// and a backward-compatible `.lock()` alias returning `RwLockWriteGuard` so legacy
/// `.lock()` callers compile unchanged while hot request checks run concurrently under `.read()`.
pub struct SharedShield(RwLock<ShieldEngine>);

impl SharedShield {
    pub fn new(engine: ShieldEngine) -> Self {
        Self(RwLock::new(engine))
    }

    pub fn read(&self) -> LockResult<RwLockReadGuard<'_, ShieldEngine>> {
        self.0.read()
    }

    pub fn write(&self) -> LockResult<RwLockWriteGuard<'_, ShieldEngine>> {
        self.0.write()
    }

    /// Backward-compatible alias for `.write()` so existing `.lock()` callers compile untouched.
    pub fn lock(&self) -> LockResult<RwLockWriteGuard<'_, ShieldEngine>> {
        self.0.write()
    }
}

/// Shared process-wide application state referenced across all in-process `BrowserWindow`s.
pub struct AppRuntime {
    pub base_data_dir: PathBuf,
    pub data_dir: PathBuf,
    #[cfg(test)]
    pub profile_id: String,
    pub storage: Arc<Mutex<StorageManager>>,
    pub profiles: Mutex<ProfilesManifest>,
    pub extensions: Arc<Mutex<ExtensionsManifest>>,
    pub tab_env_config: Mutex<TabEnvConfig>,
    tab_env_manager: Mutex<Option<Arc<Mutex<SharedTabEnvManager>>>>,
    pub vault: Arc<Mutex<PasswordVault>>,
    pub vault_kdf_lock: Arc<Mutex<()>>,
    pub vault_write_gen: Arc<AtomicU64>,
    pub vault_pw_change_in_flight: Arc<AtomicBool>,
    pub shield: Arc<SharedShield>,
    pub hibernation: Arc<Mutex<HibernationEngine>>,
    pub cpu_limiter: Arc<Mutex<CpuLimiter>>,
    pub tunnel: Option<Arc<TunnelManager>>,
    pub tunnel_startup_error: Mutex<Option<String>>,
    pub tab_folders: Arc<Mutex<Vec<TabFolder>>>,
    pub live_folder_items: Arc<Mutex<HashMap<String, Vec<LiveFolderItem>>>>,
    pub installed_pwas: Arc<Mutex<Vec<InstalledWebApp>>>,
    pub shared_downloads: Arc<Mutex<Vec<DownloadItem>>>,
    pub permissions_map: PermissionsStore,
    pub boost_css_map: Arc<Mutex<HashMap<String, String>>>,
    pub download_settings: Arc<Mutex<DownloadSettings>>,
    pub block_heavy_media: Arc<AtomicBool>,
    pub shortcut_map: Arc<Mutex<ShortcutMap>>,
    pub locale_strings: Arc<Mutex<LocaleStrings>>,
    pub origin_zooms: Arc<Mutex<HashMap<String, f64>>>,
    pub origin_zooms_save_lock: Arc<Mutex<()>>,
    pub(crate) origin_zooms_dirty: Arc<AtomicBool>,
    origin_zooms_worker_active: Arc<AtomicBool>,
    pub telemetry_tx: Sender<TelemetryJob>,
    pub shared_coalesced_dirty: Arc<AtomicBool>,
    pub shared_telemetry_active: Arc<AtomicBool>,
    pub shared_has_background_tabs: Arc<AtomicBool>,
    pub ticker_wake: Arc<(Mutex<bool>, Condvar)>,
    pub effective_proxy_port: Arc<AtomicU16>,
    pub update_check_in_flight: Arc<AtomicBool>,
    pub update_download_in_flight: Arc<AtomicBool>,
    #[cfg(test)]
    pub tab_args: String,
    pub profile_locked: bool,
    pub unclean_shutdown_at_start: bool,
    pub crash_session_tabs_at_start: Vec<SavedTab>,
    pub mounted_partitions: Mutex<HashMap<String, usize>>,
    pub pending_partition_wipes: Mutex<HashMap<String, PendingPartitionWipe>>,
    proxy_auth_realm: String,
    proxy_auth_password: String,
    pub mcp_bridge: Mutex<Option<crate::mcp_bridge::McpBridgeHandle>>,
    pub pilot: Arc<Mutex<aether_pilot::PilotSlot>>,
}

impl Drop for AppRuntime {
    fn drop(&mut self) {
        aether_vault::zeroize_string(&mut self.proxy_auth_password);
    }
}
