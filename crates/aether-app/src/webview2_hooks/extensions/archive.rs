use super::crx::strip_crx_header;
use super::{MAX_EXTENSION_FILES, MAX_EXTENSION_UNCOMPRESSED_BYTES};
use flate2::read::DeflateDecoder;
use flate2::Crc;
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

pub(super) fn read_u16_le(buf: &[u8], off: usize) -> Result<u16, String> {
    let end = off
        .checked_add(2)
        .ok_or_else(|| "Offset overflow reading ZIP u16".to_string())?;
    let slice = buf
        .get(off..end)
        .ok_or_else(|| "Unexpected EOF reading ZIP u16".to_string())?;
    Ok(u16::from_le_bytes([slice[0], slice[1]]))
}

pub(super) fn read_u32_le(buf: &[u8], off: usize) -> Result<u32, String> {
    let end = off
        .checked_add(4)
        .ok_or_else(|| "Offset overflow reading ZIP u32".to_string())?;
    let slice = buf
        .get(off..end)
        .ok_or_else(|| "Unexpected EOF reading ZIP u32".to_string())?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn is_windows_reserved_name(segment: &str) -> bool {
    let stem = segment.split('.').next().unwrap_or(segment).trim_end();
    let upper = stem.to_ascii_uppercase();
    matches!(
        upper.as_str(),
        "CON"
            | "CONIN$"
            | "CONOUT$"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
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
        if seg.ends_with('.') || seg.ends_with(' ') || is_windows_reserved_name(seg) {
            return Err(format!(
                "Reserved or invalid Windows filename in ZIP entry path rejected: {raw}"
            ));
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
    let mut seen_entry_paths: HashSet<String> = HashSet::new();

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
        let normalized_key = rel_path
            .to_string_lossy()
            .replace('\\', "/")
            .to_ascii_lowercase();
        if !seen_entry_paths.insert(normalized_key) {
            return Err(format!(
                "Duplicate ZIP Central Directory entry rejected: {raw_name}"
            ));
        }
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
