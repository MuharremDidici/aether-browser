//! `AppRuntime` profile initialization orchestrated from cohesive startup submodules.

mod bg_tasks;
mod locked;
mod tunnel_setup;

use super::helpers::{default_chrome_custom_schemes, try_load_fresh_shield_snapshot};
use super::profiles::{sanitize_profile_id, should_persist_profiles_on_startup};
use super::{AppRuntime, SharedShield};
use crate::browser::{self, compile_boost_css};
use crate::events::UserEvent;
use crate::limiter::CpuLimiter;
use crate::locale_strings::{LocaleStrings, GLOBAL_LOCALE};
#[cfg(test)]
use crate::webview2_hooks;
use crate::webview2_hooks::{DownloadSettings, PermissionsStore, ShortcutMap, TabEnvConfig};
use aether_core::hibernation::HibernationEngine;
use aether_core::models::{now_millis, BrowserSettings};
use aether_core::storage::{
    load_extensions_manifest, load_profiles_manifest, save_profiles_manifest, StorageManager,
};
use aether_shield::ShieldEngine;
use bg_tasks::{spawn_startup_filter_loader, spawn_startup_update_check};
use locked::{
    build_initial_pilot_slot, build_unlocked_stub_runtime, init_vault_for_profile,
    mark_stale_downloads_interrupted,
};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU64};
use std::sync::{Arc, Condvar, Mutex};
use tao::event_loop::EventLoopProxy;
use tunnel_setup::start_tunnel_and_hydrate_lanes;

impl AppRuntime {
    #[cfg(test)]
    pub fn initialize(
        data_dir: PathBuf,
        proxy: EventLoopProxy<UserEvent>,
        external_webview2_args: bool,
    ) -> Arc<Self> {
        Self::initialize_for_profile(
            data_dir.clone(),
            data_dir,
            "default".to_string(),
            proxy,
            external_webview2_args,
        )
    }

