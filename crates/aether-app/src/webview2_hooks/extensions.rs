//! Chrome / MV3 WebExtensions loader for Aether Browser.
//!
//! Includes:
//! - Pure-Rust CRX2/CRX3 (`Cr24`) + ZIP (Store / Deflate via `flate2`) extractor with strict
//!   zip-slip, symlink, file-count (2,048), and uncompressed-size (64 MB) bounds.
//! - `manifest.json` parser (`ExtensionManifest` / `InstalledExtension`) supporting MV2 & MV3.
//! - WebView2 COM wrappers for `ICoreWebView2Profile7::{AddBrowserExtension, GetBrowserExtensions}`
//!   and `ICoreWebView2BrowserExtension::{Enable, Remove}`.

#![allow(dead_code)]

use flate2::read::DeflateDecoder;
use flate2::Crc;
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// Maximum cumulative uncompressed size allowed for a single extension archive (64 MB).
pub const MAX_EXTENSION_UNCOMPRESSED_BYTES: usize = 64 * 1024 * 1024;

/// Maximum number of entries allowed inside a single extension archive.
pub const MAX_EXTENSION_FILES: usize = 2_048;

/// Parsed Chrome WebExtension `manifest.json` metadata (MV2 / MV3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtensionManifest {
    pub name: String,
    pub version: String,
    pub manifest_version: u8,
    pub description: String,
    pub permissions: Vec<String>,
    pub host_permissions: Vec<String>,
}

/// Persisted / installed extension descriptor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstalledExtension {
    pub id: String,
    pub name: String,
    pub version: String,
    pub manifest_version: u8,
    pub description: String,
    pub permissions: Vec<String>,
    pub host_permissions: Vec<String>,
    pub enabled: bool,
    pub install_path: PathBuf,
}

/// Live WebView2 extension descriptor queried from `ICoreWebView2Profile7`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrowserExtensionInfo {
    pub id: String,
    pub name: String,
    pub enabled: bool,
}

/// Strips a CRX2 or CRX3 (`Cr24`) header if present and returns the underlying ZIP byte slice.
pub fn strip_crx_header(archive_bytes: &[u8]) -> Result<&[u8], String> {
    if archive_bytes.len() >= 4 && &archive_bytes[..4] == b"Cr24" {
        if archive_bytes.len() < 12 {
            return Err("Truncated CRX header".to_string());
        }
        let version = u32::from_le_bytes([
            archive_bytes[4],
            archive_bytes[5],
            archive_bytes[6],
            archive_bytes[7],
        ]);
        match version {
            2 => {
                if archive_bytes.len() < 16 {
                    return Err("Truncated CRX2 header".to_string());
                }
                let pub_key_len = u32::from_le_bytes([
                    archive_bytes[8],
                    archive_bytes[9],
                    archive_bytes[10],
                    archive_bytes[11],
                ]) as usize;
                let sig_len = u32::from_le_bytes([
                    archive_bytes[12],
                    archive_bytes[13],
                    archive_bytes[14],
                    archive_bytes[15],
                ]) as usize;
                let offset = 16usize
                    .checked_add(pub_key_len)
                    .and_then(|v| v.checked_add(sig_len))
                    .ok_or_else(|| "CRX2 header length overflow".to_string())?;
                if offset > archive_bytes.len() {
                    return Err("CRX2 header exceeds archive length".to_string());
                }
                Ok(&archive_bytes[offset..])
            }
            3 => {
                let header_size = u32::from_le_bytes([
                    archive_bytes[8],
                    archive_bytes[9],
                    archive_bytes[10],
                    archive_bytes[11],
                ]) as usize;
                let offset = 12usize
                    .checked_add(header_size)
                    .ok_or_else(|| "CRX3 header length overflow".to_string())?;
                if offset > archive_bytes.len() {
                    return Err("CRX3 header exceeds archive length".to_string());
                }
                Ok(&archive_bytes[offset..])
            }
            other => Err(format!("Unsupported CRX version: {other}")),
        }
    } else {
        Ok(archive_bytes)
    }
}

