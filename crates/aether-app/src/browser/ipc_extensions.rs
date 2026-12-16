//! Extension management IPC (`extensions:*`): unpacked & `.zip`/`.crx` installs,
//! manifest persistence via `AppRuntime`, WebView2 COM registration, and safe removal.

use super::{arg_str, BrowserEngine, IpcMessage, IpcReply};
use crate::events::UserEvent;
use crate::webview2_hooks;
use aether_core::models::{
    now_millis, ExtensionPermission, ExtensionsManifest, InstalledExtension,
};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use tao::window::Window;
use uuid::Uuid;

const MAX_ARCHIVE_FILE_BYTES: u64 = 64 * 1024 * 1024;

pub(crate) fn extensions_install_root(data_dir: &Path) -> PathBuf {
    data_dir.join("extensions")
}

pub(crate) fn sanitize_extension_id(raw: &str) -> String {
    let clean: String = raw
        .trim()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let trimmed = clean.trim_matches('-');
    if trimmed.is_empty() {
        format!("ext-{}", Uuid::new_v4().simple())
    } else {
        trimmed.chars().take(64).collect()
    }
}

/// Verifies `candidate` resolves canonically inside `root` (refusing `root` itself or outside dirs).
pub(crate) fn is_path_strictly_inside_root(candidate: &Path, root: &Path) -> bool {
    let Ok(canon_root) = std::fs::canonicalize(root) else {
        return false;
    };
    let Ok(canon_cand) = std::fs::canonicalize(candidate) else {
        return false;
    };
    canon_cand != canon_root && canon_cand.starts_with(&canon_root)
}

fn manifest_to_installed_extension(
    id: String,
    manifest: webview2_hooks::extensions::ExtensionManifest,
    install_path: &Path,
) -> InstalledExtension {
    let mut perms: Vec<ExtensionPermission> = manifest
        .permissions
        .iter()
        .chain(manifest.host_permissions.iter())
        .map(|s| ExtensionPermission::from(s.as_str()))
        .collect();
    perms.dedup();
    InstalledExtension {
        id,
        name: manifest.name,
        version: manifest.version,
        description: manifest.description,
        enabled: true,
        manifest_version: manifest.manifest_version,
        permissions: perms,
        install_path: install_path.to_string_lossy().into_owned(),
        installed_at: now_millis(),
        icon_url: None,
    }
}

pub(crate) fn validate_and_parse_unpacked_extension_dir(
    dir: &Path,
) -> Result<InstalledExtension, String> {
    if !dir.is_dir() {
        return Err(format!(
            "Unpacked extension path is not a directory: {}",
            dir.display()
        ));
    }
    let manifest_path = dir.join("manifest.json");
    let raw = std::fs::read_to_string(&manifest_path)
        .map_err(|e| format!("Failed to read {}: {e}", manifest_path.display()))?;
    let parsed = webview2_hooks::extensions::parse_manifest_json(&raw)?;
    let folder_hint = dir
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(&parsed.name);
    let id = sanitize_extension_id(&format!("{}-{folder_hint}", parsed.name));
    Ok(manifest_to_installed_extension(id, parsed, dir))
}

