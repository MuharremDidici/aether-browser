use std::fs;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

use super::protocol::{
    normalize_and_validate_rel_path, validate_segment, ByocFolderProvider, ByocSyncTransport,
    BYOC_CHECKPOINTS_DIR, BYOC_CHECKPOINT_EXT, BYOC_DELTAS_DIR, BYOC_DELTA_EXT, BYOC_ROOT_DIR,
};
use crate::storage::write_bytes_atomic;
use crate::sync::MAX_SYNC_BUNDLE_BYTES;

/// Direct folder-backed BYOC transport for OneDrive, Google Drive Desktop, iCloud Drive, Dropbox, or NAS.
#[derive(Debug, Clone)]
pub struct ByocFsTransport {
    root_dir: PathBuf,
}

impl ByocFsTransport {
    /// Creates a folder-backed transport rooted at `root_dir` (creating `AetherSyncV2/` subdirectories on demand).
    pub fn new(root_dir: impl Into<PathBuf>) -> Result<Self, String> {
        let root_dir = root_dir.into();
        if root_dir.as_os_str().is_empty() {
            return Err("BYOC folder root cannot be empty".to_string());
        }
        for comp in root_dir.components() {
            if matches!(comp, Component::ParentDir) {
                return Err("BYOC folder root must not contain parent '..' segments".to_string());
            }
        }
        Ok(Self { root_dir })
    }

    /// Creates a transport using the default desktop sync folder for a known provider.
    pub fn for_provider(provider: ByocFolderProvider) -> Result<Self, String> {
        let hint = provider.default_folder_hint().ok_or_else(|| {
            "No automatic path hint for NasOrCustom; supply explicit path".to_string()
        })?;
        Self::new(hint)
    }

    pub fn root_dir(&self) -> &Path {
        &self.root_dir
    }

    fn resolve_validated(&self, rel_path: &str) -> Result<PathBuf, String> {
        let parts = normalize_and_validate_rel_path(rel_path)?;
        let mut full = self.root_dir.clone();
        for p in parts {
            full.push(p);
        }
        Ok(full)
    }

    fn read_bounded_file(path: &Path) -> Result<Vec<u8>, String> {
        let meta =
            fs::symlink_metadata(path).map_err(|e| format!("Failed to stat BYOC object: {e}"))?;
        if meta.file_type().is_symlink() || !meta.is_file() {
            return Err("BYOC object must be a regular file (symlinks rejected)".to_string());
        }
        if meta.len() > MAX_SYNC_BUNDLE_BYTES as u64 {
            return Err("BYOC object exceeds maximum allowed bundle size".to_string());
        }
        let file = fs::File::open(path).map_err(|e| format!("Failed to open BYOC object: {e}"))?;
        let mut bytes = Vec::new();
        file.take((MAX_SYNC_BUNDLE_BYTES + 1) as u64)
            .read_to_end(&mut bytes)
            .map_err(|e| format!("Failed to read BYOC object: {e}"))?;
        if bytes.len() > MAX_SYNC_BUNDLE_BYTES {
            return Err("BYOC object exceeds maximum allowed bundle size".to_string());
        }
        Ok(bytes)
    }
}