    #[allow(clippy::arc_with_non_send_sync)]
    pub fn initialize_for_profile(
        base_data_dir: PathBuf,
        data_dir: PathBuf,
        profile_id: String,
        proxy: EventLoopProxy<UserEvent>,
        external_webview2_args: bool,
    ) -> Arc<Self> {
        let clean_profile_id = sanitize_profile_id(&profile_id);
        let mut storage_mgr = StorageManager::try_new(data_dir.clone()).unwrap_or_else(|err| {
            eprintln!("[aether] StorageManager::try_new failed for {}: {err}; falling back to StorageManager::new", data_dir.display());
            StorageManager::new(data_dir.clone())
        });
        if !storage_mgr.is_profile_locked() {
            return build_unlocked_stub_runtime(
                base_data_dir,
                data_dir,
                clean_profile_id,
                storage_mgr,
                proxy,
                external_webview2_args,
            );
        }

        let unclean_shutdown = storage_mgr.was_unclean_shutdown();
        let crash_tabs = storage_mgr.session().map(|s| s.tabs).unwrap_or_default();
        storage_mgr.mark_session_active();
        let loaded_downloads = mark_stale_downloads_interrupted(&mut storage_mgr);

        let settings: BrowserSettings = storage_mgr.settings();
        let hibernation = Arc::new(Mutex::new(HibernationEngine::new(settings.eco.clone())));
        let tunnel_boot =
            start_tunnel_and_hydrate_lanes(&data_dir, &storage_mgr, &settings, &proxy);

        #[cfg(test)]
        let tab_args =
            build_test_tab_args(&settings, tunnel_boot.proxy_port, external_webview2_args);
        #[cfg(not(test))]
        let _ = external_webview2_args;

        let filters_dir = data_dir.join("filters");
        let (initial_shield, sync_snapshot_rules) =
            match try_load_fresh_shield_snapshot(settings.shield.clone(), &filters_dir) {
                Some((engine, count)) => (engine, count),
                None => (ShieldEngine::new_empty(settings.shield.clone()), 0),
            };
        let shield = Arc::new(SharedShield::new(initial_shield));
        let vault = init_vault_for_profile(&data_dir, settings.vault_auto_lock_minutes);

        let mut initial_boost_css = HashMap::new();
        for (origin, cfg) in storage_mgr.list_boost_configs() {
            let compiled = compile_boost_css(&cfg, None);
            if !compiled.trim().is_empty() {
                initial_boost_css.insert(origin, compiled);
            }
        }
        let mut perms = HashMap::new();
        for p in storage_mgr.list_permissions(None) {
            perms.insert((p.origin, p.permission), p.setting);
        }
        let permissions_map: PermissionsStore = Arc::new(Mutex::new(perms));

        let mut cpu_lim = CpuLimiter::new();
        let lim = settings.resource_limiter.clone().clamped();
        cpu_lim.set_limit(lim.cpu_limit_enabled, lim.cpu_limit_percent);

        let initial_download_dir = if !settings.download_directory.trim().is_empty() {
            PathBuf::from(&settings.download_directory)
        } else {
            dirs::download_dir().unwrap_or_else(|| PathBuf::from("."))
        };
        let download_settings = Arc::new(Mutex::new(DownloadSettings {
            download_dir: initial_download_dir,
            ask_where_to_save: settings.ask_where_to_save,
        }));
        let block_heavy_media = Arc::new(AtomicBool::new(settings.eco.block_heavy_media));
        let shortcut_map = Arc::new(Mutex::new(ShortcutMap::from_overrides(
            &settings.shortcut_overrides,
        )));
        let init_locale = LocaleStrings::for_language(&settings.language);
        if let Ok(mut g) = GLOBAL_LOCALE.lock() {
            *g = init_locale.clone();
        }
        let origin_zooms: HashMap<String, f64> =
            std::fs::read_to_string(data_dir.join("zoom-levels.json"))
                .ok()
                .and_then(|raw| serde_json::from_str(&raw).ok())
                .unwrap_or_default();

        let telemetry_tx = browser::spawn_telemetry_worker(proxy.clone());
        let profiles_manifest = load_and_touch_profiles_manifest(&base_data_dir, &clean_profile_id);
        let extensions_manifest = load_extensions_manifest(&data_dir);
        #[cfg(debug_assertions)]
        let ext_env_args = std::env::var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS").ok();
        #[cfg(not(debug_assertions))]
        let ext_env_args = None;
        let tab_env_cfg = TabEnvConfig {
            data_root: data_dir.join("Profiles").join("shared-tabs"),
            shield_config: settings.shield.clone(),
            hardware_acceleration: settings.eco.hardware_acceleration,
            external_args: ext_env_args,
            enable_browser_extensions: settings.extensions_enabled,
            fluent_overlay_scrollbars: false,
            custom_schemes: default_chrome_custom_schemes(),
        };

        let runtime = Arc::new(Self {
            base_data_dir,
            data_dir: data_dir.clone(),
            #[cfg(test)]
            profile_id: clean_profile_id,
            storage: Arc::new(Mutex::new(storage_mgr)),
            profiles: Mutex::new(profiles_manifest),
            extensions: Arc::new(Mutex::new(extensions_manifest)),
            tab_env_config: Mutex::new(tab_env_cfg),
            tab_env_manager: Mutex::new(None),
            vault,
            vault_kdf_lock: Arc::new(Mutex::new(())),
            vault_write_gen: Arc::new(AtomicU64::new(0)),
            vault_pw_change_in_flight: Arc::new(AtomicBool::new(false)),
            shield,
            hibernation,
            cpu_limiter: Arc::new(Mutex::new(cpu_lim)),
            tunnel: tunnel_boot.tunnel,
            tunnel_startup_error: Mutex::new(tunnel_boot.startup_error),
            tab_folders: Arc::new(Mutex::new(browser::load_tab_folders(&data_dir))),
            live_folder_items: Arc::new(Mutex::new(HashMap::new())),
            installed_pwas: Arc::new(Mutex::new(browser::load_installed_pwas(&data_dir))),
            shared_downloads: Arc::new(Mutex::new(loaded_downloads)),
            permissions_map,
            boost_css_map: Arc::new(Mutex::new(initial_boost_css)),
            download_settings,
            block_heavy_media,
            shortcut_map,
            locale_strings: Arc::new(Mutex::new(init_locale)),
            origin_zooms: Arc::new(Mutex::new(origin_zooms)),
            origin_zooms_save_lock: Arc::new(Mutex::new(())),
            origin_zooms_dirty: Arc::new(AtomicBool::new(false)),
            origin_zooms_worker_active: Arc::new(AtomicBool::new(false)),
            telemetry_tx,
            shared_coalesced_dirty: Arc::new(AtomicBool::new(false)),
            shared_telemetry_active: Arc::new(AtomicBool::new(false)),
            shared_has_background_tabs: Arc::new(AtomicBool::new(false)),
            ticker_wake: Arc::new((Mutex::new(false), Condvar::new())),
            effective_proxy_port: Arc::new(AtomicU16::new(tunnel_boot.proxy_port)),
            update_check_in_flight: Arc::new(AtomicBool::new(false)),
            update_download_in_flight: Arc::new(AtomicBool::new(false)),
            #[cfg(test)]
            tab_args,
            profile_locked: true,
            unclean_shutdown_at_start: unclean_shutdown,
            crash_session_tabs_at_start: crash_tabs,
            mounted_partitions: Mutex::new(HashMap::new()),
            pending_partition_wipes: Mutex::new(HashMap::new()),
            proxy_auth_realm: tunnel_boot.proxy_auth_realm,
            proxy_auth_password: tunnel_boot.proxy_auth_password,
            mcp_bridge: Mutex::new(None),
            pilot: Arc::new(Mutex::new(build_initial_pilot_slot(settings.ai_posture))),
        });
        runtime.sync_translator_proxy();

        spawn_startup_filter_loader(
            &runtime,
            &settings,
            filters_dir,
            sync_snapshot_rules,
            &proxy,
        );
        if settings.auto_check_updates {
            spawn_startup_update_check(&runtime, proxy);
        }
        runtime
    }
}