fn read_u16_le(buf: &[u8], off: usize) -> Result<u16, String> {
    let slice = buf
        .get(off..off + 2)
        .ok_or_else(|| "Unexpected EOF reading ZIP u16".to_string())?;
    Ok(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_u32_le(buf: &[u8], off: usize) -> Result<u32, String> {
    let slice = buf
        .get(off..off + 4)
        .ok_or_else(|| "Unexpected EOF reading ZIP u32".to_string())?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

/// Validates a relative archive path against zip-slip (`..`), absolute paths, Windows drive
/// prefixes, NUL bytes, and empty segments. Returns `(relative_path, is_dir)`.
fn validate_zip_entry_path(raw: &str) -> Result<(PathBuf, bool), String> {
    if raw.is_empty() {
        return Err("Empty ZIP entry path".to_string());
    }
    if raw.contains('\0') {
        return Err("NUL byte in ZIP entry path".to_string());
    }
    if raw.starts_with('/') || raw.starts_with('\\') {
        return Err(format!("Absolute ZIP entry path rejected: {raw}"));
    }
    if raw.contains(':') {
        return Err(format!("Drive/colon in ZIP entry path rejected: {raw}"));
    }

    let is_dir = raw.ends_with('/') || raw.ends_with('\\');
    let trimmed = raw.trim_end_matches(['/', '\\']);
    if trimmed.is_empty() {
        return Err(format!("Invalid root ZIP entry path: {raw}"));
    }

    let mut rel = PathBuf::new();
    for seg in trimmed.split(['/', '\\']) {
        if seg.is_empty() || seg == "." {
            if seg == "." {
                continue;
            }
            return Err(format!("Empty segment in ZIP entry path: {raw}"));
        }
        if seg == ".." {
            return Err(format!("Zip-slip traversal ('..') rejected: {raw}"));
        }
        rel.push(seg);
    }

    if rel.as_os_str().is_empty() {
        return Err(format!("ZIP entry path resolved to empty: {raw}"));
    }
    Ok((rel, is_dir))
}

fn find_eocd_offset(zip: &[u8]) -> Result<usize, String> {
    const EOCD_SIG: [u8; 4] = [0x50, 0x4b, 0x05, 0x06];
    if zip.len() < 22 {
        return Err("Archive too small to be a valid ZIP".to_string());
    }
    let min_offset = zip.len().saturating_sub(22 + 65_535);
    let mut pos = zip.len() - 22;
    loop {
        if zip[pos..pos + 4] == EOCD_SIG {
            let comment_len = read_u16_le(zip, pos + 20)? as usize;
            if pos + 22 + comment_len == zip.len() {
                return Ok(pos);
            }
        }
        if pos == min_offset {
            break;
        }
        pos -= 1;
    }
    Err("ZIP End-of-Central-Directory record not found".to_string())
}

/// Safely extracts a `.zip` or CRX2/CRX3 (`Cr24`) extension archive into `dest_dir`.
///
/// Enforces:
/// - Zip-slip / absolute / drive-letter / NUL path rejection
/// - Unix symlink rejection (`S_IFLNK`)
/// - Encrypted entry rejection
/// - Maximum 2,048 entries (`MAX_EXTENSION_FILES`)
/// - Maximum 64 MB cumulative uncompressed output (`MAX_EXTENSION_UNCOMPRESSED_BYTES`),
///   enforced on the actual decompressed stream (defends against forged ZIP headers)
/// - CRC-32 verification on every extracted file
pub fn extract_extension_archive(archive_bytes: &[u8], dest_dir: &Path) -> Result<usize, String> {
    let zip = strip_crx_header(archive_bytes)?;
    let eocd_pos = find_eocd_offset(zip)?;

    let disk_num = read_u16_le(zip, eocd_pos + 4)?;
    let cd_disk = read_u16_le(zip, eocd_pos + 6)?;
    let disk_entries = read_u16_le(zip, eocd_pos + 8)?;
    let total_entries = read_u16_le(zip, eocd_pos + 10)?;
    if disk_num != 0 || cd_disk != 0 || disk_entries != total_entries {
        return Err("Multi-disk ZIP archives are not supported".to_string());
    }
    if usize::from(total_entries) > MAX_EXTENSION_FILES {
        return Err(format!(
            "Extension exceeds maximum file count ({total_entries} > {MAX_EXTENSION_FILES})"
        ));
    }

    let cd_size = read_u32_le(zip, eocd_pos + 12)? as usize;
    let cd_offset = read_u32_le(zip, eocd_pos + 16)? as usize;
    let cd_end = cd_offset
        .checked_add(cd_size)
        .ok_or_else(|| "ZIP Central Directory overflow".to_string())?;
    if cd_end > eocd_pos {
        return Err("ZIP Central Directory extends past EOCD".to_string());
    }

    fs::create_dir_all(dest_dir)
        .map_err(|e| format!("Failed to create extension dir {}: {e}", dest_dir.display()))?;

    let mut pos = cd_offset;
    let mut total_uncompressed: usize = 0;
    let mut files_written: usize = 0;
    let mut seen_entries: usize = 0;

    while pos < cd_end {
        seen_entries += 1;
        if seen_entries > MAX_EXTENSION_FILES {
            return Err(format!(
                "Extension exceeds maximum file count ({MAX_EXTENSION_FILES})"
            ));
        }
        if pos + 46 > cd_end {
            return Err("Truncated ZIP Central Directory entry".to_string());
        }
        if read_u32_le(zip, pos)? != 0x0201_4b50 {
            return Err("Invalid ZIP Central Directory signature".to_string());
        }

        let flags = read_u16_le(zip, pos + 8)?;
        if flags & 0x0001 != 0 {
            return Err("Encrypted extension archives are not supported".to_string());
        }
        let method = read_u16_le(zip, pos + 10)?;
        let expected_crc = read_u32_le(zip, pos + 16)?;
        let compressed_size = read_u32_le(zip, pos + 20)? as usize;
        let declared_uncompressed = read_u32_le(zip, pos + 24)? as usize;
        let name_len = read_u16_le(zip, pos + 28)? as usize;
        let extra_len = read_u16_le(zip, pos + 30)? as usize;
        let comment_len = read_u16_le(zip, pos + 32)? as usize;
        let external_attrs = read_u32_le(zip, pos + 38)?;
        let local_offset = read_u32_le(zip, pos + 42)? as usize;

        // Reject Unix symlinks (mode bits in upper 16 bits == 0120000).
        let unix_mode = (external_attrs >> 16) & 0o170000;
        if unix_mode == 0o120000 {
            return Err("Symlink entries are forbidden in extension archives".to_string());
        }

        let name_start = pos + 46;
        let name_end = name_start
            .checked_add(name_len)
            .ok_or_else(|| "ZIP filename overflow".to_string())?;
        let next_pos = name_end
            .checked_add(extra_len)
            .and_then(|v| v.checked_add(comment_len))
            .ok_or_else(|| "ZIP CD entry overflow".to_string())?;
        if next_pos > cd_end {
            return Err("ZIP Central Directory entry extends past CD end".to_string());
        }

        let raw_name = std::str::from_utf8(&zip[name_start..name_end])
            .map_err(|_| "Non-UTF-8 filename in extension archive".to_string())?;
        let (rel_path, is_dir) = validate_zip_entry_path(raw_name)?;
        let out_path = dest_dir.join(&rel_path);
        if !out_path.starts_with(dest_dir) {
            return Err(format!("Path escaped destination root: {raw_name}"));
        }

        if is_dir {
            fs::create_dir_all(&out_path)
                .map_err(|e| format!("Failed to create dir {}: {e}", out_path.display()))?;
            pos = next_pos;
            continue;
        }

        if total_uncompressed
            .checked_add(declared_uncompressed)
            .is_none_or(|sum| sum > MAX_EXTENSION_UNCOMPRESSED_BYTES)
        {
            return Err(format!(
                "Extension exceeds {MAX_EXTENSION_UNCOMPRESSED_BYTES} byte uncompressed limit"
            ));
        }

        if local_offset + 30 > cd_offset {
            return Err("Truncated ZIP Local File Header".to_string());
        }
        if read_u32_le(zip, local_offset)? != 0x0403_4b50 {
            return Err("Invalid ZIP Local File Header signature".to_string());
        }
        let l_name_len = read_u16_le(zip, local_offset + 26)? as usize;
        let l_extra_len = read_u16_le(zip, local_offset + 28)? as usize;
        let data_start = local_offset
            .checked_add(30)
            .and_then(|v| v.checked_add(l_name_len))
            .and_then(|v| v.checked_add(l_extra_len))
            .ok_or_else(|| "ZIP Local File Header overflow".to_string())?;
        let data_end = data_start
            .checked_add(compressed_size)
            .ok_or_else(|| "ZIP compressed data overflow".to_string())?;
        if data_end > cd_offset {
            return Err("ZIP entry data overlaps Central Directory".to_string());
        }
        let compressed_slice = &zip[data_start..data_end];

        if let Some(parent) = out_path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("Failed to create parent dir {}: {e}", parent.display()))?;
        }

        let remaining_budget = MAX_EXTENSION_UNCOMPRESSED_BYTES - total_uncompressed;
        let mut crc = Crc::new();
        let mut written_for_file: usize = 0;

        let mut out_file = File::create(&out_path)
            .map_err(|e| format!("Failed to create {}: {e}", out_path.display()))?;

        match method {
            0 => {
                if compressed_slice.len() > remaining_budget {
                    return Err(format!(
                        "Extension exceeds {MAX_EXTENSION_UNCOMPRESSED_BYTES} byte uncompressed limit"
                    ));
                }
                crc.update(compressed_slice);
                out_file
                    .write_all(compressed_slice)
                    .map_err(|e| format!("Write error for {}: {e}", out_path.display()))?;
                written_for_file = compressed_slice.len();
            }
            8 => {
                let mut decoder = DeflateDecoder::new(compressed_slice);
                let mut buf = [0u8; 8192];
                loop {
                    let n = decoder
                        .read(&mut buf)
                        .map_err(|e| format!("Deflate decode error for {raw_name}: {e}"))?;
                    if n == 0 {
                        break;
                    }
                    written_for_file = written_for_file
                        .checked_add(n)
                        .ok_or_else(|| "Extension size overflow".to_string())?;
                    if written_for_file > remaining_budget {
                        return Err(format!(
                            "Extension exceeds {MAX_EXTENSION_UNCOMPRESSED_BYTES} byte uncompressed limit"
                        ));
                    }
                    crc.update(&buf[..n]);
                    out_file
                        .write_all(&buf[..n])
                        .map_err(|e| format!("Write error for {}: {e}", out_path.display()))?;
                }
            }
            other => {
                return Err(format!(
                    "Unsupported ZIP compression method {other} for {raw_name}"
                ));
            }
        }

        if crc.sum() != expected_crc {
            return Err(format!("CRC-32 mismatch for {raw_name}"));
        }

        total_uncompressed += written_for_file;
        files_written += 1;
        pos = next_pos;
    }

    Ok(files_written)
}

/// Parses and validates an extension's `manifest.json` (MV2 or MV3).
pub fn parse_manifest_json(raw: &str) -> Result<ExtensionManifest, String> {
    let val: serde_json::Value =
        serde_json::from_str(raw).map_err(|e| format!("Invalid manifest.json: {e}"))?;
    let obj = val
        .as_object()
        .ok_or_else(|| "manifest.json root must be a JSON object".to_string())?;

    let mv_u64 = obj
        .get("manifest_version")
        .and_then(|v| v.as_u64())
        .ok_or_else(|| "manifest.json missing numeric manifest_version".to_string())?;
    let manifest_version = match mv_u64 {
        2 => 2u8,
        3 => 3u8,
        other => return Err(format!("Unsupported manifest_version: {other}")),
    };

    let name = obj
        .get("name")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "manifest.json missing non-empty name".to_string())?
        .to_string();

    let version = obj
        .get("version")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "manifest.json missing non-empty version".to_string())?
        .to_string();

    let description = obj
        .get("description")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();

    let extract_str_vec = |key: &str| -> Vec<String> {
        obj.get(key)
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|item| item.as_str().map(str::trim))
                    .filter(|s| !s.is_empty())
                    .map(String::from)
                    .collect()
            })
            .unwrap_or_default()
    };

    Ok(ExtensionManifest {
        name,
        version,
        manifest_version,
        description,
        permissions: extract_str_vec("permissions"),
        host_permissions: extract_str_vec("host_permissions"),
    })
}

