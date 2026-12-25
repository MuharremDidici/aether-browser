use super::helpers::{
    active_http_proxy_url_for, default_chrome_custom_schemes, load_shield_engine_from_disk,
    should_auto_check_remote_for, try_load_fresh_shield_snapshot,
};
use super::profiles::{sanitize_profile_id, should_persist_profiles_on_startup};
use super::{AppRuntime, SharedShield};
use crate::browser::{self, compile_boost_css};
use crate::events::UserEvent;
use crate::limiter::CpuLimiter;
use crate::locale_strings::{LocaleStrings, GLOBAL_LOCALE};
use crate::updater;
#[cfg(test)]
use crate::webview2_hooks;
use crate::webview2_hooks::{DownloadSettings, PermissionsStore, ShortcutMap, TabEnvConfig};
use aether_core::hibernation::HibernationEngine;
use aether_core::models::{now_millis, BrowserSettings, APP_VERSION};
use aether_core::storage::{
    load_extensions_manifest, load_profiles_manifest, save_profiles_manifest, StorageManager,
};
use aether_shield::ShieldEngine;
use aether_tunnel::{
    StatusCallback, TunnelConnectionState, TunnelManager, TunnelMode, TunnelRuntimeConfig,
    TunnelStatus, DEFAULT_PREFERRED_PROXY_PORT,
};
use aether_vault::PasswordVault;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU64};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;
use tao::event_loop::EventLoopProxy;
use uuid::Uuid;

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
        let profile_locked = storage_mgr.is_profile_locked();
        if !profile_locked {
            let settings: BrowserSettings = storage_mgr.settings();
            let hardware_acceleration = settings.eco.hardware_acceleration;
            let init_locale = LocaleStrings::for_language(&settings.language);
            let (telemetry_tx, _telemetry_rx) = std::sync::mpsc::channel();
            let _ = proxy;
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
            let _ = external_webview2_args;
            #[cfg(not(test))]
            let _ = clean_profile_id;
            let initial_pilot_slot = {
                let mut slot = aether_pilot::PilotSlot::Dormant;
                slot.transition(browser::ai_posture_to_pilot(settings.ai_posture));
                slot
            };
            return Arc::new(Self {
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
            });
        }
        let unclean_shutdown = storage_mgr.was_unclean_shutdown();
        let crash_tabs = storage_mgr.session().map(|s| s.tabs).unwrap_or_default();
        storage_mgr.mark_session_active();

        // Mark any stale "progressing"/"paused" downloads from prior runs as "interrupted"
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

        let settings: BrowserSettings = storage_mgr.settings();
        let hibernation = Arc::new(Mutex::new(HibernationEngine::new(settings.eco.clone())));

        let clean_tunnel_cfg = settings.tunnel.clone().sanitized();
        let initial_tunnel_mode = if clean_tunnel_cfg.auto_connect_on_start {
            TunnelMode::parse_str(&clean_tunnel_cfg.mode).unwrap_or(TunnelMode::Off)
        } else {
            TunnelMode::Off
        };
        let runtime_tunnel_cfg = TunnelRuntimeConfig {
            mode: initial_tunnel_mode.as_str().to_string(),
            auto_connect_on_start: clean_tunnel_cfg.auto_connect_on_start,
            dpi_split_sni: clean_tunnel_cfg.dpi_split_sni,
            dpi_chunk_size: clean_tunnel_cfg.dpi_chunk_size,
            block_lan_in_tor: clean_tunnel_cfg.block_lan_in_tor,
            tor_exit_country: clean_tunnel_cfg.tor_exit_country.clone(),
            tor_bridges: clean_tunnel_cfg.tor_bridges.clone(),
            custom_proxy_url: clean_tunnel_cfg.custom_proxy_url.clone(),
        };
        let tunnel_proxy = proxy.clone();
        let status_cb: StatusCallback = Arc::new(move |status| {
            let _ = tunnel_proxy.send_event(UserEvent::TunnelStatusChanged(status));
        });
        let tunnel_start_res = if initial_tunnel_mode == TunnelMode::Off {
            TunnelManager::start_lazy_off_with_preferred_port(
                &data_dir,
                runtime_tunnel_cfg,
                settings.shield.doh_provider.clone(),
                settings.shield.doh_custom_url.clone(),
                status_cb,
                Some(DEFAULT_PREFERRED_PROXY_PORT),
            )
        } else {
            TunnelManager::start_with_preferred_port(
                &data_dir,
                initial_tunnel_mode,
                runtime_tunnel_cfg,
                settings.shield.doh_provider.clone(),
                settings.shield.doh_custom_url.clone(),
                status_cb,
                Some(DEFAULT_PREFERRED_PROXY_PORT),
            )
        };
        let (tunnel, tunnel_startup_error) = match tunnel_start_res {
            Ok(mgr) => (Some(Arc::new(mgr)), None),
            Err(err) => {
                eprintln!("[aether] tunnel startup failed: {err}");
                let _ = proxy.send_event(UserEvent::TunnelStatusChanged(TunnelStatus {
                    mode: initial_tunnel_mode,
                    state: TunnelConnectionState::Error,
                    proxy_port: 0,
                    tor_bootstrap_percent: 0,
                    tor_status_text: format!("Tunnel error: {err}"),
                    active_connections: 0,
                    bytes_proxied: 0,
                    doh_provider: settings.shield.doh_provider.clone(),
                    last_error: Some(err.clone()),
                    doh_enabled: settings.shield.doh_enabled,
                    doh_custom_url: settings.shield.doh_custom_url.clone(),
                    doh_queries_total: 0,
                    doh_cache_hits: 0,
                    doh_last_latency_ms: None,
                    blocked_leaks: 0,
                    tor_circuit_generation: 0,
                    tor_engine: String::new(),
                    dpi_active: false,
                    tor_exit_country: clean_tunnel_cfg.tor_exit_country.clone(),
                    custom_proxy_display: String::new(),
                }));
                (None, Some(err))
            }
        };
        let proxy_auth_realm = format!("aether-{}", Uuid::new_v4());
        let proxy_auth_password = Uuid::new_v4().to_string();
        if let Some(ref t) = tunnel {
            t.set_doh_enabled(settings.shield.doh_enabled);
            let basic_token = format!("aether:{proxy_auth_password}");
            t.set_proxy_auth_credentials(Some(basic_token), Some(proxy_auth_realm.clone()));
            crate::webview2_hooks::resource_filter::bind_cname_doh_lane_router(Some(
                Arc::downgrade(t.lane_router()),
            ));
            // Hydrate persisted per-workspace non-Direct lanes so the loopback proxy starts
            // immediately when any workspace requires Tor/CustomProxy/DoH/FastDPI even if
            // global TunnelMode is Off.
            for ws in storage_mgr.workspaces() {
                let Some(route_mode) = aether_tunnel::WorkspaceRouteMode::parse_str(&ws.route_mode)
                else {
                    continue;
                };
                if matches!(
                    route_mode,
                    aether_tunnel::WorkspaceRouteMode::Direct
                        | aether_tunnel::WorkspaceRouteMode::WireGuard
                ) {
                    continue;
                }
                if let Ok(mut pol) = aether_tunnel::WorkspaceRoutePolicy::new(&ws.id, route_mode) {
                    if route_mode == aether_tunnel::WorkspaceRouteMode::CustomProxy
                        && !clean_tunnel_cfg.custom_proxy_url.trim().is_empty()
                    {
                        pol.custom_proxy_url = Some(clean_tunnel_cfg.custom_proxy_url.clone());
                    }
                    if let Err(err) = t.set_workspace_lane(pol) {
                        eprintln!(
                            "[aether] failed to hydrate workspace lane '{}' ({}): {err}",
                            ws.id, ws.route_mode
                        );
                    }
                }
            }
        } else {
            crate::webview2_hooks::resource_filter::bind_cname_doh_lane_router(None);
        }
        let proxy_port = tunnel.as_ref().map(|t| t.proxy_port()).unwrap_or(0);
        if proxy_port > 0 {
            browser::write_active_proxy_record(&data_dir, std::process::id(), proxy_port);
        }

        #[cfg(test)]
        let tab_args = {
            let base_tab_args = webview2_hooks::build_chromium_hardening_args(
                &settings.shield,
                settings.eco.hardware_acceleration,
                proxy_port,
            );
            #[cfg(debug_assertions)]
            let merged_args = if external_webview2_args {
                let ext = std::env::var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS").ok();
                webview2_hooks::theme_eco::merge_mandatory_webview2_args(
                    &base_tab_args,
                    ext.as_deref(),
                )
            } else {
                base_tab_args
            };
            #[cfg(not(debug_assertions))]
            let merged_args = {
                let _ = external_webview2_args;
                base_tab_args
            };
            merged_args
        };
        #[cfg(not(test))]
        let _ = external_webview2_args;

        let filters_dir = data_dir.join("filters");
        let (initial_shield, sync_snapshot_rules) =
            match try_load_fresh_shield_snapshot(settings.shield.clone(), &filters_dir) {
                Some((engine, count)) => (engine, count),
                None => (ShieldEngine::new_empty(settings.shield.clone()), 0),
            };
        let shield = Arc::new(SharedShield::new(initial_shield));

        let mut vault_inst = PasswordVault::new(data_dir.join("vault.enc.json"));
        let is_seamless = vault_inst.status().initialized
            && vault_inst
                .kdf_salt()
                .is_some_and(|s| crate::vault_hello::is_device_key_enrolled(&data_dir, Some(&s)));
        if is_seamless {
            // Bypass idle auto-lock while in device-seamless mode (manual vault:lock still works).
            vault_inst.set_auto_lock_minutes(0);
            if let Some(salt) = vault_inst.kdf_salt() {
                match crate::vault_hello::unseal_device_key(&data_dir, &salt) {
                    Ok(key) => {
                        let _ = vault_inst.unlock_with_derived_key(&key.0);
                    }
                    Err(err) => {
                        eprintln!("[aether] device-seamless vault auto-unlock skipped: {err}");
                    }
                }
            }
        } else {
            vault_inst.set_auto_lock_minutes(settings.vault_auto_lock_minutes);
        }
        let vault = Arc::new(Mutex::new(vault_inst));

        let mut initial_boost_css = HashMap::new();
        for (origin, cfg) in storage_mgr.list_boost_configs() {
            let compiled = compile_boost_css(&cfg, None);
            if !compiled.trim().is_empty() {
                initial_boost_css.insert(origin, compiled);
            }
        }
        let boost_css_map = Arc::new(Mutex::new(initial_boost_css));

        let mut perms = HashMap::new();
        for p in storage_mgr.list_permissions(None) {
            perms.insert((p.origin, p.permission), p.setting);
        }
        let permissions_map: PermissionsStore = Arc::new(Mutex::new(perms));

        let mut cpu_lim = CpuLimiter::new();
        let lim = settings.resource_limiter.clone().clamped();
        cpu_lim.set_limit(lim.cpu_limit_enabled, lim.cpu_limit_percent);
        let cpu_limiter = Arc::new(Mutex::new(cpu_lim));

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
        let locale_strings = Arc::new(Mutex::new(init_locale));

        let zoom_path = data_dir.join("zoom-levels.json");
        let origin_zooms: HashMap<String, f64> = std::fs::read_to_string(&zoom_path)
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();

        let telemetry_tx = browser::spawn_telemetry_worker(proxy.clone());

        let mut profiles_manifest = load_profiles_manifest(&base_data_dir);
        let profiles_file_exists = base_data_dir.join("profiles.json").exists();
        if should_persist_profiles_on_startup(
            profiles_file_exists,
            &profiles_manifest,
            &clean_profile_id,
        ) {
            let now = now_millis();
            if let Some(p) = profiles_manifest
                .profiles
                .iter_mut()
                .find(|p| p.id == clean_profile_id)
            {
                p.last_used_at = now;
                profiles_manifest.active_profile_id = clean_profile_id.clone();
            }
            let _ = save_profiles_manifest(&base_data_dir, &profiles_manifest);
        }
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

        let initial_pilot_slot = {
            let mut slot = aether_pilot::PilotSlot::Dormant;
            slot.transition(browser::ai_posture_to_pilot(settings.ai_posture));
            slot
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
            cpu_limiter,
            tunnel,
            tunnel_startup_error: Mutex::new(tunnel_startup_error),
            tab_folders: Arc::new(Mutex::new(browser::load_tab_folders(&data_dir))),
            live_folder_items: Arc::new(Mutex::new(HashMap::new())),
            installed_pwas: Arc::new(Mutex::new(browser::load_installed_pwas(&data_dir))),
            shared_downloads: Arc::new(Mutex::new(loaded_downloads)),
            permissions_map,
            boost_css_map,
            download_settings,
            block_heavy_media,
            shortcut_map,
            locale_strings,
            origin_zooms: Arc::new(Mutex::new(origin_zooms)),
            origin_zooms_save_lock: Arc::new(Mutex::new(())),
            origin_zooms_dirty: Arc::new(AtomicBool::new(false)),
            origin_zooms_worker_active: Arc::new(AtomicBool::new(false)),
            telemetry_tx,
            shared_coalesced_dirty: Arc::new(AtomicBool::new(false)),
            shared_telemetry_active: Arc::new(AtomicBool::new(false)),
            shared_has_background_tabs: Arc::new(AtomicBool::new(false)),
            ticker_wake: Arc::new((Mutex::new(false), Condvar::new())),
            effective_proxy_port: Arc::new(AtomicU16::new(proxy_port)),
            update_check_in_flight: Arc::new(AtomicBool::new(false)),
            update_download_in_flight: Arc::new(AtomicBool::new(false)),
            #[cfg(test)]
            tab_args,
            profile_locked: true,
            unclean_shutdown_at_start: unclean_shutdown,
            crash_session_tabs_at_start: crash_tabs,
            mounted_partitions: Mutex::new(HashMap::new()),
            pending_partition_wipes: Mutex::new(HashMap::new()),
            proxy_auth_realm: proxy_auth_realm.clone(),
            proxy_auth_password: proxy_auth_password.clone(),
            mcp_bridge: Mutex::new(None),
            pilot: Arc::new(Mutex::new(initial_pilot_slot)),
        });
        runtime.sync_translator_proxy();

        // If no fresh binary snapshot existed at startup, compile cached lists in background;
        // then run community filter refresh if needed (respecting Tor readiness & active proxy).
        let bg_shield = Arc::clone(&runtime.shield);
        let bg_shield_cfg = settings.shield.clone();
        let bg_filters_dir = filters_dir;
        let bg_tunnel = runtime.tunnel.clone();
        let bg_port = Arc::clone(&runtime.effective_proxy_port);
        let bg_proxy_pw = runtime.proxy_auth_password.clone();
        let bg_proxy = proxy.clone();
        std::thread::spawn(move || {
            let cached_rules = if sync_snapshot_rules > 0 {
                sync_snapshot_rules
            } else {
                let (mut loaded_shield, count) =
                    load_shield_engine_from_disk(bg_shield_cfg.clone(), &bg_filters_dir);
                if let Ok(mut guard) = bg_shield.write() {
                    let current_cfg = guard.config().clone();
                    if current_cfg != bg_shield_cfg {
                        loaded_shield.update_config(current_cfg);
                    }
                    *guard = loaded_shield;
                }
                count
            };

            let needs_refresh = cached_rules < 5000
                || crate::instance_bootstrap::are_cached_filters_stale(&bg_filters_dir);
            if needs_refresh {
                std::thread::sleep(Duration::from_secs(2));
                if !should_auto_check_remote_for(&bg_tunnel) {
                    return;
                }
                let proxy_str = active_http_proxy_url_for(&bg_tunnel, &bg_port, &bg_proxy_pw);
                let res = aether_shield::update_filter_lists_with_proxy_sync(
                    &bg_filters_dir,
                    proxy_str.as_deref(),
                );
                if res.any_changed && !res.extra_rules.is_empty() {
                    browser::apply_downloaded_filters_and_notify(
                        &bg_shield,
                        &bg_filters_dir,
                        res,
                        None,
                        &bg_proxy,
                    );
                }
            }
        });

        // Background auto-update check (respecting Tor readiness & active proxy)
        if settings.auto_check_updates {
            let upd_tunnel = runtime.tunnel.clone();
            let upd_proxy = proxy;
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_secs(8));
                if !should_auto_check_remote_for(&upd_tunnel) {
                    return;
                }
                let res = updater::check_for_updates(APP_VERSION);
                if res.status == "available" {
                    let _ = upd_proxy.send_event(UserEvent::AppUpdateStateChanged(res));
                }
            });
        }

        runtime
    }
}
