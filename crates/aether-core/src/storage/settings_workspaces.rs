use crate::models::{
    now_millis, BrowserSettings, SiteBoostConfig, SitePermissionEntry, TabGroup, Workspace,
};
use serde_json::Value;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use super::{read_json_inner, StorageManager};

const MAX_SITE_PERMISSIONS: usize = 5000;

/// Strict RFC 3986 `%XX` percent decoding (preserves `+`, `&`, `=` literally).
fn percent_decode_basic(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (
                (bytes[i + 1] as char).to_digit(16),
                (bytes[i + 2] as char).to_digit(16),
            ) {
                out.push(((hi << 4) | lo) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    match String::from_utf8(out) {
        Ok(s) => s,
        Err(e) => String::from_utf8_lossy(e.as_bytes()).into_owned(),
    }
}

fn preserve_redacted_proxy_credentials(saved: &str, incoming: &str) -> String {
    let saved_trimmed = saved.trim();
    let inc_trimmed = incoming.trim();
    if saved_trimmed.is_empty() || inc_trimmed.is_empty() {
        return incoming.to_string();
    }
    let (Ok(saved_u), Ok(mut inc_u)) =
        (url::Url::parse(saved_trimmed), url::Url::parse(inc_trimmed))
    else {
        return incoming.to_string();
    };
    let user_redacted = inc_u.username() == "***";
    let pass_redacted = inc_u.password() == Some("***");
    if !user_redacted && !pass_redacted {
        return incoming.to_string();
    }
    let same_endpoint = saved_u.scheme().eq_ignore_ascii_case(inc_u.scheme())
        && saved_u.host_str().map(|h| h.to_ascii_lowercase())
            == inc_u.host_str().map(|h| h.to_ascii_lowercase())
        && saved_u.port_or_known_default() == inc_u.port_or_known_default();
    if !same_endpoint {
        return incoming.to_string();
    }
    if user_redacted && pass_redacted {
        return saved_trimmed.to_string();
    }
    if user_redacted && !saved_u.username().is_empty() {
        if inc_u.password() == saved_u.password() {
            return saved_trimmed.to_string();
        }
        let raw_user = zeroize::Zeroizing::new(percent_decode_basic(saved_u.username()));
        if inc_u.set_username(&raw_user).is_err() {
            eprintln!("[aether-storage] warning: could not restore redacted proxy username");
        }
    }
    if pass_redacted {
        if let Some(saved_pass) = saved_u.password() {
            if inc_u.username() == saved_u.username() {
                return saved_trimmed.to_string();
            }
            let raw_pass = zeroize::Zeroizing::new(percent_decode_basic(saved_pass));
            if inc_u.set_password(Some(&raw_pass)).is_err() {
                eprintln!("[aether-storage] warning: could not restore redacted proxy password");
            }
        }
    }
    inc_u.into()
}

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

    pub fn clear_unreadable_proxy_url(&mut self) {
        self.settings_encrypted_proxy_url_raw = None;
    }

    pub fn try_update_settings(
        &mut self,
        mut next: BrowserSettings,
    ) -> Result<BrowserSettings, String> {
        if !self.is_profile_locked() {
            return Err("Cannot write settings.json without holding profile.lock".into());
        }
        let had_readable_proxy = !self.settings.tunnel.custom_proxy_url.is_empty();
        let next_proxy_empty = next.tunnel.custom_proxy_url.trim().is_empty();
        // Protect `ai_api_key` from redacted round-trip overwrites (`redacted_for_ipc()` sets
        // `ai_api_key = ""` and `ai_api_key_configured = true`).
        let preserve_redacted_ai_key = next.ai_api_key.is_empty()
            && next.ai_api_key_configured
            && (!self.settings.ai_api_key.is_empty()
                || self.settings_encrypted_ai_key_raw.is_some());
        if preserve_redacted_ai_key {
            next.ai_api_key = self.settings.ai_api_key.clone();
        }
        next.tunnel.custom_proxy_url = preserve_redacted_proxy_credentials(
            &self.settings.tunnel.custom_proxy_url,
            &next.tunnel.custom_proxy_url,
        );
        let next_ai_raw = if !next.ai_api_key.is_empty() {
            None
        } else {
            self.settings_encrypted_ai_key_raw.as_deref()
        };
        let next_proxy_raw = if !next.tunnel.custom_proxy_url.is_empty()
            || (had_readable_proxy && next_proxy_empty)
        {
            None
        } else {
            self.settings_encrypted_proxy_url_raw.as_deref()
        };
        let disk_settings = encrypt_settings_for_disk(&next, next_ai_raw, next_proxy_raw)?;
        let mut old_settings = std::mem::replace(&mut self.settings, next);
        old_settings.zeroize_secrets();
        if !self.settings.ai_api_key.is_empty() {
            self.settings_encrypted_ai_key_raw = None;
        }
        if !self.settings.tunnel.custom_proxy_url.is_empty()
            || (had_readable_proxy && next_proxy_empty)
        {
            self.clear_unreadable_proxy_url();
        }
        self.writer
            .schedule_owned(self.data_dir.join("settings.json"), disk_settings, true);
        Ok(self.settings.clone())
    }

    pub fn update_settings(&mut self, next: BrowserSettings) -> BrowserSettings {
        match self.try_update_settings(next) {
            Ok(saved) => saved,
            Err(err) => {
                eprintln!("[aether-core] skipping settings.json write because secret encryption failed: {err}");
                self.settings.clone()
            }
        }
    }

    // --- Workspaces & Groups ---
    pub fn workspaces(&self) -> Vec<Workspace> {
        (*self.workspaces).clone()
    }

    pub fn save_workspaces(&mut self, workspaces: Vec<Workspace>) -> std::io::Result<()> {
        if !self.is_profile_locked() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::WouldBlock,
                "Cannot write workspaces.json without holding profile.lock",
            ));
        }
        self.workspaces = Arc::new(workspaces);
        self.writer.schedule_arc(
            self.data_dir.join("workspaces.json"),
            Arc::clone(&self.workspaces),
            true,
        );
        Ok(())
    }

    pub fn tab_groups(&self) -> Vec<TabGroup> {
        (*self.tab_groups).clone()
    }

    pub fn save_tab_groups(&mut self, groups: Vec<TabGroup>) -> std::io::Result<()> {
        if !self.is_profile_locked() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::WouldBlock,
                "Cannot write groups.json without holding profile.lock",
            ));
        }
        self.tab_groups = Arc::new(groups);
        self.writer.schedule_arc(
            self.data_dir.join("groups.json"),
            Arc::clone(&self.tab_groups),
            true,
        );
        Ok(())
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
            _ => (*self.permissions).clone(),
        }
    }

    pub fn set_permission(
        &mut self,
        origin: String,
        permission: String,
        setting: String,
    ) -> SitePermissionEntry {
        let now = now_millis();
        let perms = Arc::make_mut(&mut self.permissions);
        if let Some(existing) = perms
            .iter_mut()
            .find(|p| p.origin == origin && p.permission == permission)
        {
            existing.setting = setting;
            existing.updated_at = now;
            let clone = existing.clone();
            self.writer.schedule_arc(
                self.data_dir.join("permissions.json"),
                Arc::clone(&self.permissions),
                true,
            );
            return clone;
        }
        if perms.len() >= MAX_SITE_PERMISSIONS {
            if let Some((oldest_idx, _)) =
                perms.iter().enumerate().min_by_key(|(_, p)| p.updated_at)
            {
                perms.remove(oldest_idx);
            }
        }
        let entry = SitePermissionEntry {
            origin,
            permission,
            setting,
            updated_at: now,
        };
        perms.push(entry.clone());
        self.writer.schedule_arc(
            self.data_dir.join("permissions.json"),
            Arc::clone(&self.permissions),
            true,
        );
        entry
    }

    pub fn clear_permissions(&mut self, origin: Option<&str>) {
        let perms = Arc::make_mut(&mut self.permissions);
        match origin {
            Some(orig) if !orig.is_empty() => perms.retain(|p| p.origin != orig),
            _ => perms.clear(),
        }
        self.writer.schedule_arc(
            self.data_dir.join("permissions.json"),
            Arc::clone(&self.permissions),
            true,
        );
    }

    // --- Site Boosts (Typed `SiteBoostConfig` + Value compat helpers) ---
    pub fn list_boost_configs(&self) -> HashMap<String, SiteBoostConfig> {
        (*self.boosts).clone()
    }

    pub fn save_boost_config(
        &mut self,
        host: String,
        mut config: SiteBoostConfig,
    ) -> std::io::Result<HashMap<String, SiteBoostConfig>> {
        if !self.is_profile_locked() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::WouldBlock,
                "Cannot write boosts.json without holding profile.lock",
            ));
        }
        if config.host.is_empty() {
            config.host = host.clone();
        }
        Arc::make_mut(&mut self.boosts).insert(host, config);
        self.writer.schedule_arc(
            self.data_dir.join("boosts.json"),
            Arc::clone(&self.boosts),
            true,
        );
        Ok((*self.boosts).clone())
    }

    pub fn delete_boost(&mut self, origin: &str) -> bool {
        let removed = Arc::make_mut(&mut self.boosts).remove(origin).is_some();
        if removed {
            self.writer.schedule_arc(
                self.data_dir.join("boosts.json"),
                Arc::clone(&self.boosts),
                true,
            );
        }
        removed
    }
}

