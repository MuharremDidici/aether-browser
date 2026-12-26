//! `vault.hello.json` record parsing, TPM-CNG/DPAPI key sealing, wipe, and availability status.

use super::device_key::{
    is_device_key_enrolled, require_verify_on_reveal_for_vault, PROTECTION_MODE_DEVICE_HELLO,
    PROTECTION_MODE_DEVICE_SEAMLESS, PROTECTION_MODE_MASTER_PASSWORD, PROTECTION_MODE_NONE,
};
use super::{
    compute_dpapi_entropy, compute_tpm_key_name, hello_file_path, hex_encode, platform,
    sha256_bytes, HelloAvailability, HelloVerificationOutcome, TpmSealError, VaultHelloRecord,
    ZeroizedKey, AVAIL_CRED_UI, AVAIL_UNAVAILABLE, AVAIL_WINDOWS_HELLO, CACHED_OS_AVAILABILITY,
    HELLO_PAYLOAD_LEN, HELLO_PAYLOAD_MAGIC, HELLO_PROTECTION_DPAPI_FALLBACK,
    HELLO_PROTECTION_TPM_CNG, HELLO_RECORD_VERSION, HELLO_RECORD_VERSION_V1, HELLO_TPM_PAYLOAD_LEN,
    HELLO_TPM_PAYLOAD_MAGIC,
};
use crate::locale_strings::current_global_locale;
use aether_core::models::{now_millis, VaultHelloStatus, VaultStatus};
use aether_core::secrets::{
    decrypt_secret_bytes_with_entropy, encrypt_secret_bytes_with_entropy, zeroize_bytes,
};
use aether_core::storage::write_bytes_atomic;
use aether_core::sync::constant_time_eq;
use std::fs;
use std::path::Path;
use std::sync::atomic::Ordering;

/// Parses and validates a `vault.hello.json` v1 or v2 record string.
pub fn parse_hello_record(raw: &str) -> Option<VaultHelloRecord> {
    let record = serde_json::from_str::<VaultHelloRecord>(raw).ok()?;
    if record.sealed_key.is_empty() || record.vault_salt_sha256.is_empty() {
        return None;
    }
    match record.version {
        HELLO_RECORD_VERSION_V1 => Some(record),
        HELLO_RECORD_VERSION => match record.protection.as_deref() {
            Some(HELLO_PROTECTION_TPM_CNG | HELLO_PROTECTION_DPAPI_FALLBACK) => Some(record),
            _ => None,
        },
        _ => None,
    }
}

pub fn read_hello_record(profile_dir: &Path) -> Option<VaultHelloRecord> {
    let raw = fs::read_to_string(hello_file_path(profile_dir)).ok()?;
    parse_hello_record(&raw)
}

/// Returns `true` when the active `vault.hello.json` enrollment uses v2 TPM-CNG hardware wrapping.
#[cfg_attr(not(test), allow(dead_code))]
pub fn is_hello_hardware_backed(profile_dir: &Path) -> bool {
    read_hello_record(profile_dir).is_some_and(|r| {
        r.version == HELLO_RECORD_VERSION
            && r.protection.as_deref() == Some(HELLO_PROTECTION_TPM_CNG)
    })
}

/// Returns `true` when the active `vault.hello.json` enrollment uses non-hardware DPAPI wrapping
/// (either legacy v1 or v2 `dpapi-fallback`).
pub fn is_hello_dpapi_fallback(profile_dir: &Path) -> bool {
    read_hello_record(profile_dir).is_some_and(|r| {
        r.version == HELLO_RECORD_VERSION_V1
            || (r.version == HELLO_RECORD_VERSION
                && r.protection.as_deref() == Some(HELLO_PROTECTION_DPAPI_FALLBACK))
    })
}

/// Returns the active `vault.hello.json` protection mechanism (`"tpm-cng"` or `"dpapi-fallback"`).
pub fn hello_protection_kind(profile_dir: &Path) -> Option<&'static str> {
    let rec = read_hello_record(profile_dir)?;
    if rec.version == HELLO_RECORD_VERSION
        && rec.protection.as_deref() == Some(HELLO_PROTECTION_TPM_CNG)
    {
        Some(HELLO_PROTECTION_TPM_CNG)
    } else {
        Some(HELLO_PROTECTION_DPAPI_FALLBACK)
    }
}

pub fn is_hello_enrolled(profile_dir: &Path, vault_salt: Option<&[u8]>) -> bool {
    let Some(record) = read_hello_record(profile_dir) else {
        return false;
    };
    let Some(salt) = vault_salt else {
        return false;
    };
    let expected = hex_encode(&sha256_bytes(salt));
    constant_time_eq(record.vault_salt_sha256.as_bytes(), expected.as_bytes())
}

