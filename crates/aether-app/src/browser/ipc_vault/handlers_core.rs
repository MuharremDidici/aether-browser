use super::super::{arg_str, BrowserEngine, IpcMessage, IpcReply};
use super::helpers::{
    enrich_hello_status_json, enriched_vault_status, extract_origin_strict,
    generate_secret_from_args, is_autofill_origin_allowed, is_vault_device_seamless,
    wipe_vault_hello_state, zeroize_imported_credential, zeroize_pending_prompt,
    zeroize_vault_entry,
};
use crate::events::UserEvent;
use crate::webview2_hooks;
use aether_core::models::{now_millis, VaultAddress, VaultCard, VaultEntry};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use uuid::Uuid;

pub(crate) fn requires_reveal_verification(
    profile_dir: &Path,
    vault: &aether_vault::PasswordVault,
) -> bool {
    is_vault_device_seamless(profile_dir, vault)
        && crate::vault_hello::require_verify_on_reveal_for_vault(
            profile_dir,
            vault.kdf_salt().as_deref(),
        )
}

fn ensure_reveal_verified(
    vault: &Arc<Mutex<aether_vault::PasswordVault>>,
    profile_dir: &Path,
    label: &str,
    verify_os: impl FnOnce() -> crate::vault_hello::HelloVerificationOutcome,
) -> Result<bool, String> {
    let (is_unlocked, need_verify) = {
        let mut guard = vault.lock().unwrap_or_else(|e| e.into_inner());
        guard.touch(now_millis());
        (
            guard.is_unlocked(),
            requires_reveal_verification(profile_dir, &guard),
        )
    };
    if !is_unlocked {
        return Ok(false);
    }
    if need_verify && verify_os() != crate::vault_hello::HelloVerificationOutcome::Verified {
        return Err(format!("Identity verification required to {label}."));
    }
    Ok(true)
}

/// Retrieves a full payment card (PAN + CVC) from `vault`, enforcing `require_verify_on_reveal`
/// server-side before decrypting or returning sensitive card fields.
pub(crate) fn get_card_with_verifier(
    vault: &Arc<Mutex<aether_vault::PasswordVault>>,
    profile_dir: &Path,
    id: &str,
    verify_os: impl FnOnce() -> crate::vault_hello::HelloVerificationOutcome,
) -> Result<Value, String> {
    if !ensure_reveal_verified(vault, profile_dir, "reveal payment card details", verify_os)? {
        return Ok(Value::Null);
    }
    let card = {
        let mut guard = vault.lock().unwrap_or_else(|e| e.into_inner());
        if !guard.is_unlocked() {
            return Ok(Value::Null);
        }
        guard.touch(now_millis());
        guard.get_card(id)
    };
    Ok(json!(card))
}

/// Retrieves a decrypted login/note entry from `vault`, enforcing `require_verify_on_reveal`.
pub(crate) fn get_entry_with_verifier(
    vault: &Arc<Mutex<aether_vault::PasswordVault>>,
    profile_dir: &Path,
    id: &str,
    verify_os: impl FnOnce() -> crate::vault_hello::HelloVerificationOutcome,
) -> Result<Value, String> {
    if !ensure_reveal_verified(vault, profile_dir, "reveal vault entry", verify_os)? {
        return Ok(Value::Null);
    }
    let entry = {
        let mut guard = vault.lock().unwrap_or_else(|e| e.into_inner());
        if !guard.is_unlocked() {
            return Ok(Value::Null);
        }
        guard.touch(now_millis());
        guard.get(id)
    };
    let val = json!(entry);
    if let Some(mut e) = entry {
        zeroize_vault_entry(&mut e);
    }
    Ok(val)
}

/// Generates a TOTP code for `id`, enforcing `require_verify_on_reveal`.
pub(crate) fn get_totp_with_verifier(
    vault: &Arc<Mutex<aether_vault::PasswordVault>>,
    profile_dir: &Path,
    id: &str,
    now_secs: u64,
    verify_os: impl FnOnce() -> crate::vault_hello::HelloVerificationOutcome,
) -> Result<Value, String> {
    if !ensure_reveal_verified(vault, profile_dir, "reveal TOTP code", verify_os)? {
        return Ok(Value::Null);
    }
    let mut guard = vault.lock().unwrap_or_else(|e| e.into_inner());
    if !guard.is_unlocked() {
        return Ok(Value::Null);
    }
    guard.touch(now_millis());
    match guard.entry_totp(id, now_secs) {
        Ok(code) => Ok(json!(code)),
        Err(_) => Ok(Value::Null),
    }
}

