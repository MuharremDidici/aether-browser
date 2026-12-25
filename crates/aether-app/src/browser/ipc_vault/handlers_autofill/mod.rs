//! Autofill state, password prompt lifecycle, and inline autofill IPC handlers.

mod inline_autofill;
mod password_prompts;

use super::super::BrowserEngine;
use super::helpers::{
    enriched_vault_status, extract_origin_strict, is_vault_device_seamless, vault_protection_mode,
    wipe_vault_hello_state, zeroize_pending_prompt,
};
use aether_core::models::now_millis;
use serde_json::{json, Value};

pub(crate) fn is_password_autofill_blocked(
    tab_is_private: bool,
    tor_ephemeral_private: bool,
) -> bool {
    tab_is_private || tor_ephemeral_private
}

/// Validates that a page-reported form origin matches the tab's canonical origin exactly
/// (never eTLD+1), returning the trusted `tab_origin`.
pub(crate) fn verify_exact_tab_origin(tab_url: &str, reported_origin: &str) -> Option<String> {
    let tab_origin = extract_origin_strict(tab_url)?;
    let req_origin = extract_origin_strict(reported_origin)?;
    (tab_origin == req_origin).then_some(tab_origin)
}

impl BrowserEngine {
    pub(in crate::browser) fn try_build_autofill_state_payload(
        &mut self,
        tab_id: Option<&str>,
    ) -> Option<Value> {
        let target_tab = tab_id
            .or(self.tab_state.active_tab_id.as_deref())
            .and_then(|id| self.tabs.iter().find(|t| t.id == id))
            .cloned();
        let origin = target_tab
            .as_ref()
            .and_then(|tab| extract_origin_strict(&tab.url));
        let tor_eph = target_tab
            .as_ref()
            .map(|t| self.is_tor_ephemeral_private_active_for_workspace(&t.workspace_id))
            .unwrap_or_else(|| self.is_tor_ephemeral_private_active());

        let profile_dir = self.runtime.data_dir.clone();
        let (auto_locked, status, protection_mode, entries) = {
            let mut vault = self.try_vault_lock()?;
            let seamless = is_vault_device_seamless(&profile_dir, &vault);
            if seamless && vault.auto_lock_minutes() != 0 {
                vault.set_auto_lock_minutes(0);
            }
            let locked_now = if seamless {
                false
            } else {
                vault.check_auto_lock(now_millis())
            };
            let st = vault.status();
            let mode = vault_protection_mode(&profile_dir, &vault);
            let list = match (st.unlocked, target_tab.as_ref(), origin.as_ref()) {
                (true, Some(tab), Some(orig))
                    if !is_password_autofill_blocked(tab.is_private, tor_eph) =>
                {
                    vault.list(Some(orig))
                }
                _ => Vec::new(),
            };
            (locked_now, st, mode, list)
        };
        if auto_locked {
            if let Some(p) = self.vault_ui.pending_password_prompt.take() {
                zeroize_pending_prompt(p);
                self.emit("event:vault-password-prompt", Value::Null);
            }
            self.emit("event:vault-status", json!(status));
        }

        let Some(tab) = target_tab else {
            return Some(json!({
                "tabId": Value::Null,
                "origin": Value::Null,
                "hasForm": false,
                "locked": !status.unlocked,
                "initialized": status.initialized,
                "hasAnyEntries": status.entry_count > 0,
                "entries": [],
                "autoFilled": false,
                "showPicker": false,
                "protectionMode": protection_mode,
            }));
        };

        let has_form = self.vault_ui.password_form_tabs.contains(&tab.id);
        Some(json!({
            "tabId": tab.id,
            "origin": origin,
            "hasForm": has_form,
            "locked": !status.unlocked,
            "initialized": status.initialized,
            "hasAnyEntries": status.entry_count > 0,
            "entries": entries,
            "autoFilled": false,
            "showPicker": false,
            "protectionMode": protection_mode,
        }))
    }