fn sanitize_extension_dir_name(raw: &str) -> String {
    let clean: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let trimmed = clean.trim_matches('-');
    if trimmed.is_empty() {
        format!("ext-{}", uuid::Uuid::new_v4().simple())
    } else {
        trimmed.chars().take(64).collect()
    }
}

/// Extracts a `.zip` / `.crx` extension archive into `install_root`, validates `manifest.json`,
/// and returns [`InstalledExtension`]. Rolls back the staging directory on any validation error.
pub fn install_extension_archive(
    archive_bytes: &[u8],
    install_root: &Path,
    extension_id: Option<&str>,
) -> Result<InstalledExtension, String> {
    fs::create_dir_all(install_root)
        .map_err(|e| format!("Failed to create extensions root: {e}"))?;

    let staging = install_root.join(format!(".staging-{}", uuid::Uuid::new_v4().simple()));
    let extract_res = extract_extension_archive(archive_bytes, &staging);
    if let Err(err) = extract_res {
        let _ = fs::remove_dir_all(&staging);
        return Err(err);
    }

    let manifest_path = staging.join("manifest.json");
    let manifest_raw = match fs::read_to_string(&manifest_path) {
        Ok(s) => s,
        Err(e) => {
            let _ = fs::remove_dir_all(&staging);
            return Err(format!("manifest.json unreadable or missing: {e}"));
        }
    };
    let manifest = match parse_manifest_json(&manifest_raw) {
        Ok(m) => m,
        Err(e) => {
            let _ = fs::remove_dir_all(&staging);
            return Err(e);
        }
    };

    let id = extension_id
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .unwrap_or_else(|| sanitize_extension_dir_name(&manifest.name));
    let final_dir = install_root.join(sanitize_extension_dir_name(&id));
    if final_dir.exists() {
        let _ = fs::remove_dir_all(&final_dir);
    }
    if let Err(e) = fs::rename(&staging, &final_dir) {
        let _ = fs::remove_dir_all(&staging);
        return Err(format!("Failed to finalize extension install dir: {e}"));
    }

    Ok(InstalledExtension {
        id,
        name: manifest.name,
        version: manifest.version,
        manifest_version: manifest.manifest_version,
        description: manifest.description,
        permissions: manifest.permissions,
        host_permissions: manifest.host_permissions,
        enabled: true,
        install_path: final_dir,
    })
}

