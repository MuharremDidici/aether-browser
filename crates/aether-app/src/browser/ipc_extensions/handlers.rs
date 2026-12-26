//! `BrowserEngine` WebView2 extension registration, toggling, removal, and async IPC workers.

use super::install::{
    install_archive_into_root, pick_extension_archive_dialog,
    validate_and_parse_unpacked_extension_dir,
};
use super::prune_warmed_extension_id;
use super::validation::{
    authorize_picker_path, extensions_install_root, is_path_strictly_inside_root,
    remove_dir_all_with_retry, validate_extension_source_path,
};
use crate::browser::tab_webview_factory::TabWebView;
use crate::browser::{arg_str, BrowserEngine, IpcMessage, IpcReply};
use crate::events::UserEvent;
use crate::webview2_hooks;
use aether_core::models::{ExtensionsManifest, InstalledExtension};
use serde_json::json;
use std::collections::HashSet;
use std::path::Path;

impl BrowserEngine {
    pub(crate) fn on_extension_toggle_committed(
        &mut self,
        ipc_id: String,
        extension: InstalledExtension,
        manifest: ExtensionsManifest,
        enabled: bool,
    ) {
        self.toggle_extension_with_live_webviews(&extension, enabled);
        self.emit("event:extensions-updated", json!(manifest));
        let _ = self
            .proxy
            .send_event(UserEvent::ExtensionsUpdatedBroadcast {
                source_window_id: self.window_id,
                manifest: manifest.clone(),
                action: "toggle".to_string(),
                ext_id: Some(extension.id.clone()),
                enabled: Some(enabled),
            });
        let _ = self.proxy.send_event(UserEvent::ResolveIpc {
            id: ipc_id,
            ok: true,
            payload: json!(manifest),
        });
    }

    pub(crate) fn on_extension_remove_committed(
        &mut self,
        ipc_id: String,
        extension: InstalledExtension,
        manifest: ExtensionsManifest,
    ) {
        self.remove_extension_with_live_webviews(&extension);
        self.emit("event:extensions-updated", json!(manifest));
        let _ = self
            .proxy
            .send_event(UserEvent::ExtensionsUpdatedBroadcast {
                source_window_id: self.window_id,
                manifest: manifest.clone(),
                action: "remove".to_string(),
                ext_id: Some(extension.id.clone()),
                enabled: None,
            });
        let _ = self.proxy.send_event(UserEvent::ResolveIpc {
            id: ipc_id,
            ok: true,
            payload: json!(manifest),
        });
    }

    pub(crate) fn on_extension_installed(
        &mut self,
        ipc_id: String,
        extension: InstalledExtension,
        manifest: ExtensionsManifest,
        include_canceled: bool,
    ) {
        self.register_extension_with_live_webviews(
            &extension.id,
            Path::new(&extension.install_path),
        );
        self.emit("event:extensions-updated", json!(manifest));
        let _ = self
            .proxy
            .send_event(UserEvent::ExtensionsUpdatedBroadcast {
                source_window_id: self.window_id,
                manifest: manifest.clone(),
                action: "install".to_string(),
                ext_id: Some(extension.id.clone()),
                enabled: Some(extension.enabled),
            });
        let payload = if include_canceled {
            json!({
                "canceled": false,
                "extension": extension,
                "manifest": manifest,
            })
        } else {
            json!({
                "extension": extension,
                "manifest": manifest,
            })
        };
        let _ = self.proxy.send_event(UserEvent::ResolveIpc {
            id: ipc_id,
            ok: true,
            payload,
        });
    }

    pub(crate) fn on_extensions_updated_from_sibling(
        &mut self,
        manifest: &ExtensionsManifest,
        action: &str,
        ext_id: Option<&str>,
        enabled: Option<bool>,
    ) {
        let Some(id) = ext_id else {
            return;
        };
        match action {
            "install" => {
                if let Some(ext) = manifest.get(id) {
                    self.register_extension_with_live_webviews(id, Path::new(&ext.install_path));
                }
            }
            "toggle" => {
                if let (Some(ext), Some(en)) = (manifest.get(id), enabled) {
                    self.toggle_extension_with_live_webviews(ext, en);
                }
            }
            "remove" => {
                prune_warmed_extension_id(id);
                // Manifest already removed the extension; clear profile sync cache so newly
                // mounted profiles never re-register it.
                self.synced_extension_profiles.clear();
            }
            _ => {}
        }
    }

