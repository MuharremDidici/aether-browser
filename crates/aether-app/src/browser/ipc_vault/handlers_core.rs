use super::super::{arg_str, BrowserEngine};
use super::helpers::{
    enrich_hello_status_json, enriched_vault_status, wipe_vault_hello_state,
    zeroize_pending_prompt, zeroize_vault_entry,
};
use aether_core::models::{now_millis, VaultAddress, VaultCard, VaultEntry};
use serde_json::{json, Value};
use std::sync::atomic::Ordering;
use uuid::Uuid;

impl BrowserEngine {
    pub(super) fn handle_vault_session_ipc(
        &mut self,
        channel: &str,
        args: &[Value],
    ) -> Option<Result<Value, String>> {
        let res = match channel {
            "vault:get-status" => Ok(self.vault_status_payload()),
            "vault:hello-disable" => self.handle_vault_hello_disable_ipc(),
            "vault:lock" => {
                self.runtime.vault_write_gen.fetch_add(1, Ordering::AcqRel);
                let profile_dir = self.runtime.data_dir.clone();
                if crate::vault_hello::should_clear_on_lock(&profile_dir) {
                    wipe_vault_hello_state(&profile_dir);
                }
                let status = {
                    let mut vault = self.vault_lock();
                    vault.lock();
                    enriched_vault_status(&profile_dir, &vault)
                };
                if let Some(p) = self.vault_ui.pending_password_prompt.take() {
                    zeroize_pending_prompt(p);
                    self.emit("event:vault-password-prompt", Value::Null);
                }
                self.emit("event:vault-status", json!(status));
                self.emit_autofill_state_for_active_tab(false);
                Ok(Value::Null)
            }
            "vault:set-auto-lock" => {
                let raw_minutes = args
                    .first()
                    .and_then(|v| {
                        v.as_u64()
                            .or_else(|| v.get("minutes").and_then(|m| m.as_u64()))
                    })
                    .ok_or_else(|| "Invalid auto-lock minutes payload".to_string());
                match raw_minutes {
                    Ok(m) => {
                        let minutes = u32::try_from(m).unwrap_or(u32::MAX);
                        self.vault_lock().set_auto_lock_minutes(minutes);
                        let next_settings = {
                            let storage = self.storage_lock();
                            let mut s = storage.settings();
                            if s.vault_auto_lock_minutes != minutes {
                                s.vault_auto_lock_minutes = minutes;
                                Some(s)
                            } else {
                                None
                            }
                        };
                        if let Some(s) = next_settings {
                            self.save_and_emit_settings(s);
                        }
                        let locked = self.check_vault_auto_lock();
                        let profile_dir = self.runtime.data_dir.clone();
                        let status = enriched_vault_status(&profile_dir, &self.vault_lock());
                        if !locked {
                            self.emit("event:vault-status", json!(status));
                        }
                        Ok(json!(status))
                    }
                    Err(e) => Err(e),
                }
            }
            _ => return None,
        };
        Some(res)
    }

    fn handle_vault_hello_disable_ipc(&self) -> Result<Value, String> {
        let profile_dir = self.runtime.data_dir.clone();
        wipe_vault_hello_state(&profile_dir);
        let (status, hello_status) = {
            let vault = self.vault_lock();
            let st = enriched_vault_status(&profile_dir, &vault);
            let locked_out = st.locked_until.is_some_and(|u| u > now_millis());
            let os = crate::vault_hello::cached_os_availability().unwrap_or(
                crate::vault_hello::HelloAvailability {
                    available: cfg!(windows),
                    biometric_type: if cfg!(windows) {
                        "windows-hello"
                    } else {
                        "none"
                    },
                    unavailable_reason: if cfg!(windows) {
                        None
                    } else {
                        Some("unsupported-os")
                    },
                },
            );
            let hs = crate::vault_hello::build_hello_status(
                &profile_dir,
                st.initialized,
                vault.is_v2_vault(),
                vault.kdf_salt().as_deref(),
                locked_out,
                &os,
            );
            (st, hs)
        };
        self.emit("event:vault-status", json!(status));
        Ok(enrich_hello_status_json(&hello_status, &profile_dir))
    }

