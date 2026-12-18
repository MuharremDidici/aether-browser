use crate::browser::{
    self, compile_boost_css, remove_dir_with_retry, remove_dir_with_retry_sync, TelemetryJob,
    SHIELD_SNAPSHOT_FILE,
};
use crate::events::UserEvent;
use crate::limiter::CpuLimiter;
use crate::locale_strings::GLOBAL_LOCALE;
pub use crate::locale_strings::{current_global_locale, LocaleStrings};
use crate::translator;
use crate::updater;
use crate::webview2_hooks::{
    self, DownloadSettings, PermissionsStore, SharedTabEnvManager, ShortcutMap, TabEnvConfig,
};
use aether_core::hibernation::HibernationEngine;
use aether_core::models::{
    now_millis, BrowserProfile, BrowserSettings, ExtensionsManifest, InstalledExtension,
    ProfilesManifest, APP_VERSION,
};
use aether_core::storage::{
    load_extensions_manifest, load_profiles_manifest, save_extensions_manifest,
    save_profiles_manifest, write_json_atomic, StorageManager,
};
use aether_shield::ShieldEngine;
use aether_tunnel::{
    StatusCallback, TunnelConnectionState, TunnelManager, TunnelMode, TunnelRuntimeConfig,
    TunnelStatus, DEFAULT_PREFERRED_PROXY_PORT,
};
use aether_vault::PasswordVault;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Condvar, LockResult, Mutex, RwLock, RwLockReadGuard, RwLockWriteGuard};
use std::time::Duration;
use tao::event_loop::EventLoopProxy;
use uuid::Uuid;

#[derive(Debug, Clone)]
struct SharedPrivateProfile {
    dir: PathBuf,
    ref_count: usize,
}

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

