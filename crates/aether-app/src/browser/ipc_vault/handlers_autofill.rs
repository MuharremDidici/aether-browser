use super::super::{arg_str, BrowserEngine, PendingPasswordPrompt};
use super::helpers::{
    classify_password_prompt, enriched_vault_status, extract_origin_strict, fill_address_in_tab,
    fill_card_in_tab, is_autofill_origin_allowed, is_vault_device_seamless,
    should_auto_show_autofill_picker, validate_inline_autofill_request_context,
    vault_protection_mode, wipe_vault_hello_state, zeroize_existing_pairs, zeroize_pending_prompt,
    zeroize_vault_entry,
};
use crate::webview2_hooks;
use aether_core::models::{now_millis, VaultEntry};
use serde_json::{json, Value};
use std::sync::atomic::Ordering;
use uuid::Uuid;

pub(crate) fn is_password_autofill_blocked(
    tab_is_private: bool,
    tor_ephemeral_private: bool,
) -> bool {
    tab_is_private || tor_ephemeral_private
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

    pub fn on_password_form_detected(&mut self, tab_id: String, origin: String, focused: bool) {
        let Some(tab) = self.tabs.iter().find(|t| t.id == tab_id).cloned() else {
            return;
        };
        let Some(tab_origin) = extract_origin_strict(&tab.url) else {
            return;
        };
        if tab_origin != origin && !aether_vault::origins_match(&origin, &tab_origin) {
            return;
        }
        self.vault_ui.password_form_tabs.insert(tab_id.clone());
        let is_private_ctx = is_password_autofill_blocked(
            tab.is_private,
            self.is_tor_ephemeral_private_active_for_workspace(&tab.workspace_id),
        );
        let profile_dir = self.runtime.data_dir.clone();
        let Some((auto_locked, status, protection_mode, entries)) =
            self.try_vault_lock().map(|mut vault| {
                let seamless = is_vault_device_seamless(&profile_dir, &vault);
                if seamless && vault.auto_lock_minutes() != 0 {
                    vault.set_auto_lock_minutes(0);
                }
                let locked_now = if seamless {
                    false
                } else {
                    vault.check_auto_lock_monotonic()
                };
                let st = vault.status();
                let mode = vault_protection_mode(&profile_dir, &vault);
                let list = if st.unlocked && !is_private_ctx {
                    vault.list(Some(&origin))
                } else {
                    Vec::new()
                };
                (locked_now, st, mode, list)
            })
        else {
            return;
        };
        if auto_locked {
            if let Some(p) = self.vault_ui.pending_password_prompt.take() {
                zeroize_pending_prompt(p);
                self.emit("event:vault-password-prompt", Value::Null);
            }
            self.emit("event:vault-status", json!(status));
        }

        // Security invariant: never fill credentials passively without explicit user gesture.
        if self.tab_state.active_tab_id.as_deref() == Some(tab_id.as_str()) {
            let show_picker = should_auto_show_autofill_picker(
                focused,
                is_private_ctx,
                status.unlocked,
                entries.len(),
            );
            self.emit(
                "event:vault-autofill-state",
                json!({
                    "tabId": tab_id,
                    "origin": origin,
                    "hasForm": true,
                    "locked": !status.unlocked,
                    "initialized": status.initialized,
                    "hasAnyEntries": status.entry_count > 0,
                    "entries": entries,
                    "autoFilled": false,
                    "showPicker": show_picker,
                    "protectionMode": protection_mode,
                }),
            );
        }
    }

    pub fn on_password_form_submitted(
        &mut self,
        tab_id: String,
        origin: String,
        title: String,
        username: String,
        mut password: String,
    ) {
        if password.is_empty() {
            return;
        }
        let Some(tab) = self.tabs.iter().find(|t| t.id == tab_id).cloned() else {
            aether_vault::zeroize_string(&mut password);
            return;
        };
        if is_password_autofill_blocked(
            tab.is_private,
            self.is_tor_ephemeral_private_active_for_workspace(&tab.workspace_id),
        ) {
            aether_vault::zeroize_string(&mut password);
            return;
        }
        let Some(tab_origin) = extract_origin_strict(&tab.url) else {
            aether_vault::zeroize_string(&mut password);
            return;
        };
        if tab_origin != origin && !aether_vault::origins_match(&origin, &tab_origin) {
            aether_vault::zeroize_string(&mut password);
            return;
        }

        let profile_dir = self.runtime.data_dir.clone();
        let (auto_locked, status, protection_mode, mut existing) = {
            let mut vault = self.vault_lock();
            let seamless = is_vault_device_seamless(&profile_dir, &vault);
            if seamless && vault.auto_lock_minutes() != 0 {
                vault.set_auto_lock_minutes(0);
            }
            let locked_now = if seamless {
                false
            } else {
                vault.check_auto_lock_monotonic()
            };
            let st = vault.status();
            let mode = vault_protection_mode(&profile_dir, &vault);
            let pairs: Vec<(String, String, String)> = if st.unlocked {
                vault
                    .list(Some(&origin))
                    .into_iter()
                    .filter_map(|sum| {
                        vault.get(&sum.id).map(|mut e| {
                            let id = e.id.clone();
                            let u = e.username.clone();
                            let p = e.password.clone();
                            zeroize_vault_entry(&mut e);
                            (id, u, p)
                        })
                    })
                    .collect()
            } else {
                Vec::new()
            };
            (locked_now, st, mode, pairs)
        };
        if auto_locked {
            if let Some(p) = self.vault_ui.pending_password_prompt.take() {
                zeroize_pending_prompt(p);
                self.emit("event:vault-password-prompt", Value::Null);
            }
            self.emit("event:vault-status", json!(status));
        }

        let (mode, existing_id) = if status.unlocked {
            let classified = classify_password_prompt(&existing, &username, &password);
            zeroize_existing_pairs(&mut existing);
            let Some((m, ex_id)) = classified else {
                aether_vault::zeroize_string(&mut password);
                return;
            };
            (m, ex_id)
        } else {
            zeroize_existing_pairs(&mut existing);
            ("save".to_string(), None)
        };

        let clean_title = if !title.trim().is_empty() {
            title.trim().to_string()
        } else if !tab.title.trim().is_empty() {
            tab.title.clone()
        } else {
            origin.clone()
        };
        let pass_len = password.chars().count();
        let prompt_id = Uuid::new_v4().to_string();

        if let Some(prev) = self.vault_ui.pending_password_prompt.take() {
            zeroize_pending_prompt(prev);
        }
        self.vault_ui.pending_password_prompt = Some(PendingPasswordPrompt {
            id: prompt_id.clone(),
            tab_id: tab_id.clone(),
            origin: origin.clone(),
            title: clean_title.clone(),
            username: username.clone(),
            password,
        });

        self.emit(
            "event:vault-password-prompt",
            json!({
                "id": prompt_id,
                "tabId": tab_id,
                "origin": origin,
                "title": clean_title,
                "username": username,
                "passwordLength": pass_len,
                "mode": mode,
                "existingId": existing_id,
                "vaultInitialized": status.initialized,
                "vaultUnlocked": status.unlocked,
                "protectionMode": protection_mode,
            }),
        );
    }

    pub(super) fn commit_password_prompt(&mut self, args: &[Value]) -> Result<Value, String> {
        self.check_vault_auto_lock();
        if !self.vault_lock().is_unlocked() {
            return Err("Password vault is locked".to_string());
        }
        let prompt_id = arg_str(args, 0);
        let Some(mut prompt) = self.vault_ui.pending_password_prompt.take() else {
            return Ok(json!({ "ok": false, "action": "missing" }));
        };
        if !prompt_id.is_empty() && prompt.id != prompt_id {
            self.vault_ui.pending_password_prompt = Some(prompt);
            return Ok(json!({ "ok": false, "action": "mismatch" }));
        }
        let final_username = args
            .get(1)
            .and_then(|v| v.as_str())
            .map(str::trim)
            .map(String::from)
            .unwrap_or_else(|| prompt.username.clone());
        let final_title = args
            .get(2)
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from)
            .unwrap_or_else(|| prompt.title.clone());

        let (classification, existing_target) = {
            let vault = self.vault_lock();
            let mut existing_pairs: Vec<(String, String, String)> = vault
                .list(Some(&prompt.origin))
                .into_iter()
                .filter_map(|s| {
                    vault.get(&s.id).map(|mut e| {
                        let tuple = (e.id.clone(), e.username.clone(), e.password.clone());
                        zeroize_vault_entry(&mut e);
                        tuple
                    })
                })
                .collect();

            let cls = classify_password_prompt(&existing_pairs, &final_username, &prompt.password);
            zeroize_existing_pairs(&mut existing_pairs);
            let target = cls
                .as_ref()
                .filter(|(action, _)| action == "update")
                .and_then(|(_, id)| id.as_deref().and_then(|eid| vault.get(eid)));
            (cls, target)
        };

        let Some((action, _)) = classification else {
            zeroize_pending_prompt(prompt);
            self.emit("event:vault-password-prompt", Value::Null);
            return Ok(json!({ "ok": true, "action": "unchanged" }));
        };

        let now = now_millis();
        let entry = match existing_target.filter(|_| action == "update") {
            Some(mut ex) => {
                let out = VaultEntry {
                    id: ex.id.clone(),
                    title: if final_title.is_empty() {
                        ex.title.clone()
                    } else {
                        final_title
                    },
                    origin: ex.origin.clone(),
                    username: if final_username.is_empty() {
                        ex.username.clone()
                    } else {
                        final_username
                    },
                    password: std::mem::take(&mut prompt.password),
                    notes: ex.notes.take(),
                    created_at: ex.created_at,
                    updated_at: now,
                    last_used_at: ex.last_used_at,
                    totp_secret: ex.totp_secret.take(),
                    password_updated_at: now,
                    favorite: ex.favorite,
                    tags: std::mem::take(&mut ex.tags),
                    category: ex.category.take(),
                };
                zeroize_vault_entry(&mut ex);
                out
            }
            None => VaultEntry {
                id: Uuid::new_v4().to_string(),
                title: final_title,
                origin: prompt.origin.clone(),
                username: final_username,
                password: std::mem::take(&mut prompt.password),
                notes: None,
                created_at: now,
                updated_at: now,
                last_used_at: None,
                totp_secret: None,
                password_updated_at: now,
                favorite: false,
                tags: Vec::new(),
                category: Some("login".to_string()),
            },
        };
        zeroize_pending_prompt(prompt);

        let saved = {
            let mut vault = self.vault_lock();
            self.ensure_vault_writable_under_lock()?;
            self.runtime.vault_write_gen.fetch_add(1, Ordering::AcqRel);
            vault.save(entry)?
        };
        self.emit("event:vault-password-prompt", Value::Null);
        self.emit_autofill_state_for_active_tab(false);
        Ok(json!({
            "ok": true,
            "action": if action == "update" { "updated" } else { "saved" },
            "entry": saved,
        }))
    }

    pub(super) fn fill_vault_tab(&mut self, args: &[Value]) -> Value {
        self.check_vault_auto_lock();
        let (raw_tab_id, entry_id) = if let Some(obj) = args.first().and_then(|v| v.as_object()) {
            (
                obj.get("tabId")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
                obj.get("entryId")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
            )
        } else {
            (arg_str(args, 0), arg_str(args, 1))
        };

        let target_tab_id = if raw_tab_id.is_empty() {
            self.tab_state.active_tab_id.clone().unwrap_or_default()
        } else {
            raw_tab_id
        };
        let Some(tab) = self.tabs.iter().find(|t| t.id == target_tab_id).cloned() else {
            return json!({ "ok": false });
        };
        if is_password_autofill_blocked(
            tab.is_private,
            self.is_tor_ephemeral_private_active_for_workspace(&tab.workspace_id),
        ) || !is_autofill_origin_allowed(&tab.url, "password")
        {
            return json!({ "ok": false });
        }
        let Some(tab_origin) = extract_origin_strict(&tab.url) else {
            return json!({ "ok": false });
        };

        let mut entry = {
            let mut vault = self.vault_lock();
            vault.touch(now_millis());
            if !vault.is_unlocked() {
                return json!({ "ok": false });
            }
            let Some(e) = vault.get(&entry_id) else {
                return json!({ "ok": false });
            };
            e
        };
        if !aether_vault::origins_match(&entry.origin, &tab_origin) {
            zeroize_vault_entry(&mut entry);
            return json!({ "ok": false });
        }
        if self.tab_state.tab_webviews.contains_key(&target_tab_id) {
            let resumed = self.resume_suspended_tab_if_needed(&target_tab_id);
            if let Some(wv) = self.tab_state.tab_webviews.get(&target_tab_id) {
                webview2_hooks::fill_credentials_in_tab(wv, &entry.username, &entry.password);
            }
            zeroize_vault_entry(&mut entry);
            if !self
                .runtime
                .vault_pw_change_in_flight
                .load(Ordering::Acquire)
            {
                let _ = self.vault_lock().touch_last_used(&entry_id, now_millis());
            }
            if resumed {
                self.emit_tabs_throttled();
            }
            return json!({ "ok": true });
        }
        zeroize_vault_entry(&mut entry);
        json!({ "ok": false })
    }

    pub(in crate::browser) fn build_inline_autofill_event_payload(
        &mut self,
        tab_id: &str,
        verified_origin: &str,
        kind: &str,
        page_rect: Option<crate::webview2_hooks::ipc_bridge::InlineAutofillAnchorRect>,
    ) -> Option<Value> {
        let anchor_rect =
            page_rect.map(
                |pr| match super::super::layout_chrome::get_tab_logical_bounds(tab_id) {
                    Some(tab_rect) => {
                        super::super::layout_chrome::translate_inline_anchor_to_chrome(pr, tab_rect)
                    }
                    None => pr,
                },
            );
        let profile_dir = self.runtime.data_dir.clone();
        let mut vault = self.vault_lock();
        let initialized = vault.status().initialized;
        let protection_mode = vault_protection_mode(&profile_dir, &vault);
        let mut payload = if !vault.is_unlocked() {
            json!({
                "tabId": tab_id,
                "origin": verified_origin,
                "kind": kind,
                "locked": true,
                "initialized": initialized,
                "protectionMode": protection_mode,
                "entries": [],
                "cards": [],
                "addresses": [],
            })
        } else {
            vault.touch(now_millis());
            match kind {
                "password" => {
                    let entries = vault.list(Some(verified_origin));
                    json!({
                        "tabId": tab_id,
                        "origin": verified_origin,
                        "kind": kind,
                        "locked": false,
                        "initialized": initialized,
                        "protectionMode": protection_mode,
                        "entries": entries,
                    })
                }
                "card" => {
                    let cards = vault.list_cards();
                    json!({
                        "tabId": tab_id,
                        "origin": verified_origin,
                        "kind": kind,
                        "locked": false,
                        "initialized": initialized,
                        "protectionMode": protection_mode,
                        "cards": cards,
                    })
                }
                "address" => {
                    let addresses = vault.list_addresses();
                    json!({
                        "tabId": tab_id,
                        "origin": verified_origin,
                        "kind": kind,
                        "locked": false,
                        "initialized": initialized,
                        "protectionMode": protection_mode,
                        "addresses": addresses,
                    })
                }
                _ => return None,
            }
        };
        if let (Some(obj), Some(rect)) = (payload.as_object_mut(), anchor_rect) {
            obj.insert("anchorRect".to_string(), json!(rect));
        }
        Some(payload)
    }

    pub fn on_inline_autofill_requested(
        &mut self,
        tab_id: &str,
        origin: &str,
        kind: &str,
        page_rect: Option<crate::webview2_hooks::ipc_bridge::InlineAutofillAnchorRect>,
    ) {
        self.check_vault_auto_lock();
        let Some(tab) = self.tabs.iter().find(|t| t.id == tab_id).cloned() else {
            return;
        };
        let tor_eph = self.is_tor_ephemeral_private_active_for_workspace(&tab.workspace_id);
        let Some(verified_origin) = validate_inline_autofill_request_context(
            &tab.url,
            tab.is_private,
            tor_eph,
            origin,
            kind,
        ) else {
            return;
        };

        if kind == "password" {
            self.on_password_form_detected(tab_id.to_string(), verified_origin.clone(), true);
        }

        if let Some(payload) =
            self.build_inline_autofill_event_payload(tab_id, &verified_origin, kind, page_rect)
        {
            self.emit("event:inline-autofill-requested", payload);
        }
    }

    pub(super) fn handle_autofill_inline(&mut self, args: &[Value]) -> Value {
        self.check_vault_auto_lock();
        let first = args.first();
        let raw_tab_id = first
            .and_then(|v| v.get("tabId").and_then(|s| s.as_str()))
            .unwrap_or("");
        let kind = first
            .and_then(|v| v.get("kind").and_then(|s| s.as_str()))
            .unwrap_or("");
        let item_id = first
            .and_then(|v| {
                v.get("itemId")
                    .or_else(|| v.get("entryId"))
                    .and_then(|s| s.as_str())
            })
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from);

        let target_tab_id = if raw_tab_id.is_empty() {
            self.tab_state.active_tab_id.clone().unwrap_or_default()
        } else {
            raw_tab_id.to_string()
        };
        let Some(tab) = self.tabs.iter().find(|t| t.id == target_tab_id).cloned() else {
            return json!({ "ok": false, "reason": "tab-not-found" });
        };
        let tor_eph = self.is_tor_ephemeral_private_active_for_workspace(&tab.workspace_id);
        let Some(tab_origin) = validate_inline_autofill_request_context(
            &tab.url,
            tab.is_private,
            tor_eph,
            &tab.url,
            kind,
        ) else {
            return json!({ "ok": false, "reason": "disallowed-context" });
        };
        let Some(wv) = self.tab_state.tab_webviews.get(&target_tab_id) else {
            return json!({ "ok": false, "reason": "webview-unmounted" });
        };

        let unlocked = {
            let mut vault = self.vault_lock();
            if !vault.is_unlocked() {
                false
            } else {
                vault.touch(now_millis());
                true
            }
        };
        if !unlocked {
            return json!({ "ok": false, "reason": "vault-locked" });
        }

        match kind {
            "password" => {
                let is_auto_fallback = item_id.is_none();
                let mut entry = {
                    let vault = self.vault_lock();
                    if let Some(ref eid) = item_id {
                        vault.get(eid)
                    } else {
                        vault
                            .list(Some(&tab_origin))
                            .into_iter()
                            .find(|s| aether_vault::origins_match_exact(&s.origin, &tab_origin))
                            .and_then(|s| vault.get(&s.id))
                    }
                };
                let Some(ref mut ent) = entry else {
                    return json!({ "ok": false, "reason": "entry-not-found" });
                };
                let origin_ok = if is_auto_fallback {
                    aether_vault::origins_match_exact(&ent.origin, &tab_origin)
                } else {
                    aether_vault::origins_match(&ent.origin, &tab_origin)
                };
                if !origin_ok {
                    zeroize_vault_entry(ent);
                    return json!({ "ok": false, "reason": "origin-mismatch" });
                }
                webview2_hooks::fill_credentials_in_tab(wv, &ent.username, &ent.password);
                let used_id = ent.id.clone();
                zeroize_vault_entry(ent);
                let _ = self.vault_lock().touch_last_used(&used_id, now_millis());
                json!({ "ok": true, "kind": "password" })
            }
            "card" => {
                let card = {
                    let vault = self.vault_lock();
                    if let Some(ref cid) = item_id {
                        vault.get_card(cid)
                    } else {
                        vault
                            .list_cards()
                            .into_iter()
                            .next()
                            .and_then(|s| vault.get_card(&s.id))
                    }
                };
                let Some(c) = card else {
                    return json!({ "ok": false, "reason": "card-not-found" });
                };
                fill_card_in_tab(wv, &c, &tab_origin);
                json!({ "ok": true, "kind": "card" })
            }
            "address" => {
                let addr = {
                    let vault = self.vault_lock();
                    if let Some(ref aid) = item_id {
                        vault.get_address(aid)
                    } else {
                        vault.list_addresses().into_iter().next()
                    }
                };
                let Some(a) = addr else {
                    return json!({ "ok": false, "reason": "address-not-found" });
                };
                fill_address_in_tab(wv, &a, &tab_origin);
                json!({ "ok": true, "kind": "address" })
            }
            _ => json!({ "ok": false, "reason": "invalid-kind" }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::is_password_autofill_blocked;

    #[test]
    fn tor_ephemeral_private_blocks_password_autofill_and_save() {
        assert!(!is_password_autofill_blocked(false, false));
        assert!(is_password_autofill_blocked(true, false));
        assert!(is_password_autofill_blocked(false, true));
        assert!(is_password_autofill_blocked(true, true));
    }
}
