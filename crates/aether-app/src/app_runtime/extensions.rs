use super::AppRuntime;
use aether_core::models::{ExtensionsManifest, InstalledExtension};
use aether_core::storage::{load_extensions_manifest, save_extensions_manifest, StorageManager};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

impl AppRuntime {
    // --- Extensions Management (`extensions.json` in profile `data_dir`) ---

    pub fn extensions_store_handle(&self) -> ExtensionsStoreHandle {
        ExtensionsStoreHandle {
            data_dir: self.data_dir.clone(),
            extensions: Arc::clone(&self.extensions),
            storage: Arc::clone(&self.storage),
        }
    }

    pub fn get_extensions(&self) -> ExtensionsManifest {
        self.extensions_store_handle().get_extensions()
    }

    pub fn set_extensions(&self, manifest: ExtensionsManifest) -> Result<(), String> {
        self.extensions_store_handle().set_extensions(manifest)
    }

    #[cfg(test)]
    pub fn upsert_extension(&self, ext: InstalledExtension) -> Result<ExtensionsManifest, String> {
        self.extensions_store_handle().upsert_extension(ext)
    }

    #[cfg(test)]
    pub fn set_extension_enabled(
        &self,
        id: &str,
        enabled: bool,
    ) -> Result<ExtensionsManifest, String> {
        self.extensions_store_handle()
            .set_extension_enabled(id, enabled)
    }

    #[cfg(test)]
    pub fn remove_extension(&self, id: &str) -> Result<ExtensionsManifest, String> {
        self.extensions_store_handle().remove_extension(id)
    }

    #[allow(dead_code)]
    pub fn set_extension_pinned(
        &self,
        id: &str,
        pinned: bool,
    ) -> Result<ExtensionsManifest, String> {
        let mut next = self.get_extensions();
        let Some(entry) = next.extensions.iter_mut().find(|e| e.id == id) else {
            return Err(format!("Extension not found: {id}"));
        };
        entry.pinned_to_toolbar = pinned;
        self.set_extensions(next.clone())?;
        Ok(next)
    }

    #[allow(dead_code)]
    pub fn record_extension_chromium_id(
        &self,
        ext_id: &str,
        profile_key: &str,
        chromium_id: &str,
    ) -> Option<ExtensionsManifest> {
        if chromium_id.trim().is_empty() || profile_key.trim().is_empty() {
            return None;
        }
        let mut next = self.get_extensions();
        let entry = next
            .extensions
            .iter_mut()
            .find(|e| e.id == ext_id || e.install_path == ext_id)?;
        let mut changed = false;
        if entry.chromium_id.as_deref() != Some(chromium_id) && entry.chromium_id.is_none() {
            entry.chromium_id = Some(chromium_id.to_string());
            changed = true;
        }
        if entry
            .chromium_ids_by_profile
            .get(profile_key)
            .map(String::as_str)
            != Some(chromium_id)
        {
            entry
                .chromium_ids_by_profile
                .insert(profile_key.to_string(), chromium_id.to_string());
            changed = true;
        }
        if !changed {
            return None;
        }
        self.set_extensions(next.clone()).ok()?;
        Some(next)
    }
}

/// Thread-safe handle for mutating and persisting `extensions.json` on worker threads
/// without sending non-`Send` WebView2 COM objects across threads.
#[derive(Clone)]
pub struct ExtensionsStoreHandle {
    pub data_dir: PathBuf,
    extensions: Arc<Mutex<ExtensionsManifest>>,
    storage: Arc<Mutex<StorageManager>>,
}

impl ExtensionsStoreHandle {
    pub fn get_extensions(&self) -> ExtensionsManifest {
        self.extensions
            .lock()
            .map(|m| m.clone())
            .unwrap_or_else(|_| load_extensions_manifest(&self.data_dir))
    }

    pub fn set_extensions(&self, manifest: ExtensionsManifest) -> Result<(), String> {
        save_extensions_manifest(&self.data_dir, &manifest)
            .map_err(|e| format!("Failed to save extensions manifest: {e}"))?;
        if let Ok(mut guard) = self.extensions.lock() {
            *guard = manifest.clone();
        }
        if let Ok(mut st) = self.storage.lock() {
            let _ = st.save_extensions(manifest);
        }
        Ok(())
    }

    pub fn upsert_extension(&self, ext: InstalledExtension) -> Result<ExtensionsManifest, String> {
        let mut next = self.get_extensions();
        next.upsert(ext);
        self.set_extensions(next.clone())?;
        Ok(next)
    }

    pub fn set_extension_enabled(
        &self,
        id: &str,
        enabled: bool,
    ) -> Result<ExtensionsManifest, String> {
        let mut next = self.get_extensions();
        if !next.set_enabled(id, enabled) {
            return Err(format!("Extension not found: {id}"));
        }
        self.set_extensions(next.clone())?;
        Ok(next)
    }

    pub fn remove_extension(&self, id: &str) -> Result<ExtensionsManifest, String> {
        let mut next = self.get_extensions();
        if !next.remove(id) {
            return Err(format!("Extension not found: {id}"));
        }
        self.set_extensions(next.clone())?;
        Ok(next)
    }
}
