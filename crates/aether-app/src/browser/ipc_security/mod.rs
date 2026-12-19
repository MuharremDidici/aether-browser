//! Security, shield, filter list, permissions, browsing data clear, and panic burn IPC handlers.

mod handlers_browsing_data;
mod handlers_permissions;
mod handlers_shield;
mod helpers;

#[cfg(test)]
mod tests;

use super::{BrowserEngine, IpcMessage, IpcReply};
use serde_json::Value;
use tao::window::Window;

#[cfg(test)]
pub use helpers::parse_shield_config_update;
pub use helpers::{apply_downloaded_filters_and_notify, spawn_unmounted_partition_wipes};
#[cfg(test)]
pub(crate) use helpers::{
    apply_permission_prompt_response_with, parse_site_override_payload,
    toggle_forgetful_domain_and_persist, toggle_forgetful_domain_in_list,
};

impl BrowserEngine {
    pub(super) fn handle_ipc_security_deferred(&mut self, msg: &IpcMessage) -> Option<IpcReply> {
        match msg.channel.as_str() {
            "security:update-shield-config" => Some(self.handle_shield_update_config_deferred(msg)),
            "shield:update-filter-lists" => Some(self.handle_shield_update_lists_deferred(msg)),
            "shield:set-filter-list-enabled" => {
                Some(self.handle_shield_set_list_enabled_deferred(msg))
            }
            "shield:add-custom-filter-url" => Some(self.handle_shield_add_custom_url_deferred(msg)),
            "shield:remove-custom-filter-url" => {
                Some(self.handle_shield_remove_custom_url_deferred(msg))
            }
            "security:clear-browsing-data" | "privacy:clear-browsing-data" => {
                Some(self.handle_clear_browsing_data_deferred(msg))
            }
            _ => None,
        }
    }

    pub(super) fn handle_ipc_security(
        &mut self,
        channel: &str,
        args: &[Value],
        _window: &Window,
    ) -> Option<Result<Value, String>> {
        if let Some(res) = self.handle_shield_sync_ipc(channel, args) {
            return Some(res);
        }
        if let Some(res) = self.handle_permissions_sync_ipc(channel, args) {
            return Some(res);
        }
        self.handle_site_privacy_sync_ipc(channel, args)
    }
}