pub fn is_hello_passwordless(profile_dir: &Path, vault_salt: Option<&[u8]>) -> bool {
    let Some(record) = read_hello_record(profile_dir) else {
        return false;
    };
    if !record.passwordless {
        return false;
    }
    let Some(salt) = vault_salt else {
        return false;
    };
    let expected = hex_encode(&sha256_bytes(salt));
    constant_time_eq(record.vault_salt_sha256.as_bytes(), expected.as_bytes())
}

pub fn determine_protection_mode(
    profile_dir: &Path,
    initialized: bool,
    vault_salt: Option<&[u8]>,
) -> &'static str {
    if !initialized {
        PROTECTION_MODE_NONE
    } else if is_device_key_enrolled(profile_dir, vault_salt) {
        PROTECTION_MODE_DEVICE_SEAMLESS
    } else if is_hello_passwordless(profile_dir, vault_salt) {
        PROTECTION_MODE_DEVICE_HELLO
    } else {
        PROTECTION_MODE_MASTER_PASSWORD
    }
}

pub fn should_clear_on_lock(profile_dir: &Path) -> bool {
    read_hello_record(profile_dir).is_some_and(|r| r.clear_on_lock && !r.passwordless)
}

pub(super) fn seal_hello_dpapi(
    profile_dir: &Path,
    vault_salt: &[u8],
    salt_hash: &[u8; 32],
    derived_key: &[u8; 32],
) -> Result<String, String> {
    let mut payload = [0u8; HELLO_PAYLOAD_LEN];
    payload[..15].copy_from_slice(HELLO_PAYLOAD_MAGIC);
    payload[15..47].copy_from_slice(salt_hash);
    payload[47..79].copy_from_slice(derived_key);

    let mut entropy = compute_dpapi_entropy(vault_salt, profile_dir);
    let sealed_res = encrypt_secret_bytes_with_entropy(&payload, &entropy);
    zeroize_bytes(&mut payload);
    zeroize_bytes(&mut entropy);
    sealed_res
}

fn unseal_hello_dpapi(
    profile_dir: &Path,
    vault_salt: &[u8],
    expected_salt_sha256: &[u8; 32],
    sealed_key: &str,
) -> Result<ZeroizedKey, String> {
    let mut entropy = compute_dpapi_entropy(vault_salt, profile_dir);
    let decrypt_res = decrypt_secret_bytes_with_entropy(sealed_key, &entropy);
    zeroize_bytes(&mut entropy);
    let mut plain = decrypt_res?;

    if plain.len() != HELLO_PAYLOAD_LEN
        || !constant_time_eq(&plain[..15], HELLO_PAYLOAD_MAGIC)
        || !constant_time_eq(&plain[15..47], expected_salt_sha256)
    {
        zeroize_bytes(&mut plain);
        return Err("Unsealed Windows Hello payload failed identity verification".to_string());
    }

    let mut out = ZeroizedKey([0u8; 32]);
    out.0.copy_from_slice(&plain[47..79]);
    zeroize_bytes(&mut plain);
    Ok(out)
}

#[cfg(test)]
pub fn seal_hello_key(
    profile_dir: &Path,
    vault_salt: &[u8],
    derived_key: &[u8; 32],
    clear_on_lock: bool,
) -> Result<(), String> {
    seal_hello_key_with_options(profile_dir, vault_salt, derived_key, clear_on_lock, false)
}

#[cfg(test)]
pub fn seal_hello_key_with_options(
    profile_dir: &Path,
    vault_salt: &[u8],
    derived_key: &[u8; 32],
    clear_on_lock: bool,
    passwordless: bool,
) -> Result<(), String> {
    seal_hello_key_with_policy(
        profile_dir,
        vault_salt,
        derived_key,
        clear_on_lock,
        passwordless,
        false,
    )
}