pub(crate) fn install_archive_into_root(
    archive_path: &Path,
    install_root: &Path,
) -> Result<InstalledExtension, String> {
    let meta = std::fs::metadata(archive_path).map_err(|e| {
        format!(
            "Cannot read extension archive {}: {e}",
            archive_path.display()
        )
    })?;
    if !meta.is_file() {
        return Err(format!(
            "Extension archive is not a file: {}",
            archive_path.display()
        ));
    }
    if meta.len() > MAX_ARCHIVE_FILE_BYTES {
        return Err(format!(
            "Extension archive exceeds {} MB limit",
            MAX_ARCHIVE_FILE_BYTES / (1024 * 1024)
        ));
    }
    let bytes = std::fs::read(archive_path)
        .map_err(|e| format!("Failed to read archive {}: {e}", archive_path.display()))?;

    std::fs::create_dir_all(install_root)
        .map_err(|e| format!("Failed to create extensions directory: {e}"))?;

    let staging = install_root.join(format!(".staging-{}", Uuid::new_v4().simple()));
    if let Err(err) = webview2_hooks::extensions::extract_extension_archive(&bytes, &staging) {
        let _ = std::fs::remove_dir_all(&staging);
        return Err(err);
    }

    let manifest_raw = match std::fs::read_to_string(staging.join("manifest.json")) {
        Ok(s) => s,
        Err(e) => {
            let _ = std::fs::remove_dir_all(&staging);
            return Err(format!("manifest.json missing in archive: {e}"));
        }
    };
    let parsed = match webview2_hooks::extensions::parse_manifest_json(&manifest_raw) {
        Ok(m) => m,
        Err(e) => {
            let _ = std::fs::remove_dir_all(&staging);
            return Err(e);
        }
    };

    let id = sanitize_extension_id(&parsed.name);
    let final_dir = install_root.join(&id);
    if final_dir.exists() {
        let _ = std::fs::remove_dir_all(&final_dir);
    }
    if let Err(e) = std::fs::rename(&staging, &final_dir) {
        let _ = std::fs::remove_dir_all(&staging);
        return Err(format!(
            "Failed to finalize extension install directory: {e}"
        ));
    }

    Ok(manifest_to_installed_extension(id, parsed, &final_dir))
}

#[cfg(target_os = "windows")]
fn pick_extension_archive_dialog() -> Option<String> {
    use windows::core::HSTRING;
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
        COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::UI::Shell::{
        FileOpenDialog, IFileOpenDialog, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_NOCHANGEDIR,
        SIGDN_FILESYSPATH,
    };

    unsafe {
        let coinit = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let should_uninit = coinit.is_ok();
        let result = (|| -> Option<String> {
            let dialog: IFileOpenDialog =
                CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL).ok()?;
            let opts = dialog.GetOptions().ok()?;
            dialog
                .SetOptions(opts | FOS_FILEMUSTEXIST | FOS_FORCEFILESYSTEM | FOS_NOCHANGEDIR)
                .ok()?;
            let _ = dialog.SetTitle(&HSTRING::from("Select Extension Archive (.zip / .crx)"));
            dialog.Show(None).ok()?;
            let item = dialog.GetResult().ok()?;
            let pwstr = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
            let path = if pwstr.is_null() {
                None
            } else {
                pwstr.to_string().ok()
            };
            CoTaskMemFree(Some(pwstr.0 as *const core::ffi::c_void));
            path.filter(|s| !s.trim().is_empty())
        })();
        if should_uninit {
            CoUninitialize();
        }
        result
    }
}

#[cfg(not(target_os = "windows"))]
fn pick_extension_archive_dialog() -> Option<String> {
    None
}

fn upsert_extension_manifest_on_disk(
    data_dir: &Path,
    ext: InstalledExtension,
) -> Result<(InstalledExtension, ExtensionsManifest), String> {
    let manifest_path = data_dir.join("extensions.json");
    let mut manifest = std::fs::read_to_string(&manifest_path)
        .ok()
        .and_then(|s| serde_json::from_str::<ExtensionsManifest>(&s).ok())
        .unwrap_or_default();
    manifest.upsert(ext.clone());
    let json_bytes = serde_json::to_vec_pretty(&manifest)
        .map_err(|e| format!("Failed to serialize extensions manifest: {e}"))?;
    aether_core::storage::write_bytes_atomic(&manifest_path, &json_bytes)
        .map_err(|e| format!("Failed to save extensions manifest: {e}"))?;
    Ok((ext, manifest))
}

impl BrowserEngine {
    fn register_extension_with_live_webviews(&self, install_path: &Path) {
        let mut applied_ws = std::collections::HashSet::new();
        for (tid, wv) in &self.tab_webviews {
            if wv.is_private() {
                continue;
            }
            let ws_id = self
                .tabs
                .iter()
                .find(|t| &t.id == tid)
                .map(|t| t.workspace_id.as_str())
                .unwrap_or(self.active_workspace_id.as_str());
            if applied_ws.insert(ws_id.to_string()) {
                webview2_hooks::add_browser_extension(wv, install_path, |_| {});
            }
        }
    }

