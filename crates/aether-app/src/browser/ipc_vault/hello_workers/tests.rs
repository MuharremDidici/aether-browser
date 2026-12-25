use super::*;
use std::sync::atomic::AtomicUsize;

#[test]
fn switch_mode_policy_preserves_none_and_requires_verify_on_any_downgrade() {
    assert_eq!(
        resolve_switch_mode_policy(true, true, None, None),
        (true, true)
    );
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

    assert!(!requires_verify_for_policy_downgrade(
        true, true, true, true
    ));
    assert!(!requires_verify_for_policy_downgrade(
        false, true, false, true
    ));
    assert!(!requires_verify_for_policy_downgrade(
        false, false, false, false
    ));
    assert!(requires_verify_for_policy_downgrade(
        true, false, false, false
    ));
    assert!(requires_verify_for_policy_downgrade(
        false, false, true, false
    ));
    assert!(requires_verify_for_policy_downgrade(
        true, false, true, false
    ));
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
