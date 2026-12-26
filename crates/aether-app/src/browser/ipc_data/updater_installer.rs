//! Browser data importer, folder picker dialog, updater, installer, and download directory IPC.

use super::super::ipc_router::arg_str;
use super::super::{BrowserEngine, IpcMessage, IpcReply};
use crate::events::UserEvent;
use crate::installer;
use crate::updater;
use crate::webview2_hooks;
use aether_core::importer::{self, ImportedBrowserData};
use aether_core::models::{now_millis, ImportOptions, ImportResult, VaultEntry, APP_VERSION};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

pub fn parse_importer_run_args(args: &[Value]) -> (String, ImportOptions) {
    if let Some(obj) = args.first().and_then(|v| v.as_object()) {
        let browser_id = obj
            .get("browserId")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let options =
            serde_json::from_value::<ImportOptions>(Value::Object(obj.clone())).unwrap_or_default();
        (browser_id, options)
    } else {
        let browser_id = arg_str(args, 0);
        let options = args
            .get(1)
            .and_then(|v| serde_json::from_value::<ImportOptions>(v.clone()).ok())
            .unwrap_or_default();
        (browser_id, options)
    }
}

impl BrowserEngine {
    pub fn on_importer_finished(
        &mut self,
        ipc_id: String,
        browser_id: String,
        mut result: ImportedBrowserData,
    ) {
        let (bookmarks_imported, skipped_duplicates, history_imported) = {
            let mut storage = self.storage_lock();
            let (bm_imp, bm_skip) = if result.bookmarks.is_empty() {
                (0, 0)
            } else {
                storage.import_bookmarks_batch(result.bookmarks)
            };
            let hist_imp = if result.history.is_empty() {
                0
            } else {
                storage.import_history_batch(result.history)
            };
            (bm_imp, bm_skip, hist_imp)
        };

        let mut passwords_imported = 0usize;
        if !result.credentials.is_empty() {
            self.check_vault_auto_lock();
            let batch_res = {
                let mut vault = self.vault_lock();
                if vault.is_unlocked() {
                    let now = now_millis();
                    let entries: Vec<VaultEntry> = result
                        .credentials
                        .drain(..)
                        .map(|mut cred| VaultEntry {
                            id: String::new(),
                            title: std::mem::take(&mut cred.title),
                            origin: std::mem::take(&mut cred.origin),
                            username: std::mem::take(&mut cred.username),
                            password: std::mem::take(&mut cred.password),
                            notes: std::mem::take(&mut cred.notes),
                            created_at: now,
                            updated_at: now,
                            last_used_at: None,
                            totp_secret: std::mem::take(&mut cred.totp_secret),
                            password_updated_at: now,
                            favorite: false,
                            tags: Vec::new(),
                            category: Some("login".to_string()),
                        })
                        .collect();
                    Some(vault.save_batch(entries))
                } else {
                    None
                }
            };
            match batch_res {
                Some(Ok(count)) => {
                    passwords_imported = count;
                    if count > 0 {
                        self.emit_autofill_state_for_active_tab(false);
                    }
                }
                Some(Err(err)) => result.errors.push(err),
                None => {
                    for cred in &mut result.credentials {
                        aether_vault::zeroize_string(&mut cred.password);
                        if let Some(ref mut totp) = cred.totp_secret {
                            aether_vault::zeroize_string(totp);
                        }
                    }
                    result
                        .errors
                        .push("Vault is locked; unlock Password Vault to import passwords".into());
                }
            }
        }

        let _ = self.proxy.send_event(UserEvent::ResolveIpc {
            id: ipc_id,
            ok: true,
            payload: json!(ImportResult {
                browser_id,
                bookmarks_imported,
                skipped_duplicates,
                history_imported,
                passwords_imported,
                passwords_require_csv: result.passwords_require_csv,
                errors: result.errors,
            }),
        });
    }

    pub(super) fn handle_ipc_importer_deferred(&self, msg: &IpcMessage) -> Option<IpcReply> {
        match msg.channel.as_str() {
            "importer:detect" => Some(self.handle_importer_detect_deferred(msg)),
            "importer:run" => Some(self.handle_importer_run_deferred(msg)),
            _ => None,
        }
    }

    pub(super) fn handle_ipc_dialog_deferred(
        &self,
        msg: &IpcMessage,
        window: &tao::window::Window,
    ) -> Option<IpcReply> {
        match msg.channel.as_str() {
            "dialog:pick-folder" => Some(self.handle_dialog_pick_folder_deferred(msg, window)),
            _ => None,
        }
    }