/// Signs an SSH challenge using key `id`, enforcing `require_verify_on_reveal`.
pub(crate) fn sign_ssh_with_verifier(
    vault: &Arc<Mutex<aether_vault::PasswordVault>>,
    pw_change_in_flight: &Arc<std::sync::atomic::AtomicBool>,
    profile_dir: &Path,
    id: &str,
    payload_bytes: &[u8],
    verify_os: impl FnOnce() -> crate::vault_hello::HelloVerificationOutcome,
) -> Result<Value, String> {
    use base64::Engine as _;
    if !ensure_reveal_verified(vault, profile_dir, "sign with SSH key", verify_os)? {
        return Err("Password vault is locked.".to_string());
    }
    let sig = {
        let mut guard = vault.lock().unwrap_or_else(|e| e.into_inner());
        if pw_change_in_flight.load(Ordering::Acquire) {
            return Err(super::hello_workers::VAULT_PW_CHANGE_BUSY_ERR.to_string());
        }
        if !guard.is_unlocked() {
            return Err("Password vault is locked.".to_string());
        }
        guard.touch(now_millis());
        guard.sign_ssh_challenge(id, payload_bytes)?
    };
    Ok(json!({
        "keyId": sig.key_id,
        "algorithm": sig.algorithm,
        "fingerprintSha256": sig.fingerprint_sha256,
        "signatureB64": base64::engine::general_purpose::STANDARD.encode(&sig.signature),
    }))
}

/// Retrieves a decrypted API secret scoped to `workspace_id`, enforcing `require_verify_on_reveal`.
pub(crate) fn get_api_secret_with_verifier(
    vault: &Arc<Mutex<aether_vault::PasswordVault>>,
    profile_dir: &Path,
    id: &str,
    workspace_id: &str,
    verify_os: impl FnOnce() -> crate::vault_hello::HelloVerificationOutcome,
) -> Result<Value, String> {
    if !ensure_reveal_verified(vault, profile_dir, "reveal API secret", verify_os)? {
        return Err("Password vault is locked.".to_string());
    }
    let secret = {
        let mut guard = vault.lock().unwrap_or_else(|e| e.into_inner());
        if !guard.is_unlocked() {
            return Err("Password vault is locked.".to_string());
        }
        guard.touch(now_millis());
        guard.get_api_secret_value(id, workspace_id)?
    };
    let payload = json!({
        "id": id,
        "workspaceId": workspace_id,
        "value": secret.as_str(),
    });
    drop(secret);
    Ok(payload)
}