const ZOOM_SAVE_DEBOUNCE: Duration = Duration::from_millis(250);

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
    pub tunnel_startup_error: Option<String>,
    pub permissions_map: PermissionsStore,
    pub boost_css_map: Arc<Mutex<HashMap<String, String>>>,
    pub download_settings: Arc<Mutex<DownloadSettings>>,
    pub block_heavy_media: Arc<AtomicBool>,
    pub shortcut_map: Arc<Mutex<ShortcutMap>>,
    pub locale_strings: Arc<Mutex<LocaleStrings>>,
    pub origin_zooms: Arc<Mutex<HashMap<String, f64>>>,
    pub origin_zooms_save_lock: Arc<Mutex<()>>,
    origin_zooms_dirty: Arc<AtomicBool>,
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
    pub crash_session_tabs_at_start: Vec<aether_core::models::SavedTab>,
    pub mounted_partitions: Mutex<HashMap<String, usize>>,
    pub pending_partition_wipes: Mutex<HashMap<String, browser::PendingPartitionWipe>>,
    proxy_auth_realm: String,
    proxy_auth_password: String,
    private_profile: Mutex<Option<SharedPrivateProfile>>,
}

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
        let mut storage_mgr = StorageManager::new(data_dir.clone());
        let profile_locked = storage_mgr.is_profile_locked();
        if !profile_locked {
            let settings: BrowserSettings = storage_mgr.settings();
            let hardware_acceleration = settings.eco.hardware_acceleration;
            let init_locale = LocaleStrings::for_language(&settings.language);
            let telemetry_tx = browser::spawn_telemetry_worker(proxy);
            let profiles_manifest = load_profiles_manifest(&base_data_dir);
            let extensions_manifest = load_extensions_manifest(&data_dir);
            let tab_env_cfg = TabEnvConfig {
                data_root: data_dir.join("Profiles").join("shared-tabs"),
                shield_config: settings.shield.clone(),
                hardware_acceleration,
                external_args: std::env::var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS").ok(),
                enable_browser_extensions: settings.extensions_enabled,
                fluent_overlay_scrollbars: false,
                custom_schemes: default_chrome_custom_schemes(),
            };
            let _ = external_webview2_args;
            #[cfg(not(test))]
            let _ = clean_profile_id;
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
                tunnel_startup_error: None,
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
                private_profile: Mutex::new(None),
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
            for dl in loaded_downloads {
                storage_mgr.upsert_download(dl);
            }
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
            if external_webview2_args {
                let ext = std::env::var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS").ok();
                webview2_hooks::theme_eco::merge_mandatory_webview2_args(
                    &base_tab_args,
                    ext.as_deref(),
                )
            } else {
                base_tab_args
            }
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
        vault_inst.set_auto_lock_minutes(settings.vault_auto_lock_minutes);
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
        let ext_env_args = std::env::var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS").ok();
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
            cpu_limiter,
            tunnel,
            tunnel_startup_error,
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
            private_profile: Mutex::new(None),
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

    /// Wakes the background ticker thread immediately when dirty/telemetry/tab flags transition.
    pub fn notify_ticker(&self) {
        notify_ticker_pair(&self.ticker_wake);
    }

    pub fn active_http_proxy_url(&self) -> Option<String> {
        active_http_proxy_url_for(
            &self.tunnel,
            &self.effective_proxy_port,
            &self.proxy_auth_password,
        )
    }

    pub fn proxy_auth_credentials(&self) -> Option<(String, String)> {
        if self.tunnel.is_some()
            && !self.proxy_auth_realm.is_empty()
            && !self.proxy_auth_password.is_empty()
        {
            Some((
                self.proxy_auth_realm.clone(),
                self.proxy_auth_password.clone(),
            ))
        } else {
            None
        }
    }

    pub fn sync_translator_proxy(&self) {
        let is_tor = self
            .tunnel
            .as_ref()
            .is_some_and(|t| t.status().mode == TunnelMode::Tor);
        translator::set_active_proxy_mode(self.active_http_proxy_url(), is_tor);
    }

    pub fn sync_shortcuts_and_locale(&self, overrides: &HashMap<String, String>, language: &str) {
        if let Ok(mut map) = self.shortcut_map.lock() {
            map.sync_overrides(overrides);
        }
        let next_loc = LocaleStrings::for_language(language);
        if let Ok(mut loc) = self.locale_strings.lock() {
            *loc = next_loc.clone();
        }
        if let Ok(mut g) = GLOBAL_LOCALE.lock() {
            *g = next_loc;
        }
    }

    pub fn get_origin_zoom(&self, origin: &str) -> Option<f64> {
        let key = origin.trim();
        if key.is_empty() {
            return None;
        }
        self.origin_zooms
            .lock()
            .ok()
            .and_then(|m| m.get(key).copied())
    }

    pub fn set_origin_zoom(&self, origin: &str, factor: f64) -> f64 {
        let clamped = if factor.is_finite() {
            factor.clamp(0.25, 3.0)
        } else {
            1.0
        };
        let key = origin.trim();
        if key.is_empty() {
            return clamped;
        }
        if let Ok(mut m) = self.origin_zooms.lock() {
            if (clamped - 1.0).abs() <= 0.01 {
                m.remove(key);
            } else {
                m.insert(key.to_string(), clamped);
            }
        }
        self.persist_origin_zooms_async();
        clamped
    }

    pub fn persist_origin_zooms_async(&self) {
        schedule_coalesced_origin_zoom_save(
            Arc::clone(&self.origin_zooms),
            Arc::clone(&self.origin_zooms_save_lock),
            Arc::clone(&self.origin_zooms_dirty),
            Arc::clone(&self.origin_zooms_worker_active),
            self.data_dir.join("zoom-levels.json"),
            ZOOM_SAVE_DEBOUNCE,
        );
    }

    pub fn flush_origin_zooms_if_dirty_sync(&self) {
        if !self.origin_zooms_dirty.swap(false, Ordering::AcqRel) {
            return;
        }
        let _guard = self
            .origin_zooms_save_lock
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let snapshot = self
            .origin_zooms
            .lock()
            .map(|m| m.clone())
            .unwrap_or_default();
        let _ = write_json_atomic(&self.data_dir.join("zoom-levels.json"), &snapshot);
    }

    pub fn release_private_profile_dir(&self, dir: &Path) {
        release_shared_private_profile_in(&self.private_profile, dir, false);
    }

    pub fn mount_partition(&self, partition: &str) {
        if let Ok(mut map) = self.mounted_partitions.lock() {
            mount_partition_in(&mut map, partition);
        }
    }

    pub fn unmount_partition(&self, partition: &str) {
        if let Ok(mut map) = self.mounted_partitions.lock() {
            unmount_partition_in(&mut map, partition);
        }
    }

    pub fn unmount_partitions(&self, partitions: impl IntoIterator<Item = String>) {
        if let Ok(mut map) = self.mounted_partitions.lock() {
            for partition in partitions {
                unmount_partition_in(&mut map, &partition);
            }
        }
    }

    pub fn is_partition_mounted_anywhere(&self, partition: &str) -> bool {
        self.mounted_partitions
            .lock()
            .map(|map| map.get(partition).copied().unwrap_or(0) > 0)
            .unwrap_or(false)
    }

    pub fn queue_partition_wipe(&self, partition: &str, wipe: browser::PendingPartitionWipe) {
        if let Ok(mut map) = self.pending_partition_wipes.lock() {
            browser::queue_partition_wipe(&mut map, partition, wipe);
        }
    }

    pub fn consume_partition_wipe(&self, partition: &str) -> Option<browser::PendingPartitionWipe> {
        self.pending_partition_wipes
            .lock()
            .ok()
            .and_then(|mut map| browser::consume_partition_wipe(&mut map, partition))
    }

    pub fn remove_pending_partition_wipe(&self, partition: &str) {
        if let Ok(mut map) = self.pending_partition_wipes.lock() {
            map.remove(partition);
        }
    }

    // --- Profile Management (`profiles.json` in `base_data_dir`) ---

    pub fn get_profiles(&self) -> ProfilesManifest {
        self.profiles
            .lock()
            .map(|m| m.clone())
            .unwrap_or_else(|_| load_profiles_manifest(&self.base_data_dir))
    }

    pub fn create_profile(
        &self,
        name: &str,
        avatar_color: Option<&str>,
        avatar_emoji: Option<&str>,
    ) -> Result<BrowserProfile, String> {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err("Profile name cannot be empty".to_string());
        }
        let clean_name: String = trimmed.chars().take(64).collect();
        let mut guard = self.profiles.lock().unwrap_or_else(|e| e.into_inner());
        let base_slug = sanitize_profile_slug(&clean_name);
        let mut candidate = if base_slug == "default" {
            "profile".to_string()
        } else {
            base_slug.clone()
        };
        let mut suffix = 2usize;
        while guard.profiles.iter().any(|p| p.id == candidate) {
            candidate = format!("{base_slug}-{suffix}");
            suffix += 1;
        }
        let now = now_millis();
        let profile = BrowserProfile {
            id: candidate,
            name: clean_name,
            avatar_color: avatar_color
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("#6366f1")
                .chars()
                .take(32)
                .collect(),
            avatar_emoji: avatar_emoji
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("🌐")
                .chars()
                .take(8)
                .collect(),
            created_at: now,
            last_used_at: now,
        };
        guard.upsert_profile(profile.clone());
        save_profiles_manifest(&self.base_data_dir, &guard)
            .map_err(|e| format!("Failed to save profiles manifest: {e}"))?;
        Ok(profile)
    }

    pub fn update_profile(
        &self,
        id: &str,
        name: Option<&str>,
        avatar_color: Option<&str>,
        avatar_emoji: Option<&str>,
    ) -> Result<BrowserProfile, String> {
        let clean_id = sanitize_profile_id(id);
        let mut guard = self.profiles.lock().unwrap_or_else(|e| e.into_inner());
        let updated = {
            let Some(existing) = guard.profiles.iter_mut().find(|p| p.id == clean_id) else {
                return Err(format!("Profile not found: {clean_id}"));
            };
            if let Some(n) = name {
                let t = n.trim();
                if t.is_empty() {
                    return Err("Profile name cannot be empty".to_string());
                }
                existing.name = t.chars().take(64).collect();
            }
            if let Some(c) = avatar_color {
                let t = c.trim();
                if !t.is_empty() {
                    existing.avatar_color = t.chars().take(32).collect();
                }
            }
            if let Some(em) = avatar_emoji {
                let t = em.trim();
                if !t.is_empty() {
                    existing.avatar_emoji = t.chars().take(8).collect();
                }
            }
            existing.clone()
        };
        save_profiles_manifest(&self.base_data_dir, &guard)
            .map_err(|e| format!("Failed to save profiles manifest: {e}"))?;
        Ok(updated)
    }

    pub fn delete_profile(&self, id: &str) -> Result<ProfilesManifest, String> {
        let clean_id = sanitize_profile_id(id);
        if clean_id == "default" {
            return Err("Cannot delete the default profile".to_string());
        }
        let mut guard = self.profiles.lock().unwrap_or_else(|e| e.into_inner());
        if !guard.remove_profile(&clean_id) {
            return Err(format!("Cannot remove profile: {clean_id}"));
        }
        save_profiles_manifest(&self.base_data_dir, &guard)
            .map_err(|e| format!("Failed to save profiles manifest: {e}"))?;
        Ok(guard.clone())
    }

    pub fn set_active_profile(&self, id: &str) -> Result<ProfilesManifest, String> {
        let clean_id = sanitize_profile_id(id);
        let mut guard = self.profiles.lock().unwrap_or_else(|e| e.into_inner());
        if !guard.set_active_profile(&clean_id) {
            return Err(format!("Profile not found: {clean_id}"));
        }
        let now = now_millis();
        if let Some(p) = guard.profiles.iter_mut().find(|p| p.id == clean_id) {
            p.last_used_at = now;
        }
        save_profiles_manifest(&self.base_data_dir, &guard)
            .map_err(|e| format!("Failed to save profiles manifest: {e}"))?;
        Ok(guard.clone())
    }

    pub fn launch_profile_window(&self, profile_id: &str) -> Result<u32, String> {
        let clean_id = sanitize_profile_id(profile_id);
        {
            let mut guard = self.profiles.lock().unwrap_or_else(|e| e.into_inner());
            if clean_id != "default" && !guard.profiles.iter().any(|p| p.id == clean_id) {
                return Err(format!("Profile not found: {clean_id}"));
            }
            if let Some(p) = guard.profiles.iter_mut().find(|p| p.id == clean_id) {
                p.last_used_at = now_millis();
            }
            let _ = save_profiles_manifest(&self.base_data_dir, &guard);
        }
        let exe = std::env::current_exe()
            .map_err(|e| format!("Failed to locate current executable: {e}"))?;
        let args = build_launch_profile_args(
            &self.base_data_dir,
            &StorageManager::default_data_dir(),
            &clean_id,
        );
        let child = std::process::Command::new(exe)
            .args(&args)
            .spawn()
            .map_err(|e| format!("Failed to launch profile '{clean_id}': {e}"))?;
        Ok(child.id())
    }

    // --- Extensions Management (`extensions.json` in profile `data_dir`) ---

    pub fn extensions_store_handle(&self) -> ExtensionsStoreHandle {
        ExtensionsStoreHandle {
            data_dir: self.data_dir.clone(),
            extensions: Arc::clone(&self.extensions),
            storage: Arc::clone(&self.storage),
        }
    }

    pub fn get_extensions(&self) -> ExtensionsManifest {
        self.extensions_store_handle().get_extensions()
    }

    pub fn set_extensions(&self, manifest: ExtensionsManifest) -> Result<(), String> {
        self.extensions_store_handle().set_extensions(manifest)
    }

    #[cfg(test)]
    pub fn upsert_extension(&self, ext: InstalledExtension) -> Result<ExtensionsManifest, String> {
        self.extensions_store_handle().upsert_extension(ext)
    }

    #[cfg(test)]
    pub fn set_extension_enabled(
        &self,
        id: &str,
        enabled: bool,
    ) -> Result<ExtensionsManifest, String> {
        self.extensions_store_handle()
            .set_extension_enabled(id, enabled)
    }

    #[cfg(test)]
    pub fn remove_extension(&self, id: &str) -> Result<ExtensionsManifest, String> {
        self.extensions_store_handle().remove_extension(id)
    }

    #[allow(dead_code)]
    pub fn set_extension_pinned(
        &self,
        id: &str,
        pinned: bool,
    ) -> Result<ExtensionsManifest, String> {
        let mut next = self.get_extensions();
        let Some(entry) = next.extensions.iter_mut().find(|e| e.id == id) else {
            return Err(format!("Extension not found: {id}"));
        };
        entry.pinned_to_toolbar = pinned;
        self.set_extensions(next.clone())?;
        Ok(next)
    }

    #[allow(dead_code)]
    pub fn record_extension_chromium_id(
        &self,
        ext_id: &str,
        profile_key: &str,
        chromium_id: &str,
    ) -> Option<ExtensionsManifest> {
        if chromium_id.trim().is_empty() || profile_key.trim().is_empty() {
            return None;
        }
        let mut next = self.get_extensions();
        let entry = next
            .extensions
            .iter_mut()
            .find(|e| e.id == ext_id || e.install_path == ext_id)?;
        let mut changed = false;
        if entry.chromium_id.as_deref() != Some(chromium_id) && entry.chromium_id.is_none() {
            entry.chromium_id = Some(chromium_id.to_string());
            changed = true;
        }
        if entry
            .chromium_ids_by_profile
            .get(profile_key)
            .map(String::as_str)
            != Some(chromium_id)
        {
            entry
                .chromium_ids_by_profile
                .insert(profile_key.to_string(), chromium_id.to_string());
            changed = true;
        }
        if !changed {
            return None;
        }
        self.set_extensions(next.clone()).ok()?;
        Some(next)
    }

    // --- Shared WebView2 Tab Environment Manager ---

    pub fn tab_env_config_snapshot(&self) -> TabEnvConfig {
        self.tab_env_config
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn update_tab_env_config(&self, config: TabEnvConfig) {
        if let Ok(mut cfg) = self.tab_env_config.lock() {
            *cfg = config.clone();
        }
        if let Ok(guard) = self.tab_env_manager.lock() {
            if let Some(ref mgr) = *guard {
                if let Ok(mut m) = mgr.lock() {
                    m.update_config(config);
                }
            }
        }
    }

    /// Lazily initializes and returns the single process-wide `SharedTabEnvManager` on the UI thread.
    #[allow(clippy::arc_with_non_send_sync)]
    pub fn get_or_init_tab_env_manager(
        &self,
        _hwnd_owner: isize,
        data_dir: Option<&Path>,
    ) -> Arc<Mutex<SharedTabEnvManager>> {
        let mut guard = self
            .tab_env_manager
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(ref existing) = *guard {
            return Arc::clone(existing);
        }
        let mut cfg = self.tab_env_config_snapshot();
        if let Some(dir) = data_dir {
            cfg.data_root = dir.to_path_buf();
        }
        let mgr = Arc::new(Mutex::new(SharedTabEnvManager::new(cfg)));
        *guard = Some(Arc::clone(&mgr));
        mgr
    }

    pub fn has_tab_env_manager(&self) -> bool {
        self.tab_env_manager
            .lock()
            .map(|g| g.is_some())
            .unwrap_or(false)
    }
}

