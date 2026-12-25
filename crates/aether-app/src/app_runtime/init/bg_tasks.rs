//! Background filter compilation/refresh and startup update-check tasks.

use super::super::helpers::{
    active_http_proxy_url_for, load_shield_engine_from_disk, should_auto_check_remote_for,
};
use super::super::AppRuntime;
use crate::browser;
use crate::events::UserEvent;
use crate::updater;
use aether_core::models::{BrowserSettings, APP_VERSION};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tao::event_loop::EventLoopProxy;

pub(super) fn spawn_startup_filter_loader(
    runtime: &Arc<AppRuntime>,
    settings: &BrowserSettings,
    filters_dir: PathBuf,
    sync_snapshot_rules: usize,
    proxy: &EventLoopProxy<UserEvent>,
) {
    let bg_shield = Arc::clone(&runtime.shield);
    let bg_shield_cfg = settings.shield.clone();
    let bg_tunnel = runtime.tunnel.clone();
    let bg_port = Arc::clone(&runtime.effective_proxy_port);
    let bg_proxy_pw = runtime.proxy_auth_password.clone();
    let bg_proxy = proxy.clone();
    if let Err(err) = browser::bg_pool::shared_bg_io_pool().submit(move || {
        let cached_rules = if sync_snapshot_rules > 0 {
            sync_snapshot_rules
        } else {
            let (mut loaded_shield, count) =
                load_shield_engine_from_disk(bg_shield_cfg.clone(), &filters_dir);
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
            || crate::instance_bootstrap::are_cached_filters_stale(&filters_dir);
        if !needs_refresh {
            return;
        }
        if let Err(err) = browser::bg_pool::shared_timer_scheduler().schedule_after(
            Duration::from_secs(2),
            move || {
                if let Err(err) = browser::bg_pool::shared_bg_io_pool().submit(move || {
                    if !should_auto_check_remote_for(&bg_tunnel) {
                        return;
                    }
                    let proxy_str = active_http_proxy_url_for(&bg_tunnel, &bg_port, &bg_proxy_pw);
                    let res = aether_shield::update_filter_lists_with_proxy_sync(
                        &filters_dir,
                        proxy_str.as_deref(),
                    );
                    if res.any_changed && !res.extra_rules.is_empty() {
                        browser::apply_downloaded_filters_and_notify(
                            &bg_shield,
                            &filters_dir,
                            res,
                            None,
                            &bg_proxy,
                        );
                    }
                }) {
                    eprintln!("[aether] failed to queue startup filter refresh: {err}");
                }
            },
        ) {
            eprintln!("[aether] failed to schedule startup filter refresh: {err}");
        }
    }) {
        eprintln!("[aether] failed to queue startup filter loader: {err}");
    }
}

pub(super) fn spawn_startup_update_check(
    runtime: &Arc<AppRuntime>,
    proxy: EventLoopProxy<UserEvent>,
) {
    let upd_tunnel = runtime.tunnel.clone();
    if let Err(err) = browser::bg_pool::shared_timer_scheduler().schedule_after(
        Duration::from_secs(8),
        move || {
            if let Err(err) = browser::bg_pool::shared_bg_io_pool().submit(move || {
                if !should_auto_check_remote_for(&upd_tunnel) {
                    return;
                }
                let res = updater::check_for_updates(APP_VERSION);
                if res.status == "available" {
                    let _ = proxy.send_event(UserEvent::AppUpdateStateChanged(res));
                }
            }) {
                eprintln!("[aether] failed to queue startup update check: {err}");
            }
        },
    ) {
        eprintln!("[aether] failed to schedule startup update check: {err}");
    }
}