    pub(super) fn handle_vault_entries_ipc(
        &mut self,
        channel: &str,
        args: &[Value],
    ) -> Option<Result<Value, String>> {
        let res = match channel {
            "vault:list" => {
                self.check_vault_auto_lock();
                let origin = args.first().and_then(|v| v.as_str());
                let mut vault = self.vault_lock();
                vault.touch(now_millis());
                Ok(json!(vault.list(origin)))
            }
            "vault:get" => {
                self.check_vault_auto_lock();
                let id = arg_str(args, 0);
                let mut vault = self.vault_lock();
                vault.touch(now_millis());
                Ok(json!(vault.get(&id)))
            }
            "vault:save" | "vault:update" => self.handle_vault_save_entry_ipc(args),
            "vault:delete" => {
                self.check_vault_auto_lock();
                let id = arg_str(args, 0);
                let del_res = {
                    let mut vault = self.vault_lock();
                    if let Err(err) = self.ensure_vault_writable_under_lock() {
                        return Some(Err(err));
                    }
                    self.runtime.vault_write_gen.fetch_add(1, Ordering::AcqRel);
                    vault.delete(&id)
                };
                del_res.map(|res| {
                    self.emit_autofill_state_for_active_tab(false);
                    json!(res)
                })
            }
            "vault:commit-prompt" => self.commit_password_prompt(args),
            "vault:dismiss-prompt" => {
                if let Some(p) = self.vault_ui.pending_password_prompt.take() {
                    zeroize_pending_prompt(p);
                }
                self.emit("event:vault-password-prompt", Value::Null);
                Ok(Value::Null)
            }
            _ => return None,
        };
        Some(res)
    }

    fn handle_vault_save_entry_ipc(&mut self, args: &[Value]) -> Result<Value, String> {
        self.check_vault_auto_lock();
        let obj = args.first().cloned().unwrap_or(json!({}));
        let now = now_millis();
        let req_id = obj
            .get("id")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from);
        let new_password = obj
            .get("password")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();