/// Returns `true` only when `profiles.json` is missing on disk or its active profile metadata
/// is dirty/uninitialized — avoiding synchronous disk + NTFS ACL writes on every repeat launch.
pub(crate) fn should_persist_profiles_on_startup(
    file_exists: bool,
    manifest: &ProfilesManifest,
    active_profile_id: &str,
) -> bool {
    if !file_exists {
        return true;
    }
    if manifest.active_profile_id != active_profile_id {
        return true;
    }
    manifest
        .profiles
        .iter()
        .find(|p| p.id == active_profile_id)
        .is_some_and(|p| p.last_used_at == 0)
}

/// Thread-safe handle for mutating and persisting `extensions.json` on worker threads
/// without sending non-`Send` WebView2 COM objects across threads.
#[derive(Clone)]
pub struct ExtensionsStoreHandle {
    pub data_dir: PathBuf,
    extensions: Arc<Mutex<ExtensionsManifest>>,
    storage: Arc<Mutex<StorageManager>>,
}

impl ExtensionsStoreHandle {
    pub fn get_extensions(&self) -> ExtensionsManifest {
        self.extensions
            .lock()
            .map(|m| m.clone())
            .unwrap_or_else(|_| load_extensions_manifest(&self.data_dir))
    }

    fn set_extensions(&self, manifest: ExtensionsManifest) -> Result<(), String> {
        save_extensions_manifest(&self.data_dir, &manifest)
            .map_err(|e| format!("Failed to save extensions manifest: {e}"))?;
        if let Ok(mut guard) = self.extensions.lock() {
            *guard = manifest.clone();
        }
        if let Ok(mut st) = self.storage.lock() {
            let _ = st.save_extensions(manifest);
        }
        Ok(())
    }