    fn handle_importer_detect_deferred(&self, msg: &IpcMessage) -> IpcReply {
        let proxy = self.proxy.clone();
        let ipc_id = msg.id.clone();
        if let Err(err) = super::super::bg_pool::shared_bg_io_pool().submit(move || {
            let detected = importer::detect_browsers();
            let _ = proxy.send_event(UserEvent::ResolveIpc {
                id: ipc_id,
                ok: true,
                payload: json!(detected),
            });
        }) {
            eprintln!("[aether] failed to submit importer:detect job: {err}");
            return IpcReply::Immediate(
                msg.id.clone(),
                false,
                json!(format!("Background pool unavailable: {err}")),
            );
        }
        IpcReply::Deferred
    }

    fn handle_importer_run_deferred(&self, msg: &IpcMessage) -> IpcReply {
        let (browser_id, options) = parse_importer_run_args(&msg.args);
        let proxy = self.proxy.clone();
        let ipc_id = msg.id.clone();
        if let Err(err) = super::super::bg_pool::shared_bg_io_pool().submit(move || {
            let result = importer::import_from_browser(&browser_id, &options);
            let _ = proxy.send_event(UserEvent::ImporterFinished {
                ipc_id,
                browser_id,
                result,
            });
        }) {
            eprintln!("[aether] failed to submit importer:run job: {err}");
            return IpcReply::Immediate(
                msg.id.clone(),
                false,
                json!(format!("Background pool unavailable: {err}")),
            );
        }
        IpcReply::Deferred
    }

