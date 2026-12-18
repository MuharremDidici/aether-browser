//! Windows Hello / OS user-consent verification and TPM-CNG / DPAPI vault-identity
//! key wrapping (`vault.hello.json`) for Password Vault Pro.

use crate::locale_strings::current_global_locale;
use aether_core::models::{now_millis, VaultHelloStatus, VaultStatus};
use aether_core::secrets::{
    decrypt_secret_bytes_with_entropy, encrypt_secret_bytes_with_entropy, zeroize_bytes,
};
use aether_core::storage::write_bytes_atomic;
use aether_core::sync::constant_time_eq;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU8, Ordering};

pub const VAULT_HELLO_FILE: &str = "vault.hello.json";
pub const HELLO_PROTECTION_TPM_CNG: &str = "tpm-cng";
pub const HELLO_PROTECTION_DPAPI_FALLBACK: &str = "dpapi-fallback";
const HELLO_DPAPI_CONTEXT_PREFIX: &[u8] = b"aether-vault:hello-dpapi-v1:";
const HELLO_TPM_KEY_CONTEXT_PREFIX: &[u8] = b"aether-vault:tpm-cng-key-v2:";
const HELLO_TPM_ENVELOPE_PREFIX: &str = "tpm-cng:v2:";
const HELLO_PAYLOAD_MAGIC: &[u8; 15] = b"AETHER-HELLO-V1";
const HELLO_PAYLOAD_LEN: usize = 15 + 32 + 32;
const HELLO_TPM_PAYLOAD_MAGIC: &[u8; 15] = b"AETHER-HELLO-V2";
const HELLO_TPM_PAYLOAD_LEN: usize = 15 + 32 + 32 + 32;
const HELLO_RECORD_VERSION_V1: u32 = 1;
const HELLO_RECORD_VERSION: u32 = 2;