#[cfg(target_os = "windows")]
mod imp {
    use super::super::AsWebViewRef;
    use super::BrowserExtensionInfo;
    use std::path::Path;
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2BrowserExtension, ICoreWebView2Profile, ICoreWebView2Profile7,
        ICoreWebView2_13,
    };
    use webview2_com::{
        take_pwstr, BrowserExtensionEnableCompletedHandler, BrowserExtensionRemoveCompletedHandler,
        ProfileAddBrowserExtensionCompletedHandler, ProfileGetBrowserExtensionsCompletedHandler,
    };
    use windows::core::{Interface, BOOL, HSTRING, PWSTR};

    fn read_extension_info(ext: &ICoreWebView2BrowserExtension) -> Option<BrowserExtensionInfo> {
        unsafe {
            let mut id_raw = PWSTR::null();
            ext.Id(&mut id_raw).ok()?;
            let id = take_pwstr(id_raw);

            let mut name_raw = PWSTR::null();
            let name = if ext.Name(&mut name_raw).is_ok() {
                take_pwstr(name_raw)
            } else {
                String::new()
            };

            let mut enabled = BOOL(0);
            let _ = ext.IsEnabled(&mut enabled);

            Some(BrowserExtensionInfo {
                id,
                name,
                enabled: enabled.as_bool(),
            })
        }
    }

    fn profile_from_webview<W: AsWebViewRef + ?Sized>(
        webview: &W,
    ) -> Result<ICoreWebView2Profile, String> {
        let core = webview
            .wv_core()
            .ok_or_else(|| "CoreWebView2 unavailable".to_string())?;
        let core13: ICoreWebView2_13 = core
            .cast()
            .map_err(|e| format!("ICoreWebView2_13 unavailable: {e}"))?;
        unsafe {
            core13
                .Profile()
                .map_err(|e| format!("CoreWebView2_13::Profile failed: {e}"))
        }
    }

    /// Loads an unpacked extension folder onto `profile` via `ICoreWebView2Profile7::AddBrowserExtension`.
    pub fn add_browser_extension_on_profile<F>(
        profile: &ICoreWebView2Profile,
        unpacked_dir: &Path,
        on_done: F,
    ) where
        F: FnOnce(Result<BrowserExtensionInfo, String>) + Send + 'static,
    {
        let cb_slot = std::sync::Arc::new(std::sync::Mutex::new(Some(on_done)));
        let finish = |res: Result<BrowserExtensionInfo, String>| {
            if let Some(cb) = cb_slot.lock().ok().and_then(|mut g| g.take()) {
                cb(res);
            }
        };

        let Ok(profile7) = profile.cast::<ICoreWebView2Profile7>() else {
            finish(Err(
                "ICoreWebView2Profile7 unavailable (WebView2 runtime too old)".to_string(),
            ));
            return;
        };

        let path_h = HSTRING::from(unpacked_dir);
        let cb_done = std::sync::Arc::clone(&cb_slot);
        let handler =
            ProfileAddBrowserExtensionCompletedHandler::create(Box::new(move |hr, ext| {
                let res = if hr.is_err() {
                    Err(format!("AddBrowserExtension failed (hr={hr:?})"))
                } else if let Some(ext) = ext.as_ref() {
                    read_extension_info(ext).ok_or_else(|| {
                        "Failed to read added browser extension metadata".to_string()
                    })
                } else {
                    Err("AddBrowserExtension returned null extension handle".to_string())
                };
                if let Some(cb) = cb_done.lock().ok().and_then(|mut g| g.take()) {
                    cb(res);
                }
                Ok(())
            }));

        if let Err(e) = unsafe { profile7.AddBrowserExtension(&path_h, &handler) } {
            finish(Err(format!("AddBrowserExtension COM call failed: {e}")));
        }
    }

    /// Lists all extensions registered on `profile` via `ICoreWebView2Profile7::GetBrowserExtensions`.
    pub fn get_browser_extensions_on_profile<F>(profile: &ICoreWebView2Profile, on_done: F)
    where
        F: FnOnce(Result<Vec<BrowserExtensionInfo>, String>) + Send + 'static,
    {
        let cb_slot = std::sync::Arc::new(std::sync::Mutex::new(Some(on_done)));
        let finish = |res: Result<Vec<BrowserExtensionInfo>, String>| {
            if let Some(cb) = cb_slot.lock().ok().and_then(|mut g| g.take()) {
                cb(res);
            }
        };

        let Ok(profile7) = profile.cast::<ICoreWebView2Profile7>() else {
            finish(Err(
                "ICoreWebView2Profile7 unavailable (WebView2 runtime too old)".to_string(),
            ));
            return;
        };

        let cb_done = std::sync::Arc::clone(&cb_slot);
        let handler =
            ProfileGetBrowserExtensionsCompletedHandler::create(Box::new(move |hr, list| {
                let res = if hr.is_err() {
                    Err(format!("GetBrowserExtensions failed (hr={hr:?})"))
                } else if let Some(list) = list {
                    let mut out = Vec::new();
                    unsafe {
                        let mut count = 0u32;
                        if list.Count(&mut count).is_ok() {
                            for i in 0..count {
                                if let Ok(ext) = list.GetValueAtIndex(i) {
                                    if let Some(info) = read_extension_info(&ext) {
                                        out.push(info);
                                    }
                                }
                            }
                        }
                    }
                    Ok(out)
                } else {
                    Ok(Vec::new())
                };
                if let Some(cb) = cb_done.lock().ok().and_then(|mut g| g.take()) {
                    cb(res);
                }
                Ok(())
            }));

        if let Err(e) = unsafe { profile7.GetBrowserExtensions(&handler) } {
            finish(Err(format!("GetBrowserExtensions COM call failed: {e}")));
        }
    }

    /// Enables or disables a loaded extension on `profile` via `ICoreWebView2BrowserExtension::Enable`.
    pub fn set_browser_extension_enabled_on_profile<F>(
        profile: &ICoreWebView2Profile,
        extension_id: &str,
        enabled: bool,
        on_done: F,
    ) where
        F: FnOnce(Result<(), String>) + Send + 'static,
    {
        let cb_slot = std::sync::Arc::new(std::sync::Mutex::new(Some(on_done)));
        let finish = |res: Result<(), String>| {
            if let Some(cb) = cb_slot.lock().ok().and_then(|mut g| g.take()) {
                cb(res);
            }
        };

        let Ok(profile7) = profile.cast::<ICoreWebView2Profile7>() else {
            finish(Err("ICoreWebView2Profile7 unavailable".to_string()));
            return;
        };

        let target_id = extension_id.to_string();
        let cb_done = std::sync::Arc::clone(&cb_slot);
        let handler =
            ProfileGetBrowserExtensionsCompletedHandler::create(Box::new(move |hr, list| {
                if hr.is_err() {
                    if let Some(cb) = cb_done.lock().ok().and_then(|mut g| g.take()) {
                        cb(Err(format!("GetBrowserExtensions failed (hr={hr:?})")));
                    }
                    return Ok(());
                }
                let mut matched: Option<ICoreWebView2BrowserExtension> = None;
                if let Some(list) = list {
                    unsafe {
                        let mut count = 0u32;
                        if list.Count(&mut count).is_ok() {
                            for i in 0..count {
                                if let Ok(ext) = list.GetValueAtIndex(i) {
                                    if read_extension_info(&ext)
                                        .is_some_and(|info| info.id == target_id)
                                    {
                                        matched = Some(ext);
                                        break;
                                    }
                                }
                            }
                        }
                    }
                }
                let Some(ext) = matched else {
                    if let Some(cb) = cb_done.lock().ok().and_then(|mut g| g.take()) {
                        cb(Err(format!("Extension not found: {target_id}")));
                    }
                    return Ok(());
                };
                let cb_enable = std::sync::Arc::clone(&cb_done);
                let enable_handler =
                    BrowserExtensionEnableCompletedHandler::create(Box::new(move |hr2| {
                        let res = if hr2.is_ok() {
                            Ok(())
                        } else {
                            Err(format!("BrowserExtension::Enable failed (hr={hr2:?})"))
                        };
                        if let Some(cb) = cb_enable.lock().ok().and_then(|mut g| g.take()) {
                            cb(res);
                        }
                        Ok(())
                    }));
                if let Err(e) = unsafe { ext.Enable(enabled, &enable_handler) } {
                    if let Some(cb) = cb_done.lock().ok().and_then(|mut g| g.take()) {
                        cb(Err(format!(
                            "BrowserExtension::Enable COM call failed: {e}"
                        )));
                    }
                }
                Ok(())
            }));

        if let Err(e) = unsafe { profile7.GetBrowserExtensions(&handler) } {
            finish(Err(format!("GetBrowserExtensions COM call failed: {e}")));
        }
    }

    /// Removes a loaded extension from `profile` via `ICoreWebView2BrowserExtension::Remove`.
    pub fn remove_browser_extension_on_profile<F>(
        profile: &ICoreWebView2Profile,
        extension_id: &str,
        on_done: F,
    ) where
        F: FnOnce(Result<(), String>) + Send + 'static,
    {
        let cb_slot = std::sync::Arc::new(std::sync::Mutex::new(Some(on_done)));
        let finish = |res: Result<(), String>| {
            if let Some(cb) = cb_slot.lock().ok().and_then(|mut g| g.take()) {
                cb(res);
            }
        };

        let Ok(profile7) = profile.cast::<ICoreWebView2Profile7>() else {
            finish(Err("ICoreWebView2Profile7 unavailable".to_string()));
            return;
        };

        let target_id = extension_id.to_string();
        let cb_done = std::sync::Arc::clone(&cb_slot);
        let handler =
            ProfileGetBrowserExtensionsCompletedHandler::create(Box::new(move |hr, list| {
                if hr.is_err() {
                    if let Some(cb) = cb_done.lock().ok().and_then(|mut g| g.take()) {
                        cb(Err(format!("GetBrowserExtensions failed (hr={hr:?})")));
                    }
                    return Ok(());
                }
                let mut matched: Option<ICoreWebView2BrowserExtension> = None;
                if let Some(list) = list {
                    unsafe {
                        let mut count = 0u32;
                        if list.Count(&mut count).is_ok() {
                            for i in 0..count {
                                if let Ok(ext) = list.GetValueAtIndex(i) {
                                    if read_extension_info(&ext)
                                        .is_some_and(|info| info.id == target_id)
                                    {
                                        matched = Some(ext);
                                        break;
                                    }
                                }
                            }
                        }
                    }
                }
                let Some(ext) = matched else {
                    if let Some(cb) = cb_done.lock().ok().and_then(|mut g| g.take()) {
                        cb(Err(format!("Extension not found: {target_id}")));
                    }
                    return Ok(());
                };
                let cb_rem = std::sync::Arc::clone(&cb_done);
                let remove_handler =
                    BrowserExtensionRemoveCompletedHandler::create(Box::new(move |hr2| {
                        let res = if hr2.is_ok() {
                            Ok(())
                        } else {
                            Err(format!("BrowserExtension::Remove failed (hr={hr2:?})"))
                        };
                        if let Some(cb) = cb_rem.lock().ok().and_then(|mut g| g.take()) {
                            cb(res);
                        }
                        Ok(())
                    }));
                if let Err(e) = unsafe { ext.Remove(&remove_handler) } {
                    if let Some(cb) = cb_done.lock().ok().and_then(|mut g| g.take()) {
                        cb(Err(format!(
                            "BrowserExtension::Remove COM call failed: {e}"
                        )));
                    }
                }
                Ok(())
            }));

        if let Err(e) = unsafe { profile7.GetBrowserExtensions(&handler) } {
            finish(Err(format!("GetBrowserExtensions COM call failed: {e}")));
        }
    }

    pub fn add_browser_extension<W: AsWebViewRef + ?Sized, F>(
        webview: &W,
        unpacked_dir: &Path,
        on_done: F,
    ) where
        F: FnOnce(Result<BrowserExtensionInfo, String>) + Send + 'static,
    {
        match profile_from_webview(webview) {
            Ok(profile) => add_browser_extension_on_profile(&profile, unpacked_dir, on_done),
            Err(e) => on_done(Err(e)),
        }
    }

    pub fn get_browser_extensions<W: AsWebViewRef + ?Sized, F>(webview: &W, on_done: F)
    where
        F: FnOnce(Result<Vec<BrowserExtensionInfo>, String>) + Send + 'static,
    {
        match profile_from_webview(webview) {
            Ok(profile) => get_browser_extensions_on_profile(&profile, on_done),
            Err(e) => on_done(Err(e)),
        }
    }

    pub fn set_browser_extension_enabled<W: AsWebViewRef + ?Sized, F>(
        webview: &W,
        extension_id: &str,
        enabled: bool,
        on_done: F,
    ) where
        F: FnOnce(Result<(), String>) + Send + 'static,
    {
        match profile_from_webview(webview) {
            Ok(profile) => {
                set_browser_extension_enabled_on_profile(&profile, extension_id, enabled, on_done)
            }
            Err(e) => on_done(Err(e)),
        }
    }

    pub fn remove_browser_extension<W: AsWebViewRef + ?Sized, F>(
        webview: &W,
        extension_id: &str,
        on_done: F,
    ) where
        F: FnOnce(Result<(), String>) + Send + 'static,
    {
        match profile_from_webview(webview) {
            Ok(profile) => remove_browser_extension_on_profile(&profile, extension_id, on_done),
            Err(e) => on_done(Err(e)),
        }
    }
}

