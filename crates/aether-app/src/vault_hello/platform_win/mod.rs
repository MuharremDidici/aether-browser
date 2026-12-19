//! Windows-specific TPM-CNG key wrapping, WinRT `UserConsentVerifier`, and CredUI fallback.

mod credui;
mod tpm;

pub(super) use credui::{check_os_availability, request_os_verification};
#[cfg(test)]
pub(super) use credui::{read_token_user_sid_bytes, verify_logon_token_matches_current_user};
pub(super) use tpm::{delete_tpm_cng_key, try_seal_tpm_cng, try_unseal_tpm_cng};
#[cfg(test)]
pub(super) use tpm::{
    tpm_decrypt_flags, tpm_finalize_key_flags, tpm_open_key_flags, tpm_ui_policy_candidates,
    TPM_UI_POLICY_VERSION,
};