    pub fn upsert_extension(&self, ext: InstalledExtension) -> Result<ExtensionsManifest, String> {
        let mut next = self.get_extensions();
        next.upsert(ext);
        self.set_extensions(next.clone())?;
        Ok(next)
    }

    pub fn set_extension_enabled(
        &self,
        id: &str,
        enabled: bool,
    ) -> Result<ExtensionsManifest, String> {
        let mut next = self.get_extensions();
        if !next.set_enabled(id, enabled) {
            return Err(format!("Extension not found: {id}"));
        }
        self.set_extensions(next.clone())?;
        Ok(next)
    }

    pub fn remove_extension(&self, id: &str) -> Result<ExtensionsManifest, String> {
        let mut next = self.get_extensions();
        if !next.remove(id) {
            return Err(format!("Extension not found: {id}"));
        }
        self.set_extensions(next.clone())?;
        Ok(next)
    }
}

/// Debounces and coalesces rapid origin zoom updates onto at most ONE background writer thread.
pub(crate) fn schedule_coalesced_origin_zoom_save(
    zooms: Arc<Mutex<HashMap<String, f64>>>,
    save_lock: Arc<Mutex<()>>,
    dirty: Arc<AtomicBool>,
    worker_active: Arc<AtomicBool>,
    path: PathBuf,
    debounce: Duration,
) -> bool {
    dirty.store(true, Ordering::Release);
    if worker_active
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return false;
    }
    let worker_active_bg = Arc::clone(&worker_active);
    let spawned = std::thread::Builder::new()
        .name("aether-zoom-save".into())
        .spawn(move || loop {
            if !debounce.is_zero() {
                std::thread::sleep(debounce);
            }
            if dirty.swap(false, Ordering::AcqRel) {
                let _guard = save_lock.lock().unwrap_or_else(|e| e.into_inner());
                let snapshot = zooms.lock().map(|m| m.clone()).unwrap_or_default();
                let _ = write_json_atomic(&path, &snapshot);
            }
            if !dirty.load(Ordering::Acquire) {
                worker_active_bg.store(false, Ordering::Release);
                if !dirty.load(Ordering::Acquire)
                    || worker_active_bg
                        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                        .is_err()
                {
                    break;
                }
            }
        });
    if spawned.is_err() {
        worker_active.store(false, Ordering::Release);
        return false;
    }
    true
}

