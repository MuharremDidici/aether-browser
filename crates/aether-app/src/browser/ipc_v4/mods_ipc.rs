//! Aether Mods manifest validation, CSS-token sanitization, and save/toggle/remove IPC.

use super::boost_css_gen::sanitize_boost_css_dual;
use crate::browser::{arg_str, BrowserEngine};
use aether_core::models::AetherModManifest;
use serde_json::{json, Value};
use uuid::Uuid;

impl BrowserEngine {
    pub(super) fn handle_mods_save(&mut self, args: &[Value]) -> Result<Value, String> {
        const MAX_AETHER_MODS: usize = 64;
        const MAX_MOD_TOKENS: usize = 64;
        const MAX_MOD_TOKEN_KEY_LEN: usize = 64;
        const MAX_MOD_TOKEN_VAL_LEN: usize = 256;
        const MAX_MOD_NAME_LEN: usize = 128;
        const MAX_MOD_VERSION_LEN: usize = 32;
        const MAX_MOD_AUTHOR_LEN: usize = 128;
        const MAX_MOD_DESCRIPTION_LEN: usize = 512;
        const MAX_MOD_ID_LEN: usize = 64;
        let raw = args
            .first()
            .cloned()
            .ok_or_else(|| "Missing Aether Mod manifest".to_string())?;
        let mut mod_manifest: AetherModManifest =
            serde_json::from_value(raw).map_err(|e| format!("Invalid AetherModManifest: {e}"))?;
        if mod_manifest.id.trim().is_empty() {
            mod_manifest.id = format!("mod-{}", Uuid::new_v4().simple());
        } else {
            let id_trim = mod_manifest.id.trim();
            if id_trim.len() > MAX_MOD_ID_LEN
                || !id_trim
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
            {
                return Err("Invalid Aether Mod id".to_string());
            }
            mod_manifest.id = id_trim.to_string();
        }
        mod_manifest.name = mod_manifest
            .name
            .trim()
            .chars()
            .filter(|c| !c.is_control())
            .take(MAX_MOD_NAME_LEN)
            .collect();
        if mod_manifest.name.is_empty() {
            return Err("Aether Mod name cannot be empty".to_string());
        }
        mod_manifest.version = mod_manifest
            .version
            .trim()
            .chars()
            .filter(|c| !c.is_control())
            .take(MAX_MOD_VERSION_LEN)
            .collect();
        mod_manifest.author = mod_manifest
            .author
            .trim()
            .chars()
            .filter(|c| !c.is_control())
            .take(MAX_MOD_AUTHOR_LEN)
            .collect();
        mod_manifest.description = mod_manifest
            .description
            .trim()
            .chars()
            .filter(|c| !c.is_control())
            .take(MAX_MOD_DESCRIPTION_LEN)
            .collect();
        if mod_manifest.tokens.len() > MAX_MOD_TOKENS {
            return Err(format!(
                "Aether Mod exceeds maximum token count ({MAX_MOD_TOKENS})"
            ));
        }
        let mut sanitized_tokens =
            std::collections::HashMap::with_capacity(mod_manifest.tokens.len());
        for (raw_key, raw_val) in mod_manifest.tokens {
            let key = raw_key.trim().to_string();
            let val = raw_val.trim().to_string();
            if key.is_empty()
                || key.len() > MAX_MOD_TOKEN_KEY_LEN
                || !key
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
            {
                return Err(format!("Invalid Aether Mod token key: '{key}'"));
            }
            if val.len() > MAX_MOD_TOKEN_VAL_LEN
                || val.chars().any(char::is_control)
                || val.contains([';', '{', '}', '<', '>'])
            {
                return Err(format!("Invalid Aether Mod token value for '{key}'"));
            }
            // Enforce CSS safety sanitizer across every token declaration and store sanitized output.
            let decl_css = format!(":root {{ {key}: {val}; }}");
            let sanitized_decl = sanitize_boost_css_dual(&decl_css)
                .map_err(|e| format!("Aether Mod token '{key}' rejected by CSS sanitizer: {e}"))?;
            let sanitized_val = sanitized_decl
                .trim()
                .strip_prefix(":root")
                .map(str::trim)
                .and_then(|s| s.strip_prefix('{'))
                .and_then(|s| s.strip_suffix('}'))
                .map(|s| s.trim().trim_end_matches(';').trim())
                .and_then(|s| s.strip_prefix(key.as_str()))
                .map(str::trim)
                .and_then(|s| s.strip_prefix(':'))
                .map(|s| s.trim().to_string())
                .ok_or_else(|| {
                    format!("Aether Mod token '{key}' failed sanitizer normalization")
                })?;
            if sanitized_val.is_empty() && !val.is_empty() {
                return Err(format!(
                    "Aether Mod token '{key}' stripped to empty by CSS sanitizer"
                ));
            }
            if sanitized_val.len() > MAX_MOD_TOKEN_VAL_LEN
                || sanitized_val.chars().any(char::is_control)
                || sanitized_val.contains([';', '{', '}', '<', '>'])
            {
                return Err(format!(
                    "Invalid sanitized Aether Mod token value for '{key}'"
                ));
            }
            sanitized_tokens.insert(key, sanitized_val);
        }
        mod_manifest.tokens = sanitized_tokens;
        let mut settings = self.storage_lock().settings();
        if let Some(pos) = settings
            .aether_mods
            .iter()
            .position(|m| m.id == mod_manifest.id)
        {
            // Preserve server-owned safe-mode / crash-tracking state across manifest updates.
            mod_manifest.safe_mode_disabled = settings.aether_mods[pos].safe_mode_disabled;
            mod_manifest.crash_count = settings.aether_mods[pos].crash_count;
            settings.aether_mods[pos] = mod_manifest;
        } else {
            if settings.aether_mods.len() >= MAX_AETHER_MODS {
                return Err(format!(
                    "Maximum number of Aether Mods reached ({MAX_AETHER_MODS})"
                ));
            }
            mod_manifest.safe_mode_disabled = false;
            mod_manifest.crash_count = 0;
            settings.aether_mods.push(mod_manifest);
        }
        let saved = self.save_and_emit_settings(settings);
        self.emit("event:mods-updated", json!(&saved.aether_mods));
        Ok(json!(saved.aether_mods))
    }