impl ByocSyncTransport for ByocFsTransport {
    fn list_delta_paths(&self) -> Result<Vec<String>, String> {
        let deltas_root = self.root_dir.join(BYOC_ROOT_DIR).join(BYOC_DELTAS_DIR);
        if !deltas_root.exists() {
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        let dev_entries = fs::read_dir(&deltas_root)
            .map_err(|e| format!("Failed to read BYOC deltas directory: {e}"))?;
        for dev_res in dev_entries {
            let dev_entry = dev_res.map_err(|e| format!("Failed to list device dir: {e}"))?;
            let dev_type = dev_entry
                .file_type()
                .map_err(|e| format!("Failed to inspect device dir type: {e}"))?;
            if !dev_type.is_dir() {
                continue;
            }
            let dev_name = dev_entry.file_name().to_string_lossy().into_owned();
            if validate_segment(&dev_name, "device_id").is_err() {
                continue;
            }
            let file_entries = fs::read_dir(dev_entry.path())
                .map_err(|e| format!("Failed to read device delta dir: {e}"))?;
            for file_res in file_entries {
                let file_entry = file_res.map_err(|e| format!("Failed to list delta file: {e}"))?;
                let file_type = file_entry
                    .file_type()
                    .map_err(|e| format!("Failed to inspect delta file type: {e}"))?;
                if !file_type.is_file() {
                    continue;
                }
                let fname = file_entry.file_name().to_string_lossy().into_owned();
                if fname.starts_with('.') || !fname.ends_with(BYOC_DELTA_EXT) {
                    continue;
                }
                if validate_segment(&fname, "delta_file").is_ok() {
                    out.push(format!(
                        "{BYOC_ROOT_DIR}/{BYOC_DELTAS_DIR}/{dev_name}/{fname}"
                    ));
                }
            }
        }
        out.sort();
        Ok(out)
    }

    fn put_delta_bytes(&self, rel_path: &str, bytes: &[u8]) -> Result<(), String> {
        if bytes.len() > MAX_SYNC_BUNDLE_BYTES {
            return Err("Delta payload exceeds MAX_SYNC_BUNDLE_BYTES".to_string());
        }
        let target = self.resolve_validated(rel_path)?;
        if fs::symlink_metadata(&target).is_ok() {
            return Err(format!("Append-only delta already exists: {rel_path}"));
        }
        write_bytes_atomic(&target, bytes)
            .map_err(|e| format!("Failed to write BYOC delta atomically: {e}"))
    }

    fn get_delta_bytes(&self, rel_path: &str) -> Result<Vec<u8>, String> {
        let target = self.resolve_validated(rel_path)?;
        Self::read_bounded_file(&target)
    }

    fn list_checkpoint_paths(&self) -> Result<Vec<String>, String> {
        let ckpt_root = self.root_dir.join(BYOC_ROOT_DIR).join(BYOC_CHECKPOINTS_DIR);
        if !ckpt_root.exists() {
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        let entries = fs::read_dir(&ckpt_root)
            .map_err(|e| format!("Failed to read BYOC checkpoints directory: {e}"))?;
        for entry_res in entries {
            let entry = entry_res.map_err(|e| format!("Failed to list checkpoint file: {e}"))?;
            let ftype = entry
                .file_type()
                .map_err(|e| format!("Failed to inspect checkpoint file type: {e}"))?;
            if !ftype.is_file() {
                continue;
            }
            let fname = entry.file_name().to_string_lossy().into_owned();
            if fname.starts_with('.') || !fname.ends_with(BYOC_CHECKPOINT_EXT) {
                continue;
            }
            if validate_segment(&fname, "checkpoint_file").is_ok() {
                out.push(format!("{BYOC_ROOT_DIR}/{BYOC_CHECKPOINTS_DIR}/{fname}"));
            }
        }
        out.sort();
        Ok(out)
    }

    fn put_checkpoint_bytes(&self, rel_path: &str, bytes: &[u8]) -> Result<(), String> {
        if bytes.len() > MAX_SYNC_BUNDLE_BYTES {
            return Err("Checkpoint payload exceeds MAX_SYNC_BUNDLE_BYTES".to_string());
        }
        let target = self.resolve_validated(rel_path)?;
        write_bytes_atomic(&target, bytes)
            .map_err(|e| format!("Failed to write BYOC checkpoint atomically: {e}"))
    }

    fn get_checkpoint_bytes(&self, rel_path: &str) -> Result<Vec<u8>, String> {
        let target = self.resolve_validated(rel_path)?;
        Self::read_bounded_file(&target)
    }

    fn delete_object(&self, rel_path: &str) -> Result<(), String> {
        let target = self.resolve_validated(rel_path)?;
        match fs::remove_file(&target) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(format!("Failed to delete BYOC object: {err}")),
        }
    }
}
