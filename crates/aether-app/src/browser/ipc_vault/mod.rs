//! Domain dispatcher and re-exports for password vault, Windows Hello,
//! breach check, and autofill IPC.

mod handlers_autofill;
mod handlers_cards_addresses;
mod handlers_core;
mod handlers_deferred;
mod handlers_dev_secrets;
mod hello_workers;
mod helpers;
mod hibp;

#[cfg(test)]
mod tests;

use super::{BrowserEngine, IpcMessage, IpcReply};
use serde_json::Value;

#[cfg(test)]
pub(crate) use hello_workers::rotate_master_password_off_lock;
pub(in crate::browser) use helpers::is_vault_device_seamless;
#[cfg(test)]
pub use helpers::{classify_password_prompt, should_auto_show_autofill_picker};
pub use helpers::{extract_origin_strict, wipe_vault_device_key_state, wipe_vault_hello_state};
#[cfg(test)]
pub(crate) use hibp::{parse_hibp_range_suffixes, run_hibp_breach_check_with_fetcher};

impl BrowserEngine {
    pub(in crate::browser) fn handle_ipc_vault_deferred(
        &mut self,
        msg: &IpcMessage,
    ) -> Option<IpcReply> {
        match msg.channel.as_str() {
            "vault:setup" => Some(self.handle_vault_setup_deferred(msg)),
            "vault:setup-mode" => Some(self.handle_vault_setup_mode_deferred(msg)),
            "vault:switch-mode" => Some(self.handle_vault_switch_mode_deferred(msg)),
            "vault:unlock" => Some(self.handle_vault_unlock_deferred(msg)),
            "vault:unlock-device" => Some(self.handle_vault_unlock_device_deferred(msg)),
            "vault:change-master-password" => Some(self.handle_vault_change_password_deferred(msg)),
            "vault:hello-status" => Some(self.handle_vault_hello_status_deferred(msg)),
            "vault:hello-enable" => Some(self.handle_vault_hello_enable_deferred(msg)),
            "vault:unlock-hello" => Some(self.handle_vault_unlock_hello_deferred(msg)),
            "vault:check-breaches" => Some(self.handle_vault_check_breaches_deferred(msg)),
            "vault:export-passwords" => Some(self.handle_vault_export_passwords_deferred(msg)),
            "vault:get" => Some(self.handle_vault_get_deferred(msg)),
            "vault:totp" => Some(self.handle_vault_totp_deferred(msg)),
            "vault:ssh-sign" => Some(self.handle_vault_ssh_sign_deferred(msg)),
            "vault:api-secrets-get" => Some(self.handle_vault_api_secrets_get_deferred(msg)),
            "vault:api-secrets-export-env" => {
                Some(self.handle_vault_api_secrets_export_env_deferred(msg))
            }
            "vault:get-card" => Some(self.handle_vault_get_card_deferred(msg)),
            "vault:get-addresses" => Some(self.handle_vault_get_addresses_deferred(msg)),
            "vault:fill-tab" => Some(self.handle_vault_fill_tab_deferred(msg)),
            "vault:autofill-inline" => Some(self.handle_vault_autofill_inline_deferred(msg)),
            _ => None,
        }
    }

    pub(in crate::browser) fn handle_ipc_vault(
        &mut self,
        channel: &str,
        args: &[Value],
    ) -> Option<Result<Value, String>> {
        if let Some(res) = self.handle_vault_session_ipc(channel, args) {
            return Some(res);
        }
        if let Some(res) = self.handle_vault_entries_ipc(channel, args) {
            return Some(res);
        }
        self.handle_vault_tools_and_cards_ipc(channel, args)
    }
}
