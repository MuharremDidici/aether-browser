//! Installed PWA manifest inspection, persistence, OS shortcut creation, and launch/remove IPC.

use crate::browser::{BrowserEngine, IpcMessage, IpcReply};
use crate::events::UserEvent;
use aether_core::pwa::{parse_web_app_manifest, validate_public_pwa_url, InstalledWebApp};
use aether_core::storage::write_bytes_atomic;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

fn pwas_file_path(data_dir: &Path) -> PathBuf {
    data_dir.join("pwa_apps.json")
}

pub(crate) fn load_installed_pwas(data_dir: &Path) -> Vec<InstalledWebApp> {
    let path = pwas_file_path(data_dir);
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str::<Vec<InstalledWebApp>>(&s).ok())
        .unwrap_or_default()
}

pub(super) fn save_installed_pwas(data_dir: &Path, apps: &[InstalledWebApp]) -> Result<(), String> {
    let json = serde_json::to_vec_pretty(apps)
        .map_err(|e| format!("Failed to serialize installed web apps: {e}"))?;
    write_bytes_atomic(&pwas_file_path(data_dir), &json)
        .map_err(|e| format!("Failed to save installed web apps: {e}"))
}

impl BrowserEngine {
    fn emit_and_broadcast_pwas_updated(&self, apps: &[InstalledWebApp]) {
        let payload = json!(apps);
        self.emit("event:pwa-apps-updated", payload.clone());
        let _ = self.proxy.send_event(UserEvent::BroadcastEvent {
            source_window_id: self.window_id,
            channel: "event:pwa-apps-updated".to_string(),
            payload,
        });
    }

    pub(super) fn handle_pwa_inspect_manifest_deferred(&self, msg: &IpcMessage) -> IpcReply {
        let first = msg.args.first();
        let obj = first.and_then(|v| v.as_object());
        let raw_url = obj
            .and_then(|o| {
                o.get("manifestUrl")
                    .or_else(|| o.get("url"))
                    .and_then(|v| v.as_str())
            })
            .or_else(|| first.and_then(|v| v.as_str()))
            .unwrap_or("")
            .trim()
            .to_string();
        let manifest_json = obj
            .and_then(|o| o.get("manifestJson").and_then(|v| v.as_str()))
            .unwrap_or("")
            .to_string();
        let workspace_id = obj
            .and_then(|o| o.get("workspaceId").and_then(|v| v.as_str()))
            .unwrap_or(&self.tab_state.active_workspace_id)
            .to_string();

        if validate_public_pwa_url(&raw_url).is_err() {
            return IpcReply::Immediate(msg.id.clone(), true, Value::Null);
        }
        if !manifest_json.trim().is_empty() {
            let payload = parse_web_app_manifest(&manifest_json, &raw_url, &workspace_id)
                .ok()
                .and_then(|app| serde_json::to_value(app).ok())
                .unwrap_or(Value::Null);
            return IpcReply::Immediate(msg.id.clone(), true, payload);
        }

        let ipc_id = msg.id.clone();
        let proxy = self.proxy.clone();
        let spawned = std::thread::Builder::new()
            .name("aether-pwa-inspect".into())
            .spawn(move || {
                let result = inspect_remote_pwa_manifest(&raw_url, &workspace_id)
                    .and_then(|app| serde_json::to_value(app).ok())
                    .unwrap_or(Value::Null);
                let _ = proxy.send_event(UserEvent::ResolveIpc {
                    id: ipc_id,
                    ok: true,
                    payload: result,
                });
            });
        if spawned.is_ok() {
            IpcReply::Deferred
        } else {
            IpcReply::Immediate(msg.id.clone(), true, Value::Null)
        }
    }

    pub(super) fn handle_pwa_inspect_manifest(&self, args: &[Value]) -> Result<Value, String> {
        let first = args.first();
        let obj = first.and_then(|v| v.as_object());
        let manifest_url = obj
            .and_then(|o| {
                o.get("manifestUrl")
                    .or_else(|| o.get("url"))
                    .and_then(|v| v.as_str())
            })
            .or_else(|| first.and_then(|v| v.as_str()))
            .unwrap_or("");
        let manifest_json = obj
            .and_then(|o| o.get("manifestJson").and_then(|v| v.as_str()))
            .unwrap_or("");
        let workspace_id = obj
            .and_then(|o| o.get("workspaceId").and_then(|v| v.as_str()))
            .unwrap_or(&self.tab_state.active_workspace_id);
        let _ = validate_public_pwa_url(manifest_url)?;
        if manifest_json.trim().is_empty() {
            return Ok(Value::Null);
        }
        let app = parse_web_app_manifest(manifest_json, manifest_url, workspace_id)?;
        Ok(json!(app))
    }

