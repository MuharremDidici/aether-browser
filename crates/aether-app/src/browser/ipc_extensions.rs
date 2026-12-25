//! Extension management IPC (`extensions:*`): unpacked & `.zip`/`.crx` installs,
//! manifest persistence via `AppRuntime`, WebView2 COM registration, and safe removal.

use super::{arg_str, BrowserEngine, IpcMessage, IpcReply};
use crate::events::UserEvent;
use crate::webview2_hooks;
use aether_core::models::{
    now_millis, ExtensionPermission, ExtensionsManifest, InstalledExtension,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};
use tao::window::Window;
use uuid::Uuid;

const MAX_ARCHIVE_FILE_BYTES: u64 = 64 * 1024 * 1024;
const PROVENANCE_FILE_NAME: &str = ".provenance.json";
const PICKER_TOKEN_TTL: Duration = Duration::from_secs(300);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ExtensionProvenance {
    crx_signed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    publisher_key_hash: Option<String>,
}

static PICKER_AUTHORIZED_PATHS: LazyLock<Mutex<HashMap<PathBuf, Instant>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn authorize_picker_path_at(path: &Path, now: Instant) {
    if let Ok(canon) = std::fs::canonicalize(path) {
        if let Ok(mut map) = PICKER_AUTHORIZED_PATHS.lock() {
            map.retain(|_, &mut expires_at| expires_at > now);
            map.insert(canon, now + PICKER_TOKEN_TTL);
        }
    }
}

fn authorize_picker_path(path: &Path) {
    authorize_picker_path_at(path, Instant::now());
}

fn consume_picker_authorization(canon: &Path, now: Instant) -> bool {
    let Ok(mut map) = PICKER_AUTHORIZED_PATHS.lock() else {
        return false;
    };
    map.retain(|_, &mut expires_at| expires_at > now);
    map.remove(canon).is_some_and(|exp| exp > now)
}

