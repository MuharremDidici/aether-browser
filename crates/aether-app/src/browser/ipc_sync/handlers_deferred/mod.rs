//! Deferred `sync:*` IPC handlers split into cohesive submodules (bundle, pairing, send-tab, run/BYOC).

mod bundle;
mod pairing;
mod run_byoc;
mod send_tab;

use super::super::{BrowserEngine, IpcMessage, IpcReply};

pub(super) use pairing::cancel_active_pairing_watcher;
#[cfg(test)]
pub(crate) use pairing::{
    complete_pairing_initiator_core, create_pairing_core, join_pairing_core,
    join_pairing_core_with_wait, MAX_PAIRING_WATCHER_TTL_MS,
};
#[cfg(test)]
pub(crate) use send_tab::{poll_sent_tabs_relay_core, send_tab_relay_core};

impl BrowserEngine {
    pub(in crate::browser) fn handle_ipc_sync_deferred(
        &mut self,
        msg: &IpcMessage,
    ) -> Option<IpcReply> {
        match msg.channel.as_str() {
            "sync:setup-key" => Some(self.handle_sync_setup_key(msg)),
            "sync:export-bundle" => Some(self.handle_sync_export_bundle(msg)),
            "sync:import-bundle" => Some(self.handle_sync_import_bundle(msg)),
            "sync:create-pairing" => Some(self.handle_sync_create_pairing(msg)),
            "sync:join-pairing" => Some(self.handle_sync_join_pairing(msg)),
            "sync:send-tab" => Some(self.handle_sync_send_tab(msg)),
            "sync:poll-sent-tabs" => Some(self.handle_sync_poll_sent_tabs(msg)),
            "sync:run-now" => Some(self.handle_sync_run_now(msg)),
            "sync:byoc-pick-folder" => Some(self.handle_sync_byoc_pick_folder(msg)),
            "sync:byoc-sync-now" => Some(self.handle_sync_byoc_sync_now(msg)),
            _ => None,
        }
    }
}