    pub(super) fn handle_pwa_install_app(&mut self, args: &[Value]) -> Result<Value, String> {
        let obj = args
            .first()
            .and_then(|v| v.as_object())
            .ok_or_else(|| "Expected PWA install payload".to_string())?;
        let workspace_id = obj
            .get("workspaceId")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&self.tab_state.active_workspace_id)
            .to_string();
        let app: InstalledWebApp = if let Some(raw_json) =
            obj.get("manifestJson").and_then(|v| v.as_str())
        {
            let manifest_url = obj
                .get("manifestUrl")
                .or_else(|| obj.get("url"))
                .and_then(|v| v.as_str())
                .ok_or_else(|| "Missing manifestUrl for PWA install".to_string())?;
            parse_web_app_manifest(raw_json, manifest_url, &workspace_id)?
        } else {
            let start_url = obj
                .get("startUrl")
                .or_else(|| obj.get("url"))
                .and_then(|v| v.as_str())
                .ok_or_else(|| "Missing startUrl or manifestJson for PWA install".to_string())?;
            let parsed = validate_public_pwa_url(start_url)?;
            let host = parsed.host_str().unwrap_or("app").to_string();
            let name = obj
                .get("name")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(&host)
                .to_string();
            let scope = parsed.origin().ascii_serialization();
            let synthetic_manifest = json!({
                "name": name,
                "start_url": parsed.as_str(),
                "scope": scope,
                "display": "standalone",
            });
            parse_web_app_manifest(
                &synthetic_manifest.to_string(),
                parsed.as_str(),
                &workspace_id,
            )?
        };
        let mut app = app;
        let shortcut_path = super::super::pwa_launcher::create_pwa_shortcut(&app)
            .ok()
            .map(|p| p.to_string_lossy().to_string());
        app.shortcut_path = shortcut_path.clone();
        let apps_snapshot = {
            let mut apps = self
                .runtime
                .installed_pwas
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let mut next = apps.clone();
            if let Some(pos) = next.iter().position(|a| a.app_id == app.app_id) {
                next[pos] = app.clone();
            } else {
                next.push(app.clone());
            }
            save_installed_pwas(&self.runtime.data_dir, &next)?;
            *apps = next.clone();
            next
        };
        self.emit_and_broadcast_pwas_updated(&apps_snapshot);
        Ok(json!({
            "ok": true,
            "app": app,
            "apps": apps_snapshot,
            "shortcutPath": shortcut_path,
        }))
    }

    pub(super) fn handle_pwa_launch_app(&self, args: &[Value]) -> Result<Value, String> {
        let app_id = args
            .first()
            .and_then(|v| {
                v.as_str().or_else(|| {
                    v.get("appId")
                        .or_else(|| v.get("id"))
                        .and_then(|s| s.as_str())
                })
            })
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "Missing appId for pwa:launch-app".to_string())?;
        let app = self
            .runtime
            .installed_pwas
            .lock()
            .ok()
            .and_then(|apps| apps.iter().find(|a| a.app_id == app_id).cloned())
            .ok_or_else(|| format!("Installed PWA not found: {app_id}"))?;
        super::super::pwa_launcher::launch_pwa_window(&app)?;
        Ok(json!({ "ok": true, "appId": app.app_id }))
    }

    pub(super) fn handle_pwa_remove_app(&mut self, args: &[Value]) -> Result<Value, String> {
        let app_id = args
            .first()
            .and_then(|v| {
                v.as_str().or_else(|| {
                    v.get("appId")
                        .or_else(|| v.get("id"))
                        .and_then(|s| s.as_str())
                })
            })
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "Missing appId for pwa:remove-app".to_string())?;
        let (removed, apps_snapshot) = {
            let mut apps = self
                .runtime
                .installed_pwas
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let Some(pos) = apps.iter().position(|a| a.app_id == app_id) else {
                return Err(format!("Installed PWA not found: {app_id}"));
            };
            let mut next = apps.clone();
            let removed = next.remove(pos);
            save_installed_pwas(&self.runtime.data_dir, &next)?;
            *apps = next.clone();
            (removed, next)
        };
        if let Err(err) = super::super::pwa_launcher::remove_pwa_shortcut(&removed) {
            eprintln!("[aether-pwa] warning: failed to remove shortcut: {err}");
        }
        self.emit_and_broadcast_pwas_updated(&apps_snapshot);
        Ok(json!({ "ok": true, "removed": removed, "apps": apps_snapshot }))
    }
}

fn inspect_remote_pwa_manifest(raw_url: &str, workspace_id: &str) -> Option<InstalledWebApp> {
    let max_bytes = crate::browser::live_folders::MAX_MANIFEST_FETCH_BYTES;
    let (fetched_url, content_type, body) = crate::browser::live_folders::fetch_https_ssrf_safe(
        raw_url,
        max_bytes,
        "application/manifest+json, application/json, text/html;q=0.8",
    )
    .ok()?;
    let text = String::from_utf8(body).ok()?;
    let trimmed = text.trim_start();
    let looks_html = content_type.contains("text/html") || trimmed.starts_with('<');
    if looks_html {
        let manifest_url =
            crate::browser::live_folders::extract_manifest_url_from_html(&text, &fetched_url)?;
        let (final_url, _ct2, manifest_bytes) =
            crate::browser::live_folders::fetch_https_ssrf_safe(
                manifest_url.as_str(),
                max_bytes,
                "application/manifest+json, application/json;q=0.9",
            )
            .ok()?;
        let manifest_text = String::from_utf8(manifest_bytes).ok()?;
        return parse_web_app_manifest(&manifest_text, final_url.as_str(), workspace_id).ok();
    }
    parse_web_app_manifest(&text, fetched_url.as_str(), workspace_id).ok()
}
