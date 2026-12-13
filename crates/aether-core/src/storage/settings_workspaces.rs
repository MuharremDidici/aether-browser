use crate::models::{
    now_millis, BrowserSettings, SiteBoostConfig, SitePermissionEntry, TabGroup, Workspace,
};
use serde_json::Value;
use std::collections::HashMap;
use std::path::Path;

use super::{read_json, StorageManager};

impl StorageManager {
    // --- Settings ---
    pub fn settings(&self) -> BrowserSettings {
        self.settings.clone()
    }

    pub fn settings_ref(&self) -> &BrowserSettings {
        &self.settings
    }

    pub fn has_ai_api_key(&self) -> bool {
        !self.settings.ai_api_key.is_empty() || self.settings_encrypted_ai_key_raw.is_some()
    }

    pub fn clear_unreadable_ai_api_key(&mut self) {
        self.settings_encrypted_ai_key_raw = None;
    }

    pub fn update_settings(&mut self, next: BrowserSettings) -> BrowserSettings {
        self.settings = next;
        if !self.settings.ai_api_key.is_empty() {
            self.settings_encrypted_ai_key_raw = None;
        }
        match encrypt_settings_for_disk(
            &self.settings,
            self.settings_encrypted_ai_key_raw.as_deref(),
        ) {
            Ok(disk_settings) => {
                self.writer
                    .schedule_owned(self.data_dir.join("settings.json"), disk_settings, true);
            }
            Err(err) => {
                eprintln!("[aether-core] skipping settings.json write because secret encryption failed: {err}");
            }
        }
        self.settings.clone()
    }

    // --- Workspaces & Groups ---
    pub fn workspaces(&self) -> Vec<Workspace> {
        self.workspaces.clone()
    }

    pub fn save_workspaces(&mut self, workspaces: Vec<Workspace>) {
        self.workspaces = workspaces;
        self.writer
            .schedule(self.data_dir.join("workspaces.json"), &self.workspaces, true);
    }

    pub fn tab_groups(&self) -> Vec<TabGroup> {
        self.tab_groups.clone()
    }

    pub fn save_tab_groups(&mut self, groups: Vec<TabGroup>) {
        self.tab_groups = groups;
        self.writer
            .schedule(self.data_dir.join("groups.json"), &self.tab_groups, true);
    }

    // --- Site Permissions ---
    pub fn list_permissions(&self, origin: Option<&str>) -> Vec<SitePermissionEntry> {
        match origin {
            Some(orig) if !orig.is_empty() => self
                .permissions
                .iter()
                .filter(|p| p.origin == orig)
                .cloned()
                .collect(),
            _ => self.permissions.clone(),
        }
    }

    pub fn set_permission(
        &mut self,
        origin: String,
        permission: String,
        setting: String,
    ) -> SitePermissionEntry {
        let now = now_millis();
        if let Some(existing) = self
            .permissions
            .iter_mut()
            .find(|p| p.origin == origin && p.permission == permission)
        {
            existing.setting = setting;
            existing.updated_at = now;
            let clone = existing.clone();
            self.writer.schedule(
                self.data_dir.join("permissions.json"),
                &self.permissions,
                true,
            );
            return clone;
        }
        let entry = SitePermissionEntry {
            origin,
            permission,
            setting,
            updated_at: now,
        };
        self.permissions.push(entry.clone());
        self.writer.schedule(
            self.data_dir.join("permissions.json"),
            &self.permissions,
            true,
        );
        entry
    }

    pub fn clear_permissions(&mut self, origin: Option<&str>) {
        match origin {
            Some(orig) if !orig.is_empty() => self.permissions.retain(|p| p.origin != orig),
            _ => self.permissions.clear(),
        }
        self.writer.schedule(
            self.data_dir.join("permissions.json"),
            &self.permissions,
            true,
        );
    }

    // --- Site Boosts (Typed `SiteBoostConfig` + Value compat helpers) ---
    pub fn list_boost_configs(&self) -> HashMap<String, SiteBoostConfig> {
        self.boosts.clone()
    }

