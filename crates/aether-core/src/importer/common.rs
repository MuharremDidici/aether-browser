use std::fs::File;
use std::io::Read;
use std::path::Path;

pub(super) const MAX_IMPORT_HISTORY: usize = 5000;
pub(super) const MAX_DETECT_EXACT_BYTES: u64 = 512 * 1024;
pub(super) const MAX_BOOKMARK_TREE_DEPTH: usize = 32;
pub(super) const MAX_IMPORT_TEXT_BYTES: u64 = 32 * 1024 * 1024;

pub(super) fn is_safe_import_http_url(url: &str) -> bool {
    crate::net::is_safe_http_url(url)
}

/// Reads at most `max_bytes` from `path` using `Read::take(max_bytes + 1)` to avoid
/// metadata-length TOCTOU races if the file grows while being read.
pub(super) fn read_bounded_file_bytes(path: &Path, max_bytes: u64) -> Result<Vec<u8>, String> {
    let file = File::open(path).map_err(|e| format!("Could not open {}: {e}", path.display()))?;
    let mut buf = Vec::new();
    let limit = max_bytes.saturating_add(1);
    file.take(limit)
        .read_to_end(&mut buf)
        .map_err(|e| format!("Could not read {}: {e}", path.display()))?;
    if buf.len() as u64 > max_bytes {
        return Err(format!(
            "File {} exceeds maximum allowed import size ({max_bytes} bytes)",
            path.display()
        ));
    }
    Ok(buf)
}

pub(super) fn read_bounded_file_string(path: &Path, max_bytes: u64) -> Result<String, String> {
    let bytes = read_bounded_file_bytes(path, max_bytes)?;
    String::from_utf8(bytes).map_err(|e| format!("File {} is not valid UTF-8: {e}", path.display()))
}