#[cfg(not(target_os = "windows"))]
mod imp {
    use super::super::AsWebViewRef;
    use super::BrowserExtensionInfo;
    use std::path::Path;

    pub fn add_browser_extension<W: AsWebViewRef + ?Sized, F>(
        _webview: &W,
        _unpacked_dir: &Path,
        on_done: F,
    ) where
        F: FnOnce(Result<BrowserExtensionInfo, String>) + Send + 'static,
    {
        on_done(Err("WebView2 extensions unsupported on non-Windows".into()));
    }

    pub fn get_browser_extensions<W: AsWebViewRef + ?Sized, F>(_webview: &W, on_done: F)
    where
        F: FnOnce(Result<Vec<BrowserExtensionInfo>, String>) + Send + 'static,
    {
        on_done(Err("WebView2 extensions unsupported on non-Windows".into()));
    }

    pub fn set_browser_extension_enabled<W: AsWebViewRef + ?Sized, F>(
        _webview: &W,
        _extension_id: &str,
        _enabled: bool,
        on_done: F,
    ) where
        F: FnOnce(Result<(), String>) + Send + 'static,
    {
        on_done(Err("WebView2 extensions unsupported on non-Windows".into()));
    }

    pub fn remove_browser_extension<W: AsWebViewRef + ?Sized, F>(
        _webview: &W,
        _extension_id: &str,
        on_done: F,
    ) where
        F: FnOnce(Result<(), String>) + Send + 'static,
    {
        on_done(Err("WebView2 extensions unsupported on non-Windows".into()));
    }
}

