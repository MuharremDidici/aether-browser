//! Workspace container lifecycle, CRUD, routing, biometric lock, and theme IPC handlers.

mod handlers_crud;
mod handlers_lock_routing;
mod helpers;
mod lifecycle;

#[cfg(test)]
mod tests;

use super::{BrowserEngine, IpcMessage, IpcReply};
use serde_json::Value;
use tao::window::Window;

pub(crate) use helpers::resolve_effective_theme_for_workspace;
#[cfg(test)]
pub(crate) use helpers::resolve_effective_theme_for_workspace_at;

impl BrowserEngine {
    pub(super) fn handle_ipc_workspaces_deferred(
        &mut self,
        msg: &IpcMessage,
        window: &Window,
    ) -> Option<IpcReply> {
        self.handle_workspace_unlock_deferred(msg, window)
    }

    pub(super) fn handle_ipc_workspaces(
        &mut self,
        channel: &str,
        args: &[Value],
        window: &Window,
    ) -> Option<Result<Value, String>> {
        if let Some(res) = self.handle_ipc_workspaces_crud(channel, args, window) {
            return Some(res);
        }
        self.handle_ipc_workspaces_lock_routing(channel, args, window)
    }
}