fn load_and_touch_profiles_manifest(
    base_data_dir: &std::path::Path,
    clean_profile_id: &str,
) -> aether_core::models::ProfilesManifest {
    let mut profiles_manifest = load_profiles_manifest(base_data_dir);
    let profiles_file_exists = base_data_dir.join("profiles.json").exists();
    if should_persist_profiles_on_startup(
        profiles_file_exists,
        &profiles_manifest,
        clean_profile_id,
    ) {
        let now = now_millis();
        if let Some(p) = profiles_manifest
            .profiles
            .iter_mut()
            .find(|p| p.id == clean_profile_id)
        {
            p.last_used_at = now;
            profiles_manifest.active_profile_id = clean_profile_id.to_string();
        }
        if let Err(err) = save_profiles_manifest(base_data_dir, &profiles_manifest) {
            eprintln!(
                "[aether] failed to save profiles manifest to {}: {err}",
                base_data_dir.join("profiles.json").display()
            );
        }
    }
    profiles_manifest
}

#[cfg(test)]
fn build_test_tab_args(
    settings: &BrowserSettings,
    proxy_port: u16,
    external_webview2_args: bool,
) -> String {
    let base_tab_args = webview2_hooks::build_chromium_hardening_args(
        &settings.shield,
        settings.eco.hardware_acceleration,
        proxy_port,
    );
    #[cfg(debug_assertions)]
    {
        if external_webview2_args {
            let ext = std::env::var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS").ok();
            webview2_hooks::theme_eco::merge_mandatory_webview2_args(&base_tab_args, ext.as_deref())
        } else {
            base_tab_args
        }
    }
    #[cfg(not(debug_assertions))]
    {
        let _ = external_webview2_args;
        base_tab_args
    }
}