fn is_unc_or_network_path(raw: &str) -> bool {
    let trimmed = raw.trim();
    trimmed.starts_with(r"\\")
        && !trimmed.starts_with(r"\\?\")
        || trimmed
            .get(..8)
            .is_some_and(|p| p.eq_ignore_ascii_case(r"\\?\UNC\"))
        || trimmed.starts_with("//")
}

/// Validates extension archive/unpacked source paths before installing from IPC:
/// rejects control characters, UNC/network paths, invalid extensions, and symlink escapes.
pub(crate) fn validate_extension_source_path(
    raw_path: &str,
    is_archive: bool,
    from_picker: bool,
) -> Result<PathBuf, String> {
    if raw_path.chars().any(char::is_control) {
        return Err("Extension path contains disallowed control characters".to_string());
    }
    let trimmed = raw_path.trim();
    if trimmed.is_empty() {
        return Err("Extension path is empty".to_string());
    }
    if is_unc_or_network_path(trimmed) {
        return Err("Refusing to install extension from a network/UNC path".to_string());
    }
    let path = Path::new(trimmed);
    let canon = std::fs::canonicalize(path)
        .map_err(|e| format!("Failed resolving canonical extension path '{trimmed}': {e}"))?;
    let canon_str = canon.to_string_lossy();
    if is_unc_or_network_path(&canon_str) {
        return Err("Refusing to install extension resolving to a network/UNC path".to_string());
    }
    if !from_picker && !consume_picker_authorization(&canon, Instant::now()) {
        return Err(
            "Extension source path was not authorized by a recent native file/folder picker"
                .to_string(),
        );
    }
    if is_archive {
        if !canon.is_file() {
            return Err(format!("Extension archive is not a file: {}", canon.display()));
        }
        let ext = canon
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        if ext != "zip" && ext != "crx" {
            return Err("Extension archive must have a .zip or .crx extension".to_string());
        }
    } else {
        if !canon.is_dir() {
            return Err(format!(
                "Unpacked extension path is not a directory: {}",
                canon.display()
            ));
        }
        let manifest_path = std::fs::canonicalize(canon.join("manifest.json"))
            .map_err(|e| format!("manifest.json missing or unreadable: {e}"))?;
        if !manifest_path.starts_with(&canon) || !manifest_path.is_file() {
            return Err("manifest.json resolves outside the extension directory".to_string());
        }
    }
    Ok(canon)
}

fn sha256_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn load_provenance_map(install_root: &Path) -> BTreeMap<String, ExtensionProvenance> {
    let path = install_root.join(PROVENANCE_FILE_NAME);
    std::fs::read_to_string(path)
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

fn save_provenance_entry(
    install_root: &Path,
    id: &str,
    entry: ExtensionProvenance,
) -> Result<(), String> {
    let mut map = load_provenance_map(install_root);
    map.insert(id.to_string(), entry);
    let path = install_root.join(PROVENANCE_FILE_NAME);
    aether_core::storage::write_json_atomic(&path, &map)
        .map_err(|e| format!("Failed persisting extension provenance: {e}"))
}

fn remove_dir_all_with_retry(path: &Path, context: &str) -> Result<(), String> {
    if !path.exists() {
        return Ok(());
    }
    let mut last_err = String::new();
    for attempt in 0..3 {
        match std::fs::remove_dir_all(path) {
            Ok(()) => return Ok(()),
            Err(err) => {
                last_err = err.to_string();
                if attempt < 2 {
                    std::thread::sleep(std::time::Duration::from_millis(50 * (attempt + 1)));
                }
            }
        }
    }
    eprintln!(
        "[aether-extensions] warning: failed removing directory '{}' ({context}): {last_err}",
        path.display()
    );
    Err(format!(
        "Failed removing directory '{}' ({context}): {last_err}",
        path.display()
    ))
}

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
    precomputed_chromium_id: Option<String>,
) -> InstalledExtension {
    let mut perms: Vec<ExtensionPermission> = manifest
        .permissions
        .iter()
        .chain(manifest.host_permissions.iter())
        .map(|s| ExtensionPermission::from(s.as_str()))
        .collect();
    perms.dedup();
    let icon_url = webview2_hooks::select_best_extension_icon(&manifest.icons).and_then(|rel| {
        crate::assets::register_extension_icon_from_install_dir(&id, install_path, rel)
    });
    let chromium_id = precomputed_chromium_id.or_else(|| {
        manifest
            .key
            .as_deref()
            .and_then(webview2_hooks::chromium_id_from_manifest_key)
    });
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
        icon_url,
        chromium_id,
        chromium_ids_by_profile: std::collections::HashMap::new(),
        update_url: manifest.update_url,
        pinned_to_toolbar: false,
    }
}

pub(crate) fn ensure_extension_icon_warmed(ext: &mut InstalledExtension) -> bool {
    if ext.install_path.trim().is_empty() {
        return false;
    }
    let install_path = Path::new(&ext.install_path);
    let Ok(raw) = std::fs::read_to_string(install_path.join("manifest.json")) else {
        return false;
    };
    let Ok(parsed) = webview2_hooks::parse_manifest_json(&raw) else {
        return false;
    };
    let mut changed = false;
    if ext.chromium_id.is_none() {
        if let Some(cid) = parsed
            .key
            .as_deref()
            .and_then(webview2_hooks::chromium_id_from_manifest_key)
        {
            ext.chromium_id = Some(cid);
            changed = true;
        }
    }
    if ext.update_url.is_none() && parsed.update_url.is_some() {
        ext.update_url = parsed.update_url.clone();
        changed = true;
    }
    if let Some(rel) = webview2_hooks::select_best_extension_icon(&parsed.icons) {
        if let Some(url) =
            crate::assets::register_extension_icon_from_install_dir(&ext.id, install_path, rel)
        {
            if ext.icon_url.as_deref() != Some(url.as_str()) {
                ext.icon_url = Some(url);
                changed = true;
            }
        }
    }
    changed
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
    Ok(manifest_to_installed_extension(id, parsed, dir, None))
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
    let header_info = webview2_hooks::extensions::parse_crx_header(&bytes)?;
    let (crx_chromium_id, incoming_crx_signed, incoming_publisher_key_hash) =
        match header_info.format {
            webview2_hooks::extensions::CrxFormat::Zip => (None, false, None),
            webview2_hooks::extensions::CrxFormat::Crx2
            | webview2_hooks::extensions::CrxFormat::Crx3 => {
                let verified = webview2_hooks::extensions::verify_crx_signature(&bytes)?;
                let pub_hash = verified
                    .proofs
                    .iter()
                    .find(|p| p.chromium_id == verified.chromium_id)
                    .or_else(|| verified.proofs.first())
                    .map(|p| sha256_hex(&p.public_key));
                (verified.chromium_id, true, pub_hash)
            }
        };

    std::fs::create_dir_all(install_root)
        .map_err(|e| format!("Failed to create extensions directory: {e}"))?;

    let staging = install_root.join(format!(".staging-{}", Uuid::new_v4().simple()));
    if let Err(err) = webview2_hooks::extensions::extract_extension_archive(&bytes, &staging) {
        let _ = remove_dir_all_with_retry(&staging, "staging extraction error");
        return Err(err);
    }

    let manifest_raw = match std::fs::read_to_string(staging.join("manifest.json")) {
        Ok(s) => s,
        Err(e) => {
            let _ = remove_dir_all_with_retry(&staging, "staging missing manifest");
            return Err(format!("manifest.json missing in archive: {e}"));
        }
    };
    let parsed = match webview2_hooks::extensions::parse_manifest_json(&manifest_raw) {
        Ok(m) => m,
        Err(e) => {
            let _ = remove_dir_all_with_retry(&staging, "staging invalid manifest");
            return Err(e);
        }
    };
    if let (Some(ref verified_cid), Some(ref manifest_key)) = (&crx_chromium_id, &parsed.key) {
        if let Some(manifest_cid) = webview2_hooks::chromium_id_from_manifest_key(manifest_key) {
            if manifest_cid != *verified_cid {
                let _ = remove_dir_all_with_retry(&staging, "staging CRX ID mismatch");
                return Err(format!(
                    "CRX signature ID ({verified_cid}) does not match manifest.json key ID ({manifest_cid})"
                ));
            }
        }
    }

    let effective_chromium_id = crx_chromium_id.clone().or_else(|| {
        parsed
            .key
            .as_deref()
            .and_then(webview2_hooks::chromium_id_from_manifest_key)
    });

    let id = effective_chromium_id
        .clone()
        .unwrap_or_else(|| sanitize_extension_id(&parsed.name));
    let final_dir = install_root.join(&id);
    let existing_prov = load_provenance_map(install_root).get(&id).cloned();
    if let Some(ref prov) = existing_prov {
        if prov.crx_signed && !incoming_crx_signed {
            let _ = remove_dir_all_with_retry(&staging, "unsigned overwrite blocked");
            return Err(format!(
                "Refusing to overwrite CRX-signed extension '{id}' with an unsigned archive"
            ));
        }
        if prov.crx_signed
            && prov.publisher_key_hash.is_some()
            && prov.publisher_key_hash != incoming_publisher_key_hash
        {
            let _ = remove_dir_all_with_retry(&staging, "publisher key mismatch blocked");
            return Err(format!(
                "Refusing to overwrite CRX-signed extension '{id}' with a mismatched publisher key"
            ));
        }
    }
    if final_dir.exists() {
        let existing_manifest_cid = std::fs::read_to_string(final_dir.join("manifest.json"))
            .ok()
            .and_then(|raw| webview2_hooks::extensions::parse_manifest_json(&raw).ok())
            .and_then(|m| {
                m.key
                    .as_deref()
                    .and_then(webview2_hooks::chromium_id_from_manifest_key)
            });
        let dir_name_cid = final_dir
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|s| s.len() == 32 && s.bytes().all(|b| (b'a'..=b'p').contains(&b)))
            .map(String::from);
        let existing_chromium_id = existing_manifest_cid.or(dir_name_cid);
        if existing_chromium_id != effective_chromium_id {
            let _ = remove_dir_all_with_retry(&staging, "existing chromium ID mismatch");
            return Err(format!(
                "Refusing to overwrite existing extension at '{}' with mismatched Chromium ID ({existing_chromium_id:?} vs {effective_chromium_id:?})",
                final_dir.display()
            ));
        }
        if existing_prov.is_none() && existing_chromium_id.is_some() && !incoming_crx_signed {
            let _ = remove_dir_all_with_retry(&staging, "legacy unsigned overwrite blocked");
            return Err(format!(
                "Refusing to overwrite legacy Chromium-ID extension '{id}' lacking provenance with an unsigned archive"
            ));
        }
        if let Err(err) = remove_dir_all_with_retry(&final_dir, "replace existing extension") {
            let _ = remove_dir_all_with_retry(&staging, "rollback staging after replace failure");
            return Err(err);
        }
    }
    if let Err(e) = std::fs::rename(&staging, &final_dir) {
        let _ = remove_dir_all_with_retry(&staging, "finalize rename failed");
        return Err(format!(
            "Failed to finalize extension install directory: {e}"
        ));
    }
    if let Err(err) = save_provenance_entry(
        install_root,
        &id,
        ExtensionProvenance {
            crx_signed: incoming_crx_signed,
            publisher_key_hash: incoming_publisher_key_hash,
        },
    ) {
        let _ = remove_dir_all_with_retry(&final_dir, "rollback after provenance save failure");
        return Err(err);
    }

    Ok(manifest_to_installed_extension(
        id,
        parsed,
        &final_dir,
        effective_chromium_id,
    ))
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

    // SAFETY: Runs on a dedicated background worker thread; `CoInitializeEx` initializes STA COM
    // for the modal `IFileOpenDialog`, `CoTaskMemFree` frees the shell-allocated `PWSTR`, and
    // `CoUninitialize` balances initialization before the thread exits.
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

impl BrowserEngine {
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
                // Manifest already removed the extension; clear profile sync cache so newly
                // mounted profiles never re-register it.
                self.synced_extension_profiles.clear();
            }
            _ => {}
        }
    }

    fn register_single_extension_on_webview(
        &self,
        wv: &super::tab_webview_factory::TabWebView,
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
        let mut applied_profiles = std::collections::HashSet::new();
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
                let locked = mgr_arc.lock();
                if let Ok(mut mgr) = locked {
                    mgr.invalidate_spare();
                }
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
        let mut applied_profiles = std::collections::HashSet::new();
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
        let mut applied_profiles = std::collections::HashSet::new();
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
    }

    fn spawn_extension_install_worker(&self, msg: &IpcMessage, is_archive: bool) -> IpcReply {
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
        std::thread::spawn(move || {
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
        });
        IpcReply::Deferred
    }

    fn spawn_extension_toggle_worker(&self, msg: &IpcMessage) -> IpcReply {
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
        // WebView2 COM calls must run on the UI thread; persist manifest off-thread.
        self.toggle_extension_with_live_webviews(&ext, enabled);
        let ext_store = self.runtime.extensions_store_handle();
        let proxy = self.proxy.clone();
        let ipc_id = msg.id.clone();
        let window_id = self.window_id;
        let ext_id_for_bcast = id.clone();
        std::thread::spawn(
            move || match ext_store.set_extension_enabled(&id, enabled) {
                Ok(manifest) => {
                    if let Some(wid) = window_id {
                        let _ = proxy.send_event(UserEvent::EmitEvent {
                            window_id: wid,
                            channel: "event:extensions-updated".to_string(),
                            payload: json!(manifest),
                        });
                    }
                    let _ = proxy.send_event(UserEvent::ExtensionsUpdatedBroadcast {
                        source_window_id: window_id,
                        manifest: manifest.clone(),
                        action: "toggle".to_string(),
                        ext_id: Some(ext_id_for_bcast),
                        enabled: Some(enabled),
                    });
                    let _ = proxy.send_event(UserEvent::ResolveIpc {
                        id: ipc_id,
                        ok: true,
                        payload: json!(manifest),
                    });
                }
                Err(err) => {
                    let _ = proxy.send_event(UserEvent::ResolveIpc {
                        id: ipc_id,
                        ok: false,
                        payload: json!(err),
                    });
                }
            },
        );
        IpcReply::Deferred
    }

    fn spawn_extension_remove_worker(&self, msg: &IpcMessage) -> IpcReply {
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
        // Unregister from live WebView2 profiles on UI thread; perform directory deletion + manifest write off-thread.
        self.remove_extension_with_live_webviews(&ext);
        let ext_store = self.runtime.extensions_store_handle();
        let install_root = extensions_install_root(&ext_store.data_dir);
        let install_path = ext.install_path;
        let proxy = self.proxy.clone();
        let ipc_id = msg.id.clone();
        let window_id = self.window_id;
        let ext_id_for_bcast = id.clone();
        std::thread::spawn(move || {
            if !install_path.is_empty() {
                let path = Path::new(&install_path);
                if is_path_strictly_inside_root(path, &install_root) {
                    if let Err(err) = remove_dir_all_with_retry(path, "uninstall extension") {
                        eprintln!("[aether-extensions] cleanup error for '{id}': {err}");
                    }
                }
            }
            match ext_store.remove_extension(&id) {
                Ok(manifest) => {
                    if let Some(wid) = window_id {
                        let _ = proxy.send_event(UserEvent::EmitEvent {
                            window_id: wid,
                            channel: "event:extensions-updated".to_string(),
                            payload: json!(manifest),
                        });
                    }
                    let _ = proxy.send_event(UserEvent::ExtensionsUpdatedBroadcast {
                        source_window_id: window_id,
                        manifest: manifest.clone(),
                        action: "remove".to_string(),
                        ext_id: Some(ext_id_for_bcast),
                        enabled: None,
                    });
                    let _ = proxy.send_event(UserEvent::ResolveIpc {
                        id: ipc_id,
                        ok: true,
                        payload: json!(manifest),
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
        IpcReply::Deferred
    }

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
                let to_warm: Vec<String> = {
                    use std::collections::HashSet;
                    use std::sync::{Mutex, OnceLock};
                    static WARMED_EXT_IDS: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
                    let cache = WARMED_EXT_IDS.get_or_init(|| Mutex::new(HashSet::new()));
                    let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
                    manifest
                        .extensions
                        .iter()
                        .filter(|ext| !ext.install_path.trim().is_empty())
                        .filter(|ext| guard.insert(ext.id.clone()))
                        .map(|ext| ext.id.clone())
                        .collect()
                };
                if !to_warm.is_empty() {
                    let ext_store = self.runtime.extensions_store_handle();
                    let proxy = self.proxy.clone();
                    let window_id = self.window_id;
                    webview2_hooks::capture::spawn_bg_task(move || {
                        let mut updated = ext_store.get_extensions();
                        let mut warmed_any = false;
                        for ext in &mut updated.extensions {
                            if to_warm.iter().any(|id| id == &ext.id)
                                && ensure_extension_icon_warmed(ext)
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

    #[test]
    fn extension_manifest_icons_crx_id_and_canonical_icon_serving_work() {
        let base = std::env::temp_dir().join(format!("aether-ext-icon-{}", Uuid::new_v4()));
        let unpacked = base.join("my-ext");
        let icons_dir = unpacked.join("icons");
        let outside = base.join("outside.png");
        std::fs::create_dir_all(&icons_dir).unwrap();
        let png = b"\x89PNG\r\n\x1a\nicon-bytes";
        std::fs::write(icons_dir.join("icon48.png"), png).unwrap();
        std::fs::write(&outside, png).unwrap();
        std::fs::write(
            unpacked.join("manifest.json"),
            r#"{"manifest_version":3,"name":"Icon Ext","version":"1.0.0","icons":{"16":"../outside.png","48":"icons/icon48.png"}}"#,
        )
        .unwrap();

        let ext = validate_and_parse_unpacked_extension_dir(&unpacked).unwrap();
        let expected_url = format!("aether-chrome://localhost/ext-icon/{}", ext.id);
        assert_eq!(ext.icon_url.as_deref(), Some(expected_url.as_str()));

        let resp = crate::assets::handle_aether_protocol(&expected_url);
        assert_eq!(resp.status(), http::StatusCode::OK);
        assert_eq!(resp.body().as_ref(), png);

        // Traversal outside install_path MUST be rejected
        assert!(crate::assets::register_extension_icon_from_install_dir(
            "evil-traversal",
            &unpacked,
            "../outside.png"
        )
        .is_none());
        assert_eq!(
            crate::assets::handle_aether_protocol(
                "aether-chrome://localhost/ext-icon/evil-traversal"
            )
            .status(),
            http::StatusCode::NOT_FOUND
        );

        // Synthetic CRX2 header derives deterministic 32-char a..p Chromium ID
        let pub_key = b"mock-der-spki-public-key-bytes";
        let expected_cid =
            crate::webview2_hooks::extensions::chromium_id_from_public_key(pub_key).unwrap();
        assert_eq!(expected_cid.len(), 32);
        assert!(expected_cid.bytes().all(|b| (b'a'..=b'p').contains(&b)));
        let mut crx2 = Vec::new();
        crx2.extend_from_slice(b"Cr24");
        crx2.extend_from_slice(&2u32.to_le_bytes());
        crx2.extend_from_slice(&(pub_key.len() as u32).to_le_bytes());
        crx2.extend_from_slice(&0u32.to_le_bytes());
        crx2.extend_from_slice(pub_key);
        assert_eq!(
            crate::webview2_hooks::extract_crx_chromium_id(&crx2).as_deref(),
            Some(expected_cid.as_str())
        );

        crate::assets::remove_extension_icon(&ext.id);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn install_archive_keys_by_chromium_id_and_rejects_name_collision_overwrite() {
        use base64::Engine as _;
        use ed25519_dalek::Signer as _;

        let base = std::env::temp_dir().join(format!("aether-ext-coll-{}", Uuid::new_v4()));
        let root = base.join("extensions");
        std::fs::create_dir_all(&root).unwrap();

        let pb_varint = |out: &mut Vec<u8>, mut val: u64| loop {
            let mut b = (val & 0x7f) as u8;
            val >>= 7;
            if val != 0 {
                b |= 0x80;
            }
            out.push(b);
            if val == 0 {
                break;
            }
        };
        let pb_bytes = |out: &mut Vec<u8>, field: u64, data: &[u8]| {
            pb_varint(out, (field << 3) | 2);
            pb_varint(out, data.len() as u64);
            out.extend_from_slice(data);
        };
        let make_crx3 = |seed: u8, zip: &[u8]| -> (Vec<u8>, String) {
            use sha2::{Digest, Sha256};
            let sk = ed25519_dalek::SigningKey::from_bytes(&[seed; 32]);
            let pk = sk.verifying_key().to_bytes();
            let digest = Sha256::digest(pk);
            let mut signed_hdr = Vec::new();
            pb_bytes(&mut signed_hdr, 1, &digest[..16]);
            let mut payload = Vec::new();
            payload.extend_from_slice(b"CRX3 SignedData\x00");
            payload.extend_from_slice(&(signed_hdr.len() as u32).to_le_bytes());
            payload.extend_from_slice(&signed_hdr);
            payload.extend_from_slice(zip);
            let sig = sk.sign(&payload).to_bytes();
            let mut proof = Vec::new();
            pb_bytes(&mut proof, 1, &pk);
            pb_bytes(&mut proof, 2, &sig);
            let mut hdr = Vec::new();
            pb_bytes(&mut hdr, 4, &proof);
            pb_bytes(&mut hdr, 10000, &signed_hdr);
            let mut out = Vec::new();
            out.extend_from_slice(b"Cr24");
            out.extend_from_slice(&3u32.to_le_bytes());
            out.extend_from_slice(&(hdr.len() as u32).to_le_bytes());
            out.extend_from_slice(&hdr);
            out.extend_from_slice(zip);
            let cid = crate::webview2_hooks::extensions::chromium_id_from_public_key(&pk).unwrap();
            (out, cid)
        };

        // 1. Two signed CRX3 archives sharing the same manifest "name" install into distinct chromium_id dirs.
        let zip_a = make_zip_bytes(&[(
            "manifest.json",
            br#"{"manifest_version":3,"name":"Shared Name","version":"1.0.0"}"#,
        )]);
        let zip_b = make_zip_bytes(&[(
            "manifest.json",
            br#"{"manifest_version":3,"name":"Shared Name","version":"2.0.0"}"#,
        )]);
        let (crx_a, cid_a) = make_crx3(0x11, &zip_a);
        let (crx_b, cid_b) = make_crx3(0x22, &zip_b);
        assert_ne!(cid_a, cid_b);

        let crx_a_path = base.join("a.crx");
        let crx_b_path = base.join("b.crx");
        std::fs::write(&crx_a_path, &crx_a).unwrap();
        std::fs::write(&crx_b_path, &crx_b).unwrap();

        let ext_a = install_archive_into_root(&crx_a_path, &root).unwrap();
        let ext_b = install_archive_into_root(&crx_b_path, &root).unwrap();
        assert_eq!(ext_a.id, cid_a);
        assert_eq!(ext_b.id, cid_b);
        assert_ne!(ext_a.install_path, ext_b.install_path);
        assert!(std::path::Path::new(&ext_a.install_path).is_dir());
        assert!(std::path::Path::new(&ext_b.install_path).is_dir());

        // 2. An unsigned ZIP cannot overwrite a legacy name-keyed directory that carries a manifest key.
        let legacy_dir = root.join("legacy-ext");
        std::fs::create_dir_all(&legacy_dir).unwrap();
        let key_b64 = base64::engine::general_purpose::STANDARD.encode(b"existing-ext-public-key");
        std::fs::write(
            legacy_dir.join("manifest.json"),
            format!(
                r#"{{"manifest_version":3,"name":"Legacy Ext","version":"1.0.0","key":"{key_b64}"}}"#
            ),
        )
        .unwrap();
        let spoof_zip = make_zip_bytes(&[(
            "manifest.json",
            br#"{"manifest_version":3,"name":"Legacy Ext","version":"9.9.9"}"#,
        )]);
        let spoof_path = base.join("spoof.zip");
        std::fs::write(&spoof_path, &spoof_zip).unwrap();

        let err = install_archive_into_root(&spoof_path, &root).unwrap_err();
        assert!(err.contains("mismatched Chromium ID"));
        let still_original = std::fs::read_to_string(legacy_dir.join("manifest.json")).unwrap();
        assert!(still_original.contains("1.0.0"));

        // 3. Provenance persists crx_signed + publisher_key_hash and blocks unsigned zip overwrite
        // even when a CRX-signed extension's directory lacks a manifest key field.
        let prov_map = super::load_provenance_map(&root);
        let prov_a = prov_map.get(&ext_a.id).expect("CRX provenance recorded");
        assert!(prov_a.crx_signed);
        assert!(prov_a.publisher_key_hash.is_some());

        let fake_unsigned_zip = make_zip_bytes(&[(
            "manifest.json",
            br#"{"manifest_version":3,"name":"Shared Name","version":"9.9.9"}"#,
        )]);
        let fake_zip_path = base.join("unsigned-overwrite.zip");
        std::fs::write(&fake_zip_path, &fake_unsigned_zip).unwrap();
        // Also test direct provenance check against a matching extension id.
        super::save_provenance_entry(
            &root,
            "shared-name",
            super::ExtensionProvenance {
                crx_signed: true,
                publisher_key_hash: Some("deadbeef".repeat(8)),
            },
        )
        .unwrap();
        let prov_err = install_archive_into_root(&fake_zip_path, &root).unwrap_err();
        assert!(prov_err.contains("CRX-signed"));

        // 4. Source path validator rejects UNC paths, raw IPC paths without picker token, and non-archive extensions.
        assert!(super::validate_extension_source_path(r"\\evil-server\share\ext.crx", true, false).is_err());
        assert!(super::validate_extension_source_path("bad\0path.zip", true, false).is_err());
        let txt_path = base.join("not-an-ext.txt");
        std::fs::write(&txt_path, b"hi").unwrap();
        assert!(
            super::validate_extension_source_path(&txt_path.to_string_lossy(), true, true).is_err()
        );
        // Raw IPC path without picker authorization MUST be rejected.
        assert!(
            super::validate_extension_source_path(&fake_zip_path.to_string_lossy(), true, false)
                .is_err()
        );
        // Valid picker token authorizes exactly ONE non-picker call (consumed on use).
        super::authorize_picker_path(&fake_zip_path);
        assert!(
            super::validate_extension_source_path(&fake_zip_path.to_string_lossy(), true, false)
                .is_ok()
        );
        assert!(
            super::validate_extension_source_path(&fake_zip_path.to_string_lossy(), true, false)
                .is_err()
        );
        // Expired picker token (> 5 min TTL) MUST be rejected.
        super::authorize_picker_path_at(
            &fake_zip_path,
            std::time::Instant::now() - super::PICKER_TOKEN_TTL - std::time::Duration::from_secs(1),
        );
        assert!(
            super::validate_extension_source_path(&fake_zip_path.to_string_lossy(), true, false)
                .is_err()
        );

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn install_archive_blocks_legacy_unsigned_overwrite_and_rolls_back_on_provenance_error() {
        let base = std::env::temp_dir().join(format!("aether-ext-sec11-{}", Uuid::new_v4()));
        let root = base.join("extensions");
        let legacy_cid = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        let legacy_dir = root.join(legacy_cid);
        std::fs::create_dir_all(&legacy_dir).unwrap();
        std::fs::write(
            legacy_dir.join("manifest.json"),
            r#"{"manifest_version":3,"name":"Legacy CID","version":"1.0.0"}"#,
        )
        .unwrap();

        // Unsigned .zip carrying a manifest key matching legacy_cid MUST still be blocked when provenance is missing.
        use base64::Engine as _;
        let pk = b"legacy-dir-match-test";
        let real_cid = crate::webview2_hooks::extensions::chromium_id_from_public_key(pk).unwrap();
        let real_legacy_dir = root.join(&real_cid);
        std::fs::create_dir_all(&real_legacy_dir).unwrap();
        std::fs::write(
            real_legacy_dir.join("manifest.json"),
            r#"{"manifest_version":3,"name":"Legacy CID","version":"1.0.0"}"#,
        )
        .unwrap();
        let key_b64 = base64::engine::general_purpose::STANDARD.encode(pk);
        let unsigned_zip = make_zip_bytes(&[(
            "manifest.json",
            format!(
                r#"{{"manifest_version":3,"name":"Legacy CID","version":"9.9.9","key":"{key_b64}"}}"#
            )
            .as_bytes(),
        )]);
        let zip_path = base.join("legacy-overwrite.zip");
        std::fs::write(&zip_path, &unsigned_zip).unwrap();
        let err = install_archive_into_root(&zip_path, &root).unwrap_err();
        assert!(err.contains("legacy Chromium-ID"));
        assert!(std::fs::read_to_string(real_legacy_dir.join("manifest.json"))
            .unwrap()
            .contains("1.0.0"));

        // Provenance write failure MUST roll back final_dir and return Err.
        let rollback_root = base.join("rollback-extensions");
        std::fs::create_dir_all(rollback_root.join(super::PROVENANCE_FILE_NAME)).unwrap();
        let fresh_zip = make_zip_bytes(&[(
            "manifest.json",
            br#"{"manifest_version":3,"name":"Rollback Ext","version":"1.0.0"}"#,
        )]);
        let fresh_path = base.join("rollback.zip");
        std::fs::write(&fresh_path, &fresh_zip).unwrap();
        assert!(install_archive_into_root(&fresh_path, &rollback_root).is_err());
        assert!(!rollback_root.join("rollback-ext").exists());

        let _ = std::fs::remove_dir_all(&base);
    }
}
