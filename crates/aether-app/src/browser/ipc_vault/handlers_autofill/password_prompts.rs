//! Password form detection, submission capture, save/update prompts, and tab credential fill.

use super::super::super::{arg_str, BrowserEngine, PendingPasswordPrompt};
use super::super::helpers::{
    classify_password_prompt, extract_origin_strict, is_autofill_origin_allowed,
    is_vault_device_seamless, should_auto_show_autofill_picker, vault_protection_mode,
    zeroize_existing_pairs, zeroize_pending_prompt, zeroize_vault_entry,
};
use super::{is_password_autofill_blocked, verify_exact_tab_origin};
use crate::webview2_hooks;
use aether_core::models::{now_millis, VaultEntry};
use serde_json::{json, Value};
use std::sync::atomic::Ordering;
use uuid::Uuid;

impl BrowserEngine {
    pub fn on_password_form_detected(&mut self, tab_id: String, origin: String, focused: bool) {
        let Some(tab) = self.tabs.iter().find(|t| t.id == tab_id).cloned() else {
            return;
        };
        let Some(tab_origin) = verify_exact_tab_origin(&tab.url, &origin) else {
            return;
        };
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
                    vault.list(Some(&tab_origin))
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
                    "origin": tab_origin,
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
        let Some(tab_origin) = verify_exact_tab_origin(&tab.url, &origin) else {
            aether_vault::zeroize_string(&mut password);
            return;
        };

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
                    .list(Some(&tab_origin))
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
            tab_origin.clone()
        };
        let pass_len = password.chars().count();
        let prompt_id = Uuid::new_v4().to_string();

        if let Some(prev) = self.vault_ui.pending_password_prompt.take() {
            zeroize_pending_prompt(prev);
        }
        self.vault_ui.pending_password_prompt = Some(PendingPasswordPrompt {
            id: prompt_id.clone(),
            tab_id: tab_id.clone(),
            origin: tab_origin.clone(),
            title: clean_title.clone(),
            username: username.clone(),
            password,
        });

