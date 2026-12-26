//! Vault protection-mode setup and switching workers with policy downgrade guards.

use super::super::helpers::{
    enriched_vault_status, vault_profile_dir, wipe_vault_device_key_state, wipe_vault_hello_state,
};
use super::{
    mode_err, mode_outcome_with_provenance, ModeActionOutcome, PwChangeInFlightGuard,
    VaultSetupModeRequest, VaultSwitchModeRequest,
};
use crate::events::UserEvent;
use std::path::Path;
use std::sync::atomic::Ordering;

pub(in crate::browser::ipc_vault) fn run_vault_setup_mode_worker(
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
                    if let Err(rm_err) = std::fs::remove_file(&vault_path) {
                        eprintln!(
                            "[aether-vault] warning: failed to remove rolled-back vault {}: {rm_err}",
                            vault_path.display()
                        );
                    }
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
                    if let Err(rm_err) = std::fs::remove_file(&vault_path) {
                        eprintln!(
                            "[aether-vault] warning: failed to remove rolled-back vault {}: {rm_err}",
                            vault_path.display()
                        );
                    }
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
                                if let Err(rm_err) = std::fs::remove_file(&vault_path) {
                                    eprintln!(
                                        "[aether-vault] warning: failed to remove rolled-back vault {}: {rm_err}",
                                        vault_path.display()
                                    );
                                }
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
pub(in crate::browser::ipc_vault) fn run_vault_switch_mode_worker(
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
    let (vault_path, start_gen, current_mode, existing_key, existing_salt, cur_status) = {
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
            write_gen.load(Ordering::Acquire),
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
        return mode_err(
            &profile_dir,
            cur_status,
            "Unsupported target protection mode.",
        );
    }

    // Fast path: update requireVerifyOnReveal and/or requireHardwareHello while staying in
    // device-seamless mode. Omitted (`None`) flags always preserve their authenticated values,
    // and ANY `true -> false` policy transition strictly requires OS user verification.
    if current_mode == crate::vault_hello::PROTECTION_MODE_DEVICE_SEAMLESS
        && req.target_mode == crate::vault_hello::PROTECTION_MODE_DEVICE_SEAMLESS
    {
        return switch_device_seamless_policy_only(
            vault,
            &profile_dir,
            existing_salt.as_deref(),
            cur_status,
            &mut req,
            verify_os,
        );
    }

    let mut staged = aether_vault::PasswordVault::new(vault_path.clone());
    staged.set_auto_lock_minutes(0);

    // Step 1: verify/unlock staged vault from current mode.
    if let Err(err_outcome) = unlock_staged_for_mode_switch(
        vault,
        &profile_dir,
        &current_mode,
        existing_key.as_deref(),
        cur_status.clone(),
        &mut staged,
        &mut req,
    ) {
        return *err_outcome;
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
    let (switch_res, recovery_key) = rekey_staged_to_target_mode(
        &profile_dir,
        &current_mode,
        existing_salt.as_deref(),
        configured_auto_lock,
        &mut staged,
        &mut req,
        effective_require_verify,
        effective_require_hw,
        downgrading_policy,
        verify_os,
    );
    aether_vault::zeroize_string(&mut req.new_password);
    if let Err(err) = switch_res {
        return mode_err(&profile_dir, cur_status, err);
    }

    let (installed, status) = {
        let mut guard = vault.lock().unwrap_or_else(|e| e.into_inner());
        let same_gen = write_gen.load(Ordering::Acquire) == start_gen;
        if same_gen {
            *guard = staged;
            write_gen.fetch_add(1, Ordering::AcqRel);
        }
        pw_change_in_flight.store(false, Ordering::Release);
        (same_gen, enriched_vault_status(&profile_dir, &guard))
    };
    if !installed {
        return mode_err(
            &profile_dir,
            status,
            "Vault changed concurrently during protection mode switch; please retry.",
        );
    }
    mode_outcome_with_provenance(&profile_dir, true, status, recovery_key, None)
}

fn switch_device_seamless_policy_only(
    vault: &std::sync::Arc<std::sync::Mutex<aether_vault::PasswordVault>>,
    profile_dir: &Path,
    existing_salt: Option<&[u8]>,
    cur_status: aether_core::models::VaultStatus,
    req: &mut VaultSwitchModeRequest,
    verify_os: impl FnOnce() -> crate::vault_hello::HelloVerificationOutcome,
) -> ModeActionOutcome {
    aether_vault::zeroize_string(&mut req.current_password);
    aether_vault::zeroize_string(&mut req.new_password);
    let Some(salt) = existing_salt else {
        return mode_err(
            profile_dir,
            cur_status,
            "Vault key identity is unavailable.",
        );
    };
    let cur_policy = match crate::vault_hello::read_device_key_policy(profile_dir, salt) {
        Ok(p) => p,
        Err(err) => return mode_err(profile_dir, cur_status, err),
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
        return mode_err(
            profile_dir,
            cur_status,
            "Identity verification required to weaken vault security policy.",
        );
    }
    if next_verify != cur_policy.require_verify_on_reveal
        || next_hw != cur_policy.require_hardware_hello
    {
        if let Err(err) =
            crate::vault_hello::set_device_key_policy(profile_dir, salt, next_verify, next_hw)
        {
            return mode_err(profile_dir, cur_status, err);
        }
    }
    let status = {
        let guard = vault.lock().unwrap_or_else(|e| e.into_inner());
        enriched_vault_status(profile_dir, &guard)
    };
    mode_outcome_with_provenance(profile_dir, true, status, None, None)
}

fn unlock_staged_for_mode_switch(
    vault: &std::sync::Arc<std::sync::Mutex<aether_vault::PasswordVault>>,
    profile_dir: &Path,
    current_mode: &str,
    existing_key: Option<&[u8; 32]>,
    cur_status: aether_core::models::VaultStatus,
    staged: &mut aether_vault::PasswordVault,
    req: &mut VaultSwitchModeRequest,
) -> Result<(), Box<ModeActionOutcome>> {
    if current_mode == crate::vault_hello::PROTECTION_MODE_MASTER_PASSWORD {
        let unlock_res = staged.unlock(&req.current_password);
        aether_vault::zeroize_string(&mut req.current_password);
        match unlock_res {
            Ok(true) => Ok(()),
            Ok(false) | Err(_) => {
                let err_msg = match unlock_res {
                    Ok(false) => "Current master password is incorrect.".to_string(),
                    Err(err) => err,
                    Ok(true) => unreachable!(),
                };
                let status = {
                    let mut guard = vault.lock().unwrap_or_else(|e| e.into_inner());
                    if !guard.is_unlocked() {
                        *guard = std::mem::replace(
                            staged,
                            aether_vault::PasswordVault::new(guard.vault_file_path().to_path_buf()),
                        );
                    }
                    enriched_vault_status(profile_dir, &guard)
                };
                aether_vault::zeroize_string(&mut req.new_password);
                Err(Box::new(mode_err(profile_dir, status, err_msg)))
            }
        }
    } else {
        aether_vault::zeroize_string(&mut req.current_password);
        let unlocked_ok = if let Some(key) = existing_key {
            matches!(staged.unlock_with_derived_key(key), Ok(true))
        } else if current_mode == crate::vault_hello::PROTECTION_MODE_DEVICE_SEAMLESS {
            if let Some(salt) = staged.kdf_salt() {
                match crate::vault_hello::unseal_device_key(profile_dir, &salt) {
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
            return Err(Box::new(mode_err(
                profile_dir,
                cur_status,
                "Please unlock your vault first.",
            )));
        }
        Ok(())
    }
}

#[allow(clippy::too_many_arguments)]
fn rekey_staged_to_target_mode(
    profile_dir: &Path,
    current_mode: &str,
    existing_salt: Option<&[u8]>,
    configured_auto_lock: u32,
    staged: &mut aether_vault::PasswordVault,
    req: &mut VaultSwitchModeRequest,
    effective_require_verify: bool,
    effective_require_hw: bool,
    downgrading_policy: bool,
    verify_os: impl FnOnce() -> crate::vault_hello::HelloVerificationOutcome,
) -> (Result<(), String>, Option<String>) {
    let mut verify_os_opt = Some(verify_os);
    let mut recovery_key: Option<String> = None;
    let res = (|| -> Result<(), String> {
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
                    profile_dir,
                    &new_salt,
                    &new_key,
                    effective_require_verify,
                    effective_require_hw,
                )?;
                if let Err(err) = staged.rekey_to_new_key(new_key, new_kdf) {
                    wipe_vault_device_key_state(profile_dir);
                    return Err(err);
                }
                wipe_vault_hello_state(profile_dir);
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
                let hello_path = crate::vault_hello::hello_file_path(profile_dir);
                let prev_hello_bytes = std::fs::read(&hello_path).ok();
                let rk = aether_vault::PasswordVault::format_recovery_key(&new_key);
                crate::vault_hello::seal_hello_key_with_policy(
                    profile_dir,
                    &new_salt,
                    &new_key,
                    false,
                    true,
                    effective_require_hw,
                )?;
                if let Err(err) = staged.rekey_to_new_key(new_key, new_kdf) {
                    if let Some(prev) = prev_hello_bytes {
                        if let Err(restore_err) =
                            aether_core::storage::write_bytes_atomic(&hello_path, &prev)
                        {
                            eprintln!(
                                "[aether-vault] warning: failed to restore hello metadata at '{}': {restore_err}",
                                hello_path.display()
                            );
                        }
                    } else {
                        wipe_vault_hello_state(profile_dir);
                    }
                    return Err(err);
                }
                wipe_vault_device_key_state(profile_dir);
                recovery_key = Some(rk);
                staged.set_auto_lock_minutes(configured_auto_lock);
                Ok(())
            }
            crate::vault_hello::PROTECTION_MODE_MASTER_PASSWORD => {
                let must_verify_leave = requires_verify_before_leaving_device_seamless(
                    profile_dir,
                    current_mode,
                    &req.target_mode,
                    existing_salt,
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
                let hello_path = crate::vault_hello::hello_file_path(profile_dir);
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
                            profile_dir,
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
                            if let Err(restore_err) =
                                aether_core::storage::write_bytes_atomic(&hello_path, &prev)
                            {
                                eprintln!(
                                    "[aether-vault] warning: failed to restore hello metadata at '{}': {restore_err}",
                                    hello_path.display()
                                );
                            }
                        } else {
                            wipe_vault_hello_state(profile_dir);
                        }
                    }
                    return Err(err);
                }
                wipe_vault_device_key_state(profile_dir);
                if !sealed_hello {
                    wipe_vault_hello_state(profile_dir);
                }
                staged.set_auto_lock_minutes(configured_auto_lock);
                Ok(())
            }
            _ => Err("Unsupported target protection mode.".to_string()),
        }
    })();
    (res, recovery_key)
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