    fn register_single_extension_on_webview(
        &self,
        wv: &TabWebView,
        ext_id: &str,
        install_path: &Path,
        profile_key: &str,
    ) {
        let proxy = self.proxy.clone();
        let ext_id_owned = ext_id.to_string();
        let profile_key_owned = profile_key.to_string();
        webview2_hooks::add_browser_extension(wv, install_path, move |res| {
            if let Ok(info) = res {
                let _ = proxy.send_event(UserEvent::ExtensionRegisteredInProfile {
                    ext_id: ext_id_owned,
                    profile_key: profile_key_owned,
                    chromium_id: info.id,
                });
            }
        });
    }

    /// Registers an extension on every live non-private profile and invalidates stale
    /// `synced_extension_profiles` entries (essential for 0-tab installs so the next
    /// non-private profile init picks up all persisted extensions cleanly).
    pub(crate) fn register_extension_with_live_webviews(
        &mut self,
        ext_id: &str,
        install_path: &Path,
    ) {
        let mut applied_profiles = HashSet::new();
        for wv in self.tab_state.tab_webviews.values() {
            if wv.is_private() {
                continue;
            }
            let profile_key = wv.profile_name().to_string();
            if applied_profiles.insert(profile_key.clone()) {
                self.register_single_extension_on_webview(wv, ext_id, install_path, &profile_key);
            }
        }
        if applied_profiles.is_empty() {
            // 0-tab install: invalidate any parked spare WebView and clear synced profile
            // tracking so the next non-private tab/profile creation syncs this extension.
            self.synced_extension_profiles.clear();
            if self.runtime.has_tab_env_manager() {
                let mgr_arc = self.runtime.get_or_init_tab_env_manager(0, None);
                let stale_spare = mgr_arc
                    .lock()
                    .ok()
                    .and_then(|mut mgr| mgr.take_spare_webview());
                drop(stale_spare);
            }
        } else {
            self.synced_extension_profiles
                .retain(|p| applied_profiles.contains(p));
        }
    }

    /// Syncs all persisted `extensions.json` entries onto a newly initialized non-private
    /// profile WebView (`synced_extension_profiles` prevents redundant per-tab COM work).
    pub(crate) fn sync_persisted_extensions_for_tab(&mut self, tab_id: &str) {
        if !self.storage_lock().settings_ref().extensions_enabled {
            return;
        }
        let Some(wv) = self.tab_state.tab_webviews.get(tab_id) else {
            return;
        };
        if wv.is_private() {
            return;
        }
        let profile_key = wv.profile_name().to_string();
        if self.synced_extension_profiles.contains(&profile_key) {
            return;
        }
        self.synced_extension_profiles.insert(profile_key.clone());
        let manifest = self.runtime.get_extensions();
        for ext in &manifest.extensions {
            if ext.install_path.trim().is_empty() {
                continue;
            }
            let path = Path::new(&ext.install_path);
            if path.is_dir() {
                self.register_single_extension_on_webview(wv, &ext.id, path, &profile_key);
            }
        }
    }

    pub(crate) fn toggle_extension_on_profile(
        &self,
        ext: &InstalledExtension,
        profile_key: &str,
        enabled: bool,
    ) {
        for wv in self.tab_state.tab_webviews.values() {
            if wv.is_private() || wv.profile_name() != profile_key {
                continue;
            }
            let target_id = ext
                .chromium_ids_by_profile
                .get(profile_key)
                .or(ext.chromium_id.as_ref())
                .map(String::as_str)
                .unwrap_or(ext.id.as_str());
            webview2_hooks::set_browser_extension_enabled_matching(
                wv,
                target_id,
                Some(&ext.name),
                enabled,
                |_| {},
            );
            break;
        }
    }