#[allow(unused_imports)]
pub use imp::{
    add_browser_extension, get_browser_extensions, remove_browser_extension,
    set_browser_extension_enabled,
};
#[allow(unused_imports)]
#[cfg(target_os = "windows")]
pub use imp::{
    add_browser_extension_on_profile, get_browser_extensions_on_profile,
    remove_browser_extension_on_profile, set_browser_extension_enabled_on_profile,
};

#[cfg(test)]
mod tests {
    use super::{
        extract_extension_archive, install_extension_archive, parse_manifest_json,
        strip_crx_header, MAX_EXTENSION_FILES, MAX_EXTENSION_UNCOMPRESSED_BYTES,
    };
    use flate2::write::DeflateEncoder;
    use flate2::{Compression, Crc};
    use std::fs;
    use std::io::Write;
    use std::path::PathBuf;

    struct ZipEntrySpec<'a> {
        name: &'a str,
        data: &'a [u8],
        deflate: bool,
        external_attrs: u32,
    }

    fn build_test_zip(entries: &[ZipEntrySpec<'_>]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut cd = Vec::new();

        for e in entries {
            let local_off = out.len() as u32;
            let mut crc = Crc::new();
            crc.update(e.data);
            let crc_val = crc.sum();

            let (method, payload): (u16, Vec<u8>) = if e.deflate {
                let mut enc = DeflateEncoder::new(Vec::new(), Compression::default());
                enc.write_all(e.data).unwrap();
                (8, enc.finish().unwrap())
            } else {
                (0, e.data.to_vec())
            };

            let name_bytes = e.name.as_bytes();
            let name_len = name_bytes.len() as u16;
            let comp_len = payload.len() as u32;
            let uncomp_len = e.data.len() as u32;

            // Local file header
            out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
            out.extend_from_slice(&20u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&method.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&crc_val.to_le_bytes());
            out.extend_from_slice(&comp_len.to_le_bytes());
            out.extend_from_slice(&uncomp_len.to_le_bytes());
            out.extend_from_slice(&name_len.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(name_bytes);
            out.extend_from_slice(&payload);

            // Central directory header
            cd.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
            cd.extend_from_slice(&0x031Eu16.to_le_bytes());
            cd.extend_from_slice(&20u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&method.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&crc_val.to_le_bytes());
            cd.extend_from_slice(&comp_len.to_le_bytes());
            cd.extend_from_slice(&uncomp_len.to_le_bytes());
            cd.extend_from_slice(&name_len.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&e.external_attrs.to_le_bytes());
            cd.extend_from_slice(&local_off.to_le_bytes());
            cd.extend_from_slice(name_bytes);
        }

        let cd_off = out.len() as u32;
        let cd_len = cd.len() as u32;
        out.extend_from_slice(&cd);

        let count = entries.len() as u16;
        out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&count.to_le_bytes());
        out.extend_from_slice(&count.to_le_bytes());
        out.extend_from_slice(&cd_len.to_le_bytes());
        out.extend_from_slice(&cd_off.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out
    }

    fn temp_test_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "aether_ext_test_{tag}_{}",
            uuid::Uuid::new_v4().simple()
        ));
        let _ = fs::create_dir_all(&dir);
        dir
    }

    #[test]
    fn valid_zip_store_and_deflate_extract_and_parse_manifest() {
        let manifest = r#"{
            "manifest_version": 3,
            "name": "Aether Test Ext",
            "version": "1.2.3",
            "description": "Sample MV3 extension",
            "permissions": ["storage", "tabs"],
            "host_permissions": ["https://*.example.com/*"]
        }"#;
        let zip_bytes = build_test_zip(&[
            ZipEntrySpec {
                name: "manifest.json",
                data: manifest.as_bytes(),
                deflate: true,
                external_attrs: 0,
            },
            ZipEntrySpec {
                name: "popup/index.html",
                data: b"<!doctype html><html><body>Hi</body></html>",
                deflate: false,
                external_attrs: 0,
            },
        ]);

        let root = temp_test_dir("valid_zip");
        let installed = install_extension_archive(&zip_bytes, &root, Some("test-ext")).unwrap();
        assert_eq!(installed.id, "test-ext");
        assert_eq!(installed.name, "Aether Test Ext");
        assert_eq!(installed.version, "1.2.3");
        assert_eq!(installed.manifest_version, 3);
        assert_eq!(installed.permissions, vec!["storage", "tabs"]);
        assert_eq!(installed.host_permissions, vec!["https://*.example.com/*"]);
        assert!(installed.install_path.join("manifest.json").exists());
        assert!(installed.install_path.join("popup/index.html").exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn crx3_and_crx2_headers_strip_cleanly_and_extract() {
        let manifest = r#"{"manifest_version":3,"name":"CRX3 Ext","version":"0.1.0"}"#;
        let zip_bytes = build_test_zip(&[ZipEntrySpec {
            name: "manifest.json",
            data: manifest.as_bytes(),
            deflate: true,
            external_attrs: 0,
        }]);

        // Build CRX3 wrapper: "Cr24" + version=3 + header_size=6 + 6 header bytes + zip
        let mut crx3 = Vec::new();
        crx3.extend_from_slice(b"Cr24");
        crx3.extend_from_slice(&3u32.to_le_bytes());
        crx3.extend_from_slice(&6u32.to_le_bytes());
        crx3.extend_from_slice(b"hdr123");
        crx3.extend_from_slice(&zip_bytes);

        assert_eq!(strip_crx_header(&crx3).unwrap(), zip_bytes.as_slice());

        let root = temp_test_dir("crx3");
        let installed = install_extension_archive(&crx3, &root, None).unwrap();
        assert_eq!(installed.name, "CRX3 Ext");
        assert_eq!(installed.manifest_version, 3);
        let _ = fs::remove_dir_all(&root);

        // Build CRX2 wrapper: "Cr24" + version=2 + pk_len=4 + sig_len=5 + bytes + zip
        let mut crx2 = Vec::new();
        crx2.extend_from_slice(b"Cr24");
        crx2.extend_from_slice(&2u32.to_le_bytes());
        crx2.extend_from_slice(&4u32.to_le_bytes());
        crx2.extend_from_slice(&5u32.to_le_bytes());
        crx2.extend_from_slice(b"pkey");
        crx2.extend_from_slice(b"sig12");
        crx2.extend_from_slice(&zip_bytes);
        assert_eq!(strip_crx_header(&crx2).unwrap(), zip_bytes.as_slice());
    }

    #[test]
    fn zip_slip_absolute_drive_and_symlink_entries_are_rejected() {
        let dest = temp_test_dir("zip_slip");
        for bad_path in [
            "../evil.txt",
            "sub/../../evil.txt",
            "/etc/passwd",
            "\\Windows\\System32\\evil.dll",
            "C:evil.txt",
        ] {
            let zip = build_test_zip(&[ZipEntrySpec {
                name: bad_path,
                data: b"bad",
                deflate: false,
                external_attrs: 0,
            }]);
            let err = extract_extension_archive(&zip, &dest).unwrap_err();
            assert!(
                !err.is_empty(),
                "expected rejection for malicious path {bad_path}"
            );
        }

        // Unix symlink external attribute (0120777 << 16)
        let symlink_zip = build_test_zip(&[ZipEntrySpec {
            name: "link.txt",
            data: b"/etc/passwd",
            deflate: false,
            external_attrs: 0o120777u32 << 16,
        }]);
        let err = extract_extension_archive(&symlink_zip, &dest).unwrap_err();
        assert!(err.contains("Symlink"));

        let _ = fs::remove_dir_all(&dest);
    }

    #[test]
    fn file_count_and_uncompressed_size_caps_are_enforced() {
        let dest = temp_test_dir("caps");

        // File count cap > 2048
        let many_entries: Vec<ZipEntrySpec<'_>> = (0..=MAX_EXTENSION_FILES)
            .map(|i| {
                // Leak small string only in unit test for static-lifetime convenience? Better build owned and borrow.
                let _ = i;
                ZipEntrySpec {
                    name: "",
                    data: b"x",
                    deflate: false,
                    external_attrs: 0,
                }
            })
            .collect();
        drop(many_entries);
        let names: Vec<String> = (0..=MAX_EXTENSION_FILES)
            .map(|i| format!("f{i}.txt"))
            .collect();
        let specs: Vec<ZipEntrySpec<'_>> = names
            .iter()
            .map(|n| ZipEntrySpec {
                name: n.as_str(),
                data: b"x",
                deflate: false,
                external_attrs: 0,
            })
            .collect();
        let too_many_zip = build_test_zip(&specs);
        let err_count = extract_extension_archive(&too_many_zip, &dest).unwrap_err();
        assert!(err_count.contains("maximum file count"));

        // Deflate stream exceeding 64 MB uncompressed cap (highly compressible zero buffer)
        let oversized = vec![0u8; MAX_EXTENSION_UNCOMPRESSED_BYTES + 4096];
        let mut big_zip = build_test_zip(&[ZipEntrySpec {
            name: "big.bin",
            data: &oversized,
            deflate: true,
            external_attrs: 0,
        }]);
        // Even if an attacker forges declared uncompressed_size in CD header to 100 bytes:
        // CD entry is right before EOCD (last 22 bytes). Patch declared uncompressed_size to 100.
        let cd_uncomp_off = big_zip.len() - 22 - ("big.bin".len() + 46) + 24;
        big_zip[cd_uncomp_off..cd_uncomp_off + 4].copy_from_slice(&100u32.to_le_bytes());

        let err_size = extract_extension_archive(&big_zip, &dest).unwrap_err();
        assert!(err_size.contains("uncompressed limit"));

        let _ = fs::remove_dir_all(&dest);
    }

    #[test]
    fn manifest_json_parser_supports_mv2_mv3_and_rejects_invalid() {
        let mv2 = parse_manifest_json(
            r#"{"manifest_version":2,"name":"Legacy","version":"2.0","permissions":["https://*/*","cookies"]}"#,
        )
        .unwrap();
        assert_eq!(mv2.manifest_version, 2);
        assert_eq!(mv2.permissions, vec!["https://*/*", "cookies"]);

        assert!(
            parse_manifest_json(r#"{"manifest_version":1,"name":"Old","version":"1"}"#).is_err()
        );
        assert!(parse_manifest_json(r#"{"manifest_version":3,"name":"","version":"1"}"#).is_err());
        assert!(parse_manifest_json(r#"{"manifest_version":3,"name":"NoVer"}"#).is_err());
    }
}
