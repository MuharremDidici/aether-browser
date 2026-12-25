//! Locked-profile stub runtime construction, download cleanup, and vault initialization helpers.

use super::super::helpers::default_chrome_custom_schemes;
use super::super::{AppRuntime, SharedShield};
use crate::browser;
use crate::events::UserEvent;
use crate::limiter::CpuLimiter;
use crate::locale_strings::LocaleStrings;
use crate::webview2_hooks::{DownloadSettings, ShortcutMap, TabEnvConfig};
use aether_core::hibernation::HibernationEngine;
use aether_core::models::{BrowserSettings, DownloadItem};
use aether_core::storage::{load_extensions_manifest, load_profiles_manifest, StorageManager};
use aether_shield::ShieldEngine;
use aether_vault::PasswordVault;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU64};
use std::sync::{Arc, Condvar, Mutex};
use tao::event_loop::EventLoopProxy;

#[allow(clippy::arc_with_non_send_sync)]
pub(super) fn build_unlocked_stub_runtime(
    base_data_dir: PathBuf,
    data_dir: PathBuf,
    clean_profile_id: String,
    storage_mgr: StorageManager,
    proxy: EventLoopProxy<UserEvent>,
    external_webview2_args: bool,
) -> Arc<AppRuntime> {
    let settings: BrowserSettings = storage_mgr.settings();
    let hardware_acceleration = settings.eco.hardware_acceleration;
    let init_locale = LocaleStrings::for_language(&settings.language);
    let (telemetry_tx, _telemetry_rx) = std::sync::mpsc::channel();
    let _ = (proxy, external_webview2_args);
    #[cfg(not(test))]
    let _ = clean_profile_id;
    let profiles_manifest = load_profiles_manifest(&base_data_dir);
    let extensions_manifest = load_extensions_manifest(&data_dir);
    let tab_env_cfg = TabEnvConfig {
        data_root: data_dir.join("Profiles").join("shared-tabs"),
        shield_config: settings.shield.clone(),
        hardware_acceleration,
        #[cfg(debug_assertions)]
        external_args: std::env::var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS").ok(),
        #[cfg(not(debug_assertions))]
        external_args: None,
        enable_browser_extensions: settings.extensions_enabled,
        fluent_overlay_scrollbars: false,
        custom_schemes: default_chrome_custom_schemes(),
    };
    let initial_pilot_slot = build_initial_pilot_slot(settings.ai_posture);
    Arc::new(AppRuntime {
        base_data_dir,
        data_dir: data_dir.clone(),
        #[cfg(test)]
        profile_id: clean_profile_id,
        storage: Arc::new(Mutex::new(storage_mgr)),
        profiles: Mutex::new(profiles_manifest),
        extensions: Arc::new(Mutex::new(extensions_manifest)),
        tab_env_config: Mutex::new(tab_env_cfg),
        tab_env_manager: Mutex::new(None),
        vault: Arc::new(Mutex::new(PasswordVault::new(
            data_dir.join("vault.enc.json"),
        ))),
        vault_kdf_lock: Arc::new(Mutex::new(())),
        vault_write_gen: Arc::new(AtomicU64::new(0)),
        vault_pw_change_in_flight: Arc::new(AtomicBool::new(false)),
        shield: Arc::new(SharedShield::new(ShieldEngine::new_empty(settings.shield))),
        hibernation: Arc::new(Mutex::new(HibernationEngine::new(settings.eco))),
        cpu_limiter: Arc::new(Mutex::new(CpuLimiter::new())),
        tunnel: None,
        tunnel_startup_error: Mutex::new(None),
        tab_folders: Arc::new(Mutex::new(Vec::new())),
        live_folder_items: Arc::new(Mutex::new(HashMap::new())),
        installed_pwas: Arc::new(Mutex::new(Vec::new())),
        shared_downloads: Arc::new(Mutex::new(Vec::new())),
        permissions_map: Arc::new(Mutex::new(HashMap::new())),
        boost_css_map: Arc::new(Mutex::new(HashMap::new())),
        download_settings: Arc::new(Mutex::new(DownloadSettings {
            download_dir: dirs::download_dir().unwrap_or_else(|| PathBuf::from(".")),
            ask_where_to_save: settings.ask_where_to_save,
        })),
        block_heavy_media: Arc::new(AtomicBool::new(false)),
        shortcut_map: Arc::new(Mutex::new(ShortcutMap::default())),
        locale_strings: Arc::new(Mutex::new(init_locale)),
        origin_zooms: Arc::new(Mutex::new(HashMap::new())),
        origin_zooms_save_lock: Arc::new(Mutex::new(())),
        origin_zooms_dirty: Arc::new(AtomicBool::new(false)),
        origin_zooms_worker_active: Arc::new(AtomicBool::new(false)),
        telemetry_tx,
        shared_coalesced_dirty: Arc::new(AtomicBool::new(false)),
        shared_telemetry_active: Arc::new(AtomicBool::new(false)),
        shared_has_background_tabs: Arc::new(AtomicBool::new(false)),
        ticker_wake: Arc::new((Mutex::new(false), Condvar::new())),
        effective_proxy_port: Arc::new(AtomicU16::new(0)),
        update_check_in_flight: Arc::new(AtomicBool::new(false)),
        update_download_in_flight: Arc::new(AtomicBool::new(false)),
        #[cfg(test)]
        tab_args: String::new(),
        profile_locked: false,
        unclean_shutdown_at_start: false,
        crash_session_tabs_at_start: Vec::new(),
        mounted_partitions: Mutex::new(HashMap::new()),
        pending_partition_wipes: Mutex::new(HashMap::new()),
        proxy_auth_realm: String::new(),
        proxy_auth_password: String::new(),
        mcp_bridge: Mutex::new(None),
        pilot: Arc::new(Mutex::new(initial_pilot_slot)),
    })
}