        self.emit(
            "event:vault-password-prompt",
            json!({
                "id": prompt_id,
                "tabId": tab_id,
                "origin": tab_origin,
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

    pub(in crate::browser::ipc_vault) fn commit_password_prompt(
        &mut self,
        args: &[Value],
    ) -> Result<Value, String> {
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

    pub(in crate::browser::ipc_vault) fn handle_vault_fill_tab_deferred(
        &mut self,
        msg: &super::super::super::IpcMessage,
    ) -> super::super::super::IpcReply {
        use super::super::super::IpcReply;
        use super::inline_autofill::{
            consume_verified_autofill_ticket, issue_verified_autofill_ticket,
        };
        use crate::events::UserEvent;

        self.check_vault_auto_lock();
        let (raw_tab_id, entry_id, verified_ticket) =
            if let Some(obj) = msg.args.first().and_then(|v| v.as_object()) {
                (
                    obj.get("tabId")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string(),
                    obj.get("entryId")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string(),
                    obj.get("_verifiedTicket")
                        .and_then(|v| v.as_str())
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(String::from),
                )
            } else {
                (arg_str(&msg.args, 0), arg_str(&msg.args, 1), None)
            };

        let target_tab_id = if raw_tab_id.is_empty() {
            self.tab_state.active_tab_id.clone().unwrap_or_default()
        } else {
            raw_tab_id
        };
        let reply = |proxy: &tao::event_loop::EventLoopProxy<UserEvent>,
                     ipc_id: &str,
                     payload: Value,
                     deferred: bool| {
            if deferred {
                let _ = proxy.send_event(UserEvent::ResolveIpc {
                    id: ipc_id.to_string(),
                    ok: true,
                    payload,
                });
                IpcReply::Deferred
            } else {
                IpcReply::Immediate(ipc_id.to_string(), true, payload)
            }
        };
        let Some(tab) = self.tabs.iter().find(|t| t.id == target_tab_id).cloned() else {
            return reply(
                &self.proxy,
                &msg.id,
                json!({ "ok": false }),
                verified_ticket.is_some(),
            );
        };
        if is_password_autofill_blocked(
            tab.is_private,
            self.is_tor_ephemeral_private_active_for_workspace(&tab.workspace_id),
        ) || !is_autofill_origin_allowed(&tab.url, "password")
        {
            return reply(
                &self.proxy,
                &msg.id,
                json!({ "ok": false }),
                verified_ticket.is_some(),
            );
        }
        let Some(tab_origin) = extract_origin_strict(&tab.url) else {
            return reply(
                &self.proxy,
                &msg.id,
                json!({ "ok": false }),
                verified_ticket.is_some(),
            );
        };

        let item_opt = (!entry_id.is_empty()).then(|| entry_id.clone());
        if let Some(ref ticket) = verified_ticket {
            if !consume_verified_autofill_ticket(
                ticket,
                &msg.id,
                "vault:fill-tab",
                &target_tab_id,
                &item_opt,
                &tab_origin,
            ) {
                return reply(
                    &self.proxy,
                    &msg.id,
                    json!({ "ok": false, "reason": "invalid-or-expired-ticket" }),
                    true,
                );
            }
            let payload = self.fill_vault_tab_verified(&target_tab_id, &entry_id, &tab_origin);
            return reply(&self.proxy, &msg.id, payload, true);
        }

        let profile_dir = self.runtime.data_dir.clone();
        let (is_unlocked, need_verify) = {
            let mut vault = self.vault_lock();
            vault.touch(now_millis());
            if !vault.is_unlocked() {
                (false, false)
            } else {
                (
                    true,
                    super::super::handlers_core::requires_reveal_verification(&profile_dir, &vault),
                )
            }
        };
        if !is_unlocked {
            return IpcReply::Immediate(msg.id.clone(), true, json!({ "ok": false }));
        }
        if !need_verify {
            let payload = self.fill_vault_tab_verified(&target_tab_id, &entry_id, &tab_origin);
            return IpcReply::Immediate(msg.id.clone(), true, payload);
        }

        let Some(window_id) = self.window_id else {
            return IpcReply::Immediate(
                msg.id.clone(),
                true,
                json!({
                    "ok": false,
                    "reason": "window-unavailable",
                    "error": "Active window unavailable for verified credential fill.",
                }),
            );
        };
        let proxy = self.proxy.clone();
        let ipc_id = msg.id.clone();
        std::thread::spawn(move || {
            let outcome = crate::vault_hello::request_os_verification(
                crate::vault_hello::localized_hello_prompt_message(),
            );
            if outcome != crate::vault_hello::HelloVerificationOutcome::Verified {
                let _ = proxy.send_event(UserEvent::ResolveIpc {
                    id: ipc_id,
                    ok: true,
                    payload: json!({
                        "ok": false,
                        "reason": "verification-required",
                        "error": "Identity verification required to fill saved credentials.",
                    }),
                });
                return;
            }
            let Some(ticket) = issue_verified_autofill_ticket(
                ipc_id.clone(),
                "vault:fill-tab".to_string(),
                target_tab_id.clone(),
                item_opt,
                tab_origin,
            ) else {
                let _ = proxy.send_event(UserEvent::ResolveIpc {
                    id: ipc_id,
                    ok: true,
                    payload: json!({
                        "ok": false,
                        "reason": "ticket-store-full",
                        "error": "Too many pending autofill verifications; retry shortly.",
                    }),
                });
                return;
            };
            let raw = json!({
                "id": ipc_id,
                "channel": "vault:fill-tab",
                "args": [{
                    "tabId": target_tab_id,
                    "entryId": entry_id,
                    "_verifiedTicket": ticket,
                }],
            })
            .to_string();
            let _ = proxy.send_event(UserEvent::IpcRequest { window_id, raw });
        });
        IpcReply::Deferred
    }

    pub(in crate::browser::ipc_vault) fn fill_vault_tab(&mut self, args: &[Value]) -> Value {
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
        let profile_dir = self.runtime.data_dir.clone();
        let (is_unlocked, need_verify) = {
            let mut vault = self.vault_lock();
            vault.touch(now_millis());
            if !vault.is_unlocked() {
                (false, false)
            } else {
                (
                    true,
                    super::super::handlers_core::requires_reveal_verification(&profile_dir, &vault),
                )
            }
        };
        if !is_unlocked {
            return json!({ "ok": false });
        }
        if need_verify {
            return json!({
                "ok": false,
                "reason": "verification-required",
                "error": "Identity verification required to fill saved credentials.",
            });
        }
        self.fill_vault_tab_verified(&target_tab_id, &entry_id, &tab_origin)
    }

    fn fill_vault_tab_verified(
        &mut self,
        target_tab_id: &str,
        entry_id: &str,
        tab_origin: &str,
    ) -> Value {
        let mut entry = {
            let mut vault = self.vault_lock();
            vault.touch(now_millis());
            if !vault.is_unlocked() {
                return json!({ "ok": false });
            }
            let Some(e) = vault.get(entry_id) else {
                return json!({ "ok": false });
            };
            e
        };
        if !aether_vault::origins_match(&entry.origin, tab_origin) {
            zeroize_vault_entry(&mut entry);
            return json!({ "ok": false });
        }
        if self.tab_state.tab_webviews.contains_key(target_tab_id) {
            let resumed = self.resume_suspended_tab_if_needed(target_tab_id);
            if let Some(wv) = self.tab_state.tab_webviews.get(target_tab_id) {
                if webview2_hooks::fill_credentials_in_tab_for_origin(
                    wv,
                    &entry.username,
                    &entry.password,
                    tab_origin,
                )
                .is_err()
                {
                    zeroize_vault_entry(&mut entry);
                    return json!({ "ok": false, "reason": "origin-invalid" });
                }
            }
            zeroize_vault_entry(&mut entry);
            if !self
                .runtime
                .vault_pw_change_in_flight
                .load(Ordering::Acquire)
            {
                let _ = self.vault_lock().touch_last_used(entry_id, now_millis());
            }
            if resumed {
                self.emit_tabs_throttled();
            }
            return json!({ "ok": true });
        }
        zeroize_vault_entry(&mut entry);
        json!({ "ok": false })
    }
}
