//! Windows Hello / OS user-consent verification and TPM-CNG / DPAPI vault-identity
//! key wrapping (`vault.hello.json`) for Password Vault Pro.

mod device_key;
mod enrollment;

#[cfg(target_os = "windows")]
mod platform_win;
#[cfg(target_os = "windows")]
use platform_win as platform;

#[cfg(not(target_os = "windows"))]
mod platform_stub;
#[cfg(not(target_os = "windows"))]
use platform_stub as platform;

#[cfg(test)]
mod tests;

use aether_core::secrets::zeroize_bytes;
use aether_core::sync::constant_time_eq;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicU8;

#[cfg(test)]
pub use device_key::{
    compute_device_key_entropy, device_key_file_path, parse_device_key_record,
    read_device_key_record, seal_device_key, set_require_verify_on_reveal,
    unseal_device_key_with_policy, PROTECTION_MODE_NONE, VAULT_DEVICE_KEY_FILE,
};
pub use device_key::{
    is_device_key_enrolled, read_device_key_policy, require_hardware_hello_for_vault,
    require_verify_on_reveal_for_vault, seal_device_key_with_options, set_device_key_policy,
    unseal_device_key, wipe_device_key_state, PROTECTION_MODE_DEVICE_HELLO,
    PROTECTION_MODE_DEVICE_SEAMLESS, PROTECTION_MODE_MASTER_PASSWORD,
};
pub use enrollment::{
    build_hello_status, cached_os_availability, determine_protection_mode, enrich_vault_status,
    hello_protection_kind, is_hello_dpapi_fallback, is_hello_enrolled, is_hello_hardware_backed,
    is_hello_passwordless, localized_hello_prompt_message, refresh_os_availability,
    request_os_verification, seal_hello_key_with_policy, should_clear_on_lock, unseal_hello_key,
    wipe_vault_hello_state,
};
#[cfg(test)]
pub use enrollment::{
    parse_hello_record, read_hello_record, seal_hello_key, seal_hello_key_with_options,
};

pub const VAULT_HELLO_FILE: &str = "vault.hello.json";
pub const HELLO_PROTECTION_TPM_CNG: &str = "tpm-cng";
pub const HELLO_PROTECTION_DPAPI_FALLBACK: &str = "dpapi-fallback";
pub(super) const HELLO_DPAPI_CONTEXT_PREFIX: &[u8] = b"aether-vault:hello-dpapi-v1:";
pub(super) const HELLO_TPM_KEY_CONTEXT_PREFIX: &[u8] = b"aether-vault:tpm-cng-key-v2:";
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(super) const HELLO_TPM_ENVELOPE_PREFIX: &str = "tpm-cng:v2:";
pub(super) const HELLO_PAYLOAD_MAGIC: &[u8; 15] = b"AETHER-HELLO-V1";
pub(super) const HELLO_PAYLOAD_LEN: usize = 15 + 32 + 32;
pub(super) const HELLO_TPM_PAYLOAD_MAGIC: &[u8; 15] = b"AETHER-HELLO-V2";
pub(super) const HELLO_TPM_PAYLOAD_LEN: usize = 15 + 32 + 32 + 32;
pub(super) const HELLO_RECORD_VERSION_V1: u32 = 1;
pub(super) const HELLO_RECORD_VERSION: u32 = 2;

pub(super) static CACHED_OS_AVAILABILITY: AtomicU8 = AtomicU8::new(0);
pub(super) const AVAIL_UNAVAILABLE: u8 = 1;
pub(super) const AVAIL_WINDOWS_HELLO: u8 = 2;
pub(super) const AVAIL_CRED_UI: u8 = 3;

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
    #[serde(default)]
    pub passwordless: bool,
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