pub fn seal_hello_key_with_policy(
    profile_dir: &Path,
    vault_salt: &[u8],
    derived_key: &[u8; 32],
    clear_on_lock: bool,
    passwordless: bool,
    require_hardware_hello: bool,
) -> Result<(), String> {
    if vault_salt.len() < 16 {
        return Err("Vault salt is too short for Windows Hello binding".to_string());
    }
    let salt_hash = sha256_bytes(vault_salt);
    let salt_hash_hex = hex_encode(&salt_hash);

    let mut context_hash = compute_dpapi_entropy(vault_salt, profile_dir);
    let mut tpm_payload = [0u8; HELLO_TPM_PAYLOAD_LEN];
    tpm_payload[..15].copy_from_slice(HELLO_TPM_PAYLOAD_MAGIC);
    tpm_payload[15..47].copy_from_slice(&salt_hash);
    tpm_payload[47..79].copy_from_slice(&context_hash);
    tpm_payload[79..111].copy_from_slice(derived_key);

    let key_name = compute_tpm_key_name(profile_dir, &salt_hash_hex);
    let tpm_sealed = platform::try_seal_tpm_cng(&key_name, &tpm_payload);
    zeroize_bytes(&mut tpm_payload);
    zeroize_bytes(&mut context_hash);

    let (sealed_key, protection) = match tpm_sealed {
        Ok(sealed) => (sealed, HELLO_PROTECTION_TPM_CNG.to_string()),
        Err(TpmSealError::Unavailable(reason)) => {
            if require_hardware_hello {
                return Err(format!(
                    "Hardware-backed TPM KSP is unavailable and requireHardwareHello is enabled: {reason}"
                ));
            }
            (
                seal_hello_dpapi(profile_dir, vault_salt, &salt_hash, derived_key)?,
                HELLO_PROTECTION_DPAPI_FALLBACK.to_string(),
            )
        }
        Err(TpmSealError::Failed(err)) => return Err(err),
    };

    let record = VaultHelloRecord {
        version: HELLO_RECORD_VERSION,
        vault_salt_sha256: salt_hash_hex,
        sealed_key,
        created_at: now_millis(),
        clear_on_lock: if passwordless { false } else { clear_on_lock },
        protection: Some(protection),
        passwordless,
    };
    let json_bytes = serde_json::to_vec_pretty(&record)
        .map_err(|e| format!("Failed to serialize vault.hello.json: {e}"))?;
    let hello_path = hello_file_path(profile_dir);
    write_bytes_atomic(&hello_path, &json_bytes)
        .map_err(|e| format!("Failed to atomically persist vault.hello.json: {e}"))?;
    aether_core::storage::harden_sensitive_file(&hello_path)
        .map_err(|e| format!("Failed to harden ACL on vault.hello.json: {e}"))
}

pub fn unseal_hello_key(profile_dir: &Path, vault_salt: &[u8]) -> Result<ZeroizedKey, String> {
    let record = read_hello_record(profile_dir)
        .ok_or_else(|| "Windows Hello unlock is not configured for this vault".to_string())?;
    let expected_salt_sha256 = sha256_bytes(vault_salt);
    let expected_salt_hex = hex_encode(&expected_salt_sha256);
    if !constant_time_eq(
        record.vault_salt_sha256.as_bytes(),
        expected_salt_hex.as_bytes(),
    ) {
        return Err("Windows Hello enrollment does not match active vault identity".to_string());
    }

    match (record.version, record.protection.as_deref()) {
        (HELLO_RECORD_VERSION_V1, _) => unseal_hello_dpapi(
            profile_dir,
            vault_salt,
            &expected_salt_sha256,
            &record.sealed_key,
        ),
        (HELLO_RECORD_VERSION, Some(HELLO_PROTECTION_DPAPI_FALLBACK)) => unseal_hello_dpapi(
            profile_dir,
            vault_salt,
            &expected_salt_sha256,
            &record.sealed_key,
        ),
        (HELLO_RECORD_VERSION, Some(HELLO_PROTECTION_TPM_CNG)) => {
            let key_name = compute_tpm_key_name(profile_dir, &expected_salt_hex);
            let mut plain = platform::try_unseal_tpm_cng(&key_name, &record.sealed_key)?;
            let mut expected_context = compute_dpapi_entropy(vault_salt, profile_dir);
            let valid = plain.len() == HELLO_TPM_PAYLOAD_LEN
                && constant_time_eq(&plain[..15], HELLO_TPM_PAYLOAD_MAGIC)
                && constant_time_eq(&plain[15..47], &expected_salt_sha256)
                && constant_time_eq(&plain[47..79], &expected_context);
            zeroize_bytes(&mut expected_context);
            if !valid {
                zeroize_bytes(&mut plain);
                return Err(
                    "Unsealed TPM-CNG Windows Hello payload failed identity verification"
                        .to_string(),
                );
            }
            let mut out = ZeroizedKey([0u8; 32]);
            out.0.copy_from_slice(&plain[79..111]);
            zeroize_bytes(&mut plain);
            Ok(out)
        }
        _ => Err("Unsupported Windows Hello enrollment format".to_string()),
    }
}

/// Overwrites `vault.hello.json` with zeros if present, deletes any associated TPM-CNG key,
/// and removes `vault.hello.json` from disk.
pub fn wipe_vault_hello_state(profile_dir: &Path) {
    if let Some(record) = read_hello_record(profile_dir) {
        if record.version == HELLO_RECORD_VERSION
            && record.protection.as_deref() == Some(HELLO_PROTECTION_TPM_CNG)
        {
            let key_name = compute_tpm_key_name(profile_dir, &record.vault_salt_sha256);
            platform::delete_tpm_cng_key(&key_name);
        }
    }
    let path = hello_file_path(profile_dir);
    if let Ok(meta) = fs::metadata(&path) {
        let len = usize::try_from(meta.len()).unwrap_or(4096).min(64 * 1024);
        if len > 0 {
            let zeros = vec![0u8; len];
            let _ = fs::write(&path, &zeros);
        }
    }
    let _ = fs::remove_file(&path);
}