        let save_res = {
            let mut vault = self.vault_lock();
            self.ensure_vault_writable_under_lock()?;
            self.runtime.vault_write_gen.fetch_add(1, Ordering::AcqRel);
            let mut existing = req_id.as_deref().and_then(|id| vault.get(id));
            let (created_at, last_used_at, password_updated_at) = if let Some(ref ex) = existing {
                let pw_changed = ex.password != new_password;
                (
                    ex.created_at,
                    ex.last_used_at,
                    if pw_changed {
                        now
                    } else {
                        ex.password_updated_at
                    },
                )
            } else {
                (now, None, now)
            };
            if let Some(ref mut ex) = existing {
                zeroize_vault_entry(ex);
            }
            let entry = VaultEntry {
                id: req_id.unwrap_or_else(|| Uuid::new_v4().to_string()),
                title: obj
                    .get("title")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .into(),
                origin: obj
                    .get("origin")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .into(),
                username: obj
                    .get("username")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .into(),
                password: new_password,
                notes: obj.get("notes").and_then(|v| v.as_str()).map(String::from),
                created_at,
                updated_at: now,
                last_used_at,
                totp_secret: obj
                    .get("totpSecret")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.trim().is_empty())
                    .map(String::from),
                password_updated_at,
            };
            vault.save(entry)
        };
        save_res.map(|saved| {
            self.emit_autofill_state_for_active_tab(false);
            json!(saved)
        })
    }

    pub(super) fn handle_vault_tools_and_cards_ipc(
        &mut self,
        channel: &str,
        args: &[Value],
    ) -> Option<Result<Value, String>> {
        let res = match channel {
            "vault:fill-tab" | "vault:fill" => Ok(self.fill_vault_tab(args)),
            "vault:autofill-state" => {
                let tab_id = args
                    .first()
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty());
                Ok(self.build_autofill_state_payload(tab_id))
            }
            "vault:totp" => {
                self.check_vault_auto_lock();
                let id = arg_str(args, 0);
                let now_secs = now_millis() / 1000;
                let mut vault = self.vault_lock();
                vault.touch(now_millis());
                match vault.entry_totp(&id, now_secs) {
                    Ok(code) => Ok(json!(code)),
                    Err(_) => Ok(Value::Null),
                }
            }
            "vault:health" => {
                self.check_vault_auto_lock();
                let report = {
                    let mut vault = self.vault_lock();
                    vault.touch(now_millis());
                    vault.analyze_health()
                };
                Ok(json!(report))
            }
            "vault:generate-password" => {
                let len = args.first().and_then(|v| v.as_u64()).unwrap_or(20) as usize;
                let opts = args.get(1).cloned().unwrap_or(json!({}));
                let symbols = opts
                    .get("symbols")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);
                let numbers = opts
                    .get("numbers")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);
                let upper = opts
                    .get("uppercase")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);
                let lower = opts
                    .get("lowercase")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);
                let exclude_ambiguous = opts
                    .get("excludeAmbiguous")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                Ok(json!(self.vault_lock().generate_password_with_options(
                    len,
                    upper,
                    lower,
                    numbers,
                    symbols,
                    exclude_ambiguous
                )))
            }
            "vault:get-cards"
            | "vault:get-card"
            | "vault:save-card"
            | "vault:delete-card"
            | "vault:get-addresses"
            | "vault:save-address"
            | "vault:delete-address" => self.handle_card_address_vault_ipc(channel, args),
            "vault:autofill-inline" => Ok(self.handle_autofill_inline(args)),
            "vault:passkeys-list" => {
                let rp_id = args
                    .first()
                    .and_then(|v| {
                        v.as_str()
                            .or_else(|| v.get("rpId").and_then(|r| r.as_str()))
                    })
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                let passkeys = self.vault_lock().list_passkeys(rp_id);
                Ok(json!(passkeys))
            }
            "vault:ssh-list" => {
                let ws_id = args
                    .first()
                    .and_then(|v| {
                        v.as_str()
                            .or_else(|| v.get("workspaceId").and_then(|w| w.as_str()))
                    })
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                let keys = self.vault_lock().list_ssh_keys(ws_id);
                Ok(json!(keys))
            }
            _ => return None,
        };
        Some(res)
    }

    fn handle_card_address_vault_ipc(
        &mut self,
        channel: &str,
        args: &[Value],
    ) -> Result<Value, String> {
        match channel {
            "vault:get-cards" => {
                self.check_vault_auto_lock();
                let mut vault = self.vault_lock();
                vault.touch(now_millis());
                Ok(json!(vault.list_cards()))
            }
            "vault:get-card" => {
                self.check_vault_auto_lock();
                let id = args
                    .first()
                    .and_then(|v| v.as_str().or_else(|| v.get("id").and_then(|s| s.as_str())))
                    .unwrap_or_default()
                    .trim()
                    .to_string();
                let mut vault = self.vault_lock();
                vault.touch(now_millis());
                Ok(json!(vault.get_card(&id)))
            }
            "vault:save-card" => {
                self.check_vault_auto_lock();
                let raw = args.first().cloned().unwrap_or(json!({}));
                let card: VaultCard = serde_json::from_value(raw)
                    .map_err(|e| format!("Invalid VaultCard payload: {e}"))?;
                let (saved, cards) = {
                    let mut vault = self.vault_lock();
                    self.ensure_vault_writable_under_lock()?;
                    self.runtime.vault_write_gen.fetch_add(1, Ordering::AcqRel);
                    let saved = vault.save_card(card)?;
                    (saved, vault.list_cards())
                };
                self.emit("event:vault-cards-updated", json!(cards));
                Ok(json!(saved))
            }
            "vault:delete-card" => {
                self.check_vault_auto_lock();
                let id = args
                    .first()
                    .and_then(|v| v.as_str().or_else(|| v.get("id").and_then(|s| s.as_str())))
                    .unwrap_or_default()
                    .trim()
                    .to_string();
                let (deleted, cards) = {
                    let mut vault = self.vault_lock();
                    self.ensure_vault_writable_under_lock()?;
                    self.runtime.vault_write_gen.fetch_add(1, Ordering::AcqRel);
                    let deleted = vault.delete_card(&id)?;
                    (deleted, vault.list_cards())
                };
                self.emit("event:vault-cards-updated", json!(cards));
                Ok(json!(deleted))
            }
            "vault:get-addresses" => {
                self.check_vault_auto_lock();
                let mut vault = self.vault_lock();
                vault.touch(now_millis());
                Ok(json!(vault.list_addresses()))
            }
            "vault:save-address" => {
                self.check_vault_auto_lock();
                let raw = args.first().cloned().unwrap_or(json!({}));
                let addr: VaultAddress = serde_json::from_value(raw)
                    .map_err(|e| format!("Invalid VaultAddress payload: {e}"))?;
                let (saved, addrs) = {
                    let mut vault = self.vault_lock();
                    self.ensure_vault_writable_under_lock()?;
                    self.runtime.vault_write_gen.fetch_add(1, Ordering::AcqRel);
                    let saved = vault.save_address(addr)?;
                    (saved, vault.list_addresses())
                };
                self.emit("event:vault-addresses-updated", json!(addrs));
                Ok(json!(saved))
            }
            "vault:delete-address" => {
                self.check_vault_auto_lock();
                let id = args
                    .first()
                    .and_then(|v| v.as_str().or_else(|| v.get("id").and_then(|s| s.as_str())))
                    .unwrap_or_default()
                    .trim()
                    .to_string();
                let (deleted, addrs) = {
                    let mut vault = self.vault_lock();
                    self.ensure_vault_writable_under_lock()?;
                    self.runtime.vault_write_gen.fetch_add(1, Ordering::AcqRel);
                    let deleted = vault.delete_address(&id)?;
                    (deleted, vault.list_addresses())
                };
                self.emit("event:vault-addresses-updated", json!(addrs));
                Ok(json!(deleted))
            }
            _ => Err(format!("Unsupported card/address vault channel: {channel}")),
        }
    }
}
