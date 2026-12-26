use super::super::{arg_str, BrowserEngine, IpcMessage, IpcReply};
use super::helpers::{
    enrich_hello_status_json, enriched_vault_status, extract_origin_strict,
    generate_secret_from_args, is_autofill_origin_allowed, is_vault_device_seamless,
    wipe_vault_hello_state, zeroize_imported_credential, zeroize_pending_prompt,
    zeroize_vault_address, zeroize_vault_card, zeroize_vault_entry,
};
use crate::events::UserEvent;
use crate::webview2_hooks;
use aether_core::models::{now_millis, VaultEntry};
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
    let mut card = {
        let mut guard = vault.lock().unwrap_or_else(|e| e.into_inner());
        if !guard.is_unlocked() {
            return Ok(Value::Null);
        }
        guard.touch(now_millis());
        guard.get_card(id)
    };
    let val = json!(card);
    if let Some(ref mut c) = card {
        zeroize_vault_card(c);
    }
    Ok(val)
}

/// Retrieves all saved postal addresses from `vault`, enforcing `require_verify_on_reveal`
/// server-side before returning personal address details.
pub(crate) fn get_addresses_with_verifier(
    vault: &Arc<Mutex<aether_vault::PasswordVault>>,
    profile_dir: &Path,
    verify_os: impl FnOnce() -> crate::vault_hello::HelloVerificationOutcome,
) -> Result<Value, String> {
    if !ensure_reveal_verified(vault, profile_dir, "reveal saved addresses", verify_os)? {
        return Ok(json!([]));
    }
    let mut addrs = {
        let mut guard = vault.lock().unwrap_or_else(|e| e.into_inner());
        if !guard.is_unlocked() {
            return Ok(json!([]));
        }
        guard.touch(now_millis());
        guard.list_addresses()
    };
    let val = json!(addrs);
    for addr in &mut addrs {
        zeroize_vault_address(addr);
    }
    Ok(val)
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
    if !ensure_reveal_verified(
        vault,
        profile_dir,
        "export workspace API secrets",
        verify_os,
    )? {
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
    F: FnOnce(&Arc<Mutex<aether_vault::PasswordVault>>, &Path, bool) -> Result<Value, String>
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
            "vault:save" => self.handle_vault_save_entry_ipc(args),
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
            "vault:fill-tab" => Ok(self.fill_vault_tab(args)),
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
                get_card_with_verifier(vault, profile_dir, &id, || default_os_verify(invoke_prompt))
            },
        )
    }

    /// Deferred handler for `vault:get-addresses` enforcing `require_verify_on_reveal` off the UI thread.
    pub(super) fn handle_vault_get_addresses_deferred(&mut self, msg: &IpcMessage) -> IpcReply {
        self.check_vault_auto_lock();
        run_verified_vault_reply(
            self.runtime.vault.clone(),
            self.runtime.data_dir.clone(),
            self.proxy.clone(),
            msg.id.clone(),
            move |vault, profile_dir, invoke_prompt| {
                get_addresses_with_verifier(vault, profile_dir, || default_os_verify(invoke_prompt))
            },
        )
    }
}

pub(super) fn format_dotenv_value(value: &str) -> String {
    // Strip NUL and unsafe control bytes (< 0x20 except CR/LF which are escaped in double-quoted
    // mode, and DEL 0x7f). Single-quote values containing `!` to prevent shell history expansion,
    // stripping CR/LF inside single quotes as well to prevent `.env` line injection.
    let has_bang = value.contains('!');
    let cleaned: String = value
        .chars()
        .filter(|&c| {
            let code = c as u32;
            if code == 0 || code == 0x7f {
                return false;
            }
            if code < 0x20 {
                return !has_bang && (c == '\n' || c == '\r');
            }
            true
        })
        .collect();
    if has_bang {
        let escaped = cleaned.replace('\'', "'\\''");
        return format!("'{escaped}'");
    }
    let needs_quotes = cleaned.is_empty()
        || cleaned.chars().any(|c| {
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
                )
        });
    if !needs_quotes {
        return cleaned;
    }
    let escaped = cleaned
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
    use aether_core::models::VaultCard;
    use std::sync::atomic::AtomicU64;

    #[test]
    fn format_dotenv_value_prevents_shell_expansion_in_double_quotes() {
        assert_eq!(format_dotenv_value("$(rm -rf /)"), "\"\\$(rm -rf /)\"");
        assert_eq!(format_dotenv_value("`whoami`"), "\"\\`whoami\\`\"");
        assert_eq!(format_dotenv_value("${HOME}/key"), "\"\\${HOME}/key\"");
        assert_eq!(format_dotenv_value("a\\$(b)`c`"), "\"a\\\\\\$(b)\\`c\\`\"");
        assert_eq!(format_dotenv_value("plain_token_123"), "plain_token_123");
        assert_eq!(format_dotenv_value("p@ss!word'1"), "'p@ss!word'\\''1'");
        assert_eq!(format_dotenv_value("bang!\nnext"), "'bang!next'");
        assert_eq!(format_dotenv_value("a\0b\x07c\x7fd"), "abcd");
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

        let ok = get_card_with_verifier(&vault, &dir, &saved_card.id, || {
            crate::vault_hello::HelloVerificationOutcome::Verified
        })
        .expect("verified vault:get-card must succeed");
        assert_eq!(ok["cardNumber"], json!("4242424242424242"));
        assert_eq!(ok["cvc"], json!("987"));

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
            .create_ssh_key(
                "Dev",
                aether_vault::SshKeyAlgorithm::Ed25519,
                "ada@host",
                None,
            )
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

        assert!(get_entry_with_verifier(&vault, &dir, &entry.id, || {
            crate::vault_hello::HelloVerificationOutcome::Canceled
        })
        .is_err());
        assert!(
            get_totp_with_verifier(&vault, &dir, &entry.id, 1_700_000_000, || {
                crate::vault_hello::HelloVerificationOutcome::AuthError
            })
            .is_err()
        );
        assert!(
            sign_ssh_with_verifier(&vault, &pw_in_flight, &dir, &ssh.id, b"msg", || {
                crate::vault_hello::HelloVerificationOutcome::Unavailable
            })
            .is_err()
        );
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

        assert_eq!(
            get_entry_with_verifier(&vault, &dir, &entry.id, || {
                crate::vault_hello::HelloVerificationOutcome::Verified
            })
            .unwrap()["password"],
            json!("SecretPassword!99")
        );
        assert!(
            get_totp_with_verifier(&vault, &dir, &entry.id, 1_700_000_000, || {
                crate::vault_hello::HelloVerificationOutcome::Verified
            })
            .unwrap()["code"]
                .is_string()
        );
        assert!(
            sign_ssh_with_verifier(&vault, &pw_in_flight, &dir, &ssh.id, b"msg", || {
                crate::vault_hello::HelloVerificationOutcome::Verified
            })
            .unwrap()["signatureB64"]
                .is_string()
        );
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
        assert!(get_addresses_with_verifier(&vault, &dir, || {
            crate::vault_hello::HelloVerificationOutcome::Canceled
        })
        .is_err());
        assert_eq!(
            get_addresses_with_verifier(&vault, &dir, || {
                crate::vault_hello::HelloVerificationOutcome::Verified
            })
            .unwrap(),
            json!([])
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