/// Exports all API secrets for `workspace_id` as `.env` text, enforcing `require_verify_on_reveal`.
pub(crate) fn export_workspace_env_with_verifier(
    vault: &Arc<Mutex<aether_vault::PasswordVault>>,
    profile_dir: &Path,
    workspace_id: &str,
    verify_os: impl FnOnce() -> crate::vault_hello::HelloVerificationOutcome,
) -> Result<Value, String> {
    if !ensure_reveal_verified(vault, profile_dir, "export workspace API secrets", verify_os)? {
        return Err("Password vault is locked.".to_string());
    }
    let pairs = {
        let mut guard = vault.lock().unwrap_or_else(|e| e.into_inner());
        if !guard.is_unlocked() {
            return Err("Password vault is locked.".to_string());
        }
        guard.touch(now_millis());
        guard.export_workspace_env(workspace_id)?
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

pub(super) fn run_verified_vault_reply<F>(
    vault: Arc<Mutex<aether_vault::PasswordVault>>,
    profile_dir: std::path::PathBuf,
    proxy: tao::event_loop::EventLoopProxy<UserEvent>,
    ipc_id: String,
    op: F,
) -> IpcReply
where
    F: FnOnce(
            &Arc<Mutex<aether_vault::PasswordVault>>,
            &Path,
            bool,
        ) -> Result<Value, String>
        + Send
        + 'static,
{
    let need_verify = {
        let guard = vault.lock().unwrap_or_else(|e| e.into_inner());
        guard.is_unlocked() && requires_reveal_verification(&profile_dir, &guard)
    };
    if !need_verify {
        return match op(&vault, &profile_dir, false) {
            Ok(val) => IpcReply::Immediate(ipc_id, true, val),
            Err(err) => IpcReply::Immediate(ipc_id, false, json!(err)),
        };
    }
    std::thread::spawn(move || {
        let res = op(&vault, &profile_dir, true);
        match res {
            Ok(val) => {
                let _ = proxy.send_event(UserEvent::ResolveIpc {
                    id: ipc_id,
                    ok: true,
                    payload: val,
                });
            }
            Err(err) => {
                let _ = proxy.send_event(UserEvent::ResolveIpc {
                    id: ipc_id,
                    ok: false,
                    payload: json!(err),
                });
            }
        }
    });
    IpcReply::Deferred
}

pub(super) fn default_os_verify(
    invoke_prompt: bool,
) -> crate::vault_hello::HelloVerificationOutcome {
    if invoke_prompt {
        crate::vault_hello::request_os_verification(
            crate::vault_hello::localized_hello_prompt_message(),
        )
    } else {
        crate::vault_hello::HelloVerificationOutcome::Unavailable
    }
}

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
                let profile_dir = self.runtime.data_dir.clone();
                let vault = self.runtime.vault.clone();
                get_entry_with_verifier(&vault, &profile_dir, &id, || default_os_verify(true))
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
                let profile_dir = self.runtime.data_dir.clone();
                let vault = self.runtime.vault.clone();
                get_totp_with_verifier(&vault, &profile_dir, &id, now_secs, || {
                    default_os_verify(true)
                })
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
                let profile_dir = self.runtime.data_dir.clone();
                let vault = self.runtime.vault.clone();
                let pw_in_flight = self.runtime.vault_pw_change_in_flight.clone();
                sign_ssh_with_verifier(
                    &vault,
                    &pw_in_flight,
                    &profile_dir,
                    id,
                    &payload_bytes,
                    || default_os_verify(true),
                )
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
                let profile_dir = self.runtime.data_dir.clone();
                let vault = self.runtime.vault.clone();
                get_api_secret_with_verifier(&vault, &profile_dir, id, workspace_id, || {
                    default_os_verify(true)
                })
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
                let profile_dir = self.runtime.data_dir.clone();
                let vault = self.runtime.vault.clone();
                export_workspace_env_with_verifier(&vault, &profile_dir, &workspace_id, || {
                    default_os_verify(true)
                })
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
                let profile_dir = self.runtime.data_dir.clone();
                let vault = self.runtime.vault.clone();
                get_card_with_verifier(&vault, &profile_dir, &id, || {
                    crate::vault_hello::request_os_verification(
                        crate::vault_hello::localized_hello_prompt_message(),
                    )
                })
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
        if tab.is_private || self.is_tor_ephemeral_private_active_for_workspace(&tab.workspace_id) {
            return json!({ "ok": false, "reason": "private-tab" });
        }
        if !is_autofill_origin_allowed(&tab.url, "password") {
            return json!({ "ok": false, "reason": "disallowed-origin" });
        }
        let Some(tab_origin) = extract_origin_strict(&tab.url) else {
            return json!({ "ok": false, "reason": "disallowed-origin" });
        };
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
            // SEC-09: `tab_origin` is verified in Rust and re-asserted inside JS IIFE.
            if webview2_hooks::fill_generated_password_in_tab_for_origin(wv, &password, &tab_origin)
                .is_err()
            {
                aether_vault::zeroize_string(&mut password);
                return json!({ "ok": false, "reason": "origin-invalid" });
            }
        }
        if resumed {
            self.emit_tabs_throttled();
        }
        let payload = json!({ "ok": true, "password": password });
        aether_vault::zeroize_string(&mut password);
        payload
    }

    /// Deferred handler for `vault:get-card` so Windows Hello verification runs off the UI
    /// thread whenever `require_verify_on_reveal` is active, while resolving immediately when off.
    pub(super) fn handle_vault_get_card_deferred(&mut self, msg: &IpcMessage) -> IpcReply {
        self.check_vault_auto_lock();
        let id = msg
            .args
            .first()
            .and_then(|v| v.as_str().or_else(|| v.get("id").and_then(|s| s.as_str())))
            .unwrap_or_default()
            .trim()
            .to_string();
        run_verified_vault_reply(
            self.runtime.vault.clone(),
            self.runtime.data_dir.clone(),
            self.proxy.clone(),
            msg.id.clone(),
            move |vault, profile_dir, invoke_prompt| {
                get_card_with_verifier(vault, profile_dir, &id, || {
                    default_os_verify(invoke_prompt)
                })
            },
        )
    }
}