    pub(super) fn handle_mods_toggle(&mut self, args: &[Value]) -> Result<Value, String> {
        let obj = args.first().and_then(|v| v.as_object());
        let id = obj
            .and_then(|o| o.get("id").and_then(|v| v.as_str()))
            .map(String::from)
            .unwrap_or_else(|| arg_str(args, 0));
        let enabled = obj
            .and_then(|o| o.get("enabled").and_then(|v| v.as_bool()))
            .or_else(|| args.get(1).and_then(|v| v.as_bool()))
            .ok_or_else(|| "Expected { id, enabled } for mods:toggle".to_string())?;
        let reset_safe_mode = obj
            .and_then(|o| o.get("resetSafeMode").and_then(|v| v.as_bool()))
            .unwrap_or(false);
        let mut settings = self.storage_lock().settings();
        let Some(entry) = settings.aether_mods.iter_mut().find(|m| m.id == id) else {
            return Err(format!("Mod not found: {id}"));
        };
        if enabled && entry.safe_mode_disabled && !reset_safe_mode {
            return Err(format!(
                "Mod '{id}' is disabled by safe mode after {} crash(es); pass resetSafeMode=true to re-enable",
                entry.crash_count
            ));
        }
        if reset_safe_mode {
            entry.safe_mode_disabled = false;
            entry.crash_count = 0;
        }
        entry.enabled = enabled;
        let saved = self.save_and_emit_settings(settings);
        self.emit("event:mods-updated", json!(&saved.aether_mods));
        Ok(json!(saved.aether_mods))
    }

    pub(super) fn handle_mods_remove(&mut self, args: &[Value]) -> Result<Value, String> {
        let id = args
            .first()
            .and_then(|v| v.as_str().or_else(|| v.get("id").and_then(|s| s.as_str())))
            .map(String::from)
            .unwrap_or_else(|| arg_str(args, 0));
        let mut settings = self.storage_lock().settings();
        let before = settings.aether_mods.len();
        settings.aether_mods.retain(|m| m.id != id);
        if settings.aether_mods.len() == before {
            return Err(format!("Mod not found: {id}"));
        }
        let saved = self.save_and_emit_settings(settings);
        self.emit("event:mods-updated", json!(&saved.aether_mods));
        Ok(json!(saved.aether_mods))
    }
}