    pub fn save_boost_config(
        &mut self,
        host: String,
        mut config: SiteBoostConfig,
    ) -> HashMap<String, SiteBoostConfig> {
        if config.host.is_empty() {
            config.host = host.clone();
        }
        self.boosts.insert(host, config);
        self.writer
            .schedule(self.data_dir.join("boosts.json"), &self.boosts, true);
        self.boosts.clone()
    }

    pub fn delete_boost(&mut self, origin: &str) -> bool {
        let removed = self.boosts.remove(origin).is_some();
        if removed {
            self.writer
                .schedule(self.data_dir.join("boosts.json"), &self.boosts, true);
        }
        removed
    }
}

pub(crate) fn encrypt_settings_for_disk_with<F>(
    settings: &BrowserSettings,
    preserved_encrypted_raw: Option<&str>,
    encrypt_fn: F,
) -> Result<BrowserSettings, String>
where
    F: FnOnce(&str) -> Result<String, String>,
{
    let mut disk = settings.clone();
    disk.ai_api_key_configured = false;
    if !disk.ai_api_key.is_empty() {
        if !crate::secrets::is_encrypted_secret(&disk.ai_api_key) {
            match encrypt_fn(&disk.ai_api_key) {
                Ok(cipher) => disk.ai_api_key = cipher,
                Err(err) => {
                    if let Some(raw_cipher) = preserved_encrypted_raw {
                        disk.ai_api_key = raw_cipher.to_string();
                    } else {
                        return Err(err);
                    }
                }
            }
        }
    } else if let Some(raw_cipher) = preserved_encrypted_raw {
        disk.ai_api_key = raw_cipher.to_string();
    }
    Ok(disk)
}

pub(crate) fn encrypt_settings_for_disk(
    settings: &BrowserSettings,
    preserved_encrypted_raw: Option<&str>,
) -> Result<BrowserSettings, String> {
    encrypt_settings_for_disk_with(settings, preserved_encrypted_raw, crate::secrets::encrypt_secret)
}

fn parse_boost_value(host: &str, val: &Value) -> SiteBoostConfig {
    if let Ok(mut cfg) = serde_json::from_value::<SiteBoostConfig>(val.clone()) {
        if cfg.host.is_empty() {
            cfg.host = host.to_string();
        }
        cfg.normalize_legacy_css(val.get("customCss").is_some());
        cfg
    } else {
        let mut cfg = SiteBoostConfig {
            host: host.to_string(),
            ..Default::default()
        };
        if let Some(css) = val
            .get("customCss")
            .or_else(|| val.get("css"))
            .and_then(|v| v.as_str())
        {
            cfg.custom_css = css.to_string();
        }
        cfg
    }
}

