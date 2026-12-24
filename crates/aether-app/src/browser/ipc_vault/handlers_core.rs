use super::super::{arg_str, BrowserEngine};
use super::helpers::{
    enrich_hello_status_json, enriched_vault_status, generate_secret_from_args,
    is_vault_device_seamless, wipe_vault_hello_state, zeroize_imported_credential,
    zeroize_pending_prompt, zeroize_vault_entry,
};
use crate::webview2_hooks;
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
                        let profile_dir = self.runtime.data_dir.clone();
                        {
                            let mut vault = self.vault_lock();
                            let effective = if is_vault_device_seamless(&profile_dir, &vault) {
                                0
                            } else {
                                minutes
                            };
                            vault.set_auto_lock_minutes(effective);
                        }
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

    fn handle_vault_hello_disable_ipc(&mut self) -> Result<Value, String> {
        self.check_vault_auto_lock();
        let profile_dir = self.runtime.data_dir.clone();
        {
            let vault = self.vault_lock();
            if !vault.is_unlocked() {
                return Err("Password vault must be unlocked to disable Windows Hello.".to_string());
            }
        }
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
                favorite: obj
                    .get("favorite")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false),
                tags: obj
                    .get("tags")
                    .and_then(|v| v.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|t| t.as_str().map(String::from))
                            .collect()
                    })
                    .unwrap_or_default(),
                category: obj
                    .get("category")
                    .and_then(|v| v.as_str())
                    .map(String::from),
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
            "vault:fill-generated" => Ok(self.fill_generated_vault_tab(args)),
            "vault:import-passwords" => self.handle_vault_import_passwords_ipc(args),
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
                let vault = self.vault_lock();
                Ok(json!(generate_secret_from_args(
                    &vault,
                    args.first(),
                    args.get(1)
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
            "vault:passkeys-list"
            | "vault:passkeys-create"
            | "vault:passkeys-delete"
            | "vault:ssh-list"
            | "vault:ssh-generate"
            | "vault:ssh-import"
            | "vault:ssh-delete"
            | "vault:ssh-sign"
            | "vault:api-secrets-list"
            | "vault:api-secrets-save"
            | "vault:api-secrets-get"
            | "vault:api-secrets-export-env"
            | "vault:api-secrets-delete" => self.handle_dev_secrets_vault_ipc(channel, args),
            _ => return None,
        };
        Some(res)
    }

    fn handle_dev_secrets_vault_ipc(
        &mut self,
        channel: &str,
        args: &[Value],
    ) -> Result<Value, String> {
        use base64::Engine as _;
        use std::str::FromStr;

        match channel {
            "vault:passkeys-list" => {
                self.check_vault_auto_lock();
                let rp_id = args
                    .first()
                    .and_then(|v| {
                        v.as_str()
                            .or_else(|| v.get("rpId").and_then(|r| r.as_str()))
                    })
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                let mut vault = self.vault_lock();
                vault.touch(now_millis());
                Ok(json!(vault.list_passkeys(rp_id)))
            }
            "vault:passkeys-create" => {
                self.check_vault_auto_lock();
                let obj = args.first().and_then(|v| v.as_object()).ok_or_else(|| {
                    "Expected object payload for vault:passkeys-create".to_string()
                })?;
                let rp_id = obj.get("rpId").and_then(|v| v.as_str()).unwrap_or_default();
                let user_name = obj
                    .get("userName")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default();
                let user_handle = obj
                    .get("userHandle")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default();
                let alg_raw = obj
                    .get("algorithm")
                    .and_then(|v| v.as_str())
                    .unwrap_or("ES256");
                let algorithm = aether_vault::PasskeyAlgorithm::from_str(alg_raw)?;
                let profile_dir = self.runtime.data_dir.clone();
                let (created, status) = {
                    let mut vault = self.vault_lock();
                    self.ensure_vault_writable_under_lock()?;
                    self.runtime.vault_write_gen.fetch_add(1, Ordering::AcqRel);
                    vault.touch(now_millis());
                    let created = vault.create_passkey(rp_id, user_name, user_handle, algorithm)?;
                    let status = enriched_vault_status(&profile_dir, &vault);
                    (created, status)
                };
                self.emit("event:vault-status", json!(status));
                Ok(json!(created))
            }
            "vault:passkeys-delete" => {
                self.check_vault_auto_lock();
                let id = args
                    .first()
                    .and_then(|v| v.as_str().or_else(|| v.get("id").and_then(|s| s.as_str())))
                    .unwrap_or_default()
                    .trim()
                    .to_string();
                if id.is_empty() {
                    return Err("Passkey id is required".to_string());
                }
                let profile_dir = self.runtime.data_dir.clone();
                let (deleted, status) = {
                    let mut vault = self.vault_lock();
                    self.ensure_vault_writable_under_lock()?;
                    self.runtime.vault_write_gen.fetch_add(1, Ordering::AcqRel);
                    vault.touch(now_millis());
                    let deleted = vault.delete_passkey(&id)?;
                    let status = enriched_vault_status(&profile_dir, &vault);
                    (deleted, status)
                };
                self.emit("event:vault-status", json!(status));
                Ok(json!(deleted))
            }
            "vault:ssh-list" => {
                self.check_vault_auto_lock();
                let ws_id = args
                    .first()
                    .and_then(|v| {
                        v.as_str()
                            .or_else(|| v.get("workspaceId").and_then(|w| w.as_str()))
                    })
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                let mut vault = self.vault_lock();
                vault.touch(now_millis());
                Ok(json!(vault.list_ssh_keys(ws_id)))
            }
            "vault:ssh-generate" => {
                self.check_vault_auto_lock();
                let obj = args
                    .first()
                    .and_then(|v| v.as_object())
                    .ok_or_else(|| "Expected object payload for vault:ssh-generate".to_string())?;
                let label = obj
                    .get("label")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default();
                let alg_raw = obj
                    .get("algorithm")
                    .and_then(|v| v.as_str())
                    .unwrap_or("ssh-ed25519");
                let algorithm = aether_vault::SshKeyAlgorithm::from_str(alg_raw)?;
                let comment = obj
                    .get("comment")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default();
                let workspace_scope = obj
                    .get("workspaceScope")
                    .or_else(|| obj.get("workspaceId"))
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                let mut vault = self.vault_lock();
                self.ensure_vault_writable_under_lock()?;
                self.runtime.vault_write_gen.fetch_add(1, Ordering::AcqRel);
                vault.touch(now_millis());
                let created = vault.create_ssh_key(label, algorithm, comment, workspace_scope)?;
                Ok(json!(created))
            }
            "vault:ssh-import" => {
                self.check_vault_auto_lock();
                let obj = args
                    .first()
                    .and_then(|v| v.as_object())
                    .ok_or_else(|| "Expected object payload for vault:ssh-import".to_string())?;
                let label = obj
                    .get("label")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default();
                let mut private_key = obj
                    .get("privateKey")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_string();
                let algorithm_hint = match obj
                    .get("algorithm")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    Some(raw) => Some(aether_vault::SshKeyAlgorithm::from_str(raw)?),
                    None => None,
                };
                let comment = obj
                    .get("comment")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default();
                let workspace_scope = obj
                    .get("workspaceScope")
                    .or_else(|| obj.get("workspaceId"))
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                let res = {
                    let mut vault = self.vault_lock();
                    let writable = self.ensure_vault_writable_under_lock();
                    if let Err(err) = writable {
                        aether_vault::zeroize_string(&mut private_key);
                        return Err(err);
                    }
                    self.runtime.vault_write_gen.fetch_add(1, Ordering::AcqRel);
                    vault.touch(now_millis());
                    vault.import_ssh_key(
                        label,
                        &private_key,
                        algorithm_hint,
                        comment,
                        workspace_scope,
                    )
                };
                aether_vault::zeroize_string(&mut private_key);
                Ok(json!(res?))
            }
            "vault:ssh-delete" => {
                self.check_vault_auto_lock();
                let id = args
                    .first()
                    .and_then(|v| v.as_str().or_else(|| v.get("id").and_then(|s| s.as_str())))
                    .unwrap_or_default()
                    .trim()
                    .to_string();
                if id.is_empty() {
                    return Err("SSH key id is required".to_string());
                }
                let mut vault = self.vault_lock();
                self.ensure_vault_writable_under_lock()?;
                self.runtime.vault_write_gen.fetch_add(1, Ordering::AcqRel);
                vault.touch(now_millis());
                Ok(json!(vault.delete_ssh_key(&id)?))
            }
            "vault:ssh-sign" => {
                self.check_vault_auto_lock();
                let obj = args
                    .first()
                    .and_then(|v| v.as_object())
                    .ok_or_else(|| "Expected object payload for vault:ssh-sign".to_string())?;
                let id = obj
                    .get("id")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| "SSH key id is required".to_string())?;
                let payload_bytes = if let Some(b64) = obj.get("dataB64").and_then(|v| v.as_str()) {
                    base64::engine::general_purpose::STANDARD
                        .decode(b64.trim())
                        .map_err(|e| format!("Invalid base64 dataB64 payload: {e}"))?
                } else if let Some(msg) = obj.get("message").and_then(|v| v.as_str()) {
                    msg.as_bytes().to_vec()
                } else {
                    return Err("Expected 'dataB64' or 'message' for vault:ssh-sign".to_string());
                };
                let sig = {
                    let mut vault = self.vault_lock();
                    self.ensure_vault_writable_under_lock()?;
                    vault.touch(now_millis());
                    vault.sign_ssh_challenge(id, &payload_bytes)?
                };
                Ok(json!({
                    "keyId": sig.key_id,
                    "algorithm": sig.algorithm,
                    "fingerprintSha256": sig.fingerprint_sha256,
                    "signatureB64": base64::engine::general_purpose::STANDARD.encode(&sig.signature),
                }))
            }
            "vault:api-secrets-list" => {
                self.check_vault_auto_lock();
                let ws_id = args
                    .first()
                    .and_then(|v| {
                        v.as_str()
                            .or_else(|| v.get("workspaceId").and_then(|w| w.as_str()))
                    })
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                let mut vault = self.vault_lock();
                vault.touch(now_millis());
                Ok(json!(vault.list_api_secrets(ws_id)))
            }
            "vault:api-secrets-save" => {
                self.check_vault_auto_lock();
                let obj = args.first().and_then(|v| v.as_object()).ok_or_else(|| {
                    "Expected object payload for vault:api-secrets-save".to_string()
                })?;
                let workspace_id = obj
                    .get("workspaceId")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default();
                let name = obj.get("name").and_then(|v| v.as_str()).unwrap_or_default();
                let service = obj
                    .get("service")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default();
                let env_var_name = obj
                    .get("envVarName")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                let mut value = obj
                    .get("value")
                    .or_else(|| obj.get("secretValue"))
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_string();
                let notes = obj
                    .get("notes")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                let res = {
                    let mut vault = self.vault_lock();
                    if let Err(err) = self.ensure_vault_writable_under_lock() {
                        aether_vault::zeroize_string(&mut value);
                        return Err(err);
                    }
                    self.runtime.vault_write_gen.fetch_add(1, Ordering::AcqRel);
                    vault.touch(now_millis());
                    vault.save_api_secret(workspace_id, name, service, env_var_name, &value, notes)
                };
                aether_vault::zeroize_string(&mut value);
                Ok(json!(res?))
            }
            "vault:api-secrets-get" => {
                self.check_vault_auto_lock();
                let obj = args.first().and_then(|v| v.as_object()).ok_or_else(|| {
                    "Expected object payload for vault:api-secrets-get".to_string()
                })?;
                let id = obj
                    .get("id")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| "API secret id is required".to_string())?;
                let workspace_id = obj
                    .get("workspaceId")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| {
                        "workspaceId is required for vault:api-secrets-get".to_string()
                    })?;
                let secret = {
                    let mut vault = self.vault_lock();
                    vault.touch(now_millis());
                    vault.get_api_secret_value(id, workspace_id)?
                };
                let payload = json!({
                    "id": id,
                    "workspaceId": workspace_id,
                    "value": secret.as_str(),
                });
                drop(secret);
                Ok(payload)
            }
            "vault:api-secrets-export-env" => {
                self.check_vault_auto_lock();
                let workspace_id = args
                    .first()
                    .and_then(|v| {
                        v.as_str()
                            .or_else(|| v.get("workspaceId").and_then(|w| w.as_str()))
                    })
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| {
                        "workspaceId is required for vault:api-secrets-export-env".to_string()
                    })?
                    .to_string();
                let pairs = {
                    let mut vault = self.vault_lock();
                    vault.touch(now_millis());
                    vault.export_workspace_env(&workspace_id)?
                };
                let count = pairs.len();
                let mut env_text = String::new();
                for (key, val) in &pairs {
                    let escaped = format_dotenv_value(val.as_str());
                    env_text.push_str(key);
                    env_text.push('=');
                    env_text.push_str(&escaped);
                    env_text.push('\n');
                }
                drop(pairs);
                let payload = json!({
                    "workspaceId": workspace_id,
                    "envText": env_text,
                    "count": count,
                });
                aether_vault::zeroize_string(&mut env_text);
                Ok(payload)
            }
            "vault:api-secrets-delete" => {
                self.check_vault_auto_lock();
                let id = args
                    .first()
                    .and_then(|v| v.as_str().or_else(|| v.get("id").and_then(|s| s.as_str())))
                    .unwrap_or_default()
                    .trim()
                    .to_string();
                if id.is_empty() {
                    return Err("API secret id is required".to_string());
                }
                let mut vault = self.vault_lock();
                self.ensure_vault_writable_under_lock()?;
                self.runtime.vault_write_gen.fetch_add(1, Ordering::AcqRel);
                vault.touch(now_millis());
                Ok(json!(vault.delete_api_secret(&id)?))
            }
            _ => Err(format!("Unsupported dev-secrets vault channel: {channel}")),
        }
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

    fn handle_vault_import_passwords_ipc(&mut self, args: &[Value]) -> Result<Value, String> {
        self.check_vault_auto_lock();
        let content = arg_str(args, 0);
        if content.trim().is_empty() {
            return Ok(json!({
                "ok": false,
                "imported": 0,
                "skipped": 0,
                "total": 0,
                "error": "Import content is empty.",
            }));
        }
        let mut creds = match aether_core::importer::parse_passwords_import(&content) {
            Ok(list) => list,
            Err(err) => {
                return Ok(json!({
                    "ok": false,
                    "imported": 0,
                    "skipped": 0,
                    "total": 0,
                    "error": err,
                }));
            }
        };
        let total = creds.len();
        let now = now_millis();
        let entries: Vec<VaultEntry> = creds
            .iter_mut()
            .map(|c| {
                let entry = VaultEntry {
                    id: String::new(),
                    title: std::mem::take(&mut c.title),
                    origin: std::mem::take(&mut c.origin),
                    username: std::mem::take(&mut c.username),
                    password: std::mem::take(&mut c.password),
                    notes: c.notes.take(),
                    created_at: now,
                    updated_at: now,
                    last_used_at: None,
                    totp_secret: c.totp_secret.take(),
                    password_updated_at: now,
                    favorite: false,
                    tags: Vec::new(),
                    category: Some("login".to_string()),
                };
                zeroize_imported_credential(c);
                entry
            })
            .collect();
        creds.clear();

        let batch_res = {
            let mut vault = self.vault_lock();
            self.ensure_vault_writable_under_lock()?;
            self.runtime.vault_write_gen.fetch_add(1, Ordering::AcqRel);
            vault.save_batch(entries)
        };
        match batch_res {
            Ok(imported) => {
                let skipped = total.saturating_sub(imported);
                self.emit_autofill_state_for_active_tab(false);
                Ok(json!({
                    "ok": true,
                    "imported": imported,
                    "skipped": skipped,
                    "total": total,
                }))
            }
            Err(err) => Ok(json!({
                "ok": false,
                "imported": 0,
                "skipped": total,
                "total": total,
                "error": err,
            })),
        }
    }

    fn fill_generated_vault_tab(&mut self, args: &[Value]) -> Value {
        let first = args.first();
        let raw_tab_id = first
            .and_then(|v| v.get("tabId").and_then(|s| s.as_str()))
            .unwrap_or("");
        let target_tab_id = if raw_tab_id.is_empty() {
            self.tab_state.active_tab_id.clone().unwrap_or_default()
        } else {
            raw_tab_id.to_string()
        };
        let Some(tab) = self.tabs.iter().find(|t| t.id == target_tab_id).cloned() else {
            return json!({ "ok": false, "reason": "tab-not-found" });
        };
        if tab.is_private {
            return json!({ "ok": false, "reason": "private-tab" });
        }
        let mut password = {
            let vault = self.vault_lock();
            generate_secret_from_args(&vault, first, args.get(1))
        };
        if !self.tab_state.tab_webviews.contains_key(&target_tab_id) {
            aether_vault::zeroize_string(&mut password);
            return json!({ "ok": false, "reason": "webview-unmounted" });
        }
        let resumed = self.resume_suspended_tab_if_needed(&target_tab_id);
        if let Some(wv) = self.tab_state.tab_webviews.get(&target_tab_id) {
            webview2_hooks::fill_generated_password_in_tab(wv, &password);
        }
        if resumed {
            self.emit_tabs_throttled();
        }
        let payload = json!({ "ok": true, "password": password });
        aether_vault::zeroize_string(&mut password);
        payload
    }
}

pub(super) fn format_dotenv_value(value: &str) -> String {
    let needs_quotes = value.is_empty()
        || value
            .chars()
            .any(|c| c.is_whitespace() || matches!(c, '#' | '"' | '\'' | '\\' | '$' | '`' | '='));
    if !needs_quotes {
        return value.to_string();
    }
    let escaped = value
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
        .replace('\r', "\\r");
    format!("\"{escaped}\"")
}
