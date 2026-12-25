use super::atomic_io::backup_corrupt_file;
use crate::models::BrowserSettings;
use serde_json::{Map, Value};
use std::fs;
use std::path::Path;

fn try_merge_settings_object(base: &mut Map<String, Value>, incoming: &Map<String, Value>) {
    for (key, value) in incoming {
        let prev = base.insert(key.clone(), value.clone());
        let ok = serde_json::from_value::<BrowserSettings>(Value::Object(base.clone())).is_ok();
        if ok {
            continue;
        }
        // Restore previous value, then recursively salvage sub-keys if both are JSON objects
        // (e.g. a single invalid enum variant inside `eco` or `tunnel` preserves all siblings).
        match prev {
            Some(old) => {
                base.insert(key.clone(), old);
            }
            None => {
                base.remove(key);
            }
        }
        if let (Some(Value::Object(_)), Value::Object(sub_in)) = (base.get(key), value) {
            for (sub_k, sub_v) in sub_in {
                let sub_prev = base
                    .get_mut(key)
                    .and_then(Value::as_object_mut)
                    .and_then(|sub_base| sub_base.insert(sub_k.clone(), sub_v.clone()));
                let sub_ok =
                    serde_json::from_value::<BrowserSettings>(Value::Object(base.clone())).is_ok();
                if !sub_ok {
                    if let Some(sub_base_mut) = base.get_mut(key).and_then(Value::as_object_mut) {
                        match sub_prev {
                            Some(old_sub) => {
                                sub_base_mut.insert(sub_k.clone(), old_sub);
                            }
                            None => {
                                sub_base_mut.remove(sub_k);
                            }
                        }
                    }
                }
            }
        }
    }
}

fn salvage_settings_from_value(val: &Value, predates_onboarding: bool) -> BrowserSettings {
    let Some(incoming) = val.as_object() else {
        return BrowserSettings::default();
    };
    let mut base_val = serde_json::to_value(BrowserSettings::default())
        .unwrap_or_else(|_| Value::Object(Map::new()));
    if let Some(base_obj) = base_val.as_object_mut() {
        try_merge_settings_object(base_obj, incoming);
    }
    let mut settings = serde_json::from_value::<BrowserSettings>(base_val).unwrap_or_default();
    if predates_onboarding {
        settings.onboarding_completed = true;
    }
    settings
}

pub(crate) fn load_settings_single_parse(path: &Path, allow_backup: bool) -> BrowserSettings {
    let Ok(raw) = fs::read_to_string(path) else {
        return BrowserSettings::default();
    };
    match serde_json::from_str::<Value>(&raw) {
        Ok(val) => {
            let predates_onboarding = val
                .as_object()
                .is_some_and(|obj| !obj.contains_key("onboardingCompleted"));
            match serde_json::from_value::<BrowserSettings>(val.clone()) {
                Ok(mut settings) => {
                    if predates_onboarding {
                        settings.onboarding_completed = true;
                    }
                    settings
                }
                Err(_) => {
                    if allow_backup && !raw.trim().is_empty() {
                        backup_corrupt_file(path);
                    }
                    salvage_settings_from_value(&val, predates_onboarding)
                }
            }
        }
        Err(_) => {
            if allow_backup && !raw.trim().is_empty() {
                backup_corrupt_file(path);
            }
            BrowserSettings::default()
        }
    }
}

/// Side-effect-free settings reader: never acquires `profile.lock`, never mutates ACLs,
/// never writes files or `.corrupt.bak`, and never spawns a background writer thread.
pub fn read_settings_readonly(data_dir: &Path) -> BrowserSettings {
    let settings_path = data_dir.join("settings.json");
    let mut settings = load_settings_single_parse(&settings_path, false);
    if !settings.ai_api_key.is_empty() && crate::secrets::is_encrypted_secret(&settings.ai_api_key)
    {
        match crate::secrets::decrypt_secret(&settings.ai_api_key) {
            Ok(plain) => settings.ai_api_key = plain,
            Err(_) => settings.ai_api_key.clear(),
        }
    }
    if !settings.tunnel.custom_proxy_url.is_empty()
        && crate::secrets::is_encrypted_secret(&settings.tunnel.custom_proxy_url)
    {
        match crate::secrets::decrypt_secret(&settings.tunnel.custom_proxy_url) {
            Ok(plain) => settings.tunnel.custom_proxy_url = plain,
            Err(_) => settings.tunnel.custom_proxy_url.clear(),
        }
    }
    settings
}
