//! Bounded CRX/ZIP archive extraction (delegated to `aether-core::extensions_pkg`).

use super::CwsError;
pub use aether_core::extensions_pkg::ArchiveExtractReport;
use std::path::{Path, PathBuf};

fn map_archive_err(msg: String) -> CwsError {
    if msg.starts_with("Failed to create ") || msg.starts_with("Write error for ") {
        CwsError::Io(msg)
    } else {
        CwsError::InvalidArchive(msg)
    }
}

/// Validates a relative archive entry path against zip-slip (`..`), absolute paths,
/// Windows drive prefixes, NUL bytes, empty segments, and Windows reserved/trailing-dot/space names.
pub(crate) fn validate_zip_entry_path(raw: &str) -> Result<(PathBuf, bool), CwsError> {
    aether_core::extensions_pkg::validate_zip_entry_path(raw).map_err(CwsError::InvalidArchive)
}

/// Safely extracts raw ZIP bytes into `dest_dir` with explicit file-count and byte limits.
pub(crate) fn extract_zip_bounded(
    zip: &[u8],
    dest_dir: &Path,
    max_files: usize,
    max_uncompressed_bytes: usize,
) -> Result<(usize, usize), CwsError> {
    aether_core::extensions_pkg::extract_zip_bounded(
        zip,
        dest_dir,
        max_files,
        max_uncompressed_bytes,
    )
    .map_err(map_archive_err)
}

/// Safely extracts a CRX2, CRX3, or ZIP extension archive into `dest_dir`,
/// enforcing zip-slip, symlink, 2,048-file, 64 MB uncompressed stream, and CRC-32 checks.
pub fn extract_crx_or_zip(
    archive_bytes: &[u8],
    dest_dir: &Path,
) -> Result<ArchiveExtractReport, CwsError> {
    aether_core::extensions_pkg::extract_crx_or_zip(archive_bytes, dest_dir)
        .map_err(map_archive_err)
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