pub fn localized_hello_prompt_message() -> &'static str {
    let locale = current_global_locale();
    match locale.lang.as_str() {
        "tr" => "Aether Parola Kasası kilidini açmak için kimliğinizi doğrulayın",
        "de" => "Identität bestätigen, um den Aether Passwort-Tresor zu entsperren",
        "fr" => "Vérifiez votre identité pour déverrouiller le coffre-fort Aether",
        "es" => "Verifica tu identidad para desbloquear la bóveda de Aether",
        _ => "Verify your identity to unlock Aether Password Vault",
    }
}

pub fn cached_os_availability() -> Option<HelloAvailability> {
    match CACHED_OS_AVAILABILITY.load(Ordering::Acquire) {
        AVAIL_WINDOWS_HELLO => Some(HelloAvailability {
            available: true,
            biometric_type: "windows-hello",
            unavailable_reason: None,
        }),
        AVAIL_CRED_UI => Some(HelloAvailability {
            available: true,
            biometric_type: "pin-or-credential",
            unavailable_reason: None,
        }),
        AVAIL_UNAVAILABLE => Some(HelloAvailability {
            available: false,
            biometric_type: "none",
            unavailable_reason: Some(if cfg!(windows) {
                "not-configured"
            } else {
                "unsupported-os"
            }),
        }),
        _ => None,
    }
}

pub fn refresh_os_availability() -> HelloAvailability {
    let avail = platform::check_os_availability();
    let code = if avail.available {
        if avail.biometric_type == "pin-or-credential" {
            AVAIL_CRED_UI
        } else {
            AVAIL_WINDOWS_HELLO
        }
    } else {
        AVAIL_UNAVAILABLE
    };
    CACHED_OS_AVAILABILITY.store(code, Ordering::Release);
    avail
}

pub fn request_os_verification(message: &str) -> HelloVerificationOutcome {
    platform::request_os_verification(message)
}

pub fn build_hello_status(
    profile_dir: &Path,
    initialized: bool,
    is_v2: bool,
    vault_salt: Option<&[u8]>,
    locked_out: bool,
    os: &HelloAvailability,
) -> VaultHelloStatus {
    let record = read_hello_record(profile_dir);
    let enrolled = is_hello_enrolled(profile_dir, vault_salt);
    let clear_on_lock = record.as_ref().map(|r| r.clear_on_lock);

    if !os.available {
        return VaultHelloStatus {
            available: false,
            enabled: false,
            biometric_type: Some(os.biometric_type.to_string()),
            unavailable_reason: os.unavailable_reason.map(str::to_string),
            clear_on_lock,
        };
    }

    if !initialized {
        return VaultHelloStatus {
            available: true,
            enabled: false,
            biometric_type: Some(os.biometric_type.to_string()),
            unavailable_reason: Some("vault-uninitialized".to_string()),
            clear_on_lock,
        };
    }

    if !is_v2 {
        return VaultHelloStatus {
            available: true,
            enabled: false,
            biometric_type: Some(os.biometric_type.to_string()),
            unavailable_reason: Some("vault-v1-migration-required".to_string()),
            clear_on_lock,
        };
    }

    if locked_out {
        return VaultHelloStatus {
            available: true,
            enabled: enrolled,
            biometric_type: Some(os.biometric_type.to_string()),
            unavailable_reason: Some("locked-out".to_string()),
            clear_on_lock,
        };
    }

    VaultHelloStatus {
        available: true,
        enabled: enrolled,
        biometric_type: Some(os.biometric_type.to_string()),
        unavailable_reason: None,
        clear_on_lock,
    }
}

pub fn enrich_vault_status(
    profile_dir: &Path,
    vault_salt: Option<&[u8]>,
    mut status: VaultStatus,
) -> VaultStatus {
    let cached = cached_os_availability();
    let mode = determine_protection_mode(profile_dir, status.initialized, vault_salt);
    status.hello_available = cached.as_ref().map(|a| a.available);
    status.hello_enabled = Some(
        status.initialized
            && cached.as_ref().map(|a| a.available).unwrap_or(true)
            && is_hello_enrolled(profile_dir, vault_salt),
    );
    status.protection_mode = Some(mode.to_string());
    status.has_master_password = Some(mode == PROTECTION_MODE_MASTER_PASSWORD);
    status.require_verify_on_reveal = Some(if mode == PROTECTION_MODE_DEVICE_SEAMLESS {
        require_verify_on_reveal_for_vault(profile_dir, vault_salt)
    } else {
        false
    });
    status
}
