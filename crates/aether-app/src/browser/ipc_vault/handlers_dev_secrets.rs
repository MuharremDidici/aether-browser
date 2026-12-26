//! Developer secrets IPC handlers (passkeys, SSH keys, and workspace-scoped API secrets).

use super::super::BrowserEngine;
use super::handlers_core::{
    default_os_verify, export_workspace_env_with_verifier, get_api_secret_with_verifier,
    sign_ssh_with_verifier,
};
use super::helpers::enriched_vault_status;
use aether_core::models::now_millis;
use base64::Engine as _;
use serde_json::{json, Value};
use std::str::FromStr;
use std::sync::atomic::Ordering;

impl BrowserEngine {
    pub(super) fn handle_dev_secrets_vault_ipc(
        &mut self,
        channel: &str,
        args: &[Value],
    ) -> Result<Value, String> {
        if channel.starts_with("vault:passkeys-") {
            return self.handle_passkeys_vault_ipc(channel, args);
        }
        if channel.starts_with("vault:ssh-") {
            return self.handle_ssh_vault_ipc(channel, args);
        }
        if channel.starts_with("vault:api-secrets-") {
            return self.handle_api_secrets_vault_ipc(channel, args);
        }
        Err(format!("Unsupported dev-secrets vault channel: {channel}"))
    }

    fn handle_passkeys_vault_ipc(
        &mut self,
        channel: &str,
        args: &[Value],
    ) -> Result<Value, String> {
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
            _ => Err(format!("Unsupported dev-secrets vault channel: {channel}")),
        }
    }

    fn handle_ssh_vault_ipc(&mut self, channel: &str, args: &[Value]) -> Result<Value, String> {
        match channel {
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
            _ => Err(format!("Unsupported dev-secrets vault channel: {channel}")),
        }
    }

    fn handle_api_secrets_vault_ipc(
        &mut self,
        channel: &str,
        args: &[Value],
    ) -> Result<Value, String> {
        match channel {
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
}
