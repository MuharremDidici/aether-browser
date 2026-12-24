use super::SharedPrivateProfile;
use crate::browser::{remove_dir_with_retry, remove_dir_with_retry_sync, SHIELD_SNAPSHOT_FILE};
use crate::webview2_hooks;
use aether_core::storage::write_json_atomic;
use aether_shield::ShieldEngine;
use aether_tunnel::{TunnelConnectionState, TunnelManager, TunnelMode};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;
#[cfg(test)]
use uuid::Uuid;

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
                if let Err(err) = write_json_atomic(&path, &snapshot) {
                    eprintln!(
                        "[aether-runtime] failed atomic zoom save to {}: {err}",
                        path.display()
                    );
                }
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

pub(crate) fn notify_ticker_pair(wake: &(Mutex<bool>, Condvar)) {
    let (lock, cvar) = wake;
    if let Ok(mut woken) = lock.lock() {
        *woken = true;
        cvar.notify_one();
    }
}

pub(super) fn mount_partition_in(map: &mut HashMap<String, usize>, partition: &str) {
    *map.entry(partition.to_string()).or_insert(0) += 1;
}

pub(super) fn unmount_partition_in(map: &mut HashMap<String, usize>, partition: &str) {
    if let Some(count) = map.get_mut(partition) {
        if *count <= 1 {
            map.remove(partition);
        } else {
            *count -= 1;
        }
    }
}

#[cfg(test)]
pub(super) fn acquire_shared_private_profile_in(
    slot: &Mutex<Option<SharedPrivateProfile>>,
) -> PathBuf {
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

pub(super) fn release_shared_private_profile_in(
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

pub(super) fn active_http_proxy_url_for(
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

pub(super) fn should_auto_check_remote_for(tunnel: &Option<Arc<TunnelManager>>) -> bool {
    let Some(ref mgr) = tunnel else {
        return true;
    };
    let status = mgr.status();
    !(status.mode == TunnelMode::Tor && status.state != TunnelConnectionState::Connected)
}

pub(super) fn try_load_fresh_shield_snapshot(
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

pub(super) fn load_shield_engine_from_disk(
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