    pub(in crate::browser) fn build_autofill_state_payload(
        &mut self,
        tab_id: Option<&str>,
    ) -> Value {
        if let Some(payload) = self.try_build_autofill_state_payload(tab_id) {
            return payload;
        }
        let target_tab = tab_id
            .or(self.tab_state.active_tab_id.as_deref())
            .and_then(|id| self.tabs.iter().find(|t| t.id == id));
        let origin = target_tab.and_then(|t| extract_origin_strict(&t.url));
        json!({
            "tabId": target_tab.map(|t| t.id.as_str()),
            "origin": origin,
            "hasForm": target_tab.is_some_and(|t| self.vault_ui.password_form_tabs.contains(&t.id)),
            "locked": true,
            "initialized": true,
            "hasAnyEntries": false,
            "entries": [],
            "autoFilled": false,
            "showPicker": false,
        })
    }

    /// Checks idle auto-lock; when transitioning unlocked -> locked, clears pending prompts
    /// and notifies the Chrome UI so its lock badge stays synced even when the Vault tab is closed.
    /// Uses `try_vault_lock()` so background UI-thread sweeps never block on Scrypt KDF.
    pub fn check_vault_auto_lock(&mut self) -> bool {
        let profile_dir = self.runtime.data_dir.clone();
        let Some((locked_now, status)) = self.try_vault_lock().map(|mut vault| {
            let seamless = is_vault_device_seamless(&profile_dir, &vault);
            if seamless && vault.auto_lock_minutes() != 0 {
                vault.set_auto_lock_minutes(0);
            }
            let locked = if seamless {
                false
            } else {
                vault.check_auto_lock_monotonic()
            };
            if locked && crate::vault_hello::should_clear_on_lock(&profile_dir) {
                wipe_vault_hello_state(&profile_dir);
            }
            (locked, enriched_vault_status(&profile_dir, &vault))
        }) else {
            return false;
        };
        if locked_now {
            if let Some(p) = self.vault_ui.pending_password_prompt.take() {
                zeroize_pending_prompt(p);
                self.emit("event:vault-password-prompt", Value::Null);
            }
            self.emit_autofill_state_for_active_tab(false);
            self.emit("event:vault-status", json!(status));
            true
        } else {
            false
        }
    }

    pub fn emit_autofill_state_for_active_tab(&mut self, _auto_fill_if_single: bool) {
        let active_id = self.tab_state.active_tab_id.clone();
        if let Some(payload) = self.try_build_autofill_state_payload(active_id.as_deref()) {
            self.emit("event:vault-autofill-state", payload);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{is_password_autofill_blocked, verify_exact_tab_origin};

    #[test]
    fn tor_ephemeral_private_blocks_password_autofill_and_save() {
        assert!(!is_password_autofill_blocked(false, false));
        assert!(is_password_autofill_blocked(true, false));
        assert!(is_password_autofill_blocked(false, true));
        assert!(is_password_autofill_blocked(true, true));
    }

    #[test]
    fn sec15_password_form_origin_requires_exact_match_and_stores_tab_origin() {
        assert_eq!(
            verify_exact_tab_origin(
                "https://login.example.com/signin?next=/",
                "https://login.example.com"
            ),
            Some("https://login.example.com".to_string())
        );
        assert_eq!(
            verify_exact_tab_origin(
                "https://login.example.com/signin",
                "https://login.example.com:443"
            ),
            Some("https://login.example.com".to_string())
        );
        assert_eq!(
            verify_exact_tab_origin(
                "https://evil.example.com/phish",
                "https://login.example.com"
            ),
            None
        );
        assert_eq!(
            verify_exact_tab_origin("https://sub.example.com/login", "https://example.com"),
            None
        );
        assert_eq!(
            verify_exact_tab_origin("http://example.com/login", "https://example.com"),
            None
        );
        assert_eq!(
            verify_exact_tab_origin("https://example.com:8443/login", "https://example.com"),
            None
        );
        assert_eq!(
            verify_exact_tab_origin("https://example.com/login", "not-a-url"),
            None
        );
    }
}