/// Custom WebView2 scheme descriptor registered exclusively on the Direct environment
/// so `aether-chrome://localhost/...` resolves inside the privileged Chrome UI controller only.
pub fn default_chrome_custom_schemes() -> Vec<webview2_hooks::CustomSchemeConfig> {
    vec![webview2_hooks::CustomSchemeConfig {
        scheme_name: "aether-chrome".to_string(),
        treat_as_secure: true,
        has_authority_component: true,
        allowed_origins: Vec::new(),
    }]
}

/// Sanitizes a CLI or persisted profile identifier to `[a-zA-Z0-9_-]`, falling back to `"default"`.
pub fn sanitize_profile_id(raw: &str) -> String {
    let cleaned: String = raw
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(64)
        .collect();
    let trimmed = cleaned.trim_matches(['-', '_']);
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("default") {
        "default".to_string()
    } else {
        trimmed.to_string()
    }
}

fn sanitize_profile_slug(name: &str) -> String {
    let mut slug = String::new();
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
        } else if (ch == '-' || ch == '_' || ch.is_whitespace()) && !slug.ends_with('-') {
            slug.push('-');
        }
        if slug.len() >= 48 {
            break;
        }
    }
    let trimmed = slug.trim_matches(['-', '_']);
    if trimmed.is_empty() {
        "profile".to_string()
    } else {
        trimmed.to_string()
    }
}

