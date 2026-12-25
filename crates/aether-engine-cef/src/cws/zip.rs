//! Bounded CRX/ZIP archive extraction with zip-slip, symlink, size, and CRC-32 checks.

use super::{
    parse_crx_header, CrxHeaderInfo, CwsError, MAX_EXTENSION_FILES,
    MAX_EXTENSION_UNCOMPRESSED_BYTES,
};
use flate2::read::DeflateDecoder;
use flate2::Crc;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// Summary produced after safely extracting a CRX/ZIP archive.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchiveExtractReport {
    /// Detected CRX/ZIP container metadata.
    pub header: CrxHeaderInfo,
    /// Number of regular files written to disk.
    pub files_written: usize,
    /// Total uncompressed bytes written.
    pub total_uncompressed_bytes: usize,
}

fn read_u16_le(buf: &[u8], off: usize) -> Result<u16, CwsError> {
    let end = off
        .checked_add(2)
        .ok_or_else(|| CwsError::InvalidArchive("offset overflow reading ZIP u16".into()))?;
    let slice = buf
        .get(off..end)
        .ok_or_else(|| CwsError::InvalidArchive("unexpected EOF reading ZIP u16".into()))?;
    Ok(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_u32_le(buf: &[u8], off: usize) -> Result<u32, CwsError> {
    let end = off
        .checked_add(4)
        .ok_or_else(|| CwsError::InvalidArchive("offset overflow reading ZIP u32".into()))?;
    let slice = buf
        .get(off..end)
        .ok_or_else(|| CwsError::InvalidArchive("unexpected EOF reading ZIP u32".into()))?;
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

/// Validates a relative archive entry path against zip-slip (`..`), absolute paths,
/// Windows drive prefixes, NUL bytes, empty segments, and Windows reserved/trailing-dot/space names.
pub(crate) fn validate_zip_entry_path(raw: &str) -> Result<(PathBuf, bool), CwsError> {
    if raw.is_empty() {
        return Err(CwsError::InvalidArchive("empty ZIP entry path".into()));
    }
    if raw.contains('\0') {
        return Err(CwsError::InvalidArchive(
            "NUL byte in ZIP entry path".into(),
        ));
    }
    if raw.starts_with('/') || raw.starts_with('\\') {
        return Err(CwsError::InvalidArchive(format!(
            "absolute ZIP entry path rejected: {raw}"
        )));
    }
    if raw.contains(':') {
        return Err(CwsError::InvalidArchive(format!(
            "drive/colon in ZIP entry path rejected: {raw}"
        )));
    }

    let is_dir = raw.ends_with('/') || raw.ends_with('\\');
    let trimmed = raw.trim_end_matches(['/', '\\']);
    if trimmed.is_empty() {
        return Err(CwsError::InvalidArchive(format!(
            "invalid root ZIP entry path: {raw}"
        )));
    }

    let mut rel = PathBuf::new();
    for seg in trimmed.split(['/', '\\']) {
        if seg.is_empty() || seg == "." {
            if seg == "." {
                continue;
            }
            return Err(CwsError::InvalidArchive(format!(
                "empty segment in ZIP entry path: {raw}"
            )));
        }
        if seg == ".." {
            return Err(CwsError::InvalidArchive(format!(
                "zip-slip traversal ('..') rejected: {raw}"
            )));
        }
        if seg.ends_with('.') || seg.ends_with(' ') || is_windows_reserved_name(seg) {
            return Err(CwsError::InvalidArchive(format!(
                "reserved or invalid Windows filename in ZIP entry path rejected: {raw}"
            )));
        }
        rel.push(seg);
    }

    if rel.as_os_str().is_empty() {
        return Err(CwsError::InvalidArchive(format!(
            "ZIP entry path resolved to empty: {raw}"
        )));
    }
    Ok((rel, is_dir))
}

fn find_eocd_offset(zip: &[u8]) -> Result<usize, CwsError> {
    const EOCD_SIG: [u8; 4] = [0x50, 0x4b, 0x05, 0x06];
    if zip.len() < 22 {
        return Err(CwsError::InvalidArchive(
            "archive too small to be a valid ZIP".into(),
        ));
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
    Err(CwsError::InvalidArchive(
        "ZIP End-of-Central-Directory record not found".into(),
    ))
}

/// Safely extracts raw ZIP bytes into `dest_dir` with explicit file-count and byte limits.
pub(crate) fn extract_zip_bounded(
    zip: &[u8],
    dest_dir: &Path,
    max_files: usize,
    max_uncompressed_bytes: usize,
) -> Result<(usize, usize), CwsError> {
    let eocd_pos = find_eocd_offset(zip)?;
    let disk_num = read_u16_le(zip, eocd_pos + 4)?;
    let cd_disk = read_u16_le(zip, eocd_pos + 6)?;
    let disk_entries = read_u16_le(zip, eocd_pos + 8)?;
    let total_entries = read_u16_le(zip, eocd_pos + 10)?;
    if disk_num != 0 || cd_disk != 0 || disk_entries != total_entries {
        return Err(CwsError::InvalidArchive(
            "multi-disk ZIP archives are not supported".into(),
        ));
    }
    if usize::from(total_entries) > max_files {
        return Err(CwsError::InvalidArchive(format!(
            "archive exceeds maximum file count ({total_entries} > {max_files})"
        )));
    }

    let cd_size = read_u32_le(zip, eocd_pos + 12)? as usize;
    let cd_offset = read_u32_le(zip, eocd_pos + 16)? as usize;
    let cd_end = cd_offset
        .checked_add(cd_size)
        .ok_or_else(|| CwsError::InvalidArchive("ZIP Central Directory overflow".into()))?;
    if cd_end > eocd_pos {
        return Err(CwsError::InvalidArchive(
            "ZIP Central Directory extends past EOCD".into(),
        ));
    }

    fs::create_dir_all(dest_dir)
        .map_err(|e| CwsError::Io(format!("failed to create dir {}: {e}", dest_dir.display())))?;

    let mut pos = cd_offset;
    let mut total_uncompressed: usize = 0;
    let mut files_written: usize = 0;
    let mut seen_entries: usize = 0;
    let mut seen_entry_paths: HashSet<String> = HashSet::new();

    while pos < cd_end {
        seen_entries += 1;
        if seen_entries > max_files {
            return Err(CwsError::InvalidArchive(format!(
                "archive exceeds maximum file count ({max_files})"
            )));
        }
        if pos + 46 > cd_end {
            return Err(CwsError::InvalidArchive(
                "truncated ZIP Central Directory entry".into(),
            ));
        }
        if read_u32_le(zip, pos)? != 0x0201_4b50 {
            return Err(CwsError::InvalidArchive(
                "invalid ZIP Central Directory signature".into(),
            ));
        }

        let flags = read_u16_le(zip, pos + 8)?;
        if flags & 0x0001 != 0 {
            return Err(CwsError::InvalidArchive(
                "encrypted ZIP entries are not supported".into(),
            ));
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

        let unix_mode = (external_attrs >> 16) & 0o170000;
        if unix_mode == 0o120000 {
            return Err(CwsError::InvalidArchive(
                "symlink entries are forbidden in extension archives".into(),
            ));
        }

        let name_start = pos + 46;
        let name_end = name_start
            .checked_add(name_len)
            .ok_or_else(|| CwsError::InvalidArchive("ZIP filename overflow".into()))?;
        let next_pos = name_end
            .checked_add(extra_len)
            .and_then(|v| v.checked_add(comment_len))
            .ok_or_else(|| CwsError::InvalidArchive("ZIP CD entry overflow".into()))?;
        if next_pos > cd_end {
            return Err(CwsError::InvalidArchive(
                "ZIP Central Directory entry extends past CD end".into(),
            ));
        }

        let raw_name = std::str::from_utf8(&zip[name_start..name_end])
            .map_err(|_| CwsError::InvalidArchive("non-UTF-8 filename in archive".into()))?;
        let (rel_path, is_dir) = validate_zip_entry_path(raw_name)?;
        let normalized_key = rel_path
            .to_string_lossy()
            .replace('\\', "/")
            .to_ascii_lowercase();
        if !seen_entry_paths.insert(normalized_key) {
            return Err(CwsError::InvalidArchive(format!(
                "duplicate ZIP Central Directory entry rejected: {raw_name}"
            )));
        }
        let out_path = dest_dir.join(&rel_path);
        if !out_path.starts_with(dest_dir) {
            return Err(CwsError::InvalidArchive(format!(
                "path escaped destination root: {raw_name}"
            )));
        }

        if is_dir {
            fs::create_dir_all(&out_path).map_err(|e| {
                CwsError::Io(format!("failed to create dir {}: {e}", out_path.display()))
            })?;
            pos = next_pos;
            continue;
        }

        if total_uncompressed
            .checked_add(declared_uncompressed)
            .is_none_or(|sum| sum > max_uncompressed_bytes)
        {
            return Err(CwsError::InvalidArchive(format!(
                "archive exceeds {max_uncompressed_bytes} byte uncompressed limit"
            )));
        }

        if local_offset + 30 > cd_offset {
            return Err(CwsError::InvalidArchive(
                "truncated ZIP Local File Header".into(),
            ));
        }
        if read_u32_le(zip, local_offset)? != 0x0403_4b50 {
            return Err(CwsError::InvalidArchive(
                "invalid ZIP Local File Header signature".into(),
            ));
        }
        let l_name_len = read_u16_le(zip, local_offset + 26)? as usize;
        let l_extra_len = read_u16_le(zip, local_offset + 28)? as usize;
        let data_start = local_offset
            .checked_add(30)
            .and_then(|v| v.checked_add(l_name_len))
            .and_then(|v| v.checked_add(l_extra_len))
            .ok_or_else(|| CwsError::InvalidArchive("ZIP Local File Header overflow".into()))?;
        let data_end = data_start
            .checked_add(compressed_size)
            .ok_or_else(|| CwsError::InvalidArchive("ZIP compressed data overflow".into()))?;
        if data_end > cd_offset {
            return Err(CwsError::InvalidArchive(
                "ZIP entry data overlaps Central Directory".into(),
            ));
        }
        let compressed_slice = &zip[data_start..data_end];

        if let Some(parent) = out_path.parent() {
            fs::create_dir_all(parent).map_err(|e| {
                CwsError::Io(format!("failed to create dir {}: {e}", parent.display()))
            })?;
        }

        let remaining_budget = max_uncompressed_bytes - total_uncompressed;
        let mut crc = Crc::new();

        let mut out_file = File::create(&out_path)
            .map_err(|e| CwsError::Io(format!("failed to create {}: {e}", out_path.display())))?;

        let write_result: Result<usize, CwsError> = (|| {
            let mut local_written: usize = 0;
            match method {
                0 => {
                    if compressed_slice.len() > remaining_budget {
                        return Err(CwsError::InvalidArchive(format!(
                            "archive exceeds {max_uncompressed_bytes} byte uncompressed limit"
                        )));
                    }
                    crc.update(compressed_slice);
                    out_file.write_all(compressed_slice).map_err(|e| {
                        CwsError::Io(format!("write error for {}: {e}", out_path.display()))
                    })?;
                    local_written = compressed_slice.len();
                }
                8 => {
                    let mut decoder = DeflateDecoder::new(compressed_slice);
                    let mut buf = [0u8; 8192];
                    loop {
                        let n = decoder.read(&mut buf).map_err(|e| {
                            CwsError::InvalidArchive(format!(
                                "deflate decode error for {raw_name}: {e}"
                            ))
                        })?;
                        if n == 0 {
                            break;
                        }
                        local_written = local_written
                            .checked_add(n)
                            .ok_or_else(|| {
                                CwsError::InvalidArchive("archive size overflow".into())
                            })?;
                        if local_written > remaining_budget {
                            return Err(CwsError::InvalidArchive(format!(
                                "archive exceeds {max_uncompressed_bytes} byte uncompressed limit"
                            )));
                        }
                        crc.update(&buf[..n]);
                        out_file.write_all(&buf[..n]).map_err(|e| {
                            CwsError::Io(format!("write error for {}: {e}", out_path.display()))
                        })?;
                    }
                }
                other => {
                    return Err(CwsError::InvalidArchive(format!(
                        "unsupported ZIP compression method {other} for {raw_name}"
                    )));
                }
            }
            if crc.sum() != expected_crc {
                return Err(CwsError::InvalidArchive(format!(
                    "CRC-32 mismatch for {raw_name}"
                )));
            }
            Ok(local_written)
        })();

        drop(out_file);
        let written_for_file = match write_result {
            Ok(n) => n,
            Err(err) => {
                let _ = fs::remove_file(&out_path);
                return Err(err);
            }
        };

        total_uncompressed += written_for_file;
        files_written += 1;
        pos = next_pos;
    }

    Ok((files_written, total_uncompressed))
}

/// Safely extracts a CRX2, CRX3, or ZIP extension archive into `dest_dir`,
/// enforcing zip-slip, symlink, 2,048-file, 64 MB uncompressed stream, and CRC-32 checks.
pub fn extract_crx_or_zip(
    archive_bytes: &[u8],
    dest_dir: &Path,
) -> Result<ArchiveExtractReport, CwsError> {
    let header = parse_crx_header(archive_bytes)?;
    let zip = &archive_bytes[header.zip_offset..];
    let (files_written, total_uncompressed_bytes) = extract_zip_bounded(
        zip,
        dest_dir,
        MAX_EXTENSION_FILES,
        MAX_EXTENSION_UNCOMPRESSED_BYTES,
    )?;
    Ok(ArchiveExtractReport {
        header,
        files_written,
        total_uncompressed_bytes,
    })
}

#[cfg(test)]
mod tests {
    use super::{extract_zip_bounded, validate_zip_entry_path};
    use flate2::Crc;

    fn make_store_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut cd = Vec::new();
        for (name, data) in entries {
            let local_off = out.len() as u32;
            let mut crc = Crc::new();
            crc.update(data);
            let crc_val = crc.sum();
            let nlen = name.len() as u16;
            let len = data.len() as u32;

            out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
            out.extend_from_slice(&20u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&crc_val.to_le_bytes());
            out.extend_from_slice(&len.to_le_bytes());
            out.extend_from_slice(&len.to_le_bytes());
            out.extend_from_slice(&nlen.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(data);

            cd.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
            cd.extend_from_slice(&20u16.to_le_bytes());
            cd.extend_from_slice(&20u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&crc_val.to_le_bytes());
            cd.extend_from_slice(&len.to_le_bytes());
            cd.extend_from_slice(&len.to_le_bytes());
            cd.extend_from_slice(&nlen.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u32.to_le_bytes());
            cd.extend_from_slice(&local_off.to_le_bytes());
            cd.extend_from_slice(name.as_bytes());
        }
        let cd_off = out.len() as u32;
        let cd_len = cd.len() as u32;
        let count = entries.len() as u16;
        out.extend_from_slice(&cd);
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

    #[test]
    fn rejects_conin_conout_and_duplicate_central_directory_entries() {
        for reserved in ["CONIN$", "CONOUT$", "dir/conin$.txt", "conout$.json"] {
            assert!(
                validate_zip_entry_path(reserved).is_err(),
                "expected {reserved} to be rejected"
            );
        }

        let tmp = tempfile::TempDir::new().unwrap();
        let dup_exact =
            make_store_zip(&[("manifest.json", b"{}"), ("manifest.json", b"{\"x\":1}")]);
        assert!(extract_zip_bounded(&dup_exact, tmp.path(), 64, 1024 * 1024).is_err());

        let dup_case = make_store_zip(&[("manifest.json", b"{}"), ("MANIFEST.JSON", b"{\"x\":1}")]);
        assert!(extract_zip_bounded(&dup_case, tmp.path(), 64, 1024 * 1024).is_err());
    }
}
