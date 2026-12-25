//! Device-seamless unlock and encrypted password export background workers.

use super::super::helpers::{
    enriched_vault_status, is_vault_device_seamless, serialize_entries_export,
    should_apply_staged_unlock, vault_profile_dir, zeroize_vault_entry,
};
use crate::events::UserEvent;
use serde_json::json;
use std::sync::atomic::Ordering;

pub(in crate::browser::ipc_vault) fn run_vault_unlock_device_worker(
    vault: &std::sync::Arc<std::sync::Mutex<aether_vault::PasswordVault>>,
    kdf_lock: &std::sync::Arc<std::sync::Mutex<()>>,
    write_gen: &std::sync::Arc<std::sync::atomic::AtomicU64>,
    proxy: &tao::event_loop::EventLoopProxy<UserEvent>,
    ipc_id: String,
    recovery_key: Option<String>,
) {
    let (res, status) = unlock_device_off_lock(vault, kdf_lock, write_gen, recovery_key);
    let _ = proxy.send_event(UserEvent::VaultStatusUpdated(status));
    match res {
        Ok(ok) => {
            let _ = proxy.send_event(UserEvent::ResolveIpc {
                id: ipc_id,
                ok: true,
                payload: json!(ok),
            });
        }
        Err(err) => {
            let _ = proxy.send_event(UserEvent::ResolveIpc {
                id: ipc_id,
                ok: false,
                payload: json!(err),
            });
        }
    }
}

pub(crate) fn unlock_device_off_lock(
    vault: &std::sync::Arc<std::sync::Mutex<aether_vault::PasswordVault>>,
    kdf_lock: &std::sync::Arc<std::sync::Mutex<()>>,
    write_gen: &std::sync::Arc<std::sync::atomic::AtomicU64>,
    mut recovery_key: Option<String>,
) -> (Result<bool, String>, aether_core::models::VaultStatus) {
    let _kdf_guard = kdf_lock.lock().unwrap_or_else(|e| e.into_inner());
    let (vault_path, auto_lock_min, start_gen) = {
        let guard = vault.lock().unwrap_or_else(|e| e.into_inner());
        (
            guard.vault_file_path().to_path_buf(),
            guard.auto_lock_minutes(),
            write_gen.load(Ordering::Acquire),
        )
    };
    let profile_dir = vault_profile_dir(&vault_path);
    let mut staged = aether_vault::PasswordVault::new(vault_path);
    staged.set_auto_lock_minutes(auto_lock_min);

    if let Err(lockout_err) = staged.check_lockout_now() {
        if let Some(ref mut rk) = recovery_key {
            aether_vault::zeroize_string(rk);
        }
        let status = {
            let guard = vault.lock().unwrap_or_else(|e| e.into_inner());
            enriched_vault_status(&profile_dir, &guard)
        };
        return (Err(lockout_err), status);
    }

    if !staged.status().initialized {
        if let Some(ref mut rk) = recovery_key {
            aether_vault::zeroize_string(rk);
        }
        let status = {
            let guard = vault.lock().unwrap_or_else(|e| e.into_inner());
            enriched_vault_status(&profile_dir, &guard)
        };
        return (Ok(false), status);
    }

    let is_seamless_path = recovery_key.is_none();
    let res: Result<bool, String> = if let Some(ref mut rk) = recovery_key {
        let parsed = aether_vault::PasswordVault::parse_recovery_key(rk);
        aether_vault::zeroize_string(rk);
        match parsed {
            Ok(key) => staged.unlock_with_derived_key(&key),
            Err(_) => {
                staged.record_external_failed_attempt();
                Ok(false)
            }
        }
    } else if let Some(salt) = staged
        .kdf_salt()
        .filter(|s| crate::vault_hello::is_device_key_enrolled(&profile_dir, Some(s)))
    {
        match crate::vault_hello::unseal_device_key(&profile_dir, &salt) {
            Ok(key) => staged.unlock_with_derived_key(&key.0),
            Err(_) => {
                staged.record_external_failed_attempt();
                Ok(false)
            }
        }
    } else {
        Ok(false)
    };

    let status = {
        let mut guard = vault.lock().unwrap_or_else(|e| e.into_inner());
        let same_gen = write_gen.load(Ordering::Acquire) == start_gen;
        if should_apply_staged_unlock(guard.status().unlocked, &res, same_gen) {
            let effective_auto =
                if is_seamless_path || is_vault_device_seamless(&profile_dir, &staged) {
                    0
                } else {
                    guard.auto_lock_minutes()
                };
            staged.set_auto_lock_minutes(effective_auto);
            *guard = staged;
        }
        enriched_vault_status(&profile_dir, &guard)
    };
    (res, status)
}

pub(in crate::browser::ipc_vault) fn run_vault_export_passwords_worker(
    vault: &std::sync::Arc<std::sync::Mutex<aether_vault::PasswordVault>>,
    proxy: &tao::event_loop::EventLoopProxy<UserEvent>,
    ipc_id: String,
    format: String,
) {
    let payload = export_passwords_with(vault, &format, || {
        crate::vault_hello::request_os_verification(
            crate::vault_hello::localized_hello_prompt_message(),
        )
    });
    let _ = proxy.send_event(UserEvent::ResolveIpc {
        id: ipc_id,
        ok: true,
        payload,
    });
}

pub(crate) fn export_passwords_with(
    vault: &std::sync::Arc<std::sync::Mutex<aether_vault::PasswordVault>>,
    format: &str,
    verify_os: impl FnOnce() -> crate::vault_hello::HelloVerificationOutcome,
) -> serde_json::Value {
    let (profile_dir, is_unlocked, need_verify) = {
        let guard = vault.lock().unwrap_or_else(|e| e.into_inner());
        let pd = vault_profile_dir(guard.vault_file_path());
        let need_v = super::super::handlers_core::requires_reveal_verification(&pd, &guard);
        (pd, guard.is_unlocked(), need_v)
    };
    if !is_unlocked {
        return json!({ "ok": false, "error": "Password vault is locked." });
    }
    if need_verify && verify_os() != crate::vault_hello::HelloVerificationOutcome::Verified {
        return json!({ "ok": false, "error": "Identity verification required to export passwords." });
    }
    let _ = profile_dir;
    let mut entries = {
        let guard = vault.lock().unwrap_or_else(|e| e.into_inner());
        if !guard.is_unlocked() {
            return json!({ "ok": false, "error": "Password vault is locked." });
        }
        guard
            .list(None)
            .into_iter()
            .filter_map(|s| guard.get(&s.id))
            .collect::<Vec<_>>()
    };
    let (mut content, count) = serialize_entries_export(&entries, format);
    for e in &mut entries {
        zeroize_vault_entry(e);
    }
    entries.clear();
    let payload = json!({
        "ok": true,
        "content": content,
        "count": count,
    });
    aether_vault::zeroize_string(&mut content);
    payload
}