    fn toggle_extension_with_live_webviews(&self, ext: &InstalledExtension, enabled: bool) {
        let mut applied_profiles = HashSet::new();
        for wv in self.tab_state.tab_webviews.values() {
            if wv.is_private() {
                continue;
            }
            let profile_key = wv.profile_name().to_string();
            if applied_profiles.insert(profile_key.clone()) {
                let target_id = ext
                    .chromium_ids_by_profile
                    .get(&profile_key)
                    .or(ext.chromium_id.as_ref())
                    .map(String::as_str)
                    .unwrap_or(ext.id.as_str());
                webview2_hooks::set_browser_extension_enabled_matching(
                    wv,
                    target_id,
                    Some(&ext.name),
                    enabled,
                    |_| {},
                );
            }
        }
    }

    fn remove_extension_with_live_webviews(&self, ext: &InstalledExtension) {
        let mut applied_profiles = HashSet::new();
        for wv in self.tab_state.tab_webviews.values() {
            if wv.is_private() {
                continue;
            }
            let profile_key = wv.profile_name().to_string();
            if applied_profiles.insert(profile_key.clone()) {
                let target_id = ext
                    .chromium_ids_by_profile
                    .get(&profile_key)
                    .or(ext.chromium_id.as_ref())
                    .map(String::as_str)
                    .unwrap_or(ext.id.as_str());
                webview2_hooks::remove_browser_extension_matching(
                    wv,
                    target_id,
                    Some(&ext.name),
                    |_| {},
                );
            }
        }
        crate::assets::remove_extension_icon(&ext.id);
        prune_warmed_extension_id(&ext.id);
    }