static CACHED_OS_AVAILABILITY: AtomicU8 = AtomicU8::new(0);
const AVAIL_UNAVAILABLE: u8 = 1;
const AVAIL_WINDOWS_HELLO: u8 = 2;
const AVAIL_CRED_UI: u8 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HelloVerificationOutcome {
    Verified,
    Canceled,
    AuthError,
    Unavailable,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HelloAvailability {
    pub available: bool,
    pub biometric_type: &'static str,
    pub unavailable_reason: Option<&'static str>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct VaultHelloRecord {
    pub version: u32,
    pub vault_salt_sha256: String,
    pub sealed_key: String,
    pub created_at: u64,
    #[serde(default)]
    pub clear_on_lock: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub protection: Option<String>,
}

/// 32-byte key wrapper that zeroizes its contents immediately on `Drop`.
pub struct ZeroizedKey(pub [u8; 32]);

impl Drop for ZeroizedKey {
    fn drop(&mut self) {
        zeroize_bytes(&mut self.0);
    }
}

/// Volatile-zeroizes every element of a UTF-16 buffer via `zeroize_bytes`.
pub fn zeroize_utf16_buf(buf: &mut [u16]) {
    if buf.is_empty() {
        return;
    }
    // SAFETY: Any `[u16]` slice is valid as a mutable `[u8]` slice of `size_of_val(buf)` bytes.
    let raw = unsafe {
        std::slice::from_raw_parts_mut(buf.as_mut_ptr().cast::<u8>(), std::mem::size_of_val(buf))
    };
    zeroize_bytes(raw);
}

/// RAII wrapper for sensitive UTF-16 credential buffers that volatile-zeroizes on `Drop`.
#[cfg_attr(not(any(target_os = "windows", test)), allow(dead_code))]
pub(crate) struct ZeroizedUtf16Buf(pub(crate) Vec<u16>);

impl ZeroizedUtf16Buf {
    #[cfg_attr(not(any(target_os = "windows", test)), allow(dead_code))]
    pub(crate) fn new_zeroed(len: usize) -> Self {
        Self(vec![0u16; len])
    }
}

impl Drop for ZeroizedUtf16Buf {
    fn drop(&mut self) {
        zeroize_utf16_buf(&mut self.0);
    }
}

#[cfg_attr(not(any(target_os = "windows", test)), allow(dead_code))]
pub(crate) fn utf16_cstr_is_empty(buf: &[u16]) -> bool {
    buf.first().copied().unwrap_or(0) == 0
}

#[cfg_attr(not(any(target_os = "windows", test)), allow(dead_code))]
pub(crate) fn should_fallback_to_interactive_logon(win32_err: u32) -> bool {
    const ERROR_PRIVILEGE_NOT_HELD_CODE: u32 = 1314;
    const ERROR_LOGON_TYPE_NOT_GRANTED_CODE: u32 = 1385;
    matches!(
        win32_err,
        ERROR_PRIVILEGE_NOT_HELD_CODE | ERROR_LOGON_TYPE_NOT_GRANTED_CODE
    )
}

#[cfg_attr(not(any(target_os = "windows", test)), allow(dead_code))]
pub(crate) fn map_credui_status_and_logon(
    credui_status: u32,
    unpack_ok: bool,
    logon_ok: bool,
) -> HelloVerificationOutcome {
    const ERROR_CANCELLED_CODE: u32 = 1223;
    if credui_status == ERROR_CANCELLED_CODE {
        return HelloVerificationOutcome::Canceled;
    }
    if credui_status != 0 || !unpack_ok || !logon_ok {
        return HelloVerificationOutcome::AuthError;
    }
    HelloVerificationOutcome::Verified
}

#[cfg_attr(not(any(target_os = "windows", test)), allow(dead_code))]
pub(crate) fn sid_bytes_equal(a: &[u8], b: &[u8]) -> bool {
    !a.is_empty() && constant_time_eq(a, b)
}

#[cfg_attr(not(any(target_os = "windows", test)), allow(dead_code))]
pub(crate) fn verify_sid_pair_matches(a: Option<&[u8]>, b: Option<&[u8]>) -> bool {
    match (a, b) {
        (Some(sa), Some(sb)) => sid_bytes_equal(sa, sb),
        _ => false,
    }
}

pub fn hello_file_path(profile_dir: &Path) -> PathBuf {
    profile_dir.join(VAULT_HELLO_FILE)
}

pub fn sha256_bytes(input: &[u8]) -> [u8; 32] {
    Sha256::digest(input).into()
}

pub fn hex_encode(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

/// Computes deterministic DPAPI optional entropy bound to both the vault's KDF salt and
/// the canonicalized profile directory:
/// `SHA-256("aether-vault:hello-dpapi-v1:" || vault_salt || canonical_profile_dir)`.
pub fn compute_dpapi_entropy(vault_salt: &[u8], profile_dir: &Path) -> [u8; 32] {
    let canonical = profile_dir
        .canonicalize()
        .unwrap_or_else(|_| profile_dir.to_path_buf());
    let canonical_utf8 = canonical.to_string_lossy();
    let mut hasher = Sha256::new();
    hasher.update(HELLO_DPAPI_CONTEXT_PREFIX);
    hasher.update(vault_salt);
    hasher.update(canonical_utf8.as_bytes());
    hasher.finalize().into()
}

/// Derives a deterministic CNG TPM KSP persisted key container name bound to both the
/// canonicalized profile directory and the vault salt SHA-256 hex digest.
#[cfg_attr(not(any(target_os = "windows", test)), allow(dead_code))]
pub(crate) fn compute_tpm_key_name(profile_dir: &Path, salt_hash_hex: &str) -> String {
    let canonical = profile_dir
        .canonicalize()
        .unwrap_or_else(|_| profile_dir.to_path_buf());
    let canonical_utf8 = canonical.to_string_lossy();
    let mut hasher = Sha256::new();
    hasher.update(HELLO_TPM_KEY_CONTEXT_PREFIX);
    hasher.update(salt_hash_hex.as_bytes());
    hasher.update(canonical_utf8.as_bytes());
    let digest: [u8; 32] = hasher.finalize().into();
    format!("AetherVaultHello_{}", &hex_encode(&digest)[..24])
}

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

pub fn should_clear_on_lock(profile_dir: &Path) -> bool {
    read_hello_record(profile_dir).is_some_and(|r| r.clear_on_lock)
}

fn seal_hello_dpapi(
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum TpmSealError {
    /// Host genuinely lacks a usable TPM Platform Crypto Provider; DPAPI fallback is allowed.
    Unavailable(String),
    /// User cancel, access denied, or arbitrary policy/crypto error; MUST fail closed.
    Failed(String),
}

/// Returns `true` ONLY for genuine TPM / Platform Crypto Provider unavailability HRESULTs.
/// User cancel (`NTE_USER_CANCELLED`, `ERROR_CANCELLED`), access denied (`NTE_PERM`), and
/// arbitrary policy/crypto errors always return `false` (fail closed).
pub(crate) fn is_tpm_unavailable_hresult(code: u32) -> bool {
    matches!(
        code,
        0x8009_0011 // NTE_NOT_FOUND
            | 0x8009_0013 // NTE_BAD_PROVIDER
            | 0x8009_0017 // NTE_PROV_TYPE_NOT_DEF
            | 0x8009_001B // NTE_PROV_TYPE_NO_MATCH
            | 0x8009_0029 // NTE_NOT_SUPPORTED
            | 0x8009_0030 // NTE_DEVICE_NOT_READY
            | 0x8028_0006 // TPM_E_DEACTIVATED
            | 0x8028_0007 // TPM_E_DISABLED
            | 0x8028_400F // TBS_E_TPM_NOT_FOUND
    )
}

pub(crate) fn classify_tpm_seal_hresult(context: &str, code: u32) -> TpmSealError {
    let msg = format!("{context}: 0x{code:08X}");
    if is_tpm_unavailable_hresult(code) {
        TpmSealError::Unavailable(msg)
    } else {
        TpmSealError::Failed(msg)
    }
}

pub fn seal_hello_key(
    profile_dir: &Path,
    vault_salt: &[u8],
    derived_key: &[u8; 32],
    clear_on_lock: bool,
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
        Err(TpmSealError::Unavailable(_)) => (
            seal_hello_dpapi(profile_dir, vault_salt, &salt_hash, derived_key)?,
            HELLO_PROTECTION_DPAPI_FALLBACK.to_string(),
        ),
        Err(TpmSealError::Failed(err)) => return Err(err),
    };

    let record = VaultHelloRecord {
        version: HELLO_RECORD_VERSION,
        vault_salt_sha256: salt_hash_hex,
        sealed_key,
        created_at: now_millis(),
        clear_on_lock,
        protection: Some(protection),
    };
    let json_bytes = serde_json::to_vec_pretty(&record)
        .map_err(|e| format!("Failed to serialize vault.hello.json: {e}"))?;
    write_bytes_atomic(&hello_file_path(profile_dir), &json_bytes)
        .map_err(|e| format!("Failed to atomically persist vault.hello.json: {e}"))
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
    status.hello_available = cached.as_ref().map(|a| a.available);
    status.hello_enabled = Some(
        status.initialized
            && cached.as_ref().map(|a| a.available).unwrap_or(true)
            && is_hello_enrolled(profile_dir, vault_salt),
    );
    status
}

#[cfg(target_os = "windows")]
mod platform {
    use super::{
        map_credui_status_and_logon, should_fallback_to_interactive_logon, utf16_cstr_is_empty,
        verify_sid_pair_matches, zeroize_bytes, HelloAvailability, HelloVerificationOutcome,
        ZeroizedUtf16Buf, HELLO_TPM_ENVELOPE_PREFIX,
    };
    use base64::Engine as _;
    use std::ffi::c_void;
    use std::mem::size_of;
    use std::ptr;
    use windows::core::{s, w, HSTRING, PCWSTR, PWSTR};
    use windows::Security::Credentials::UI::{
        UserConsentVerificationResult, UserConsentVerifier, UserConsentVerifierAvailability,
    };
    use windows::Win32::Foundation::{
        CloseHandle, FreeLibrary, GetLastError, ERROR_INSUFFICIENT_BUFFER, HANDLE, HWND,
        RPC_E_CHANGED_MODE,
    };
    use windows::Win32::Security::Credentials::{
        CredUIPromptForWindowsCredentialsW, CredUnPackAuthenticationBufferW,
        CREDUIWIN_ENUMERATE_CURRENT_USER, CREDUI_INFOW, CRED_PACK_FLAGS,
        CRED_PACK_PROTECTED_CREDENTIALS,
    };
    use windows::Win32::Security::Cryptography::{
        NCryptDecrypt, NCryptDeleteKey, NCryptFreeObject, NCryptOpenKey, NCryptOpenStorageProvider,
        NCryptSetProperty, AT_KEYEXCHANGE, BCRYPT_OAEP_PADDING_INFO, BCRYPT_SHA256_ALGORITHM,
        MS_PLATFORM_CRYPTO_PROVIDER, NCRYPT_FLAGS, NCRYPT_HANDLE, NCRYPT_KEY_HANDLE,
        NCRYPT_PAD_OAEP_FLAG, NCRYPT_PROV_HANDLE, NCRYPT_UI_FORCE_HIGH_PROTECTION_FLAG,
        NCRYPT_UI_POLICY, NCRYPT_UI_POLICY_PROPERTY, NCRYPT_UI_PROTECT_KEY_FLAG,
        NCRYPT_WINDOW_HANDLE_PROPERTY,
    };
    use windows::Win32::Security::{
        EqualSid, GetLengthSid, GetTokenInformation, LogonUserW, TokenUser,
        LOGON32_LOGON_INTERACTIVE, LOGON32_LOGON_UNLOCK, LOGON32_PROVIDER_DEFAULT, TOKEN_QUERY,
        TOKEN_USER,
    };
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::System::LibraryLoader::{
        GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32,
    };
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    use windows::Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED};
    use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

    struct HandleGuard(HANDLE);

    impl Drop for HandleGuard {
        fn drop(&mut self) {
            if !self.0.is_invalid() && !self.0 .0.is_null() {
                // SAFETY: Closes a Win32 handle owned by this guard.
                let _ = unsafe { CloseHandle(self.0) };
                self.0 = HANDLE::default();
            }
        }
    }

    struct NCryptProvGuard(NCRYPT_PROV_HANDLE);

    impl Drop for NCryptProvGuard {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                // SAFETY: Frees CNG storage provider handle acquired via `NCryptOpenStorageProvider`.
                let _ = unsafe { NCryptFreeObject(NCRYPT_HANDLE(self.0 .0)) };
                self.0 = NCRYPT_PROV_HANDLE::default();
            }
        }
    }

    struct NCryptKeyGuard(NCRYPT_KEY_HANDLE);

    impl NCryptKeyGuard {
        fn disarm(mut self) -> NCRYPT_KEY_HANDLE {
            let h = self.0;
            self.0 = NCRYPT_KEY_HANDLE::default();
            h
        }
    }

    impl Drop for NCryptKeyGuard {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                // SAFETY: Frees CNG key handle acquired via `NCryptCreatePersistedKey` / `NCryptOpenKey`.
                let _ = unsafe { NCryptFreeObject(NCRYPT_HANDLE(self.0 .0)) };
                self.0 = NCRYPT_KEY_HANDLE::default();
            }
        }
    }

    fn to_wide_z(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub(super) const TPM_UI_POLICY_VERSION: u32 = 1;

    /// Preferred `NCRYPT_UI_POLICY.dwFlags` order: require high-protection user consent first,
    /// falling back only to standard `NCRYPT_UI_PROTECT_KEY_FLAG` if the TPM KSP rejects high
    /// protection. Never falls back to silent/unprotected key usage.
    pub(super) fn tpm_ui_policy_candidates() -> [u32; 2] {
        [
            NCRYPT_UI_PROTECT_KEY_FLAG | NCRYPT_UI_FORCE_HIGH_PROTECTION_FLAG,
            NCRYPT_UI_PROTECT_KEY_FLAG,
        ]
    }

    pub(super) fn tpm_finalize_key_flags() -> NCRYPT_FLAGS {
        NCRYPT_FLAGS(0)
    }

    pub(super) fn tpm_open_key_flags() -> NCRYPT_FLAGS {
        NCRYPT_FLAGS(0)
    }

    pub(super) fn tpm_decrypt_flags() -> NCRYPT_FLAGS {
        NCRYPT_PAD_OAEP_FLAG
    }

    fn bind_tpm_window_handle(key: NCRYPT_KEY_HANDLE) {
        // SAFETY: Queries current foreground HWND for parenting the OS CNG user-presence prompt.
        let hwnd = unsafe { GetForegroundWindow() };
        if !hwnd.0.is_null() {
            let hwnd_bytes = (hwnd.0 as usize).to_ne_bytes();
            // SAFETY: `key` is a live CNG key handle and `hwnd_bytes` stores a valid `HWND` value.
            let _ = unsafe {
                NCryptSetProperty(
                    NCRYPT_HANDLE(key.0),
                    NCRYPT_WINDOW_HANDLE_PROPERTY,
                    &hwnd_bytes,
                    NCRYPT_FLAGS(0),
                )
            };
        }
    }

    fn bind_tpm_ui_policy(key: NCRYPT_KEY_HANDLE) -> Result<(), String> {
        let title_w = to_wide_z("Aether Password Vault");
        let friendly_w = to_wide_z("Aether Browser Vault Key");
        let desc_w = to_wide_z(super::localized_hello_prompt_message());
        let mut last_err = String::new();

        for dw_flags in tpm_ui_policy_candidates() {
            let policy = NCRYPT_UI_POLICY {
                dwVersion: TPM_UI_POLICY_VERSION,
                dwFlags: dw_flags,
                pszCreationTitle: PCWSTR(title_w.as_ptr()),
                pszFriendlyName: PCWSTR(friendly_w.as_ptr()),
                pszDescription: PCWSTR(desc_w.as_ptr()),
            };
            // SAFETY: `policy` is a `#[repr(C)]` `NCRYPT_UI_POLICY` struct whose UTF-16 string
            // pointers remain valid for the duration of the synchronous `NCryptSetProperty` call.
            let policy_bytes = unsafe {
                std::slice::from_raw_parts(
                    (&policy as *const NCRYPT_UI_POLICY).cast::<u8>(),
                    size_of::<NCRYPT_UI_POLICY>(),
                )
            };
            // SAFETY: Sets `NCRYPT_UI_POLICY_PROPERTY` on the unfinalized TPM CNG key so every
            // private-key decrypt enforces OS user-presence verification (no silent bypass).
            match unsafe {
                NCryptSetProperty(
                    NCRYPT_HANDLE(key.0),
                    NCRYPT_UI_POLICY_PROPERTY,
                    policy_bytes,
                    NCRYPT_FLAGS(0),
                )
            } {
                Ok(()) => return Ok(()),
                Err(e) => last_err = format!("{e}"),
            }
        }
        Err(format!(
            "Failed binding TPM-CNG user-presence UI policy: {last_err}"
        ))
    }

    pub(super) fn try_seal_tpm_cng(
        key_name: &str,
        payload: &[u8],
    ) -> Result<String, super::TpmSealError> {
        // Unit tests run non-interactively; avoid popping a modal Windows CNG protection dialog
        // during `cargo test` while exercising `seal_hello_key` roundtrip via DPAPI fallback.
        #[cfg(test)]
        {
            let _ = (
                key_name,
                payload,
                bind_tpm_window_handle,
                bind_tpm_ui_policy,
            );
            Err(super::TpmSealError::Unavailable(
                "Interactive TPM-CNG UI policy prompt skipped in unit tests".to_string(),
            ))
        }

        #[cfg(not(test))]
        {
            use windows::Win32::Security::Cryptography::{
                NCryptCreatePersistedKey, NCryptEncrypt, NCryptFinalizeKey, BCRYPT_RSA_ALGORITHM,
                NCRYPT_LENGTH_PROPERTY, NCRYPT_OVERWRITE_KEY_FLAG,
            };

            let classify_hresult = |context: &str, e: windows::core::Error| {
                super::classify_tpm_seal_hresult(context, e.code().0 as u32)
            };

            let mut prov = NCRYPT_PROV_HANDLE::default();
            // SAFETY: Opens the Windows Platform Crypto Provider (TPM KSP).
            unsafe { NCryptOpenStorageProvider(&mut prov, MS_PLATFORM_CRYPTO_PROVIDER, 0) }
                .map_err(|e| classify_hresult("TPM KSP unavailable", e))?;
            let prov_guard = NCryptProvGuard(prov);

            let key_name_w = to_wide_z(key_name);
            let mut key = NCRYPT_KEY_HANDLE::default();
            // SAFETY: Creates a persisted non-exportable RSA key in the user's TPM KSP.
            unsafe {
                NCryptCreatePersistedKey(
                    prov_guard.0,
                    &mut key,
                    BCRYPT_RSA_ALGORITHM,
                    PCWSTR(key_name_w.as_ptr()),
                    AT_KEYEXCHANGE,
                    NCRYPT_OVERWRITE_KEY_FLAG,
                )
            }
            .map_err(|e| classify_hresult("Failed creating TPM-CNG key", e))?;
            let key_guard = NCryptKeyGuard(key);

            let key_bits: [u8; 4] = 2048u32.to_ne_bytes();
            // SAFETY: Sets RSA-2048 bit length property on the pending CNG key handle.
            unsafe {
                NCryptSetProperty(
                    NCRYPT_HANDLE(key_guard.0 .0),
                    NCRYPT_LENGTH_PROPERTY,
                    &key_bits,
                    NCRYPT_FLAGS(0),
                )
            }
            .map_err(|e| {
                super::TpmSealError::Failed(format!("Failed setting TPM-CNG RSA-2048 length: {e}"))
            })?;

            bind_tpm_window_handle(key_guard.0);
            bind_tpm_ui_policy(key_guard.0).map_err(super::TpmSealError::Failed)?;

            // SAFETY: Finalizes the hardware-backed RSA key with interactive OS user-presence
            // protection enforced by `NCRYPT_UI_POLICY` (no `NCRYPT_SILENT_FLAG` bypass).
            unsafe { NCryptFinalizeKey(key_guard.0, tpm_finalize_key_flags()) }.map_err(|e| {
                super::TpmSealError::Failed(format!("Failed finalizing TPM-CNG key: {e}"))
            })?;

            let padding = BCRYPT_OAEP_PADDING_INFO {
                pszAlgId: BCRYPT_SHA256_ALGORITHM,
                pbLabel: ptr::null_mut(),
                cbLabel: 0,
            };
            let pad_ptr = (&padding as *const BCRYPT_OAEP_PADDING_INFO).cast::<c_void>();
            let mut out_len: u32 = 0;

            // SAFETY: Sizing query for RSA-OAEP SHA-256 public-key encryption on `key_guard`.
            unsafe {
                NCryptEncrypt(
                    key_guard.0,
                    Some(payload),
                    Some(pad_ptr),
                    None,
                    &mut out_len,
                    NCRYPT_PAD_OAEP_FLAG,
                )
            }
            .map_err(|e| super::TpmSealError::Failed(format!("TPM-CNG OAEP sizing failed: {e}")))?;

            let mut cipher = vec![0u8; out_len as usize];
            // SAFETY: `cipher` is sized to `out_len` bytes as returned by `NCryptEncrypt`.
            unsafe {
                NCryptEncrypt(
                    key_guard.0,
                    Some(payload),
                    Some(pad_ptr),
                    Some(&mut cipher),
                    &mut out_len,
                    NCRYPT_PAD_OAEP_FLAG,
                )
            }
            .map_err(|e| {
                super::TpmSealError::Failed(format!("TPM-CNG OAEP encryption failed: {e}"))
            })?;
            cipher.truncate(out_len as usize);

            let encoded = base64::engine::general_purpose::STANDARD.encode(&cipher);
            Ok(format!("{HELLO_TPM_ENVELOPE_PREFIX}{encoded}"))
        }
    }

    pub(super) fn try_unseal_tpm_cng(key_name: &str, sealed: &str) -> Result<Vec<u8>, String> {
        let b64 = sealed
            .strip_prefix(HELLO_TPM_ENVELOPE_PREFIX)
            .ok_or_else(|| "Unrecognized TPM-CNG sealed envelope prefix".to_string())?;
        let cipher = base64::engine::general_purpose::STANDARD
            .decode(b64)
            .map_err(|e| format!("Invalid base64 in TPM-CNG sealed key: {e}"))?;

        let mut prov = NCRYPT_PROV_HANDLE::default();
        // SAFETY: Opens the Windows Platform Crypto Provider (TPM KSP).
        unsafe { NCryptOpenStorageProvider(&mut prov, MS_PLATFORM_CRYPTO_PROVIDER, 0) }
            .map_err(|e| format!("TPM KSP unavailable for unseal: {e}"))?;
        let prov_guard = NCryptProvGuard(prov);

        let key_name_w = to_wide_z(key_name);
        let mut key = NCRYPT_KEY_HANDLE::default();
        // SAFETY: Opens the persisted TPM key without `NCRYPT_SILENT_FLAG` so OS user-presence
        // UI protection bound via `NCRYPT_UI_POLICY` is enforced on private-key decryption.
        unsafe {
            NCryptOpenKey(
                prov_guard.0,
                &mut key,
                PCWSTR(key_name_w.as_ptr()),
                AT_KEYEXCHANGE,
                tpm_open_key_flags(),
            )
        }
        .map_err(|e| format!("Failed opening TPM-CNG key: {e}"))?;
        let key_guard = NCryptKeyGuard(key);

        bind_tpm_window_handle(key_guard.0);

        let padding = BCRYPT_OAEP_PADDING_INFO {
            pszAlgId: BCRYPT_SHA256_ALGORITHM,
            pbLabel: ptr::null_mut(),
            cbLabel: 0,
        };
        let pad_ptr = (&padding as *const BCRYPT_OAEP_PADDING_INFO).cast::<c_void>();
        let mut out_len: u32 = 0;

        // SAFETY: Sizing query for RSA-OAEP SHA-256 decryption without `NCRYPT_SILENT_FLAG`.
        unsafe {
            NCryptDecrypt(
                key_guard.0,
                Some(&cipher),
                Some(pad_ptr),
                None,
                &mut out_len,
                tpm_decrypt_flags(),
            )
        }
        .map_err(|e| format!("TPM-CNG OAEP decrypt sizing failed: {e}"))?;

        let mut plain = vec![0u8; out_len as usize];
        // SAFETY: `plain` is sized to `out_len` bytes as returned by `NCryptDecrypt`;
        // omitting `NCRYPT_SILENT_FLAG` enforces OS user-presence verification on decrypt.
        if let Err(e) = unsafe {
            NCryptDecrypt(
                key_guard.0,
                Some(&cipher),
                Some(pad_ptr),
                Some(&mut plain),
                &mut out_len,
                tpm_decrypt_flags(),
            )
        } {
            zeroize_bytes(&mut plain);
            return Err(format!("TPM-CNG OAEP decryption failed: {e}"));
        }
        plain.truncate(out_len as usize);
        Ok(plain)
    }

    pub(super) fn delete_tpm_cng_key(key_name: &str) {
        let mut prov = NCRYPT_PROV_HANDLE::default();
        // SAFETY: Opens the Windows Platform Crypto Provider (TPM KSP) to locate the persisted key.
        if unsafe { NCryptOpenStorageProvider(&mut prov, MS_PLATFORM_CRYPTO_PROVIDER, 0) }.is_err()
        {
            return;
        }
        let prov_guard = NCryptProvGuard(prov);
        let key_name_w = to_wide_z(key_name);
        let mut key = NCRYPT_KEY_HANDLE::default();
        // SAFETY: Opens the persisted TPM key by null-terminated UTF-16 name prior to deletion.
        if unsafe {
            NCryptOpenKey(
                prov_guard.0,
                &mut key,
                PCWSTR(key_name_w.as_ptr()),
                AT_KEYEXCHANGE,
                NCRYPT_FLAGS(0),
            )
        }
        .is_ok()
        {
            let guard = NCryptKeyGuard(key);
            // SAFETY: On success `NCryptDeleteKey` frees the handle; disarm guard so we don't double-free.
            if unsafe { NCryptDeleteKey(guard.0, 0) }.is_ok() {
                let _ = guard.disarm();
            }
        }
    }

    pub(super) fn read_token_user_sid_bytes(token: HANDLE) -> Option<Vec<u8>> {
        let mut needed_len: u32 = 0;
        // SAFETY: Queries required buffer size for `TOKEN_USER`.
        let size_res = unsafe { GetTokenInformation(token, TokenUser, None, 0, &mut needed_len) };
        if let Err(err) = size_res {
            if err.code() != ERROR_INSUFFICIENT_BUFFER.into() {
                return None;
            }
        }
        if needed_len < size_of::<TOKEN_USER>() as u32 || needed_len > 16 * 1024 {
            return None;
        }

        let word_len = (needed_len as usize).div_ceil(size_of::<usize>());
        let mut aligned_buf = vec![0usize; word_len];
        let mut returned_len: u32 = 0;
        // SAFETY: `aligned_buf` is pointer-aligned and holds at least `needed_len` bytes.
        unsafe {
            GetTokenInformation(
                token,
                TokenUser,
                Some(aligned_buf.as_mut_ptr().cast::<c_void>()),
                needed_len,
                &mut returned_len,
            )
        }
        .ok()?;

        if (returned_len as usize) < size_of::<TOKEN_USER>() {
            return None;
        }
        // SAFETY: `GetTokenInformation(TokenUser)` populated a valid `TOKEN_USER` in `aligned_buf`.
        let token_user = unsafe { &*(aligned_buf.as_ptr().cast::<TOKEN_USER>()) };
        let psid = token_user.User.Sid;
        if psid.is_invalid() || psid.0.is_null() {
            return None;
        }
        // SAFETY: `psid` points inside `aligned_buf` populated by `GetTokenInformation`.
        let sid_len = unsafe { GetLengthSid(psid) } as usize;
        if sid_len == 0 || sid_len > returned_len as usize {
            return None;
        }
        // SAFETY: `psid.0` is valid for `sid_len` bytes inside `aligned_buf`.
        let sid_slice = unsafe { std::slice::from_raw_parts(psid.0.cast::<u8>(), sid_len) };
        Some(sid_slice.to_vec())
    }

    pub(super) fn verify_logon_token_matches_current_user(logon_token: HANDLE) -> bool {
        let mut current_token = HANDLE::default();
        // SAFETY: Opens a query-only handle to the current process's access token.
        if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut current_token) }
            .is_err()
        {
            return false;
        }
        let _cur_guard = HandleGuard(current_token);

        let logon_sid = read_token_user_sid_bytes(logon_token);
        let current_sid = read_token_user_sid_bytes(current_token);
        if !verify_sid_pair_matches(logon_sid.as_deref(), current_sid.as_deref()) {
            return false;
        }

        let (Some(mut s1), Some(mut s2)) = (logon_sid, current_sid) else {
            return false;
        };
        let psid1 = windows::Win32::Security::PSID(s1.as_mut_ptr().cast::<c_void>());
        let psid2 = windows::Win32::Security::PSID(s2.as_mut_ptr().cast::<c_void>());
        // SAFETY: Both SID buffers are valid `TOKEN_USER` SIDs extracted via `GetTokenInformation`.
        unsafe { EqualSid(psid1, psid2) }.is_ok()
    }

    struct AuthBufferGuard {
        ptr: *mut c_void,
        size: u32,
    }

    impl Drop for AuthBufferGuard {
        fn drop(&mut self) {
            if !self.ptr.is_null() {
                if self.size > 0 {
                    // SAFETY: `CredUIPromptForWindowsCredentialsW` allocated `size` bytes via CoTaskMemAlloc.
                    let slice = unsafe {
                        std::slice::from_raw_parts_mut(self.ptr.cast::<u8>(), self.size as usize)
                    };
                    zeroize_bytes(slice);
                }
                // SAFETY: Matches `CoTaskMemAlloc` allocation from CredUI.
                unsafe { CoTaskMemFree(Some(self.ptr)) };
                self.ptr = ptr::null_mut();
                self.size = 0;
            }
        }
    }

    struct WinRtInitGuard {
        should_uninit: bool,
    }

    impl WinRtInitGuard {
        fn enter() -> Self {
            // SAFETY: Initializes WinRT MTA on the current worker thread if not already initialized.
            let should_uninit = match unsafe { RoInitialize(RO_INIT_MULTITHREADED) } {
                Ok(()) => true,
                Err(err) if err.code() == RPC_E_CHANGED_MODE => false,
                Err(_) => false,
            };
            Self { should_uninit }
        }
    }

    impl Drop for WinRtInitGuard {
        fn drop(&mut self) {
            if self.should_uninit {
                // SAFETY: Matches a successful `RoInitialize` call on this thread.
                unsafe { RoUninitialize() };
            }
        }
    }

    fn probe_credui_available() -> bool {
        // SAFETY: Loads system `credui.dll` from System32 only and checks for the credential prompt API.
        unsafe {
            let Ok(module) = LoadLibraryExW(w!("credui.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32)
            else {
                return false;
            };
            let has_proc =
                GetProcAddress(module, s!("CredUIPromptForWindowsCredentialsW")).is_some();
            let _ = FreeLibrary(module);
            has_proc
        }
    }

    pub(super) fn check_os_availability() -> HelloAvailability {
        let _winrt = WinRtInitGuard::enter();
        match UserConsentVerifier::CheckAvailabilityAsync().and_then(|op| op.get()) {
            Ok(UserConsentVerifierAvailability::Available)
            | Ok(UserConsentVerifierAvailability::DeviceBusy) => HelloAvailability {
                available: true,
                biometric_type: "windows-hello",
                unavailable_reason: None,
            },
            Ok(UserConsentVerifierAvailability::DeviceNotPresent)
            | Ok(UserConsentVerifierAvailability::NotConfiguredForUser)
            | Ok(UserConsentVerifierAvailability::DisabledByPolicy)
            | Ok(_) => HelloAvailability {
                available: false,
                biometric_type: "none",
                unavailable_reason: Some("not-configured"),
            },
            Err(_) => {
                if probe_credui_available() {
                    HelloAvailability {
                        available: true,
                        biometric_type: "pin-or-credential",
                        unavailable_reason: None,
                    }
                } else {
                    HelloAvailability {
                        available: false,
                        biometric_type: "none",
                        unavailable_reason: Some("not-configured"),
                    }
                }
            }
        }
    }

    fn try_unpack_auth_buffer_with_flags(
        flags: CRED_PACK_FLAGS,
        auth_buf: *const c_void,
        auth_size: u32,
    ) -> Option<(ZeroizedUtf16Buf, ZeroizedUtf16Buf, ZeroizedUtf16Buf)> {
        let mut user_len: u32 = 0;
        let mut domain_len: u32 = 0;
        let mut pass_len: u32 = 0;

        // SAFETY: Sizing query passes `None` output buffers to learn required UTF-16 capacities.
        let size_res = unsafe {
            CredUnPackAuthenticationBufferW(
                flags,
                auth_buf,
                auth_size,
                None,
                &mut user_len,
                None,
                Some(&mut domain_len),
                None,
                &mut pass_len,
            )
        };
        if let Err(err) = size_res {
            if err.code() != ERROR_INSUFFICIENT_BUFFER.into() {
                return None;
            }
        }
        if user_len == 0 || user_len > 4096 || domain_len > 4096 || pass_len > 4096 {
            return None;
        }

        let mut user_buf = ZeroizedUtf16Buf::new_zeroed(user_len as usize);
        let mut domain_buf = ZeroizedUtf16Buf::new_zeroed(domain_len as usize);
        let mut pass_buf = ZeroizedUtf16Buf::new_zeroed(pass_len.max(1) as usize);

        let domain_ptr = if domain_len > 0 {
            Some(PWSTR(domain_buf.0.as_mut_ptr()))
        } else {
            None
        };
        // SAFETY: Output buffers are allocated to the exact UTF-16 character counts reported above
        // and are wrapped in `ZeroizedUtf16Buf` so they are volatile-zeroized on every exit path.
        let unpack_res = unsafe {
            CredUnPackAuthenticationBufferW(
                flags,
                auth_buf,
                auth_size,
                Some(PWSTR(user_buf.0.as_mut_ptr())),
                &mut user_len,
                domain_ptr,
                Some(&mut domain_len),
                Some(PWSTR(pass_buf.0.as_mut_ptr())),
                &mut pass_len,
            )
        };
        if unpack_res.is_err() {
            return None;
        }
        if user_buf.0.last().copied() != Some(0) {
            user_buf.0.push(0);
        }
        if !domain_buf.0.is_empty() && domain_buf.0.last().copied() != Some(0) {
            domain_buf.0.push(0);
        }
        if pass_buf.0.last().copied() != Some(0) {
            pass_buf.0.push(0);
        }
        if utf16_cstr_is_empty(&user_buf.0) {
            return None;
        }
        Some((user_buf, domain_buf, pass_buf))
    }

    fn verify_unpacked_windows_logon(
        user_buf: &ZeroizedUtf16Buf,
        domain_buf: &ZeroizedUtf16Buf,
        pass_buf: &ZeroizedUtf16Buf,
    ) -> bool {
        let user_ptr = PCWSTR(user_buf.0.as_ptr());
        let domain_ptr = if utf16_cstr_is_empty(&domain_buf.0) {
            PCWSTR::null()
        } else {
            PCWSTR(domain_buf.0.as_ptr())
        };
        let pass_ptr = PCWSTR(pass_buf.0.as_ptr());

        let mut token = HANDLE::default();
        // SAFETY: All UTF-16 credential strings are null-terminated and stay pinned for the call.
        let mut res = unsafe {
            LogonUserW(
                user_ptr,
                domain_ptr,
                pass_ptr,
                LOGON32_LOGON_UNLOCK,
                LOGON32_PROVIDER_DEFAULT,
                &mut token,
            )
        };
        if res.is_err() {
            // SAFETY: Reads thread-local Win32 last-error code from the failed `LogonUserW` call.
            let win32_err = unsafe { GetLastError().0 };
            if should_fallback_to_interactive_logon(win32_err) {
                // SAFETY: Retry with interactive logon only when unlock logon type/privilege is denied.
                res = unsafe {
                    LogonUserW(
                        user_ptr,
                        domain_ptr,
                        pass_ptr,
                        LOGON32_LOGON_INTERACTIVE,
                        LOGON32_PROVIDER_DEFAULT,
                        &mut token,
                    )
                };
            }
        }
        let _token_guard = HandleGuard(token);
        if res.is_err() || token.is_invalid() || token.0.is_null() {
            return false;
        }
        verify_logon_token_matches_current_user(token)
    }

    fn prompt_credui(message: &str) -> HelloVerificationOutcome {
        let caption_utf16 = ZeroizedUtf16Buf("Aether Browser\0".encode_utf16().collect());
        let msg_utf16 =
            ZeroizedUtf16Buf(message.encode_utf16().chain(std::iter::once(0)).collect());
        // SAFETY: Queries foreground HWND on Windows; safe fallback to null HWND if none.
        let hwnd: HWND = unsafe { GetForegroundWindow() };

        let ui_info = CREDUI_INFOW {
            cbSize: size_of::<CREDUI_INFOW>() as u32,
            hwndParent: hwnd,
            pszMessageText: PCWSTR(msg_utf16.0.as_ptr()),
            pszCaptionText: PCWSTR(caption_utf16.0.as_ptr()),
            hbmBanner: Default::default(),
        };

        let mut auth_package: u32 = 0;
        let mut out_auth_buf: *mut c_void = ptr::null_mut();
        let mut out_auth_size: u32 = 0;

        // SAFETY: `ui_info` holds valid null-terminated UTF-16 buffers for the duration of the modal prompt.
        let status = unsafe {
            CredUIPromptForWindowsCredentialsW(
                Some(&ui_info),
                0,
                &mut auth_package,
                None,
                0,
                &mut out_auth_buf,
                &mut out_auth_size,
                None,
                CREDUIWIN_ENUMERATE_CURRENT_USER,
            )
        };

        let _auth_guard = AuthBufferGuard {
            ptr: out_auth_buf,
            size: out_auth_size,
        };
        drop(caption_utf16);
        drop(msg_utf16);

        if status != 0 {
            return map_credui_status_and_logon(status, false, false);
        }
        if out_auth_buf.is_null() || out_auth_size == 0 {
            return HelloVerificationOutcome::AuthError;
        }

        // Unpack standard or protected CredUI auth buffers; CNG/NGC PIN buffers cannot be
        // unpacked into plaintext passwords and cleanly fail closed with `AuthError`.
        let unpacked = try_unpack_auth_buffer_with_flags(
            CRED_PACK_FLAGS(0),
            out_auth_buf.cast_const(),
            out_auth_size,
        )
        .or_else(|| {
            try_unpack_auth_buffer_with_flags(
                CRED_PACK_PROTECTED_CREDENTIALS,
                out_auth_buf.cast_const(),
                out_auth_size,
            )
        });

        let Some((user_buf, domain_buf, pass_buf)) = unpacked else {
            return map_credui_status_and_logon(status, false, false);
        };

        let logon_ok = verify_unpacked_windows_logon(&user_buf, &domain_buf, &pass_buf);
        drop(pass_buf);
        drop(domain_buf);
        drop(user_buf);
        map_credui_status_and_logon(status, true, logon_ok)
    }

    pub(super) fn request_os_verification(message: &str) -> HelloVerificationOutcome {
        let _winrt = WinRtInitGuard::enter();
        match UserConsentVerifier::CheckAvailabilityAsync().and_then(|op| op.get()) {
            Ok(UserConsentVerifierAvailability::Available) => {
                let hmsg = HSTRING::from(message);
                match UserConsentVerifier::RequestVerificationAsync(&hmsg).and_then(|op| op.get()) {
                    Ok(UserConsentVerificationResult::Verified) => {
                        HelloVerificationOutcome::Verified
                    }
                    Ok(UserConsentVerificationResult::Canceled) => {
                        HelloVerificationOutcome::Canceled
                    }
                    Ok(UserConsentVerificationResult::RetriesExhausted)
                    | Ok(UserConsentVerificationResult::DeviceBusy) => {
                        HelloVerificationOutcome::AuthError
                    }
                    Ok(_) => HelloVerificationOutcome::Unavailable,
                    Err(_) => HelloVerificationOutcome::AuthError,
                }
            }
            Ok(UserConsentVerifierAvailability::DeviceBusy) => HelloVerificationOutcome::AuthError,
            Ok(_) => HelloVerificationOutcome::Unavailable,
            Err(_) => prompt_credui(message),
        }
    }
}

#[cfg(not(target_os = "windows"))]
mod platform {
    use super::{HelloAvailability, HelloVerificationOutcome};

    pub(super) fn try_seal_tpm_cng(
        _key_name: &str,
        _payload: &[u8],
    ) -> Result<String, super::TpmSealError> {
        Err(super::TpmSealError::Unavailable(
            "TPM-CNG is only supported on Windows".to_string(),
        ))
    }

    pub(super) fn try_unseal_tpm_cng(_key_name: &str, _sealed: &str) -> Result<Vec<u8>, String> {
        Err("TPM-CNG is only supported on Windows".to_string())
    }

    pub(super) fn delete_tpm_cng_key(_key_name: &str) {}

    pub(super) fn check_os_availability() -> HelloAvailability {
        HelloAvailability {
            available: false,
            biometric_type: "none",
            unavailable_reason: Some("unsupported-os"),
        }
    }

    pub(super) fn request_os_verification(_message: &str) -> HelloVerificationOutcome {
        HelloVerificationOutcome::Unavailable
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "aether-vault-hello-test-{}-{}",
            name,
            Uuid::new_v4()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn seal_unseal_roundtrip_binds_salt_and_profile_dir_and_wipe_deletes() {
        let dir_a = temp_dir("profile-a");
        let dir_b = temp_dir("profile-b");
        let salt_a = [0x11u8; 32];
        let salt_b = [0x22u8; 32];
        let derived_key = [0x42u8; 32];

        // Entropy must vary with both salt and profile directory
        assert_ne!(
            compute_dpapi_entropy(&salt_a, &dir_a),
            compute_dpapi_entropy(&salt_b, &dir_a)
        );
        assert_ne!(
            compute_dpapi_entropy(&salt_a, &dir_a),
            compute_dpapi_entropy(&salt_a, &dir_b)
        );

        seal_hello_key(&dir_a, &salt_a, &derived_key, true).unwrap();
        assert!(hello_file_path(&dir_a).exists());
        assert!(is_hello_enrolled(&dir_a, Some(&salt_a)));
        assert!(!is_hello_enrolled(&dir_a, Some(&salt_b)));
        assert!(should_clear_on_lock(&dir_a));

        // Unsealing with matching profile & salt succeeds
        let unsealed = unseal_hello_key(&dir_a, &salt_a).unwrap();
        assert_eq!(unsealed.0, derived_key);

        // Unsealing with wrong salt fails
        assert!(unseal_hello_key(&dir_a, &salt_b).is_err());

        // Cross-profile replay fails (copied vault.hello.json to dir_b)
        fs::copy(hello_file_path(&dir_a), hello_file_path(&dir_b)).unwrap();
        assert!(unseal_hello_key(&dir_b, &salt_a).is_err());

        // Tampered sealed payload fails cleanly
        let mut rec = read_hello_record(&dir_a).unwrap();
        rec.sealed_key = "dpapi:v1:invalid-tampered".to_string();
        fs::write(hello_file_path(&dir_a), serde_json::to_vec(&rec).unwrap()).unwrap();
        assert!(unseal_hello_key(&dir_a, &salt_a).is_err());

        // wipe_vault_hello_state overwrites and deletes file
        wipe_vault_hello_state(&dir_a);
        assert!(!hello_file_path(&dir_a).exists());
        assert!(!is_hello_enrolled(&dir_a, Some(&salt_a)));

        let _ = fs::remove_dir_all(&dir_a);
        let _ = fs::remove_dir_all(&dir_b);
    }

    #[test]
    fn build_hello_status_reports_reasons_and_enrollment() {
        let dir = temp_dir("status");
        let salt = [0x33u8; 32];
        let key = [0x55u8; 32];

        let unavail = HelloAvailability {
            available: false,
            biometric_type: "none",
            unavailable_reason: Some("not-configured"),
        };
        let st_unavail = build_hello_status(&dir, true, true, Some(&salt), false, &unavail);
        assert!(!st_unavail.available);
        assert!(!st_unavail.enabled);
        assert_eq!(
            st_unavail.unavailable_reason.as_deref(),
            Some("not-configured")
        );

        let avail = HelloAvailability {
            available: true,
            biometric_type: "windows-hello",
            unavailable_reason: None,
        };
        let st_uninit = build_hello_status(&dir, false, false, None, false, &avail);
        assert!(st_uninit.available);
        assert_eq!(
            st_uninit.unavailable_reason.as_deref(),
            Some("vault-uninitialized")
        );

        let st_v1 = build_hello_status(&dir, true, false, Some(&salt), false, &avail);
        assert_eq!(
            st_v1.unavailable_reason.as_deref(),
            Some("vault-v1-migration-required")
        );

        seal_hello_key(&dir, &salt, &key, false).unwrap();
        let st_locked = build_hello_status(&dir, true, true, Some(&salt), true, &avail);
        assert!(st_locked.enabled);
        assert_eq!(st_locked.unavailable_reason.as_deref(), Some("locked-out"));

        let st_ready = build_hello_status(&dir, true, true, Some(&salt), false, &avail);
        assert!(st_ready.available);
        assert!(st_ready.enabled);
        assert!(st_ready.unavailable_reason.is_none());
        assert_eq!(st_ready.clear_on_lock, Some(false));

        wipe_vault_hello_state(&dir);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn hello_record_v1_v2_parsing_hardware_backed_check_and_sid_helpers() {
        let dir = temp_dir("v1-v2-records");
        let salt = [0x77u8; 32];
        let key = [0x88u8; 32];
        let salt_hash = sha256_bytes(&salt);
        let salt_hex = hex_encode(&salt_hash);

        // 1. Legacy v1 record (no `protection` field) parses, is NOT hardware-backed, and unseals cleanly
        let v1_sealed = seal_hello_dpapi(&dir, &salt, &salt_hash, &key).unwrap();
        let v1_json = serde_json::json!({
            "version": 1,
            "vaultSaltSha256": salt_hex,
            "sealedKey": v1_sealed,
            "createdAt": 123456u64,
            "clearOnLock": true
        })
        .to_string();
        let parsed_v1 = parse_hello_record(&v1_json).expect("v1 record should parse");
        assert_eq!(parsed_v1.version, 1);
        assert_eq!(parsed_v1.protection, None);
        fs::write(hello_file_path(&dir), v1_json.as_bytes()).unwrap();
        assert!(!is_hello_hardware_backed(&dir));
        assert!(is_hello_enrolled(&dir, Some(&salt)));
        assert_eq!(unseal_hello_key(&dir, &salt).unwrap().0, key);

        // 2. v2 dpapi-fallback record parses and is NOT hardware-backed
        let v2_dpapi_json = serde_json::json!({
            "version": 2,
            "vaultSaltSha256": salt_hex,
            "sealedKey": v1_sealed,
            "createdAt": 123457u64,
            "clearOnLock": false,
            "protection": "dpapi-fallback"
        })
        .to_string();
        let parsed_v2_dpapi =
            parse_hello_record(&v2_dpapi_json).expect("v2 dpapi-fallback record should parse");
        assert_eq!(parsed_v2_dpapi.version, 2);
        assert_eq!(
            parsed_v2_dpapi.protection.as_deref(),
            Some(HELLO_PROTECTION_DPAPI_FALLBACK)
        );
        fs::write(hello_file_path(&dir), v2_dpapi_json.as_bytes()).unwrap();
        assert!(!is_hello_hardware_backed(&dir));
        assert_eq!(unseal_hello_key(&dir, &salt).unwrap().0, key);

        // 3. v2 tpm-cng record parses and IS hardware-backed (pure record check; does NOT touch TPM UI)
        let v2_tpm_json = serde_json::json!({
            "version": 2,
            "vaultSaltSha256": salt_hex,
            "sealedKey": "tpm-cng:v2:AAAA",
            "createdAt": 123458u64,
            "clearOnLock": false,
            "protection": "tpm-cng"
        })
        .to_string();
        let parsed_v2_tpm =
            parse_hello_record(&v2_tpm_json).expect("v2 tpm-cng record should parse");
        assert_eq!(
            parsed_v2_tpm.protection.as_deref(),
            Some(HELLO_PROTECTION_TPM_CNG)
        );
        fs::write(hello_file_path(&dir), v2_tpm_json.as_bytes()).unwrap();
        assert!(is_hello_hardware_backed(&dir));
        // Corrupted tpm-cng ciphertext MUST fail closed without falling back to DPAPI
        assert!(unseal_hello_key(&dir, &salt).is_err());

        // 4. Invalid versions / missing or unknown protection values fail parsing
        assert!(parse_hello_record(
            r#"{"version":0,"vaultSaltSha256":"aa","sealedKey":"x","createdAt":1}"#
        )
        .is_none());
        assert!(parse_hello_record(r#"{"version":3,"vaultSaltSha256":"aa","sealedKey":"x","createdAt":1,"protection":"tpm-cng"}"#).is_none());
        assert!(parse_hello_record(
            r#"{"version":2,"vaultSaltSha256":"aa","sealedKey":"x","createdAt":1}"#
        )
        .is_none());
        assert!(parse_hello_record(r#"{"version":2,"vaultSaltSha256":"aa","sealedKey":"x","createdAt":1,"protection":"unknown"}"#).is_none());

        // 5. SID comparison helpers reject empty, missing, or mismatched SIDs
        let sid_a = [1u8, 2, 0, 0, 0, 0, 0, 5, 21, 0, 0, 0, 1, 2, 3, 4];
        let sid_b = [1u8, 2, 0, 0, 0, 0, 0, 5, 21, 0, 0, 0, 9, 9, 9, 9];
        assert!(sid_bytes_equal(&sid_a, &sid_a));
        assert!(!sid_bytes_equal(&sid_a, &sid_b));
        assert!(!sid_bytes_equal(&[], &[]));
        assert!(verify_sid_pair_matches(Some(&sid_a), Some(&sid_a)));
        assert!(!verify_sid_pair_matches(Some(&sid_a), Some(&sid_b)));
        assert!(!verify_sid_pair_matches(Some(&sid_a), None));
        assert!(!verify_sid_pair_matches(None, Some(&sid_a)));

        #[cfg(target_os = "windows")]
        {
            use windows::Win32::Foundation::HANDLE;
            use windows::Win32::Security::TOKEN_QUERY;
            use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
            let mut cur_tok = HANDLE::default();
            // SAFETY: Opens a query-only token handle for the current test process.
            unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut cur_tok) }.unwrap();
            let _guard = platform::read_token_user_sid_bytes(cur_tok).expect("current user SID");
            assert!(platform::verify_logon_token_matches_current_user(cur_tok));
            // SAFETY: Closes the token handle opened above.
            let _ = unsafe { windows::Win32::Foundation::CloseHandle(cur_tok) };
        }

        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn tpm_cng_policy_enforces_user_presence_without_silent_bypass() {
        use windows::Win32::Security::Cryptography::{
            NCRYPT_PAD_OAEP_FLAG, NCRYPT_SILENT_FLAG, NCRYPT_UI_FORCE_HIGH_PROTECTION_FLAG,
            NCRYPT_UI_PROTECT_KEY_FLAG,
        };

        let candidates = platform::tpm_ui_policy_candidates();
        assert_eq!(
            candidates[0],
            NCRYPT_UI_PROTECT_KEY_FLAG | NCRYPT_UI_FORCE_HIGH_PROTECTION_FLAG
        );
        assert_eq!(candidates[1], NCRYPT_UI_PROTECT_KEY_FLAG);
        assert_eq!(platform::TPM_UI_POLICY_VERSION, 1);

        // Finalize, open, and decrypt must NEVER set `NCRYPT_SILENT_FLAG`.
        assert_eq!(
            platform::tpm_finalize_key_flags().0 & NCRYPT_SILENT_FLAG.0,
            0
        );
        assert_eq!(platform::tpm_open_key_flags().0 & NCRYPT_SILENT_FLAG.0, 0);
        assert_eq!(platform::tpm_decrypt_flags(), NCRYPT_PAD_OAEP_FLAG);
        assert_eq!(platform::tpm_decrypt_flags().0 & NCRYPT_SILENT_FLAG.0, 0);
    }

    #[test]
    fn utf16_credential_buffers_zeroize_and_credui_outcome_fails_closed() {
        let mut secret_utf16: Vec<u16> = "P@ssw0rd!🔑\0".encode_utf16().collect();
        assert!(secret_utf16.iter().any(|&w| w != 0));
        zeroize_utf16_buf(&mut secret_utf16);
        assert!(secret_utf16.iter().all(|&w| w == 0));

        // RAII guard zeroizes buffer contents on drop
        let mut guard = ZeroizedUtf16Buf("SecretUser\0".encode_utf16().collect());
        let ptr = guard.0.as_ptr();
        let len = guard.0.len();
        assert!(!utf16_cstr_is_empty(&guard.0));
        zeroize_utf16_buf(&mut guard.0);
        // SAFETY: `ptr` still points to `len` initialized `u16` elements inside `guard.0`.
        let inspected = unsafe { std::slice::from_raw_parts(ptr, len) };
        assert!(inspected.iter().all(|&w| w == 0));
        assert!(utf16_cstr_is_empty(&guard.0));
        drop(guard);

        // CredUI status + unpack + LogonUserW mapping MUST fail closed
        assert_eq!(
            map_credui_status_and_logon(0, true, true),
            HelloVerificationOutcome::Verified
        );
        assert_eq!(
            map_credui_status_and_logon(0, false, false),
            HelloVerificationOutcome::AuthError
        );
        assert_eq!(
            map_credui_status_and_logon(0, true, false),
            HelloVerificationOutcome::AuthError
        );
        assert_eq!(
            map_credui_status_and_logon(1223, true, true),
            HelloVerificationOutcome::Canceled
        );
        assert_eq!(
            map_credui_status_and_logon(1326, true, true),
            HelloVerificationOutcome::AuthError
        );

        // Logon fallback allowed ONLY for logon-type/privilege errors, never bad password/lockout
        assert!(should_fallback_to_interactive_logon(1385));
        assert!(should_fallback_to_interactive_logon(1314));
        assert!(!should_fallback_to_interactive_logon(1326));
        assert!(!should_fallback_to_interactive_logon(1909));
    }

    #[test]
    fn tpm_dpapi_fallback_allows_only_genuine_unavailability_hresults() {
        // Genuine TPM / provider unavailability codes allow DPAPI fallback.
        for code in [
            0x8009_0011, // NTE_NOT_FOUND
            0x8009_0013, // NTE_BAD_PROVIDER
            0x8009_0017, // NTE_PROV_TYPE_NOT_DEF
            0x8009_001B, // NTE_PROV_TYPE_NO_MATCH
            0x8009_0029, // NTE_NOT_SUPPORTED
            0x8009_0030, // NTE_DEVICE_NOT_READY
            0x8028_0006, // TPM_E_DEACTIVATED
            0x8028_0007, // TPM_E_DISABLED
            0x8028_400F, // TBS_E_TPM_NOT_FOUND
        ] {
            assert!(
                matches!(
                    super::classify_tpm_seal_hresult("TPM", code),
                    super::TpmSealError::Unavailable(_)
                ),
                "expected 0x{code:08X} to classify as Unavailable"
            );
        }

        // User cancel, access denied, and arbitrary policy/crypto errors MUST fail closed.
        for code in [
            0x8009_0036, // NTE_USER_CANCELLED
            0x8007_04C7, // HRESULT_FROM_WIN32(ERROR_CANCELLED)
            0x8009_0010, // NTE_PERM
            0x8009_000B, // NTE_BAD_KEY_STATE
            0x8009_0020, // NTE_INTERNAL_ERROR
            0x8000_4005, // E_FAIL
        ] {
            assert!(
                matches!(
                    super::classify_tpm_seal_hresult("TPM", code),
                    super::TpmSealError::Failed(_)
                ),
                "expected 0x{code:08X} to classify as Failed (no DPAPI fallback)"
            );
        }
    }
}