pub(crate) fn build_launch_profile_args(
    base_data_dir: &Path,
    default_data_dir: &Path,
    profile_id: &str,
) -> Vec<String> {
    let clean_id = sanitize_profile_id(profile_id);
    let mut args = vec![format!("--profile={clean_id}")];
    if base_data_dir != default_data_dir {
        args.push(format!("--user-data-dir={}", base_data_dir.display()));
    }
    args
}

pub(crate) fn notify_ticker_pair(wake: &(Mutex<bool>, Condvar)) {
    let (lock, cvar) = wake;
    if let Ok(mut woken) = lock.lock() {
        *woken = true;
        cvar.notify_one();
    }
}

fn mount_partition_in(map: &mut HashMap<String, usize>, partition: &str) {
    *map.entry(partition.to_string()).or_insert(0) += 1;
}

fn unmount_partition_in(map: &mut HashMap<String, usize>, partition: &str) {
    if let Some(count) = map.get_mut(partition) {
        if *count <= 1 {
            map.remove(partition);
        } else {
            *count -= 1;
        }
    }
}

#[cfg(test)]
fn acquire_shared_private_profile_in(slot: &Mutex<Option<SharedPrivateProfile>>) -> PathBuf {
    let mut guard = slot.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(ref mut existing) = *guard {
        existing.ref_count += 1;
        return existing.dir.clone();
    }
    let name = crate::limiter::format_private_profile_dir_name(std::process::id(), Uuid::new_v4());
    let dir = std::env::temp_dir().join(name);
    let _ = std::fs::create_dir_all(&dir);
    *guard = Some(SharedPrivateProfile {
        dir: dir.clone(),
        ref_count: 1,
    });
    dir
}

fn release_shared_private_profile_in(
    slot: &Mutex<Option<SharedPrivateProfile>>,
    dir: &Path,
    sync_remove: bool,
) {
    let mut to_delete: Option<PathBuf> = None;
    {
        let mut guard = slot.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(ref mut existing) = *guard {
            if existing.dir == dir {
                existing.ref_count = existing.ref_count.saturating_sub(1);
                if existing.ref_count == 0 {
                    to_delete = guard.take().map(|s| s.dir);
                }
            }
        }
    }
    if let Some(stale) = to_delete {
        if sync_remove {
            remove_dir_with_retry_sync(&stale);
        } else {
            remove_dir_with_retry(stale);
        }
    }
}

fn active_http_proxy_url_for(
    tunnel: &Option<Arc<TunnelManager>>,
    effective_proxy_port: &AtomicU16,
    proxy_auth_password: &str,
) -> Option<String> {
    let port = effective_proxy_port.load(Ordering::Relaxed);
    if port == 0 {
        return None;
    }
    if let Some(ref mgr) = tunnel {
        let status = mgr.status();
        if status.mode == TunnelMode::Off {
            return None;
        }
        let live_port = if status.proxy_port > 0 {
            status.proxy_port
        } else {
            port
        };
        if proxy_auth_password.is_empty() {
            return Some(format!("http://127.0.0.1:{live_port}"));
        }
        return Some(format!(
            "http://aether:{proxy_auth_password}@127.0.0.1:{live_port}"
        ));
    }
    None
}

impl Drop for AppRuntime {
    fn drop(&mut self) {
        aether_vault::zeroize_string(&mut self.proxy_auth_password);
    }
}

fn should_auto_check_remote_for(tunnel: &Option<Arc<TunnelManager>>) -> bool {
    let Some(ref mgr) = tunnel else {
        return true;
    };
    let status = mgr.status();
    !(status.mode == TunnelMode::Tor && status.state != TunnelConnectionState::Connected)
}

fn try_load_fresh_shield_snapshot(
    config: aether_core::models::ShieldConfig,
    filters_dir: &Path,
) -> Option<(ShieldEngine, usize)> {
    let snapshot_path = filters_dir.join(SHIELD_SNAPSHOT_FILE);
    if !crate::instance_bootstrap::is_shield_snapshot_fresh(&snapshot_path, filters_dir) {
        return None;
    }
    let mut shield_engine = ShieldEngine::new_empty(config);
    if shield_engine
        .load_snapshot_from_disk(&snapshot_path)
        .is_ok()
    {
        let count = shield_engine.filter_lists_status().0;
        if count > 0 {
            return Some((shield_engine, count));
        }
    }
    None
}

fn load_shield_engine_from_disk(
    config: aether_core::models::ShieldConfig,
    filters_dir: &Path,
) -> (ShieldEngine, usize) {
    let snapshot_path = filters_dir.join(SHIELD_SNAPSHOT_FILE);
    let snapshot_fresh =
        crate::instance_bootstrap::is_shield_snapshot_fresh(&snapshot_path, filters_dir);
    let mut shield_engine = ShieldEngine::new_empty(config);
    let cached_rules = if snapshot_fresh
        && shield_engine
            .load_snapshot_from_disk(&snapshot_path)
            .is_ok()
    {
        shield_engine.filter_lists_status().0
    } else {
        let count = shield_engine.load_cached_lists(filters_dir);
        if count > 0 {
            let bytes = shield_engine.serialize_engine_snapshot();
            if let Some(parent) = snapshot_path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = aether_core::storage::write_bytes_atomic(&snapshot_path, &bytes);
        }
        count
    };
    (shield_engine, cached_rules)
}