fn encrypt_secret_field<F>(
    field: &mut String,
    preserved_encrypted_raw: Option<&str>,
    encrypt_fn: &mut F,
) -> Result<(), String>
where
    F: FnMut(&str) -> Result<String, String>,
{
    if !field.is_empty() {
        if !crate::secrets::is_encrypted_secret(field) {
            match encrypt_fn(field) {
                Ok(cipher) => *field = cipher,
                Err(err) => {
                    if let Some(raw_cipher) = preserved_encrypted_raw {
                        *field = raw_cipher.to_string();
                    } else {
                        return Err(err);
                    }
                }
            }
        }
    } else if let Some(raw_cipher) = preserved_encrypted_raw {
        *field = raw_cipher.to_string();
    }
    Ok(())
}

pub(crate) fn encrypt_settings_for_disk_with<F>(
    settings: &BrowserSettings,
    preserved_encrypted_ai_raw: Option<&str>,
    preserved_encrypted_proxy_raw: Option<&str>,
    mut encrypt_fn: F,
) -> Result<BrowserSettings, String>
where
    F: FnMut(&str) -> Result<String, String>,
{
    let mut disk = settings.clone();
    disk.ai_api_key_configured = false;
    encrypt_secret_field(
        &mut disk.ai_api_key,
        preserved_encrypted_ai_raw,
        &mut encrypt_fn,
    )?;
    encrypt_secret_field(
        &mut disk.tunnel.custom_proxy_url,
        preserved_encrypted_proxy_raw,
        &mut encrypt_fn,
    )?;
    Ok(disk)
}