    pub(super) fn spawn_extension_install_worker(
        &self,
        msg: &IpcMessage,
        is_archive: bool,
    ) -> IpcReply {
        let explicit_path = msg
            .args
            .first()
            .and_then(|v| {
                v.as_str()
                    .or_else(|| v.get("path").and_then(|p| p.as_str()))
            })
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from);
        let include_canceled = explicit_path.is_none();
        let ext_store = self.runtime.extensions_store_handle();
        let install_root = extensions_install_root(&ext_store.data_dir);
        let proxy = self.proxy.clone();
        let ipc_id = msg.id.clone();
        let window_id = self.window_id;
        if let Err(err) = crate::browser::bg_pool::shared_bg_io_pool().submit(move || {
            let (path_str, from_picker) = match explicit_path {
                Some(p) => (p, false),
                None => {
                    let picked = if is_archive {
                        pick_extension_archive_dialog()
                    } else {
                        webview2_hooks::pick_folder_dialog_with_owner(None, None)
                    };
                    match picked {
                        Some(p) => {
                            authorize_picker_path(Path::new(&p));
                            (p, true)
                        }
                        None => {
                            let _ = proxy.send_event(UserEvent::ResolveIpc {
                                id: ipc_id,
                                ok: true,
                                payload: json!({ "canceled": true }),
                            });
                            return;
                        }
                    }
                }
            };
            let parsed = validate_extension_source_path(&path_str, is_archive, from_picker)
                .and_then(|canon| {
                    if is_archive {
                        install_archive_into_root(&canon, &install_root)
                    } else {
                        validate_and_parse_unpacked_extension_dir(&canon)
                    }
                });
            match parsed.and_then(|ext| ext_store.upsert_extension(ext.clone()).map(|m| (ext, m))) {
                Ok((extension, manifest)) => {
                    let _ = proxy.send_event(UserEvent::ExtensionInstalled {
                        window_id,
                        ipc_id,
                        extension,
                        manifest,
                        include_canceled,
                    });
                }
                Err(err) => {
                    let _ = proxy.send_event(UserEvent::ResolveIpc {
                        id: ipc_id,
                        ok: false,
                        payload: json!(err),
                    });
                }
            }
        }) {
            return IpcReply::Immediate(
                msg.id.clone(),
                false,
                json!(format!("Background worker pool unavailable: {err}")),
            );
        }
        IpcReply::Deferred
    }

    pub(super) fn spawn_extension_toggle_worker(&self, msg: &IpcMessage) -> IpcReply {
        let id = msg
            .args
            .first()
            .and_then(|v| v.get("id").and_then(|s| s.as_str()))
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from);
        let enabled = msg
            .args
            .first()
            .and_then(|v| v.get("enabled").and_then(|b| b.as_bool()));
        let (Some(id), Some(enabled)) = (id, enabled) else {
            return IpcReply::Immediate(
                msg.id.clone(),
                false,
                json!("Expected { id, enabled } for extensions:toggle"),
            );
        };
        let Some(ext) = self.runtime.get_extensions().get(&id).cloned() else {
            return IpcReply::Immediate(
                msg.id.clone(),
                false,
                json!(format!("Extension not found: {id}")),
            );
        };
        // Persist manifest FIRST off-thread; only mutate live WebView2 profiles on Ok(manifest).
        let ext_store = self.runtime.extensions_store_handle();
        let proxy = self.proxy.clone();
        let ipc_id = msg.id.clone();
        let window_id = self.window_id;
        if let Err(err) = crate::browser::bg_pool::shared_bg_io_pool().submit(move || {
            match ext_store.set_extension_enabled(&id, enabled) {
                Ok(manifest) => {
                    let _ = proxy.send_event(UserEvent::ExtensionToggleCommitted {
                        source_window_id: window_id,
                        ipc_id,
                        extension: ext,
                        manifest,
                        enabled,
                    });
                }
                Err(err) => {
                    let _ = proxy.send_event(UserEvent::ResolveIpc {
                        id: ipc_id,
                        ok: false,
                        payload: json!(err),
                    });
                }
            }
        }) {
            return IpcReply::Immediate(
                msg.id.clone(),
                false,
                json!(format!("Background worker pool unavailable: {err}")),
            );
        }
        IpcReply::Deferred
    }

    pub(super) fn spawn_extension_remove_worker(&self, msg: &IpcMessage) -> IpcReply {
        let id = msg
            .args
            .first()
            .and_then(|v| v.as_str().or_else(|| v.get("id").and_then(|s| s.as_str())))
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from)
            .unwrap_or_else(|| arg_str(&msg.args, 0));
        if id.trim().is_empty() {
            return IpcReply::Immediate(msg.id.clone(), false, json!("Missing extension id"));
        }
        let Some(ext) = self.runtime.get_extensions().get(&id).cloned() else {
            return IpcReply::Immediate(
                msg.id.clone(),
                false,
                json!(format!("Extension not found: {id}")),
            );
        };
        // Persist manifest removal FIRST off-thread; only remove directory and live WebView2 registration on Ok.
        let ext_store = self.runtime.extensions_store_handle();
        let install_root = extensions_install_root(&ext_store.data_dir);
        let install_path = ext.install_path.clone();
        let proxy = self.proxy.clone();
        let ipc_id = msg.id.clone();
        let window_id = self.window_id;
        if let Err(err) = crate::browser::bg_pool::shared_bg_io_pool().submit(move || {
            match ext_store.remove_extension(&id) {
                Ok(manifest) => {
                    if !install_path.is_empty() {
                        let path = Path::new(&install_path);
                        if is_path_strictly_inside_root(path, &install_root) {
                            if let Err(err) = remove_dir_all_with_retry(path, "uninstall extension")
                            {
                                eprintln!("[aether-extensions] cleanup error for '{id}': {err}");
                            }
                        }
                    }
                    prune_warmed_extension_id(&id);
                    let _ = proxy.send_event(UserEvent::ExtensionRemoveCommitted {
                        source_window_id: window_id,
                        ipc_id,
                        extension: ext,
                        manifest,
                    });
                }
                Err(err) => {
                    let _ = proxy.send_event(UserEvent::ResolveIpc {
                        id: ipc_id,
                        ok: false,
                        payload: json!(err),
                    });
                }
            }
        }) {
            return IpcReply::Immediate(
                msg.id.clone(),
                false,
                json!(format!("Background worker pool unavailable: {err}")),
            );
        }
        IpcReply::Deferred
    }
}
