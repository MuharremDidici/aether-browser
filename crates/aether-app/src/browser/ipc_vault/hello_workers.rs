use super::helpers::{
    enrich_hello_status_json, enriched_vault_status, is_vault_device_seamless,
    serialize_entries_export, should_apply_staged_unlock, vault_profile_dir,
    wipe_vault_device_key_state, wipe_vault_hello_state, zeroize_vault_entry,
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

struct PwChangeInFlightGuard(std::sync::Arc<std::sync::atomic::AtomicBool>);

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

fn mode_outcome_with_provenance(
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

fn mode_err(
    profile_dir: &Path,
    status: aether_core::models::VaultStatus,
    msg: impl Into<String>,
) -> ModeActionOutcome {
    mode_outcome_with_provenance(profile_dir, false, status, None, Some(msg.into()))
}

pub(super) fn run_vault_setup_mode_worker(
    vault: &std::sync::Arc<std::sync::Mutex<aether_vault::PasswordVault>>,
    kdf_lock: &std::sync::Arc<std::sync::Mutex<()>>,
    write_gen: &std::sync::Arc<std::sync::atomic::AtomicU64>,
    configured_auto_lock: u32,
    proxy: &tao::event_loop::EventLoopProxy<UserEvent>,
    ipc_id: String,
    req: VaultSetupModeRequest,
) {
    let outcome = setup_mode_off_lock(
        vault,
        kdf_lock,
        write_gen,
        configured_auto_lock,
        req,
        || {
            let os = crate::vault_hello::refresh_os_availability();
            if !os.available {
                crate::vault_hello::HelloVerificationOutcome::Unavailable
            } else {
                crate::vault_hello::request_os_verification(
                    crate::vault_hello::localized_hello_prompt_message(),
                )
            }
        },
    );
    if outcome.ok {
        let _ = proxy.send_event(UserEvent::VaultStatusUpdated(outcome.status.clone()));
    }
    let _ = proxy.send_event(UserEvent::ResolveIpc {
        id: ipc_id,
        ok: true,
        payload: outcome.into_json(),
    });
}

pub(crate) fn setup_mode_off_lock(
    vault: &std::sync::Arc<std::sync::Mutex<aether_vault::PasswordVault>>,
    kdf_lock: &std::sync::Arc<std::sync::Mutex<()>>,
    write_gen: &std::sync::Arc<std::sync::atomic::AtomicU64>,
    configured_auto_lock: u32,
    mut req: VaultSetupModeRequest,
    verify_os: impl FnOnce() -> crate::vault_hello::HelloVerificationOutcome,
) -> ModeActionOutcome {
    let _kdf_guard = kdf_lock.lock().unwrap_or_else(|e| e.into_inner());
    let (vault_path, start_gen, cur_status) = {
        let guard = vault.lock().unwrap_or_else(|e| e.into_inner());
        let pd = vault_profile_dir(guard.vault_file_path());
        (
            guard.vault_file_path().to_path_buf(),
            write_gen.load(Ordering::Acquire),
            enriched_vault_status(&pd, &guard),
        )
    };
    let profile_dir = vault_profile_dir(&vault_path);
    if cur_status.initialized {
        aether_vault::zeroize_string(&mut req.master_password);
        return mode_err(
            &profile_dir,
            cur_status,
            "Vault is already initialized. Unlock it or switch protection modes.",
        );
    }

    let mut staged = aether_vault::PasswordVault::new(vault_path.clone());
    let mut recovery_key: Option<String> = None;
    let setup_res: Result<(), String> = (|| -> Result<(), String> {
        match req.mode.as_str() {
            crate::vault_hello::PROTECTION_MODE_DEVICE_SEAMLESS => {
                let (raw_key, _, _) = aether_vault::PasswordVault::generate_random_key_and_kdf();
                if !staged.setup_with_raw_key(&raw_key)? {
                    return Err("Failed to initialize device-seamless vault.".to_string());
                }
                let salt = staged
                    .kdf_salt()
                    .ok_or_else(|| "Missing vault salt after setup.".to_string())?;
                if let Err(err) = crate::vault_hello::seal_device_key_with_options(
                    &profile_dir,
                    &salt,
                    &raw_key,
                    req.require_verify_on_reveal,
                    req.require_hardware_hello,
                ) {
                    let _ = std::fs::remove_file(&vault_path);
                    return Err(err);
                }
                staged.set_auto_lock_minutes(0);
                Ok(())
            }
            crate::vault_hello::PROTECTION_MODE_DEVICE_HELLO => {
                if verify_os() != crate::vault_hello::HelloVerificationOutcome::Verified {
                    return Err("Windows Hello verification failed or is unavailable.".to_string());
                }
                let (raw_key, _, _) = aether_vault::PasswordVault::generate_random_key_and_kdf();
                if !staged.setup_with_raw_key(&raw_key)? {
                    return Err("Failed to initialize device-hello vault.".to_string());
                }
                let salt = staged
                    .kdf_salt()
                    .ok_or_else(|| "Missing vault salt after setup.".to_string())?;
                if let Err(err) = crate::vault_hello::seal_hello_key_with_policy(
                    &profile_dir,
                    &salt,
                    &raw_key,
                    false,
                    true,
                    req.require_hardware_hello,
                ) {
                    let _ = std::fs::remove_file(&vault_path);
                    return Err(err);
                }
                recovery_key = Some(aether_vault::PasswordVault::format_recovery_key(&raw_key));
                staged.set_auto_lock_minutes(configured_auto_lock);
                Ok(())
            }
            crate::vault_hello::PROTECTION_MODE_MASTER_PASSWORD => {
                staged.set_auto_lock_minutes(configured_auto_lock);
                let ok = staged.setup(&req.master_password)?;
                aether_vault::zeroize_string(&mut req.master_password);
                if !ok {
                    return Err("Master password must be at least 10 characters.".to_string());
                }
                if req.enable_hello
                    && verify_os() == crate::vault_hello::HelloVerificationOutcome::Verified
                {
                    if let (Some(salt), Some(key)) =
                        (staged.kdf_salt(), staged.derived_key_for_hello())
                    {
                        if let Err(err) = crate::vault_hello::seal_hello_key_with_policy(
                            &profile_dir,
                            &salt,
                            &key,
                            false,
                            false,
                            req.require_hardware_hello,
                        ) {
                            if req.require_hardware_hello {
                                let _ = std::fs::remove_file(&vault_path);
                                return Err(err);
                            }
                            eprintln!(
                                "[aether-vault] warning: failed to seal Windows Hello key during setup: {err}"
                            );
                        }
                    }
                }
                Ok(())
            }
            _ => Err("Unsupported vault protection mode.".to_string()),
        }
    })();
    aether_vault::zeroize_string(&mut req.master_password);
    if let Err(err) = setup_res {
        return mode_err(&profile_dir, cur_status, err);
    }

    let status = {
        let mut guard = vault.lock().unwrap_or_else(|e| e.into_inner());
        if write_gen.load(Ordering::Acquire) == start_gen && !guard.status().initialized {
            *guard = staged;
            write_gen.fetch_add(1, Ordering::AcqRel);
        }
        enriched_vault_status(&profile_dir, &guard)
    };
    mode_outcome_with_provenance(&profile_dir, true, status, recovery_key, None)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn run_vault_switch_mode_worker(
    vault: &std::sync::Arc<std::sync::Mutex<aether_vault::PasswordVault>>,
    kdf_lock: &std::sync::Arc<std::sync::Mutex<()>>,
    write_gen: &std::sync::Arc<std::sync::atomic::AtomicU64>,
    pw_change_in_flight: &std::sync::Arc<std::sync::atomic::AtomicBool>,
    configured_auto_lock: u32,
    proxy: &tao::event_loop::EventLoopProxy<UserEvent>,
    ipc_id: String,
    req: VaultSwitchModeRequest,
) {
    let outcome = switch_mode_off_lock(
        vault,
        kdf_lock,
        write_gen,
        pw_change_in_flight,
        configured_auto_lock,
        req,
        || {
            let os = crate::vault_hello::refresh_os_availability();
            if !os.available {
                crate::vault_hello::HelloVerificationOutcome::Unavailable
            } else {
                crate::vault_hello::request_os_verification(
                    crate::vault_hello::localized_hello_prompt_message(),
                )
            }
        },
    );
    let _ = proxy.send_event(UserEvent::VaultStatusUpdated(outcome.status.clone()));
    let _ = proxy.send_event(UserEvent::ResolveIpc {
        id: ipc_id,
        ok: true,
        payload: outcome.into_json(),
    });
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn switch_mode_off_lock(
    vault: &std::sync::Arc<std::sync::Mutex<aether_vault::PasswordVault>>,
    kdf_lock: &std::sync::Arc<std::sync::Mutex<()>>,
    write_gen: &std::sync::Arc<std::sync::atomic::AtomicU64>,
    pw_change_in_flight: &std::sync::Arc<std::sync::atomic::AtomicBool>,
    configured_auto_lock: u32,
    mut req: VaultSwitchModeRequest,
    verify_os: impl FnOnce() -> crate::vault_hello::HelloVerificationOutcome,
) -> ModeActionOutcome {
    let _kdf_guard = kdf_lock.lock().unwrap_or_else(|e| e.into_inner());
    let (vault_path, current_mode, existing_key, existing_salt, cur_status) = {
        let guard = vault.lock().unwrap_or_else(|e| e.into_inner());
        pw_change_in_flight.store(true, Ordering::Release);
        let pd = vault_profile_dir(guard.vault_file_path());
        let st = enriched_vault_status(&pd, &guard);
        let mode = st
            .protection_mode
            .clone()
            .unwrap_or_else(|| crate::vault_hello::PROTECTION_MODE_MASTER_PASSWORD.to_string());
        (
            guard.vault_file_path().to_path_buf(),
            mode,
            guard.derived_key_for_hello(),
            guard.kdf_salt(),
            st,
        )
    };
    let _in_flight_guard = PwChangeInFlightGuard(std::sync::Arc::clone(pw_change_in_flight));
    let profile_dir = vault_profile_dir(&vault_path);

    if !cur_status.initialized {
        aether_vault::zeroize_string(&mut req.current_password);
        aether_vault::zeroize_string(&mut req.new_password);
        return mode_err(&profile_dir, cur_status, "Vault is not initialized.");
    }
    let valid_target = matches!(
        req.target_mode.as_str(),
        crate::vault_hello::PROTECTION_MODE_DEVICE_SEAMLESS
            | crate::vault_hello::PROTECTION_MODE_DEVICE_HELLO
            | crate::vault_hello::PROTECTION_MODE_MASTER_PASSWORD
    );
    if !valid_target {
        aether_vault::zeroize_string(&mut req.current_password);
        aether_vault::zeroize_string(&mut req.new_password);
        return mode_err(&profile_dir, cur_status, "Unsupported target protection mode.");
    }

    // Fast path: update requireVerifyOnReveal and/or requireHardwareHello while staying in
    // device-seamless mode. Omitted (`None`) flags always preserve their authenticated values,
    // and ANY `true -> false` policy transition strictly requires OS user verification.
    if current_mode == crate::vault_hello::PROTECTION_MODE_DEVICE_SEAMLESS
        && req.target_mode == crate::vault_hello::PROTECTION_MODE_DEVICE_SEAMLESS
    {
        let Some(salt) = existing_salt.as_deref() else {
            aether_vault::zeroize_string(&mut req.current_password);
            aether_vault::zeroize_string(&mut req.new_password);
            return mode_err(&profile_dir, cur_status, "Vault key identity is unavailable.");
        };
        let cur_policy = match crate::vault_hello::read_device_key_policy(&profile_dir, salt) {
            Ok(p) => p,
            Err(err) => {
                aether_vault::zeroize_string(&mut req.current_password);
                aether_vault::zeroize_string(&mut req.new_password);
                return mode_err(&profile_dir, cur_status, err);
            }
        };
        let (next_verify, next_hw) = resolve_switch_mode_policy(
            cur_policy.require_verify_on_reveal,
            cur_policy.require_hardware_hello,
            req.require_verify_on_reveal,
            req.require_hardware_hello,
        );
        if requires_verify_for_policy_downgrade(
            cur_policy.require_verify_on_reveal,
            next_verify,
            cur_policy.require_hardware_hello,
            next_hw,
        ) && verify_os() != crate::vault_hello::HelloVerificationOutcome::Verified
        {
            aether_vault::zeroize_string(&mut req.current_password);
            aether_vault::zeroize_string(&mut req.new_password);
            return mode_err(
                &profile_dir,
                cur_status,
                "Identity verification required to weaken vault security policy.",
            );
        }
        if next_verify != cur_policy.require_verify_on_reveal
            || next_hw != cur_policy.require_hardware_hello
        {
            if let Err(err) =
                crate::vault_hello::set_device_key_policy(&profile_dir, salt, next_verify, next_hw)
            {
                aether_vault::zeroize_string(&mut req.current_password);
                aether_vault::zeroize_string(&mut req.new_password);
                return mode_err(&profile_dir, cur_status, err);
            }
        }
        let status = {
            let guard = vault.lock().unwrap_or_else(|e| e.into_inner());
            enriched_vault_status(&profile_dir, &guard)
        };
        aether_vault::zeroize_string(&mut req.current_password);
        aether_vault::zeroize_string(&mut req.new_password);
        return mode_outcome_with_provenance(&profile_dir, true, status, None, None);
    }

    let mut staged = aether_vault::PasswordVault::new(vault_path.clone());
    staged.set_auto_lock_minutes(0);

    // Step 1: verify/unlock staged vault from current mode.
    if current_mode == crate::vault_hello::PROTECTION_MODE_MASTER_PASSWORD {
        let unlock_res = staged.unlock(&req.current_password);
        aether_vault::zeroize_string(&mut req.current_password);
        match unlock_res {
            Ok(true) => {}
            Ok(false) => {
                let status = {
                    let mut guard = vault.lock().unwrap_or_else(|e| e.into_inner());
                    if !guard.is_unlocked() {
                        *guard = staged;
                    }
                    enriched_vault_status(&profile_dir, &guard)
                };
                aether_vault::zeroize_string(&mut req.new_password);
                return mode_err(&profile_dir, status, "Current master password is incorrect.");
            }
            Err(err) => {
                let status = {
                    let mut guard = vault.lock().unwrap_or_else(|e| e.into_inner());
                    if !guard.is_unlocked() {
                        *guard = staged;
                    }
                    enriched_vault_status(&profile_dir, &guard)
                };
                aether_vault::zeroize_string(&mut req.new_password);
                return mode_err(&profile_dir, status, err);
            }
        }
    } else {
        aether_vault::zeroize_string(&mut req.current_password);
        let unlocked_ok = if let Some(key) = existing_key {
            matches!(staged.unlock_with_derived_key(&key), Ok(true))
        } else if current_mode == crate::vault_hello::PROTECTION_MODE_DEVICE_SEAMLESS {
            if let Some(salt) = staged.kdf_salt() {
                match crate::vault_hello::unseal_device_key(&profile_dir, &salt) {
                    Ok(key) => matches!(staged.unlock_with_derived_key(&key.0), Ok(true)),
                    Err(_) => false,
                }
            } else {
                false
            }
        } else {
            false
        };
        if !unlocked_ok {
            aether_vault::zeroize_string(&mut req.new_password);
            return mode_err(&profile_dir, cur_status, "Please unlock your vault first.");
        }
    }

    // Preserve authenticated device-seamless policy flags whenever omitted (`None`), and
    // require OS user verification on ANY `true -> false` transition across all code paths.
    let existing_require_verify = current_mode
        == crate::vault_hello::PROTECTION_MODE_DEVICE_SEAMLESS
        && crate::vault_hello::require_verify_on_reveal_for_vault(
            &profile_dir,
            existing_salt.as_deref(),
        );
    let existing_require_hw = current_mode == crate::vault_hello::PROTECTION_MODE_DEVICE_SEAMLESS
        && crate::vault_hello::require_hardware_hello_for_vault(
            &profile_dir,
            existing_salt.as_deref(),
        );
    let (effective_require_verify, effective_require_hw) = resolve_switch_mode_policy(
        existing_require_verify,
        existing_require_hw,
        req.require_verify_on_reveal,
        req.require_hardware_hello,
    );
    let downgrading_policy = requires_verify_for_policy_downgrade(
        existing_require_verify,
        effective_require_verify,
        existing_require_hw,
        effective_require_hw,
    );

    // Step 2: non-destructively re-key to target mode.
    let mut verify_os_opt = Some(verify_os);
    let mut recovery_key: Option<String> = None;
    let switch_res: Result<(), String> = (|| -> Result<(), String> {
        match req.target_mode.as_str() {
            crate::vault_hello::PROTECTION_MODE_DEVICE_SEAMLESS => {
                if downgrading_policy {
                    let verify = verify_os_opt.take().ok_or_else(|| {
                        "Identity verification callback is unavailable.".to_string()
                    })?;
                    if verify() != crate::vault_hello::HelloVerificationOutcome::Verified {
                        return Err(
                            "Identity verification required to weaken vault security policy."
                                .to_string(),
                        );
                    }
                }
                let (new_key, new_salt, new_kdf) =
                    aether_vault::PasswordVault::generate_random_key_and_kdf();
                crate::vault_hello::seal_device_key_with_options(
                    &profile_dir,
                    &new_salt,
                    &new_key,
                    effective_require_verify,
                    effective_require_hw,
                )?;
                if let Err(err) = staged.rekey_to_new_key(new_key, new_kdf) {
                    wipe_vault_device_key_state(&profile_dir);
                    return Err(err);
                }
                wipe_vault_hello_state(&profile_dir);
                staged.set_auto_lock_minutes(0);
                Ok(())
            }
            crate::vault_hello::PROTECTION_MODE_DEVICE_HELLO => {
                let verify = verify_os_opt
                    .take()
                    .ok_or_else(|| "Identity verification callback is unavailable.".to_string())?;
                if verify() != crate::vault_hello::HelloVerificationOutcome::Verified {
                    return Err("Windows Hello verification failed or is unavailable.".to_string());
                }
                let (new_key, new_salt, new_kdf) =
                    aether_vault::PasswordVault::generate_random_key_and_kdf();
                let hello_path = crate::vault_hello::hello_file_path(&profile_dir);
                let prev_hello_bytes = std::fs::read(&hello_path).ok();
                let rk = aether_vault::PasswordVault::format_recovery_key(&new_key);
                crate::vault_hello::seal_hello_key_with_policy(
                    &profile_dir,
                    &new_salt,
                    &new_key,
                    false,
                    true,
                    effective_require_hw,
                )?;
                if let Err(err) = staged.rekey_to_new_key(new_key, new_kdf) {
                    if let Some(prev) = prev_hello_bytes {
                        let _ = aether_core::storage::write_bytes_atomic(&hello_path, &prev);
                    } else {
                        wipe_vault_hello_state(&profile_dir);
                    }
                    return Err(err);
                }
                wipe_vault_device_key_state(&profile_dir);
                recovery_key = Some(rk);
                staged.set_auto_lock_minutes(configured_auto_lock);
                Ok(())
            }
            crate::vault_hello::PROTECTION_MODE_MASTER_PASSWORD => {
                let must_verify_leave = requires_verify_before_leaving_device_seamless(
                    &profile_dir,
                    &current_mode,
                    &req.target_mode,
                    existing_salt.as_deref(),
                ) || downgrading_policy;
                let mut verified_once = false;
                if must_verify_leave {
                    let verify = verify_os_opt.take().ok_or_else(|| {
                        "Identity verification callback is unavailable.".to_string()
                    })?;
                    if verify() != crate::vault_hello::HelloVerificationOutcome::Verified {
                        return Err(
                            "Identity verification required to switch away from device-seamless mode."
                                .to_string(),
                        );
                    }
                    verified_once = true;
                }
                let (new_key, new_kdf) =
                    aether_vault::PasswordVault::derive_new_master_key(&req.new_password)?;
                aether_vault::zeroize_string(&mut req.new_password);
                let key_copy = crate::vault_hello::ZeroizedKey(*new_key);
                let hello_path = crate::vault_hello::hello_file_path(&profile_dir);
                let prev_hello_bytes = std::fs::read(&hello_path).ok();
                let mut sealed_hello = false;
                let hello_verified = if req.enable_hello {
                    if verified_once {
                        true
                    } else {
                        let verify = verify_os_opt.take().ok_or_else(|| {
                            "Identity verification callback is unavailable.".to_string()
                        })?;
                        verify() == crate::vault_hello::HelloVerificationOutcome::Verified
                    }
                } else {
                    false
                };
                if hello_verified {
                    if let Some(salt) = new_kdf.salt_bytes() {
                        match crate::vault_hello::seal_hello_key_with_policy(
                            &profile_dir,
                            &salt,
                            &key_copy.0,
                            false,
                            false,
                            effective_require_hw,
                        ) {
                            Ok(()) => sealed_hello = true,
                            Err(err) if effective_require_hw => {
                                drop(key_copy);
                                return Err(err);
                            }
                            Err(_) => {}
                        }
                    }
                }
                drop(key_copy);
                if let Err(err) = staged.rekey_to_new_key(new_key, new_kdf) {
                    if sealed_hello {
                        if let Some(prev) = prev_hello_bytes {
                            let _ = aether_core::storage::write_bytes_atomic(&hello_path, &prev);
                        } else {
                            wipe_vault_hello_state(&profile_dir);
                        }
                    }
                    return Err(err);
                }
                wipe_vault_device_key_state(&profile_dir);
                if !sealed_hello {
                    wipe_vault_hello_state(&profile_dir);
                }
                staged.set_auto_lock_minutes(configured_auto_lock);
                Ok(())
            }
            _ => Err("Unsupported target protection mode.".to_string()),
        }
    })();
    aether_vault::zeroize_string(&mut req.new_password);
    if let Err(err) = switch_res {
        return mode_err(&profile_dir, cur_status, err);
    }

    let status = {
        let mut guard = vault.lock().unwrap_or_else(|e| e.into_inner());
        *guard = staged;
        write_gen.fetch_add(1, Ordering::AcqRel);
        pw_change_in_flight.store(false, Ordering::Release);
        enriched_vault_status(&profile_dir, &guard)
    };
    mode_outcome_with_provenance(&profile_dir, true, status, recovery_key, None)
}

pub(super) fn run_vault_unlock_device_worker(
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

pub(super) fn run_vault_export_passwords_worker(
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
        let need_v = super::handlers_core::requires_reveal_verification(&pd, &guard);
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

pub(crate) fn resolve_switch_mode_policy(
    existing_require_verify: bool,
    existing_require_hw: bool,
    req_require_verify: Option<bool>,
    req_require_hw: Option<bool>,
) -> (bool, bool) {
    (
        req_require_verify.unwrap_or(existing_require_verify),
        req_require_hw.unwrap_or(existing_require_hw),
    )
}

pub(crate) fn requires_verify_for_policy_downgrade(
    existing_require_verify: bool,
    next_require_verify: bool,
    existing_require_hw: bool,
    next_require_hw: bool,
) -> bool {
    (existing_require_verify && !next_require_verify) || (existing_require_hw && !next_require_hw)
}

pub(crate) fn requires_verify_before_leaving_device_seamless(
    profile_dir: &Path,
    current_mode: &str,
    target_mode: &str,
    existing_salt: Option<&[u8]>,
) -> bool {
    current_mode == crate::vault_hello::PROTECTION_MODE_DEVICE_SEAMLESS
        && target_mode == crate::vault_hello::PROTECTION_MODE_MASTER_PASSWORD
        && crate::vault_hello::require_verify_on_reveal_for_vault(profile_dir, existing_salt)
}

#[cfg(test)]
mod sec05_tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    #[test]
    fn switch_mode_policy_preserves_none_and_requires_verify_on_any_downgrade() {
        assert_eq!(resolve_switch_mode_policy(true, true, None, None), (true, true));
        assert_eq!(
            resolve_switch_mode_policy(true, false, None, Some(true)),
            (true, true)
        );
        assert_eq!(
            resolve_switch_mode_policy(false, true, Some(true), None),
            (true, true)
        );
        assert_eq!(
            resolve_switch_mode_policy(true, true, Some(false), None),
            (false, true)
        );
        assert_eq!(
            resolve_switch_mode_policy(true, true, None, Some(false)),
            (true, false)
        );

        assert!(!requires_verify_for_policy_downgrade(true, true, true, true));
        assert!(!requires_verify_for_policy_downgrade(false, true, false, true));
        assert!(!requires_verify_for_policy_downgrade(false, false, false, false));
        assert!(requires_verify_for_policy_downgrade(true, false, false, false));
        assert!(requires_verify_for_policy_downgrade(false, false, true, false));
        assert!(requires_verify_for_policy_downgrade(true, false, true, false));
    }

    #[test]
    fn sec01_device_seamless_omitted_flags_preserve_policy_and_hw_downgrade_requires_os_verify() {
        let dir = std::env::temp_dir().join(format!("aether-sec01-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let vault_path = dir.join("vault.json");
        let vault = std::sync::Arc::new(std::sync::Mutex::new(aether_vault::PasswordVault::new(
            vault_path,
        )));
        let kdf_lock = std::sync::Arc::new(std::sync::Mutex::new(()));
        let write_gen = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
        let in_flight = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));

        let setup = setup_mode_off_lock(
            &vault,
            &kdf_lock,
            &write_gen,
            15,
            VaultSetupModeRequest {
                mode: crate::vault_hello::PROTECTION_MODE_DEVICE_SEAMLESS.into(),
                master_password: String::new(),
                enable_hello: false,
                require_verify_on_reveal: true,
                require_hardware_hello: true,
            },
            || crate::vault_hello::HelloVerificationOutcome::Verified,
        );
        assert!(setup.ok, "setup failed: {:?}", setup.error);

        let salt = vault.lock().unwrap().kdf_salt().unwrap();

        // Sending None for both flags must preserve both true flags without prompting.
        let noop_calls = AtomicUsize::new(0);
        let noop = switch_mode_off_lock(
            &vault,
            &kdf_lock,
            &write_gen,
            &in_flight,
            15,
            VaultSwitchModeRequest {
                target_mode: crate::vault_hello::PROTECTION_MODE_DEVICE_SEAMLESS.into(),
                current_password: String::new(),
                new_password: String::new(),
                enable_hello: false,
                require_verify_on_reveal: None,
                require_hardware_hello: None,
            },
            || {
                noop_calls.fetch_add(1, Ordering::AcqRel);
                crate::vault_hello::HelloVerificationOutcome::Canceled
            },
        );
        assert!(noop.ok);
        assert_eq!(noop_calls.load(Ordering::Acquire), 0);
        let pol = crate::vault_hello::read_device_key_policy(&dir, &salt).unwrap();
        assert!(pol.require_verify_on_reveal);
        assert!(pol.require_hardware_hello);

        // Downgrading require_hardware_hello (true -> false) while omitting require_verify_on_reveal
        // must fail without OS verification and leave both flags untouched.
        let hw_denied = switch_mode_off_lock(
            &vault,
            &kdf_lock,
            &write_gen,
            &in_flight,
            15,
            VaultSwitchModeRequest {
                target_mode: crate::vault_hello::PROTECTION_MODE_DEVICE_SEAMLESS.into(),
                current_password: String::new(),
                new_password: String::new(),
                enable_hello: false,
                require_verify_on_reveal: None,
                require_hardware_hello: Some(false),
            },
            || crate::vault_hello::HelloVerificationOutcome::Canceled,
        );
        assert!(!hw_denied.ok);
        let pol = crate::vault_hello::read_device_key_policy(&dir, &salt).unwrap();
        assert!(pol.require_verify_on_reveal);
        assert!(pol.require_hardware_hello);

        // Verified downgrade of require_hardware_hello succeeds while preserving require_verify_on_reveal.
        let hw_allowed = switch_mode_off_lock(
            &vault,
            &kdf_lock,
            &write_gen,
            &in_flight,
            15,
            VaultSwitchModeRequest {
                target_mode: crate::vault_hello::PROTECTION_MODE_DEVICE_SEAMLESS.into(),
                current_password: String::new(),
                new_password: String::new(),
                enable_hello: false,
                require_verify_on_reveal: None,
                require_hardware_hello: Some(false),
            },
            || crate::vault_hello::HelloVerificationOutcome::Verified,
        );
        assert!(hw_allowed.ok);
        let pol = crate::vault_hello::read_device_key_policy(&dir, &salt).unwrap();
        assert!(pol.require_verify_on_reveal);
        assert!(!pol.require_hardware_hello);

        // Re-enable hardware flag (false -> true) without OS prompt, then verify leaving to
        // master-password with require_verify_on_reveal=false & require_hardware_hello=false requires verify.
        let upgrade = switch_mode_off_lock(
            &vault,
            &kdf_lock,
            &write_gen,
            &in_flight,
            15,
            VaultSwitchModeRequest {
                target_mode: crate::vault_hello::PROTECTION_MODE_DEVICE_SEAMLESS.into(),
                current_password: String::new(),
                new_password: String::new(),
                enable_hello: false,
                require_verify_on_reveal: Some(false),
                require_hardware_hello: Some(true),
            },
            || crate::vault_hello::HelloVerificationOutcome::Verified,
        );
        assert!(upgrade.ok);
        let leave_denied = switch_mode_off_lock(
            &vault,
            &kdf_lock,
            &write_gen,
            &in_flight,
            15,
            VaultSwitchModeRequest {
                target_mode: crate::vault_hello::PROTECTION_MODE_MASTER_PASSWORD.into(),
                current_password: String::new(),
                new_password: "StrongMasterPassword#2026".into(),
                enable_hello: false,
                require_verify_on_reveal: None,
                require_hardware_hello: Some(false),
            },
            || crate::vault_hello::HelloVerificationOutcome::AuthError,
        );
        assert!(!leave_denied.ok);
        assert!(leave_denied
            .error
            .as_deref()
            .is_some_and(|e| e.contains("Identity verification required")));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn switching_device_seamless_with_verify_on_reveal_to_master_requires_os_verify_once() {
        let dir = std::env::temp_dir().join(format!("aether-sec05-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let vault_path = dir.join("vault.json");
        let vault = std::sync::Arc::new(std::sync::Mutex::new(aether_vault::PasswordVault::new(
            vault_path,
        )));
        let kdf_lock = std::sync::Arc::new(std::sync::Mutex::new(()));
        let write_gen = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
        let in_flight = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));

        let setup = setup_mode_off_lock(
            &vault,
            &kdf_lock,
            &write_gen,
            15,
            VaultSetupModeRequest {
                mode: crate::vault_hello::PROTECTION_MODE_DEVICE_SEAMLESS.into(),
                master_password: String::new(),
                enable_hello: false,
                require_verify_on_reveal: true,
                require_hardware_hello: false,
            },
            || crate::vault_hello::HelloVerificationOutcome::Verified,
        );
        assert!(setup.ok, "setup failed: {:?}", setup.error);

        let salt = vault.lock().unwrap().kdf_salt();
        assert!(requires_verify_before_leaving_device_seamless(
            &dir,
            crate::vault_hello::PROTECTION_MODE_DEVICE_SEAMLESS,
            crate::vault_hello::PROTECTION_MODE_MASTER_PASSWORD,
            salt.as_deref(),
        ));

        // Canceled OS verification must refuse switch to master-password.
        let denied = switch_mode_off_lock(
            &vault,
            &kdf_lock,
            &write_gen,
            &in_flight,
            15,
            VaultSwitchModeRequest {
                target_mode: crate::vault_hello::PROTECTION_MODE_MASTER_PASSWORD.into(),
                current_password: String::new(),
                new_password: "StrongMasterPassword#2026".into(),
                enable_hello: true,
                require_verify_on_reveal: None,
                require_hardware_hello: None,
            },
            || crate::vault_hello::HelloVerificationOutcome::Canceled,
        );
        assert!(!denied.ok);
        assert_eq!(
            denied.status.protection_mode.as_deref(),
            Some(crate::vault_hello::PROTECTION_MODE_DEVICE_SEAMLESS)
        );
        assert!(denied
            .error
            .as_deref()
            .is_some_and(|e| e.contains("Identity verification required")));

        // Verified outcome succeeds and is reused when enable_hello=true (only 1 prompt).
        let calls = AtomicUsize::new(0);
        let allowed = switch_mode_off_lock(
            &vault,
            &kdf_lock,
            &write_gen,
            &in_flight,
            15,
            VaultSwitchModeRequest {
                target_mode: crate::vault_hello::PROTECTION_MODE_MASTER_PASSWORD.into(),
                current_password: String::new(),
                new_password: "StrongMasterPassword#2026".into(),
                enable_hello: true,
                require_verify_on_reveal: None,
                require_hardware_hello: None,
            },
            || {
                calls.fetch_add(1, Ordering::AcqRel);
                crate::vault_hello::HelloVerificationOutcome::Verified
            },
        );
        assert!(allowed.ok, "allowed switch failed: {:?}", allowed.error);
        assert_eq!(calls.load(Ordering::Acquire), 1);
        assert_eq!(
            allowed.status.protection_mode.as_deref(),
            Some(crate::vault_hello::PROTECTION_MODE_MASTER_PASSWORD)
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
