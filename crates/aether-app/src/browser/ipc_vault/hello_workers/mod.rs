//! Background workers for Windows Hello, password rotation, vault modes, and export.

mod mode_workers;
mod unlock_export;

pub(in crate::browser::ipc_vault) use mode_workers::{
    run_vault_setup_mode_worker, run_vault_switch_mode_worker,
};
#[cfg(test)]
pub(crate) use mode_workers::{
    requires_verify_before_leaving_device_seamless, requires_verify_for_policy_downgrade,
    resolve_switch_mode_policy, setup_mode_off_lock, switch_mode_off_lock,
};
pub(in crate::browser::ipc_vault) use unlock_export::{
    run_vault_export_passwords_worker, run_vault_unlock_device_worker,
};
#[cfg(test)]
pub(crate) use unlock_export::{export_passwords_with, unlock_device_off_lock};

use super::helpers::{
    enrich_hello_status_json, enriched_vault_status, should_apply_staged_unlock,
    vault_profile_dir, wipe_vault_hello_state,
};
use crate::events::UserEvent;
use aether_core::models::now_millis;
use serde_json::json;
use std::path::Path;
use std::sync::atomic::Ordering;

pub(super) const VAULT_PW_CHANGE_BUSY_ERR: &str =
    "Master password change is in progress; please retry in a moment.";

pub(super) struct HelloEnablePolicy {
    pub(super) clear_on_lock: bool,
    pub(super) require_hardware_hello: bool,
}

pub(super) fn run_vault_hello_enable_worker(
    vault: &std::sync::Arc<std::sync::Mutex<aether_vault::PasswordVault>>,
    kdf_lock: &std::sync::Arc<std::sync::Mutex<()>>,
    write_gen: &std::sync::Arc<std::sync::atomic::AtomicU64>,
    proxy: &tao::event_loop::EventLoopProxy<UserEvent>,
    ipc_id: String,
    master_password: &mut String,
    policy: HelloEnablePolicy,
) {
    let HelloEnablePolicy {
        clear_on_lock,
        require_hardware_hello,
    } = policy;
    let _kdf_guard = kdf_lock.lock().unwrap_or_else(|e| e.into_inner());
    let os = crate::vault_hello::refresh_os_availability();
    if !os.available {
        let _ = proxy.send_event(UserEvent::ResolveIpc {
            id: ipc_id,
            ok: false,
            payload: json!("Windows Hello is unavailable on this device."),
        });
        return;
    }

    let (vault_path, auto_lock_min, start_gen, initialized, is_v2, mut salt, existing_key) = {
        let guard = vault.lock().unwrap_or_else(|e| e.into_inner());
        let st = guard.status();
        (
            guard.vault_file_path().to_path_buf(),
            guard.auto_lock_minutes(),
            write_gen.load(Ordering::Acquire),
            st.initialized,
            guard.is_v2_vault(),
            guard.kdf_salt(),
            guard
                .derived_key_for_hello()
                .map(|k| crate::vault_hello::ZeroizedKey(*k)),
        )
    };
    let profile_dir = vault_profile_dir(&vault_path);
    if !initialized {
        let _ = proxy.send_event(UserEvent::ResolveIpc {
            id: ipc_id,
            ok: false,
            payload: json!("Vault is not initialized."),
        });
        return;
    }
    if !is_v2 {
        let _ = proxy.send_event(UserEvent::ResolveIpc {
            id: ipc_id,
            ok: false,
            payload: json!("Vault v1 migration required: unlock with Master Password first."),
        });
        return;
    }

    let active_key = match resolve_hello_enable_active_key(
        vault,
        write_gen,
        &vault_path,
        &profile_dir,
        auto_lock_min,
        start_gen,
        &mut salt,
        existing_key,
        master_password,
        proxy,
    ) {
        Ok(k) => k,
        Err(err) => {
            let _ = proxy.send_event(UserEvent::ResolveIpc {
                id: ipc_id,
                ok: false,
                payload: json!(err),
            });
            return;
        }
    };
    let Some(salt_bytes) = salt else {
        let _ = proxy.send_event(UserEvent::ResolveIpc {
            id: ipc_id,
            ok: false,
            payload: json!("Vault KDF salt is missing."),
        });
        return;
    };

    let effective_require_hw = require_hardware_hello
        || (crate::vault_hello::is_device_key_enrolled(&profile_dir, Some(&salt_bytes))
            && crate::vault_hello::require_hardware_hello_for_vault(
                &profile_dir,
                Some(&salt_bytes),
            ));

    finish_vault_hello_enable_verification(
        vault,
        proxy,
        ipc_id,
        &profile_dir,
        &salt_bytes,
        &active_key,
        clear_on_lock,
        effective_require_hw,
        &os,
    );
}