#[cfg(test)]
mod tests {
    use super::load_shield_engine_from_disk;
    use super::*;
    use crate::browser::SHIELD_SNAPSHOT_FILE;
    use aether_core::models::ShieldConfig;

    #[test]
    fn shield_engine_is_send_and_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<ShieldEngine>();
        assert_send_sync::<SharedShield>();
    }

    #[test]
    fn shared_shield_supports_concurrent_reads_and_lock_alias() {
        let shared = Arc::new(SharedShield::new(ShieldEngine::new_empty(
            ShieldConfig::default(),
        )));
        std::thread::scope(|s| {
            for _ in 0..4 {
                let sh = Arc::clone(&shared);
                s.spawn(move || {
                    let guard = sh.read().expect("read lock succeeds");
                    assert!(guard.config().enabled);
                });
            }
        });
        let write_guard = shared
            .lock()
            .expect("legacy lock alias returns write guard");
        write_guard.record_https_upgrade();
        assert_eq!(write_guard.stats().https_upgrades, 1);
    }

    #[test]
    fn async_shield_loader_builds_and_reuses_disk_snapshot() {
        let dir = std::env::temp_dir().join(format!("aether-shield-bg-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let empty = ShieldEngine::new_empty(ShieldConfig::default());
        assert_eq!(empty.filter_lists_status().0, 0);

        let (compiled, count_first) = load_shield_engine_from_disk(ShieldConfig::default(), &dir);
        assert!(count_first > 0);
        assert_eq!(compiled.filter_lists_status().0, count_first);
        assert!(dir.join(SHIELD_SNAPSHOT_FILE).exists());

        let (from_snap, count_second) = load_shield_engine_from_disk(ShieldConfig::default(), &dir);
        assert_eq!(count_second, count_first);
        assert_eq!(from_snap.filter_lists_status().0, count_first);

        let (sync_snap, sync_count) =
            super::try_load_fresh_shield_snapshot(ShieldConfig::default(), &dir)
                .expect("fresh snapshot should load synchronously");
        assert_eq!(sync_count, count_first);
        assert_eq!(sync_snap.filter_lists_status().0, count_first);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn private_profile_dir_is_refcounted_and_cleaned_up_on_last_release() {
        let slot = std::sync::Mutex::new(None);
        let p1 = super::acquire_shared_private_profile_in(&slot);
        let p2 = super::acquire_shared_private_profile_in(&slot);
        assert_eq!(p1, p2);
        assert!(p1.exists());

        super::release_shared_private_profile_in(&slot, &p1, true);
        assert!(p1.exists(), "must stay alive while ref_count == 1");

        super::release_shared_private_profile_in(&slot, &p2, true);
        assert!(!p1.exists(), "must be deleted once ref_count reaches 0");
    }

    #[test]
    fn active_http_proxy_url_embeds_per_session_basic_auth_credentials() {
        let dir = std::env::temp_dir().join(format!("aether-rt-proxy-{}", Uuid::new_v4()));
        let mgr = Arc::new(
            TunnelManager::start(
                &dir,
                TunnelMode::Doh,
                TunnelRuntimeConfig::default(),
                "cloudflare",
                "",
                Arc::new(|_| {}),
            )
            .unwrap(),
        );
        let port = AtomicU16::new(mgr.proxy_port());
        let tunnel = Some(Arc::clone(&mgr));
        let url = super::active_http_proxy_url_for(&tunnel, &port, "secret-uuid-pw")
            .expect("active proxy URL should be returned when mode != Off");
        assert_eq!(
            url,
            format!(
                "http://aether:secret-uuid-pw@127.0.0.1:{}",
                mgr.proxy_port()
            )
        );
        mgr.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn storage_manager_detects_profile_lock_conflict() {
        let dir = std::env::temp_dir().join(format!("aether-rt-lock-{}", Uuid::new_v4()));
        let first = StorageManager::try_new(dir.clone()).expect("first lock succeeds");
        assert!(first.is_profile_locked());

        let second = StorageManager::new(dir.clone());
        assert!(!second.is_profile_locked());

        drop(second);
        drop(first);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn mounted_partitions_refcount_protects_sibling_windows() {
        let mut map = HashMap::new();
        mount_partition_in(&mut map, "persist:work");
        mount_partition_in(&mut map, "persist:work");
        assert_eq!(map.get("persist:work").copied(), Some(2));

        unmount_partition_in(&mut map, "persist:work");
        assert_eq!(map.get("persist:work").copied(), Some(1));

        unmount_partition_in(&mut map, "persist:work");
        assert!(!map.contains_key("persist:work"));
    }

    fn make_test_event_loop() -> tao::event_loop::EventLoop<UserEvent> {
        let mut builder = tao::event_loop::EventLoopBuilder::<UserEvent>::with_user_event();
        #[cfg(target_os = "windows")]
        {
            use tao::platform::windows::EventLoopBuilderExtWindows;
            builder.with_any_thread(true);
        }
        builder.build()
    }

    #[test]
    fn lazy_off_tunnel_uses_zero_threads_and_enables_quic() {
        let dir = std::env::temp_dir().join(format!("aether-rt-lazy-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let event_loop = make_test_event_loop();
        let proxy = event_loop.create_proxy();

        let runtime = AppRuntime::initialize(dir.clone(), proxy, false);
        assert!(runtime.profile_locked);
        assert_eq!(runtime.profile_id, "default");
        assert_eq!(runtime.effective_proxy_port.load(Ordering::Acquire), 0);
        assert!(
            !runtime.tab_args.contains("--proxy-server"),
            "lazy Off mode must not inject --proxy-server"
        );
        assert!(
            !runtime.tab_args.contains("--disable-quic"),
            "lazy Off mode must not disable HTTP/3 QUIC"
        );
        let tunnel = runtime.tunnel.as_ref().expect("tunnel manager created");
        assert!(
            !tunnel.is_runtime_active(),
            "lazy Off mode must spawn 0 Tokio/Tor/proxy threads until activated"
        );
        assert_eq!(tunnel.proxy_port(), 0);
        assert_eq!(tunnel.status().mode, TunnelMode::Off);

        // SharedTabEnvManager initializes lazily on demand
        assert!(!runtime.has_tab_env_manager());
        let env_mgr = runtime.get_or_init_tab_env_manager(0, None);
        assert!(runtime.has_tab_env_manager());
        let env_mgr2 = runtime.get_or_init_tab_env_manager(0, None);
        assert!(Arc::ptr_eq(&env_mgr, &env_mgr2));

        tunnel.shutdown();
        drop(runtime);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn profiles_and_extensions_crud_and_launch_args_work() {
        let dir = std::env::temp_dir().join(format!("aether-rt-prof-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let event_loop = make_test_event_loop();
        let proxy = event_loop.create_proxy();

        let runtime = AppRuntime::initialize(dir.clone(), proxy, false);
        let initial = runtime.get_profiles();
        assert_eq!(initial.active_profile_id, "default");
        assert_eq!(initial.profiles.len(), 1);

        let work = runtime
            .create_profile("Work Profile", Some("#10b981"), Some("💼"))
            .unwrap();
        assert_eq!(work.id, "work-profile");
        let updated = runtime
            .update_profile(&work.id, Some("Work 2"), None, Some("🚀"))
            .unwrap();
        assert_eq!(updated.name, "Work 2");
        assert_eq!(updated.avatar_emoji, "🚀");

        assert!(runtime.delete_profile("default").is_err());
        let after_del = runtime.delete_profile(&work.id).unwrap();
        assert_eq!(after_del.profiles.len(), 1);

        // Extensions CRUD
        let ext = InstalledExtension {
            id: "ext-1".into(),
            name: "Sample Ext".into(),
            version: "1.0.0".into(),
            ..Default::default()
        };
        let m1 = runtime.upsert_extension(ext).unwrap();
        assert_eq!(m1.extensions.len(), 1);
        let m2 = runtime.set_extension_enabled("ext-1", false).unwrap();
        assert!(!m2.get("ext-1").unwrap().enabled);
        let m3 = runtime.remove_extension("ext-1").unwrap();
        assert!(m3.extensions.is_empty());

        // Sanitization & launch args
        assert_eq!(sanitize_profile_id("../bad!id "), "badid");
        assert_eq!(sanitize_profile_id("!!!"), "default");
        let args = build_launch_profile_args(&dir, Path::new("C:\\Other"), "work-1");
        assert_eq!(args[0], "--profile=work-1");
        assert!(args[1].starts_with("--user-data-dir="));

        if let Some(ref t) = runtime.tunnel {
            t.shutdown();
        }
        drop(runtime);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn app_runtime_registers_aether_chrome_scheme_config_strictly() {
        let schemes = super::default_chrome_custom_schemes();
        assert_eq!(schemes.len(), 1);
        assert_eq!(schemes[0].scheme_name, "aether-chrome");
        assert!(schemes[0].treat_as_secure);
        assert!(schemes[0].has_authority_component);
        assert!(schemes[0].allowed_origins.is_empty());

        let dir = std::env::temp_dir().join(format!("aether-rt-scheme-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let event_loop = make_test_event_loop();
        let runtime = AppRuntime::initialize(dir.clone(), event_loop.create_proxy(), false);
        let snap = runtime.tab_env_config_snapshot();
        assert_eq!(snap.custom_schemes, schemes);
        if let Some(ref t) = runtime.tunnel {
            t.shutdown();
        }
        drop(runtime);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