    fn handle_dialog_pick_folder_deferred(
        &self,
        msg: &IpcMessage,
        window: &tao::window::Window,
    ) -> IpcReply {
        let initial_dir = msg
            .args
            .first()
            .and_then(|v| {
                v.get("initialDir")
                    .and_then(|d| d.as_str())
                    .or_else(|| v.as_str())
            })
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from);
        #[cfg(target_os = "windows")]
        let owner_hwnd = {
            use tao::platform::windows::WindowExtWindows;
            Some(window.hwnd())
        };
        #[cfg(not(target_os = "windows"))]
        let owner_hwnd: Option<isize> = {
            let _ = window;
            None
        };
        let proxy = self.proxy.clone();
        let ipc_id = msg.id.clone();
        if let Err(err) = super::super::bg_pool::shared_bg_io_pool().submit(move || {
            let payload = match webview2_hooks::pick_folder_dialog_with_owner(
                initial_dir.as_deref(),
                owner_hwnd,
            ) {
                Some(path) if !path.is_empty() => json!({ "canceled": false, "path": path }),
                _ => json!({ "canceled": true }),
            };
            let _ = proxy.send_event(UserEvent::ResolveIpc {
                id: ipc_id,
                ok: true,
                payload,
            });
        }) {
            eprintln!("[aether] failed to submit dialog:pick-folder job: {err}");
            return IpcReply::Immediate(
                msg.id.clone(),
                false,
                json!(format!("Background pool unavailable: {err}")),
            );
        }
        IpcReply::Deferred
    }

    pub(super) fn handle_ipc_updater(&mut self, channel: &str) -> Option<Result<Value, String>> {
        let res = match channel {
            "updater:get-state" => Ok(json!(self.session.update_state)),
            "updater:check" => {
                if !self
                    .session
                    .update_check_in_flight
                    .swap(true, Ordering::AcqRel)
                {
                    self.session.update_state.status = "checking".into();
                    self.session.update_state.error = None;
                    self.emit("event:app-update-state", json!(self.session.update_state));
                    let proxy = self.proxy.clone();
                    let in_flight = self.session.update_check_in_flight.clone();
                    if let Err(err) = super::super::bg_pool::shared_bg_io_pool().submit(move || {
                        let next = updater::check_for_updates(APP_VERSION);
                        in_flight.store(false, Ordering::Release);
                        let _ = proxy.send_event(UserEvent::AppUpdateStateChanged(next));
                    }) {
                        self.session
                            .update_check_in_flight
                            .store(false, Ordering::Release);
                        let msg = format!("Background pool unavailable: {err}");
                        eprintln!("[aether] failed to submit updater:check job: {err}");
                        self.session.update_state.status = "error".into();
                        self.session.update_state.error = Some(msg.clone());
                        self.emit("event:app-update-state", json!(self.session.update_state));
                        return Some(Err(msg));
                    }
                }
                Ok(json!(self.session.update_state))
            }
            "updater:download" => self.start_updater_download(),
            "updater:install-and-restart" => self.install_staged_update(),
            _ => return None,
        };
        Some(res)
    }

    fn start_updater_download(&mut self) -> Result<Value, String> {
        if self.session.update_state.download_url.is_none()
            || (self.session.update_state.status != "available"
                && self.session.update_state.status != "error")
        {
            return Err("No downloadable update is currently available".into());
        }
        if !self
            .session
            .update_download_in_flight
            .swap(true, Ordering::AcqRel)
        {
            self.session.update_state.status = "downloading".into();
            self.session.update_state.downloaded_bytes = 0;
            self.session.update_state.percent = 0;
            self.session.update_state.sha256_verified = false;
            self.session.update_state.error = None;
            self.emit("event:app-update-state", json!(self.session.update_state));

            let data_dir = self.storage_lock().data_dir().to_path_buf();
            let snapshot = self.session.update_state.clone();
            let strict_signature = self.storage_lock().settings_ref().strict_update_signature;
            let proxy = self.proxy.clone();
            let in_flight = self.session.update_download_in_flight.clone();
            if let Err(err) = super::super::bg_pool::shared_bg_io_pool().submit(move || {
                let progress_base = snapshot.clone();
                let result = updater::download_and_verify_update(
                    &snapshot,
                    strict_signature,
                    &data_dir,
                    |downloaded, total, pct| {
                        let mut progress_state = progress_base.clone();
                        progress_state.status = "downloading".into();
                        progress_state.downloaded_bytes = downloaded;
                        progress_state.total_bytes = total;
                        progress_state.percent = pct;
                        progress_state.error = None;
                        let _ = proxy.send_event(UserEvent::AppUpdateStateChanged(progress_state));
                    },
                );
                in_flight.store(false, Ordering::Release);
                let final_state = match result {
                    Ok(ready) => ready,
                    Err(err) => {
                        let mut failed = snapshot;
                        failed.status = "error".into();
                        failed.error = Some(err);
                        failed
                    }
                };
                let _ = proxy.send_event(UserEvent::AppUpdateStateChanged(final_state));
            }) {
                self.session
                    .update_download_in_flight
                    .store(false, Ordering::Release);
                let msg = format!("Background pool unavailable: {err}");
                eprintln!("[aether] failed to submit updater:download job: {err}");
                self.session.update_state.status = "error".into();
                self.session.update_state.error = Some(msg.clone());
                self.emit("event:app-update-state", json!(self.session.update_state));
                return Err(msg);
            }
        }
        Ok(json!(self.session.update_state))
    }

    fn install_staged_update(&mut self) -> Result<Value, String> {
        if self.session.update_state.status != "ready" {
            return Err("Update package is not ready to install".into());
        }
        let Some(staged_path) = self.session.update_state.staged_path.clone() else {
            return Err("Staged update path is missing".into());
        };
        let strict_signature = self.storage_lock().settings_ref().strict_update_signature;
        let data_dir = self.storage_lock().data_dir().to_path_buf();
        match updater::spawn_windows_self_updater(
            Path::new(&staged_path),
            self.session.update_state.staged_sha256.as_deref(),
            strict_signature,
            self.session.update_state.latest_version.as_deref(),
            &data_dir,
        ) {
            Ok(()) => {
                let _ = self.proxy.send_event(UserEvent::QuitApp);
                Ok(json!({ "ok": true }))
            }
            Err(e) => {
                self.session.update_state.error = Some(e.clone());
                self.emit("event:app-update-state", json!(self.session.update_state));
                Err(e)
            }
        }
    }

    pub(super) fn handle_ipc_installer(
        &self,
        channel: &str,
        args: &[Value],
    ) -> Option<Result<Value, String>> {
        let res = match channel {
            "app:install-status" => Ok(json!(installer::get_install_status())),
            "app:install-windows" => {
                let desktop_shortcut = args
                    .first()
                    .and_then(|v| {
                        v.get("desktopShortcut")
                            .and_then(|d| d.as_bool())
                            .or_else(|| v.as_bool())
                    })
                    .unwrap_or(true);
                installer::install_app(desktop_shortcut).map(|status| json!(status))
            }
            "app:open-default-apps" => {
                installer::open_windows_default_apps_settings().map(|()| json!(true))
            }
            _ => return None,
        };
        Some(res)
    }

    pub(in crate::browser) fn resolve_download_dir(&self) -> PathBuf {
        let storage = self.storage_lock();
        let configured = storage.settings_ref().download_directory.trim();
        if !configured.is_empty() {
            return PathBuf::from(configured);
        }
        dirs::download_dir().unwrap_or_else(|| PathBuf::from("."))
    }

    pub(in crate::browser) fn sync_download_settings(&self) {
        let ask_where_to_save = self.storage_lock().settings_ref().ask_where_to_save;
        let dir = self.resolve_download_dir();
        if let Ok(mut g) = self.session.download_settings.lock() {
            g.download_dir = dir;
            g.ask_where_to_save = ask_where_to_save;
        }
    }
}