pub(super) fn build_initial_pilot_slot(
    posture: aether_core::models::AiPosture,
) -> aether_pilot::PilotSlot {
    let mut slot = aether_pilot::PilotSlot::Dormant;
    slot.transition(browser::ai_posture_to_pilot(posture));
    slot
}

pub(super) fn mark_stale_downloads_interrupted(
    storage_mgr: &mut StorageManager,
) -> Vec<DownloadItem> {
    let mut loaded_downloads = storage_mgr.list_downloads();
    let mut cleaned_stale = false;
    for dl in &mut loaded_downloads {
        if dl.state == "progressing" || dl.state == "paused" {
            dl.state = "interrupted".into();
            dl.speed_bytes_per_sec = 0;
            cleaned_stale = true;
        }
    }
    if cleaned_stale {
        let _ = storage_mgr.save_downloads(loaded_downloads.clone());
    }
    loaded_downloads
}

pub(super) fn init_vault_for_profile(
    data_dir: &Path,
    vault_auto_lock_minutes: u32,
) -> Arc<Mutex<PasswordVault>> {
    let mut vault_inst = PasswordVault::new(data_dir.join("vault.enc.json"));
    let is_seamless = vault_inst.status().initialized
        && vault_inst
            .kdf_salt()
            .is_some_and(|s| crate::vault_hello::is_device_key_enrolled(data_dir, Some(&s)));
    if is_seamless {
        let mut unlocked_seamlessly = false;
        if let Some(salt) = vault_inst.kdf_salt() {
            match crate::vault_hello::unseal_device_key(data_dir, &salt) {
                Ok(key) => match vault_inst.unlock_with_derived_key(&key.0) {
                    Ok(true) => {
                        unlocked_seamlessly = true;
                    }
                    Ok(false) => {
                        eprintln!("[aether] device-seamless vault auto-unlock rejected key");
                    }
                    Err(err) => {
                        eprintln!("[aether] device-seamless vault auto-unlock failed: {err}");
                    }
                },
                Err(err) => {
                    eprintln!("[aether] device-seamless vault auto-unlock skipped: {err}");
                }
            }
        }
        if unlocked_seamlessly {
            // Bypass idle auto-lock only after device-seamless unlock succeeds (manual vault:lock still works).
            vault_inst.set_auto_lock_minutes(0);
        } else {
            vault_inst.set_auto_lock_minutes(vault_auto_lock_minutes);
        }
    } else {
        vault_inst.set_auto_lock_minutes(vault_auto_lock_minutes);
    }
    Arc::new(Mutex::new(vault_inst))
}
