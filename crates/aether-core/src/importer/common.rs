use std::fs;
use std::path::Path;

pub(super) const MAX_IMPORT_HISTORY: usize = 5000;
pub(super) const MAX_DETECT_EXACT_BYTES: u64 = 512 * 1024;
pub(super) const MAX_BOOKMARK_TREE_DEPTH: usize = 32;
pub(super) const MAX_IMPORT_TEXT_BYTES: u64 = 32 * 1024 * 1024;

pub(super) fn is_safe_import_http_url(url: &str) -> bool {
    !url.chars().any(char::is_control)
        && (url
            .get(..7)
            .map(|p| p.eq_ignore_ascii_case("http://"))
            .unwrap_or(false)
            || url
                .get(..8)
                .map(|p| p.eq_ignore_ascii_case("https://"))
                .unwrap_or(false))
}

pub(super) fn read_bounded_file_bytes(path: &Path, max_bytes: u64) -> Result<Vec<u8>, String> {
    let meta = fs::metadata(path).map_err(|e| format!("Could not stat {}: {e}", path.display()))?;
    if meta.len() > max_bytes {
        return Err(format!(
            "File {} exceeds maximum allowed import size ({max_bytes} bytes)",
            path.display()
        ));
    }
    fs::read(path).map_err(|e| format!("Could not read {}: {e}", path.display()))
}

pub(super) fn read_bounded_file_string(path: &Path, max_bytes: u64) -> Result<String, String> {
    let bytes = read_bounded_file_bytes(path, max_bytes)?;
    String::from_utf8(bytes).map_err(|e| format!("File {} is not valid UTF-8: {e}", path.display()))
}