pub(super) fn format_dotenv_value(value: &str) -> String {
    let needs_quotes = value.is_empty()
        || value.chars().any(|c| {
            c.is_whitespace()
                || c.is_control()
                || matches!(
                    c,
                    '#' | '"'
                        | '\''
                        | '\\'
                        | '$'
                        | '`'
                        | '='
                        | ';'
                        | '&'
                        | '|'
                        | '<'
                        | '>'
                        | '('
                        | ')'
                        | '!'
                )
        });
    if !needs_quotes {
        return value.to_string();
    }
    let escaped = value
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('$', "\\$")
        .replace('`', "\\`")
        .replace('\n', "\\n")
        .replace('\r', "\\r");
    format!("\"{escaped}\"")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::browser::ipc_vault::hello_workers::{setup_mode_off_lock, VaultSetupModeRequest};
    use std::sync::atomic::AtomicU64;

    #[test]
    fn format_dotenv_value_prevents_shell_expansion_in_double_quotes() {
        assert_eq!(format_dotenv_value("$(rm -rf /)"), "\"\\$(rm -rf /)\"");
        assert_eq!(format_dotenv_value("`whoami`"), "\"\\`whoami\\`\"");
        assert_eq!(format_dotenv_value("${HOME}/key"), "\"\\${HOME}/key\"");
        assert_eq!(format_dotenv_value("a\\$(b)`c`"), "\"a\\\\\\$(b)\\`c\\`\"");
        assert_eq!(format_dotenv_value("plain_token_123"), "plain_token_123");
    }

    #[test]
    fn get_card_enforces_require_verify_on_reveal_server_side() {
        let dir = std::env::temp_dir().join(format!("aether-card-verify-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let vault_path = dir.join("vault.enc.json");
        let vault = Arc::new(Mutex::new(aether_vault::PasswordVault::new(vault_path)));
        let kdf_lock = Arc::new(Mutex::new(()));
        let write_gen = Arc::new(AtomicU64::new(0));

        let setup = setup_mode_off_lock(
            &vault,
            &kdf_lock,
            &write_gen,
            15,
            VaultSetupModeRequest {
                mode: "device-seamless".into(),
                master_password: String::new(),
                enable_hello: false,
                require_verify_on_reveal: true,
                require_hardware_hello: false,
            },
            || crate::vault_hello::HelloVerificationOutcome::Verified,
        );
        assert!(setup.ok);

        let saved_card = vault
            .lock()
            .unwrap()
            .save_card(VaultCard {
                id: String::new(),
                label: "Corporate Visa".into(),
                cardholder_name: "Ada Lovelace".into(),
                brand: "visa".into(),
                last4: "4242".into(),
                card_number: "4242424242424242".into(),
                exp_month: 12,
                exp_year: 2029,
                cvc: "987".into(),
                created_at: 0,
                updated_at: 0,
            })
            .unwrap();

        // Unverified reveal MUST fail when require_verify_on_reveal is enabled.
        for outcome in [
            crate::vault_hello::HelloVerificationOutcome::Canceled,
            crate::vault_hello::HelloVerificationOutcome::AuthError,
            crate::vault_hello::HelloVerificationOutcome::Unavailable,
        ] {
            let err = get_card_with_verifier(&vault, &dir, &saved_card.id, || outcome).expect_err(
                "unverified vault:get-card must fail when require_verify_on_reveal=true",
            );
            assert!(err.contains("Identity verification required"));
        }

        // Verified reveal succeeds and returns the full card.
        let ok = get_card_with_verifier(&vault, &dir, &saved_card.id, || {
            crate::vault_hello::HelloVerificationOutcome::Verified
        })
        .expect("verified vault:get-card must succeed");
        assert_eq!(ok["cardNumber"], json!("4242424242424242"));
        assert_eq!(ok["cvc"], json!("987"));

        // Turning off require_verify_on_reveal allows card retrieval without OS prompt.
        let salt = vault.lock().unwrap().kdf_salt().unwrap();
        crate::vault_hello::set_require_verify_on_reveal(&dir, &salt, false).unwrap();
        let no_prompt = get_card_with_verifier(&vault, &dir, &saved_card.id, || {
            panic!("OS verification must not be invoked when require_verify_on_reveal is false")
        })
        .expect("vault:get-card succeeds when require_verify_on_reveal=false");
        assert_eq!(no_prompt["cardNumber"], json!("4242424242424242"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn all_secret_reveal_endpoints_enforce_require_verify_on_reveal() {
        let dir = std::env::temp_dir().join(format!("aether-all-reveal-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let vault_path = dir.join("vault.enc.json");
        let vault = Arc::new(Mutex::new(aether_vault::PasswordVault::new(vault_path)));
        let kdf_lock = Arc::new(Mutex::new(()));
        let write_gen = Arc::new(AtomicU64::new(0));
        let pw_in_flight = Arc::new(std::sync::atomic::AtomicBool::new(false));

        let setup = setup_mode_off_lock(
            &vault,
            &kdf_lock,
            &write_gen,
            15,
            VaultSetupModeRequest {
                mode: "device-seamless".into(),
                master_password: String::new(),
                enable_hello: false,
                require_verify_on_reveal: true,
                require_hardware_hello: false,
            },
            || crate::vault_hello::HelloVerificationOutcome::Verified,
        );
        assert!(setup.ok);

        let entry = vault
            .lock()
            .unwrap()
            .save(VaultEntry {
                id: String::new(),
                title: "GitHub".into(),
                origin: "https://github.com".into(),
                username: "ada".into(),
                password: "SecretPassword!99".into(),
                notes: None,
                created_at: 0,
                updated_at: 0,
                last_used_at: None,
                totp_secret: Some("JBSWY3DPEHPK3PXP".into()),
                password_updated_at: 0,
                favorite: false,
                tags: Vec::new(),
                category: Some("login".into()),
            })
            .unwrap();
        let ssh = vault
            .lock()
            .unwrap()
            .create_ssh_key("Dev", aether_vault::SshKeyAlgorithm::Ed25519, "ada@host", None)
            .unwrap();
        let api = vault
            .lock()
            .unwrap()
            .save_api_secret(
                "ws-dev",
                "OpenAI",
                "openai",
                Some("OPENAI_API_KEY"),
                "sk-test-123",
                None,
            )
            .unwrap();

        // Unverified calls MUST all fail when require_verify_on_reveal=true
        assert!(get_entry_with_verifier(&vault, &dir, &entry.id, || {
            crate::vault_hello::HelloVerificationOutcome::Canceled
        })
        .is_err());
        assert!(get_totp_with_verifier(&vault, &dir, &entry.id, 1_700_000_000, || {
            crate::vault_hello::HelloVerificationOutcome::AuthError
        })
        .is_err());
        assert!(sign_ssh_with_verifier(&vault, &pw_in_flight, &dir, &ssh.id, b"msg", || {
            crate::vault_hello::HelloVerificationOutcome::Unavailable
        })
        .is_err());
        assert!(
            get_api_secret_with_verifier(&vault, &dir, &api.id, "ws-dev", || {
                crate::vault_hello::HelloVerificationOutcome::Canceled
            })
            .is_err()
        );
        assert!(
            export_workspace_env_with_verifier(&vault, &dir, "ws-dev", || {
                crate::vault_hello::HelloVerificationOutcome::AuthError
            })
            .is_err()
        );

        // Verified calls MUST all succeed
        assert_eq!(
            get_entry_with_verifier(&vault, &dir, &entry.id, || {
                crate::vault_hello::HelloVerificationOutcome::Verified
            })
            .unwrap()["password"],
            json!("SecretPassword!99")
        );
        assert!(get_totp_with_verifier(&vault, &dir, &entry.id, 1_700_000_000, || {
            crate::vault_hello::HelloVerificationOutcome::Verified
        })
        .unwrap()["code"]
            .is_string());
        assert!(sign_ssh_with_verifier(&vault, &pw_in_flight, &dir, &ssh.id, b"msg", || {
            crate::vault_hello::HelloVerificationOutcome::Verified
        })
        .unwrap()["signatureB64"]
            .is_string());
        assert_eq!(
            get_api_secret_with_verifier(&vault, &dir, &api.id, "ws-dev", || {
                crate::vault_hello::HelloVerificationOutcome::Verified
            })
            .unwrap()["value"],
            json!("sk-test-123")
        );
        assert_eq!(
            export_workspace_env_with_verifier(&vault, &dir, "ws-dev", || {
                crate::vault_hello::HelloVerificationOutcome::Verified
            })
            .unwrap()["count"],
            json!(1)
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