#[allow(clippy::too_many_arguments)]
fn finish_vault_hello_enable_verification(
    vault: &std::sync::Arc<std::sync::Mutex<aether_vault::PasswordVault>>,
    proxy: &tao::event_loop::EventLoopProxy<UserEvent>,
    ipc_id: String,
    profile_dir: &Path,
    salt_bytes: &[u8],
    active_key: &crate::vault_hello::ZeroizedKey,
    clear_on_lock: bool,
    require_hardware_hello: bool,
    os: &crate::vault_hello::HelloAvailability,
) {
    let prompt_msg = crate::vault_hello::localized_hello_prompt_message();
    match crate::vault_hello::request_os_verification(prompt_msg) {
        crate::vault_hello::HelloVerificationOutcome::Verified => {
            if let Err(err) = crate::vault_hello::seal_hello_key_with_policy(
                profile_dir,
                salt_bytes,
                &active_key.0,
                clear_on_lock,
                false,
                require_hardware_hello,
            ) {
                let _ = proxy.send_event(UserEvent::ResolveIpc {
                    id: ipc_id,
                    ok: false,
                    payload: json!(err),
                });
                return;
            }
            let (vault_status, hello_status) = {
                let guard = vault.lock().unwrap_or_else(|e| e.into_inner());
                let st = enriched_vault_status(profile_dir, &guard);
                let locked_out = st.locked_until.is_some_and(|u| u > now_millis());
                let hs = crate::vault_hello::build_hello_status(
                    profile_dir,
                    st.initialized,
                    guard.is_v2_vault(),
                    Some(salt_bytes),
                    locked_out,
                    os,
                );
                (st, hs)
            };
            let _ = proxy.send_event(UserEvent::VaultStatusUpdated(vault_status));
            let _ = proxy.send_event(UserEvent::ResolveIpc {
                id: ipc_id,
                ok: true,
                payload: enrich_hello_status_json(&hello_status, profile_dir),
            });
        }
        crate::vault_hello::HelloVerificationOutcome::Canceled => {
            let hello_status = {
                let guard = vault.lock().unwrap_or_else(|e| e.into_inner());
                let st = guard.status();
                let locked_out = st.locked_until.is_some_and(|u| u > now_millis());
                crate::vault_hello::build_hello_status(
                    profile_dir,
                    st.initialized,
                    guard.is_v2_vault(),
                    Some(salt_bytes),
                    locked_out,
                    os,
                )
            };
            let _ = proxy.send_event(UserEvent::ResolveIpc {
                id: ipc_id,
                ok: true,
                payload: enrich_hello_status_json(&hello_status, profile_dir),
            });
        }
        crate::vault_hello::HelloVerificationOutcome::AuthError
        | crate::vault_hello::HelloVerificationOutcome::Unavailable => {
            let _ = proxy.send_event(UserEvent::ResolveIpc {
                id: ipc_id,
                ok: false,
                payload: json!("Windows Hello verification failed."),
            });
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn resolve_hello_enable_active_key(
    vault: &std::sync::Arc<std::sync::Mutex<aether_vault::PasswordVault>>,
    write_gen: &std::sync::Arc<std::sync::atomic::AtomicU64>,
    vault_path: &Path,
    profile_dir: &Path,
    auto_lock_min: u32,
    start_gen: u64,
    salt: &mut Option<Vec<u8>>,
    existing_key: Option<crate::vault_hello::ZeroizedKey>,
    master_password: &mut String,
    proxy: &tao::event_loop::EventLoopProxy<UserEvent>,
) -> Result<crate::vault_hello::ZeroizedKey, String> {
    if let Some(k) = existing_key {
        return Ok(k);
    }
    if master_password.is_empty() {
        return Err("Password vault is locked.".to_string());
    }
    let mut staged = aether_vault::PasswordVault::new(vault_path.to_path_buf());
    staged.set_auto_lock_minutes(auto_lock_min);
    let res = staged.unlock(master_password);
    aether_vault::zeroize_string(master_password);
    let derived = staged
        .derived_key_for_hello()
        .map(|k| crate::vault_hello::ZeroizedKey(*k));
    let updated_salt = staged.kdf_salt();
    let status = {
        let mut guard = vault.lock().unwrap_or_else(|e| e.into_inner());
        let same_gen = write_gen.load(Ordering::Acquire) == start_gen;
        if should_apply_staged_unlock(guard.status().unlocked, &res, same_gen) {
            if matches!(res, Ok(true)) && salt.is_some() && *salt != updated_salt {
                wipe_vault_hello_state(profile_dir);
            }
            staged.set_auto_lock_minutes(guard.auto_lock_minutes());
            *guard = staged;
        }
        enriched_vault_status(profile_dir, &guard)
    };
    match res {
        Ok(true) => match derived {
            Some(k) => {
                *salt = updated_salt;
                Ok(k)
            }
            None => {
                let _ = proxy.send_event(UserEvent::VaultStatusUpdated(status));
                Err("Unable to access vault key for Windows Hello.".to_string())
            }
        },
        Ok(false) => {
            let _ = proxy.send_event(UserEvent::VaultStatusUpdated(status));
            Err("Invalid master password.".to_string())
        }
        Err(err) => {
            let _ = proxy.send_event(UserEvent::VaultStatusUpdated(status));
            Err(err)
        }
    }
}

pub(super) fn run_vault_unlock_hello_worker(
    vault: &std::sync::Arc<std::sync::Mutex<aether_vault::PasswordVault>>,
    kdf_lock: &std::sync::Arc<std::sync::Mutex<()>>,
    write_gen: &std::sync::Arc<std::sync::atomic::AtomicU64>,
    proxy: &tao::event_loop::EventLoopProxy<UserEvent>,
    ipc_id: String,
) {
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
        let status = {
            let guard = vault.lock().unwrap_or_else(|e| e.into_inner());
            enriched_vault_status(&profile_dir, &guard)
        };
        let _ = proxy.send_event(UserEvent::VaultStatusUpdated(status));
        let _ = proxy.send_event(UserEvent::ResolveIpc {
            id: ipc_id,
            ok: false,
            payload: json!(lockout_err),
        });
        return;
    }
    if !staged.status().initialized {
        let _ = proxy.send_event(UserEvent::ResolveIpc {
            id: ipc_id,
            ok: true,
            payload: json!(false),
        });
        return;
    }
    if !staged.is_v2_vault() {
        let _ = proxy.send_event(UserEvent::ResolveIpc {
            id: ipc_id,
            ok: false,
            payload: json!("Vault v1 migration required: unlock with Master Password first."),
        });
        return;
    }
    let Some(salt_bytes) = staged
        .kdf_salt()
        .filter(|s| crate::vault_hello::is_hello_enrolled(&profile_dir, Some(s)))
    else {
        let _ = proxy.send_event(UserEvent::ResolveIpc {
            id: ipc_id,
            ok: true,
            payload: json!(false),
        });
        return;
    };

    let prompt_msg = crate::vault_hello::localized_hello_prompt_message();
    let res: Result<bool, String> = match crate::vault_hello::request_os_verification(prompt_msg) {
        crate::vault_hello::HelloVerificationOutcome::Canceled
        | crate::vault_hello::HelloVerificationOutcome::Unavailable => Ok(false),
        crate::vault_hello::HelloVerificationOutcome::AuthError => {
            staged.record_external_failed_attempt();
            Ok(false)
        }
        crate::vault_hello::HelloVerificationOutcome::Verified => {
            match crate::vault_hello::unseal_hello_key(&profile_dir, &salt_bytes) {
                Ok(key) => {
                    let unlock_res = staged.unlock_with_derived_key(&key.0);
                    drop(key);
                    if matches!(unlock_res, Ok(false)) {
                        wipe_vault_hello_state(&profile_dir);
                    }
                    unlock_res
                }
                Err(_) => {
                    if !crate::vault_hello::is_hello_passwordless(&profile_dir, Some(&salt_bytes)) {
                        wipe_vault_hello_state(&profile_dir);
                    }
                    staged.record_external_failed_attempt();
                    Ok(false)
                }
            }
        }
    };

    let status = {
        let mut guard = vault.lock().unwrap_or_else(|e| e.into_inner());
        let same_gen = write_gen.load(Ordering::Acquire) == start_gen;
        if should_apply_staged_unlock(guard.status().unlocked, &res, same_gen) {
            staged.set_auto_lock_minutes(guard.auto_lock_minutes());
            *guard = staged;
        }
        enriched_vault_status(&profile_dir, &guard)
    };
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

pub(super) struct PwChangeInFlightGuard(std::sync::Arc<std::sync::atomic::AtomicBool>);

impl Drop for PwChangeInFlightGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

/// Rotates the master password completely off `vault.lock()` (including any post-rotation
/// `staged.unlock(&next)`), serializing against concurrent writes via `pw_change_in_flight`
/// so disk clobbers and double-scrypt retries under the UI lock are impossible.
pub(crate) fn rotate_master_password_off_lock(
    vault: &std::sync::Arc<std::sync::Mutex<aether_vault::PasswordVault>>,
    kdf_lock: &std::sync::Arc<std::sync::Mutex<()>>,
    write_gen: &std::sync::Arc<std::sync::atomic::AtomicU64>,
    pw_change_in_flight: &std::sync::Arc<std::sync::atomic::AtomicBool>,
    cur: &str,
    next: &str,
) -> (Result<(), String>, aether_core::models::VaultStatus) {
    let _kdf_guard = kdf_lock.lock().unwrap_or_else(|e| e.into_inner());
    let (vault_path, auto_lock_min, was_unlocked, existing_derived_key) = {
        let guard = vault.lock().unwrap_or_else(|e| e.into_inner());
        pw_change_in_flight.store(true, Ordering::Release);
        (
            guard.vault_file_path().to_path_buf(),
            guard.auto_lock_minutes(),
            guard.is_unlocked(),
            guard.derived_key_for_hello(),
        )
    };
    let _in_flight_guard = PwChangeInFlightGuard(std::sync::Arc::clone(pw_change_in_flight));

    let mut staged = aether_vault::PasswordVault::new(vault_path.clone());
    staged.set_auto_lock_minutes(auto_lock_min);
    // For unlocked v2 vaults, pre-unlocking staged with the already-derived key avoids a
    // redundant 3rd scrypt pass while keeping every byte of scrypt strictly off `vault.lock()`.
    if was_unlocked {
        if let Some(ref key) = existing_derived_key {
            let _ = staged.unlock_with_derived_key(key);
        }
    }
    let res = staged.change_master_password(cur, next);
    if res.is_ok() && was_unlocked && !staged.is_unlocked() {
        match staged.unlock(next) {
            Ok(true) => {}
            Ok(false) => {
                eprintln!("[aether-vault] warning: post-rotation staged.unlock returned false");
            }
            Err(err) => {
                eprintln!("[aether-vault] warning: post-rotation staged.unlock failed: {err}");
            }
        }
    }

    let profile_dir = vault_profile_dir(&vault_path);
    let status = {
        let mut guard = vault.lock().unwrap_or_else(|e| e.into_inner());
        if res.is_ok() {
            if !guard.is_unlocked() && staged.is_unlocked() {
                staged.lock();
            }
            staged.set_auto_lock_minutes(guard.auto_lock_minutes());
            *guard = staged;
            write_gen.fetch_add(1, Ordering::AcqRel);
            wipe_vault_hello_state(&profile_dir);
        } else if !guard.is_unlocked() {
            staged.set_auto_lock_minutes(guard.auto_lock_minutes());
            *guard = staged;
        }
        pw_change_in_flight.store(false, Ordering::Release);
        enriched_vault_status(&profile_dir, &guard)
    };
    (res, status)
}

pub(super) struct VaultSetupModeRequest {
    pub(super) mode: String,
    pub(super) master_password: String,
    pub(super) enable_hello: bool,
    pub(super) require_verify_on_reveal: bool,
    pub(super) require_hardware_hello: bool,
}

pub(super) struct VaultSwitchModeRequest {
    pub(super) target_mode: String,
    pub(super) current_password: String,
    pub(super) new_password: String,
    pub(super) enable_hello: bool,
    pub(super) require_verify_on_reveal: Option<bool>,
    pub(super) require_hardware_hello: Option<bool>,
}

pub(crate) struct ModeActionOutcome {
    pub(crate) ok: bool,
    pub(crate) status: aether_core::models::VaultStatus,
    pub(crate) recovery_key: Option<String>,
    pub(crate) error: Option<String>,
    pub(crate) hardware_backed: bool,
    pub(crate) dpapi_fallback: bool,
    pub(crate) protection: Option<&'static str>,
}

impl ModeActionOutcome {
    fn into_json(self) -> serde_json::Value {
        let mut obj = serde_json::Map::new();
        obj.insert("ok".into(), json!(self.ok));
        obj.insert("status".into(), json!(self.status));
        obj.insert("hardwareBacked".into(), json!(self.hardware_backed));
        obj.insert("dpapiFallback".into(), json!(self.dpapi_fallback));
        if let Some(p) = self.protection {
            obj.insert("protection".into(), json!(p));
        }
        if let Some(rk) = self.recovery_key {
            obj.insert("recoveryKey".into(), json!(rk));
        }
        if let Some(err) = self.error {
            obj.insert("error".into(), json!(err));
        }
        serde_json::Value::Object(obj)
    }
}

pub(super) fn mode_outcome_with_provenance(
    profile_dir: &Path,
    ok: bool,
    status: aether_core::models::VaultStatus,
    recovery_key: Option<String>,
    error: Option<String>,
) -> ModeActionOutcome {
    ModeActionOutcome {
        ok,
        status,
        recovery_key,
        error,
        hardware_backed: crate::vault_hello::is_hello_hardware_backed(profile_dir),
        dpapi_fallback: crate::vault_hello::is_hello_dpapi_fallback(profile_dir),
        protection: crate::vault_hello::hello_protection_kind(profile_dir),
    }
}

pub(super) fn mode_err(
    profile_dir: &Path,
    status: aether_core::models::VaultStatus,
    msg: impl Into<String>,
) -> ModeActionOutcome {
    mode_outcome_with_provenance(profile_dir, false, status, None, Some(msg.into()))
}


#[cfg(test)]
mod tests;
