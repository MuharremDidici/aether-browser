//! Archive/unpacked extension parsing, single-handle bounded archive reads,
//! provenance persistence, and native file picker dialog.

use super::validation::{remove_dir_all_with_retry, sanitize_extension_id, sha256_hex};
use crate::webview2_hooks;
use aether_core::models::{now_millis, ExtensionPermission, InstalledExtension};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::OpenOptions;
use std::io::Read;
use std::path::Path;
use uuid::Uuid;

pub(super) const MAX_ARCHIVE_FILE_BYTES: u64 = 64 * 1024 * 1024;
pub(super) const PROVENANCE_FILE_NAME: &str = ".provenance.json";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ExtensionProvenance {
    pub(super) crx_signed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) publisher_key_hash: Option<String>,
}

pub(super) fn load_provenance_map(install_root: &Path) -> BTreeMap<String, ExtensionProvenance> {
    let path = install_root.join(PROVENANCE_FILE_NAME);
    std::fs::read_to_string(path)
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

pub(super) fn save_provenance_entry(
    install_root: &Path,
    id: &str,
    entry: ExtensionProvenance,
) -> Result<(), String> {
    let mut map = load_provenance_map(install_root);
    map.insert(id.to_string(), entry);
    let path = install_root.join(PROVENANCE_FILE_NAME);
    aether_core::storage::write_json_atomic(&path, &map)
        .map_err(|e| format!("Failed persisting extension provenance: {e}"))?;
    if let Err(err) = aether_core::storage::harden_sensitive_file(&path) {
        eprintln!(
            "[aether-extensions] warning: could not harden ACL on {}: {err}",
            path.display()
        );
    }
    Ok(())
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

pub(super) fn ensure_extension_icon_warmed(ext: &mut InstalledExtension) -> bool {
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

/// Reads an extension archive strictly from a single open file handle (no metadata->read TOCTOU),
/// enforcing `MAX_ARCHIVE_FILE_BYTES`.
pub(super) fn read_archive_bounded(archive_path: &Path, max_bytes: u64) -> Result<Vec<u8>, String> {
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_SHARE_READ (1): prevent concurrent writers/renames while reading the archive.
        opts.share_mode(1);
    }
    let file = opts.open(archive_path).map_err(|e| {
        format!(
            "Cannot open extension archive {}: {e}",
            archive_path.display()
        )
    })?;
    let meta = file.metadata().map_err(|e| {
        format!(
            "Cannot inspect extension archive {}: {e}",
            archive_path.display()
        )
    })?;
    if !meta.is_file() {
        return Err(format!(
            "Extension archive is not a file: {}",
            archive_path.display()
        ));
    }
    if meta.len() > max_bytes {
        return Err(format!(
            "Extension archive exceeds {} MB limit",
            max_bytes / (1024 * 1024)
        ));
    }
    let mut bytes = Vec::with_capacity((meta.len() as usize).min(1024 * 1024));
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|e| format!("Failed to read archive {}: {e}", archive_path.display()))?;
    if (bytes.len() as u64) > max_bytes {
        return Err(format!(
            "Extension archive exceeds {} MB limit",
            max_bytes / (1024 * 1024)
        ));
    }
    Ok(bytes)
}

pub(crate) fn install_archive_into_root(
    archive_path: &Path,
    install_root: &Path,
) -> Result<InstalledExtension, String> {
    let bytes = read_archive_bounded(archive_path, MAX_ARCHIVE_FILE_BYTES)?;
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

    // Fail closed if manifest.key is present but invalid Base64 (cannot silently skip ID check).
    let manifest_key_cid = match parsed.key.as_deref() {
        Some(manifest_key) => match webview2_hooks::chromium_id_from_manifest_key(manifest_key) {
            Some(cid) => Some(cid),
            None => {
                let _ = remove_dir_all_with_retry(&staging, "staging invalid manifest key");
                return Err(
                    "Extension manifest.json contains an invalid Base64 key; refusing install"
                        .to_string(),
                );
            }
        },
        None => None,
    };
    if let (Some(ref verified_cid), Some(ref manifest_cid)) = (&crx_chromium_id, &manifest_key_cid)
    {
        if manifest_cid != verified_cid {
            let _ = remove_dir_all_with_retry(&staging, "staging CRX ID mismatch");
            return Err(format!(
                "CRX signature ID ({verified_cid}) does not match manifest.json key ID ({manifest_cid})"
            ));
        }
    }

    let effective_chromium_id = crx_chromium_id.clone().or(manifest_key_cid);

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
pub(super) fn pick_extension_archive_dialog() -> Option<String> {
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
pub(super) fn pick_extension_archive_dialog() -> Option<String> {
    None
}
