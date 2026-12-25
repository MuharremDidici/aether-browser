//! Extension management IPC (`extensions:*`): unpacked & `.zip`/`.crx` installs,
//! manifest persistence via `AppRuntime`, WebView2 COM registration, and safe removal.

mod handlers;
mod install;
mod validation;

#[cfg(test)]
mod tests;

use super::{BrowserEngine, IpcMessage, IpcReply};
use crate::events::UserEvent;
use crate::webview2_hooks;
use aether_core::models::ExtensionsManifest;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::sync::{LazyLock, Mutex};
use tao::window::Window;

static WARMED_EXT_IDS: LazyLock<Mutex<HashSet<String>>> =
    LazyLock::new(|| Mutex::new(HashSet::new()));

pub(super) fn take_unwarmed_extension_ids(manifest: &ExtensionsManifest) -> Vec<String> {
    let mut guard = WARMED_EXT_IDS.lock().unwrap_or_else(|e| e.into_inner());
    manifest
        .extensions
        .iter()
        .filter(|ext| !ext.install_path.trim().is_empty())
        .filter(|ext| guard.insert(ext.id.clone()))
        .map(|ext| ext.id.clone())
        .collect()
}

pub(super) fn prune_warmed_extension_id(ext_id: &str) {
    let mut guard = WARMED_EXT_IDS.lock().unwrap_or_else(|e| e.into_inner());
    guard.remove(ext_id);
}

#[cfg(test)]
pub(super) fn is_extension_id_warmed(ext_id: &str) -> bool {
    let guard = WARMED_EXT_IDS.lock().unwrap_or_else(|e| e.into_inner());
    guard.contains(ext_id)
}

impl BrowserEngine {
    pub(super) fn handle_ipc_extensions_deferred(
        &self,
        msg: &IpcMessage,
        _window: &Window,
    ) -> Option<IpcReply> {
        match msg.channel.as_str() {
            "extensions:install-unpacked" => Some(self.spawn_extension_install_worker(msg, false)),
            "extensions:install-archive" => Some(self.spawn_extension_install_worker(msg, true)),
            "extensions:toggle" => Some(self.spawn_extension_toggle_worker(msg)),
            "extensions:remove" => Some(self.spawn_extension_remove_worker(msg)),
            _ => None,
        }
    }

    pub(super) fn handle_ipc_extensions(
        &mut self,
        channel: &str,
        args: &[Value],
    ) -> Option<Result<Value, String>> {
        let res = match channel {
            "extensions:list" => {
                let manifest = self.runtime.get_extensions();
                let to_warm = take_unwarmed_extension_ids(&manifest);
                if !to_warm.is_empty() {
                    let ext_store = self.runtime.extensions_store_handle();
                    let proxy = self.proxy.clone();
                    let window_id = self.window_id;
                    webview2_hooks::capture::spawn_bg_task(move || {
                        let mut updated = ext_store.get_extensions();
                        let mut warmed_any = false;
                        for ext in &mut updated.extensions {
                            if to_warm.iter().any(|id| id == &ext.id)
                                && install::ensure_extension_icon_warmed(ext)
                            {
                                warmed_any = true;
                            }
                        }
                        if warmed_any {
                            if let Err(err) = ext_store.set_extensions(updated.clone()) {
                                eprintln!(
                                    "[aether-extensions] Failed persisting warmed icons: {err}"
                                );
                            }
                            if let Some(wid) = window_id {
                                let _ = proxy.send_event(UserEvent::EmitEvent {
                                    window_id: wid,
                                    channel: "event:extensions-updated".to_string(),
                                    payload: json!(updated),
                                });
                            }
                        }
                    });
                }
                Ok(json!(manifest))
            }
            "extensions:pin" => {
                let id = args
                    .first()
                    .and_then(|v| v.as_str().or_else(|| v.get("id").and_then(|s| s.as_str())))
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(String::from);
                let pinned = args
                    .first()
                    .and_then(|v| v.get("pinned").and_then(|b| b.as_bool()))
                    .or_else(|| args.get(1).and_then(|b| b.as_bool()));
                match (id, pinned) {
                    (Some(id), Some(pinned)) => {
                        match self.runtime.set_extension_pinned(&id, pinned) {
                            Ok(manifest) => {
                                self.emit("event:extensions-updated", json!(manifest));
                                Ok(json!(manifest))
                            }
                            Err(err) => Err(err),
                        }
                    }
                    _ => Err("Expected { id, pinned } for extensions:pin".to_string()),
                }
            }
            _ => return None,
        };
        Some(res)
    }
}
