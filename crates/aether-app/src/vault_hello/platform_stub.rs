//! Non-Windows stub implementation for Windows Hello / TPM-CNG platform operations.

use super::{HelloAvailability, HelloVerificationOutcome, TpmSealError};

pub(super) fn try_seal_tpm_cng(_key_name: &str, _payload: &[u8]) -> Result<String, TpmSealError> {
    Err(TpmSealError::Unavailable(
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