pub(crate) fn read_boosts_compat(path: &Path) -> HashMap<String, SiteBoostConfig> {
    if let Some(raw) = read_json::<HashMap<String, Value>>(path) {
        return raw
            .into_iter()
            .map(|(k, v)| {
                let parsed = parse_boost_value(&k, &v);
                (k, parsed)
            })
            .collect();
    }
    HashMap::new()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use uuid::Uuid;

    #[test]
    fn permissions_and_legacy_boosts_load_cleanly() {
        let dir = std::env::temp_dir().join(format!("aether-perms-boost-{}", Uuid::new_v4()));
        let mut store = StorageManager::new(dir.clone());
        store.set_permission("https://meet.example".into(), "camera".into(), "allow".into());
        assert_eq!(store.list_permissions(Some("https://meet.example")).len(), 1);

        store.save_boost_config(
            "https://example.com".into(),
            SiteBoostConfig {
                host: "https://example.com".into(),
                enabled: true,
                force_dark: true,
                font_scale: 1.15,
                sepia_tint: false,
                grayscale: false,
                hide_images: false,
                reader_tint: "sepia".into(),
                custom_css: "body { color: red; }".into(),
                css: None,
            },
        );
        store.flush();

        let reloaded = StorageManager::new(dir.clone());
        assert_eq!(reloaded.list_permissions(None).len(), 1);
        assert!(reloaded
            .list_boost_configs()
            .get("https://example.com")
            .unwrap()
            .force_dark);

        let dir3 = std::env::temp_dir().join(format!("aether-legacy-boost-{}", Uuid::new_v4()));
        fs::create_dir_all(&dir3).unwrap();
        fs::write(
            dir3.join("boosts.json"),
            r#"{"https://example.com": {"css": "body{color:red}"}}"#,
        )
        .unwrap();
        let legacy_store = StorageManager::new(dir3.clone());
        let loaded_boost = legacy_store
            .list_boost_configs()
            .get("https://example.com")
            .cloned()
            .expect("legacy boost should load");
        assert_eq!(loaded_boost.host, "https://example.com");
        assert_eq!(loaded_boost.custom_css, "body{color:red}");

        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&dir3);
    }

    #[test]
    fn settings_encrypts_ai_api_key_at_rest_and_migrates_legacy_plaintext() {
        let dir = std::env::temp_dir().join(format!("aether-dpapi-settings-{}", Uuid::new_v4()));
        let secret = "sk-aether-super-secret-99887766";

        {
            let mut store = StorageManager::new(dir.clone());
            let mut next = store.settings();
            next.ai_api_key = secret.to_string();
            let returned = store.update_settings(next);
            assert_eq!(returned.ai_api_key, secret);
            assert_eq!(store.settings_ref().ai_api_key, secret);
            store.flush();
        }

        let on_disk_raw = fs::read_to_string(dir.join("settings.json")).unwrap();
        let on_disk_val: Value = serde_json::from_str(&on_disk_raw).unwrap();
        let stored_key = on_disk_val
            .get("aiApiKey")
            .and_then(|v| v.as_str())
            .unwrap();

        #[cfg(windows)]
        {
            assert!(!on_disk_raw.contains(secret), "plaintext secret must never hit disk");
            assert!(
                stored_key.starts_with("dpapi:v1:"),
                "expected dpapi:v1: prefix on disk, got: {stored_key}"
            );
        }

        let reloaded = StorageManager::new(dir.clone());
        assert_eq!(reloaded.settings_ref().ai_api_key, secret);
        assert_eq!(reloaded.settings().ai_api_key, secret);
        drop(reloaded);

        let legacy_dir =
            std::env::temp_dir().join(format!("aether-dpapi-legacy-{}", Uuid::new_v4()));
        fs::create_dir_all(&legacy_dir).unwrap();
        let legacy_secret = "sk-legacy-plaintext-key-1234";
        fs::write(
            legacy_dir.join("settings.json"),
            format!(r#"{{"aiApiKey":"{legacy_secret}","theme":"nord"}}"#),
        )
        .unwrap();

        let migrated_store = StorageManager::new(legacy_dir.clone());
        assert_eq!(migrated_store.settings_ref().ai_api_key, legacy_secret);
        assert_eq!(migrated_store.settings_ref().theme, "nord");

        let migrated_raw = fs::read_to_string(legacy_dir.join("settings.json")).unwrap();
        #[cfg(windows)]
        {
            assert!(!migrated_raw.contains(legacy_secret));
            let migrated_val: Value = serde_json::from_str(&migrated_raw).unwrap();
            assert!(migrated_val["aiApiKey"]
                .as_str()
                .unwrap()
                .starts_with("dpapi:v1:"));
        }

        let reloaded_migrated = StorageManager::new(legacy_dir.clone());
        assert_eq!(reloaded_migrated.settings_ref().ai_api_key, legacy_secret);

        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&legacy_dir);
    }

    #[test]
    fn encrypt_settings_for_disk_never_wipes_key_on_encryption_failure() {
        let settings = BrowserSettings {
            ai_api_key: "sk-live-secret".to_string(),
            ..Default::default()
        };

        // Without preserved ciphertext, encryption error must propagate instead of wiping to ""
        let err = encrypt_settings_for_disk_with(&settings, None, |_| {
            Err("simulated DPAPI error".to_string())
        })
        .unwrap_err();
        assert!(err.contains("DPAPI"));

        // With preserved ciphertext, encryption error preserves the existing encrypted blob
        let preserved = encrypt_settings_for_disk_with(
            &settings,
            Some("dpapi:v1:preserved-blob"),
            |_| Err("simulated DPAPI error".to_string()),
        )
        .unwrap();
        assert_eq!(preserved.ai_api_key, "dpapi:v1:preserved-blob");
    }
}