    fn toggle_extension_with_live_webviews(&self, id: &str, enabled: bool) {
        let mut applied_ws = std::collections::HashSet::new();
        for (tid, wv) in &self.tab_webviews {
            if wv.is_private() {
                continue;
            }
            let ws_id = self
                .tabs
                .iter()
                .find(|t| &t.id == tid)
                .map(|t| t.workspace_id.as_str())
                .unwrap_or(self.active_workspace_id.as_str());
            if applied_ws.insert(ws_id.to_string()) {
                webview2_hooks::set_browser_extension_enabled(wv, id, enabled, |_| {});
            }
        }
    }

    fn remove_extension_with_live_webviews(&self, id: &str) {
        let mut applied_ws = std::collections::HashSet::new();
        for (tid, wv) in &self.tab_webviews {
            if wv.is_private() {
                continue;
            }
            let ws_id = self
                .tabs
                .iter()
                .find(|t| &t.id == tid)
                .map(|t| t.workspace_id.as_str())
                .unwrap_or(self.active_workspace_id.as_str());
            if applied_ws.insert(ws_id.to_string()) {
                webview2_hooks::remove_browser_extension(wv, id, |_| {});
            }
        }
    }

    pub(super) fn handle_ipc_extensions_deferred(
        &self,
        msg: &IpcMessage,
        _window: &Window,
    ) -> Option<IpcReply> {
        let explicit_path = msg
            .args
            .first()
            .and_then(|v| {
                v.as_str()
                    .or_else(|| v.get("path").and_then(|p| p.as_str()))
            })
            .map(str::trim)
            .filter(|s| !s.is_empty());

        if explicit_path.is_some() {
            return None;
        }

        match msg.channel.as_str() {
            "extensions:install-unpacked" | "extensions:install-archive" => {
                let is_archive = msg.channel == "extensions:install-archive";
                let data_dir = self.storage_lock().data_dir().to_path_buf();
                let install_root = extensions_install_root(&data_dir);
                let proxy = self.proxy.clone();
                let ipc_id = msg.id.clone();
                let window_id = self.window_id;
                std::thread::spawn(move || {
                    let picked = if is_archive {
                        pick_extension_archive_dialog()
                    } else {
                        webview2_hooks::pick_folder_dialog_with_owner(None, None)
                    };
                    let Some(path_str) = picked else {
                        let _ = proxy.send_event(UserEvent::ResolveIpc {
                            id: ipc_id,
                            ok: true,
                            payload: json!({ "canceled": true }),
                        });
                        return;
                    };
                    let parsed = if is_archive {
                        install_archive_into_root(Path::new(&path_str), &install_root)
                    } else {
                        validate_and_parse_unpacked_extension_dir(Path::new(&path_str))
                    };
                    match parsed.and_then(|ext| upsert_extension_manifest_on_disk(&data_dir, ext)) {
                        Ok((ext, manifest)) => {
                            if let Some(wid) = window_id {
                                let _ = proxy.send_event(UserEvent::EmitEvent {
                                    window_id: wid,
                                    channel: "event:extensions-updated".to_string(),
                                    payload: json!(manifest),
                                });
                            }
                            let _ = proxy.send_event(UserEvent::ResolveIpc {
                                id: ipc_id,
                                ok: true,
                                payload: json!({
                                    "canceled": false,
                                    "extension": ext,
                                    "manifest": manifest,
                                }),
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
                });
                Some(IpcReply::Deferred)
            }
            _ => None,
        }
    }

    pub(super) fn handle_ipc_extensions(
        &mut self,
        channel: &str,
        args: &[Value],
    ) -> Option<Result<Value, String>> {
        if channel.starts_with("extensions:") {
            self.runtime.reload_extensions_manifest();
        }
        let res = match channel {
            "extensions:list" => Ok(json!(self.runtime.get_extensions())),
            "extensions:install-unpacked" => {
                let raw_path = args
                    .first()
                    .and_then(|v| {
                        v.as_str()
                            .or_else(|| v.get("path").and_then(|p| p.as_str()))
                    })
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                let Some(path_str) = raw_path else {
                    return Some(Err("Missing unpacked extension directory path".to_string()));
                };
                match validate_and_parse_unpacked_extension_dir(Path::new(path_str))
                    .and_then(|ext| self.runtime.upsert_extension(ext.clone()).map(|m| (ext, m)))
                {
                    Ok((ext, manifest)) => {
                        self.register_extension_with_live_webviews(Path::new(&ext.install_path));
                        self.emit("event:extensions-updated", json!(manifest));
                        Ok(json!({ "extension": ext, "manifest": manifest }))
                    }
                    Err(err) => Err(err),
                }
            }
            "extensions:install-archive" => {
                let raw_path = args
                    .first()
                    .and_then(|v| {
                        v.as_str()
                            .or_else(|| v.get("path").and_then(|p| p.as_str()))
                    })
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                let Some(path_str) = raw_path else {
                    return Some(Err("Missing extension archive path".to_string()));
                };
                let install_root = extensions_install_root(self.storage_lock().data_dir());
                match install_archive_into_root(Path::new(path_str), &install_root)
                    .and_then(|ext| self.runtime.upsert_extension(ext.clone()).map(|m| (ext, m)))
                {
                    Ok((ext, manifest)) => {
                        self.register_extension_with_live_webviews(Path::new(&ext.install_path));
                        self.emit("event:extensions-updated", json!(manifest));
                        Ok(json!({ "extension": ext, "manifest": manifest }))
                    }
                    Err(err) => Err(err),
                }
            }
            "extensions:toggle" => {
                let id = args
                    .first()
                    .and_then(|v| v.get("id").and_then(|s| s.as_str()))
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(String::from);
                let enabled = args
                    .first()
                    .and_then(|v| v.get("enabled").and_then(|b| b.as_bool()));
                match (id, enabled) {
                    (Some(id), Some(enabled)) => {
                        match self.runtime.set_extension_enabled(&id, enabled) {
                            Ok(manifest) => {
                                self.toggle_extension_with_live_webviews(&id, enabled);
                                self.emit("event:extensions-updated", json!(manifest));
                                Ok(json!(manifest))
                            }
                            Err(err) => Err(err),
                        }
                    }
                    _ => Err("Expected { id, enabled } for extensions:toggle".to_string()),
                }
            }
            "extensions:remove" => {
                let id = args
                    .first()
                    .and_then(|v| v.as_str().or_else(|| v.get("id").and_then(|s| s.as_str())))
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(String::from)
                    .unwrap_or_else(|| arg_str(args, 0));
                if id.trim().is_empty() {
                    return Some(Err("Missing extension id".to_string()));
                }
                let existing = self.runtime.get_extensions().get(&id).cloned();
                let Some(ext) = existing else {
                    return Some(Err(format!("Extension not found: {id}")));
                };
                self.remove_extension_with_live_webviews(&id);
                let install_root = extensions_install_root(self.storage_lock().data_dir());
                if !ext.install_path.is_empty() {
                    let install_path = Path::new(&ext.install_path);
                    if is_path_strictly_inside_root(install_path, &install_root) {
                        let _ = std::fs::remove_dir_all(install_path);
                    }
                }
                match self.runtime.remove_extension(&id) {
                    Ok(manifest) => {
                        self.emit("event:extensions-updated", json!(manifest));
                        Ok(json!(manifest))
                    }
                    Err(err) => Err(err),
                }
            }
            _ => return None,
        };
        Some(res)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        install_archive_into_root, is_path_strictly_inside_root,
        validate_and_parse_unpacked_extension_dir,
    };
    use aether_core::models::ExtensionPermission;
    use std::io::Write;
    use uuid::Uuid;

    fn make_zip_bytes(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut cd = Vec::new();
        for (name, data) in entries {
            let offset = out.len() as u32;
            // CRC32 IEEE
            let mut crc: u32 = 0xFFFF_FFFF;
            for &b in *data {
                crc ^= u32::from(b);
                for _ in 0..8 {
                    let mask = (crc & 1).wrapping_neg();
                    crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
                }
            }
            crc = !crc;
            let len = data.len() as u32;
            let nlen = name.len() as u16;
            // Local file header
            out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
            out.extend_from_slice(&20u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes()); // store
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&crc.to_le_bytes());
            out.extend_from_slice(&len.to_le_bytes());
            out.extend_from_slice(&len.to_le_bytes());
            out.extend_from_slice(&nlen.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(data);
            // Central directory entry
            cd.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
            cd.extend_from_slice(&20u16.to_le_bytes());
            cd.extend_from_slice(&20u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&crc.to_le_bytes());
            cd.extend_from_slice(&len.to_le_bytes());
            cd.extend_from_slice(&len.to_le_bytes());
            cd.extend_from_slice(&nlen.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u32.to_le_bytes());
            cd.extend_from_slice(&offset.to_le_bytes());
            cd.extend_from_slice(name.as_bytes());
        }
        let cd_off = out.len() as u32;
        let cd_size = cd.len() as u32;
        let count = entries.len() as u16;
        out.extend_from_slice(&cd);
        out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&count.to_le_bytes());
        out.extend_from_slice(&count.to_le_bytes());
        out.extend_from_slice(&cd_size.to_le_bytes());
        out.extend_from_slice(&cd_off.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out
    }

    #[test]
    fn path_containment_protects_external_dirs_and_root() {
        let base = std::env::temp_dir().join(format!("aether-ext-root-{}", Uuid::new_v4()));
        let ext_root = base.join("extensions");
        let inside = ext_root.join("my-ext");
        let outside = base.join("user-unpacked");
        std::fs::create_dir_all(&inside).unwrap();
        std::fs::create_dir_all(&outside).unwrap();

        assert!(is_path_strictly_inside_root(&inside, &ext_root));
        assert!(!is_path_strictly_inside_root(&ext_root, &ext_root));
        assert!(!is_path_strictly_inside_root(&outside, &ext_root));
        assert!(!is_path_strictly_inside_root(
            &inside.join("..").join("..").join("user-unpacked"),
            &ext_root
        ));

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn unpacked_and_archive_extension_validation_works() {
        let base = std::env::temp_dir().join(format!("aether-ext-test-{}", Uuid::new_v4()));
        let unpacked = base.join("unpacked-ext");
        std::fs::create_dir_all(&unpacked).unwrap();
        std::fs::write(
            unpacked.join("manifest.json"),
            r#"{"manifest_version":3,"name":"Test Ext","version":"1.2.0","permissions":["storage"]}"#,
        )
        .unwrap();

        let ext = validate_and_parse_unpacked_extension_dir(&unpacked).unwrap();
        assert_eq!(ext.name, "Test Ext");
        assert_eq!(ext.version, "1.2.0");
        assert_eq!(ext.permissions, vec![ExtensionPermission::Storage]);

        let zip_path = base.join("sample.zip");
        let zip_bytes = make_zip_bytes(&[(
            "manifest.json",
            br#"{"manifest_version":3,"name":"Zip Ext","version":"2.0.0","permissions":["tabs"]}"#,
        )]);
        let mut f = std::fs::File::create(&zip_path).unwrap();
        f.write_all(&zip_bytes).unwrap();
        drop(f);

        let root = base.join("extensions");
        let installed = install_archive_into_root(&zip_path, &root).unwrap();
        assert_eq!(installed.name, "Zip Ext");
        assert!(is_path_strictly_inside_root(
            std::path::Path::new(&installed.install_path),
            &root
        ));

        let bad_dir = base.join("missing");
        assert!(validate_and_parse_unpacked_extension_dir(&bad_dir).is_err());

        let _ = std::fs::remove_dir_all(&base);
    }
}