pub(crate) fn encrypt_settings_for_disk(
    settings: &BrowserSettings,
    preserved_encrypted_ai_raw: Option<&str>,
    preserved_encrypted_proxy_raw: Option<&str>,
) -> Result<BrowserSettings, String> {
    encrypt_settings_for_disk_with(
        settings,
        preserved_encrypted_ai_raw,
        preserved_encrypted_proxy_raw,
        crate::secrets::encrypt_secret,
    )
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

pub(crate) fn read_boosts_compat_inner(
    path: &Path,
    allow_backup: bool,
) -> HashMap<String, SiteBoostConfig> {
    if let Some(raw) = read_json_inner::<HashMap<String, Value>>(path, allow_backup) {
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
        store.set_permission(
            "https://meet.example".into(),
            "camera".into(),
            "allow".into(),
        );
        assert_eq!(
            store.list_permissions(Some("https://meet.example")).len(),
            1
        );

        store
            .save_boost_config(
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
                    hidden_selectors: Vec::new(),
                    font_family: None,
                },
            )
            .unwrap();
        store.flush();

        let reloaded = StorageManager::new(dir.clone());
        assert_eq!(reloaded.list_permissions(None).len(), 1);
        assert!(
            reloaded
                .list_boost_configs()
                .get("https://example.com")
                .unwrap()
                .force_dark
        );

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

        #[cfg(windows)]
        {
            let on_disk_raw = fs::read_to_string(dir.join("settings.json")).unwrap();
            let on_disk_val: Value = serde_json::from_str(&on_disk_raw).unwrap();
            let stored_key = on_disk_val
                .get("aiApiKey")
                .and_then(|v| v.as_str())
                .unwrap();
            assert!(
                !on_disk_raw.contains(secret),
                "plaintext secret must never hit disk"
            );
            assert!(
                stored_key.starts_with("dpapi:v1:"),
                "expected dpapi:v1: prefix on disk, got: {stored_key}"
            );
        }

        let reloaded = StorageManager::new(dir.clone());
        assert_eq!(reloaded.settings_ref().ai_api_key, secret);
        assert_eq!(reloaded.settings().ai_api_key, secret);

        // Redacted round-trip patch must NOT wipe saved `ai_api_key`
        let mut redacted = reloaded.settings().redacted_for_ipc();
        assert!(redacted.ai_api_key.is_empty());
        assert!(redacted.ai_api_key_configured);
        redacted.theme = "paper".into();
        drop(reloaded);
        let mut store_ro = StorageManager::new(dir.clone());
        let saved_redacted = store_ro.update_settings(redacted);
        assert_eq!(saved_redacted.ai_api_key, secret);
        assert_eq!(saved_redacted.theme, "paper");
        drop(store_ro);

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

        #[cfg(windows)]
        {
            let migrated_raw = fs::read_to_string(legacy_dir.join("settings.json")).unwrap();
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
        let err = encrypt_settings_for_disk_with(&settings, None, None, |_| {
            Err("simulated DPAPI error".to_string())
        })
        .unwrap_err();
        assert!(err.contains("DPAPI"));

        // With preserved ciphertext, encryption error preserves the existing encrypted blob
        let preserved = encrypt_settings_for_disk_with(
            &settings,
            Some("dpapi:v1:preserved-blob"),
            None,
            |_| Err("simulated DPAPI error".to_string()),
        )
        .unwrap();
        assert_eq!(preserved.ai_api_key, "dpapi:v1:preserved-blob");
    }

    #[test]
    fn settings_encrypts_proxy_url_at_rest_migrates_plaintext_and_preserves_redacted_patch() {
        let dir = std::env::temp_dir().join(format!("aether-dpapi-proxy-{}", Uuid::new_v4()));
        let secret_proxy = "socks5://alice:s3cr3tPass@proxy.example.com:1080";

        {
            let mut store = StorageManager::new(dir.clone());
            let mut next = store.settings();
            next.tunnel.mode = "proxy".into();
            next.tunnel.custom_proxy_url = secret_proxy.to_string();
            store.update_settings(next);

            // Redacted patch returning from renderer IPC must preserve saved credentials
            let mut redacted_patch = store.settings().redacted_for_ipc();
            assert_eq!(
                redacted_patch.tunnel.custom_proxy_url,
                "socks5://***:***@proxy.example.com:1080"
            );
            redacted_patch.tunnel.dpi_chunk_size = 8;
            let saved = store.update_settings(redacted_patch);
            assert_eq!(saved.tunnel.custom_proxy_url, secret_proxy);
            assert_eq!(saved.tunnel.dpi_chunk_size, 8);

            // Redacted patch targeting a DIFFERENT proxy host must NOT inherit old credentials
            let mut other_host = store.settings().redacted_for_ipc();
            other_host.tunnel.custom_proxy_url = "socks5://***:***@other.example.com:1080".into();
            let updated_other = store.update_settings(other_host);
            assert_eq!(
                updated_other.tunnel.custom_proxy_url,
                "socks5://***:***@other.example.com:1080"
            );

            // Restore real proxy for disk check
            let mut restore = store.settings();
            restore.tunnel.custom_proxy_url = secret_proxy.to_string();
            store.update_settings(restore);
            store.flush();
        }

        #[cfg(windows)]
        {
            let on_disk_raw = fs::read_to_string(dir.join("settings.json")).unwrap();
            let on_disk_val: Value = serde_json::from_str(&on_disk_raw).unwrap();
            let stored_proxy = on_disk_val["tunnel"]["customProxyUrl"].as_str().unwrap();
            assert!(!on_disk_raw.contains("s3cr3tPass"));
            assert!(stored_proxy.starts_with("dpapi:v1:"));
        }

        let reloaded = StorageManager::new(dir.clone());
        assert_eq!(
            reloaded.settings_ref().tunnel.custom_proxy_url,
            secret_proxy
        );
        drop(reloaded);

        // Legacy plaintext proxy URL migrates on load
        let legacy_dir =
            std::env::temp_dir().join(format!("aether-dpapi-proxy-legacy-{}", Uuid::new_v4()));
        fs::create_dir_all(&legacy_dir).unwrap();
        fs::write(
            legacy_dir.join("settings.json"),
            format!(r#"{{"tunnel":{{"mode":"proxy","customProxyUrl":"{secret_proxy}"}}}}"#),
        )
        .unwrap();
        let migrated = StorageManager::new(legacy_dir.clone());
        assert_eq!(
            migrated.settings_ref().tunnel.custom_proxy_url,
            secret_proxy
        );
        #[cfg(windows)]
        {
            let migrated_raw = fs::read_to_string(legacy_dir.join("settings.json")).unwrap();
            assert!(!migrated_raw.contains("s3cr3tPass"));
        }

        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&legacy_dir);
    }

    #[test]
    fn permissions_enforce_sane_cap() {
        let dir = std::env::temp_dir().join(format!("aether-perms-cap-{}", Uuid::new_v4()));
        let mut store = StorageManager::new(dir.clone());
        for i in 0..(MAX_SITE_PERMISSIONS + 15) {
            store.set_permission(
                format!("https://site-{i}.example"),
                "notifications".into(),
                "deny".into(),
            );
        }
        assert_eq!(store.list_permissions(None).len(), MAX_SITE_PERMISSIONS);
        assert_eq!(
            preserve_redacted_proxy_credentials(
                "http://user+1:p%26ss%3D1+ok@proxy.example:8080",
                "http://***:new+pass@proxy.example:8080",
            ),
            "http://user+1:new+pass@proxy.example:8080/"
        );
        assert_eq!(
            preserve_redacted_proxy_credentials(
                "http://user+1:p+ss&eq=1@proxy.example:8080",
                "http://other:***@proxy.example:8080",
            ),
            "http://other:p+ss&eq%3D1@proxy.example:8080/"
        );
        assert_eq!(percent_decode_basic("a+b&c=d%2B%26%3D%20z"), "a+b&c=d+&= z");

        let _ = fs::remove_dir_all(&dir);
    }
}
