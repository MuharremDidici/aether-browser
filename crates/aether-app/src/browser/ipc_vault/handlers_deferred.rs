use super::super::{arg_str, BrowserEngine, IpcMessage, IpcReply};
use super::hello_workers::{
    rotate_master_password_off_lock, run_vault_export_passwords_worker,
    run_vault_hello_enable_worker, run_vault_setup_mode_worker, run_vault_switch_mode_worker,
    run_vault_unlock_device_worker, run_vault_unlock_hello_worker, HelloEnablePolicy,
    VaultSetupModeRequest, VaultSwitchModeRequest, VAULT_PW_CHANGE_BUSY_ERR,
};
use super::helpers::{
    enrich_hello_status_json, enriched_vault_status, should_apply_staged_unlock, vault_profile_dir,
    wipe_vault_hello_state,
};
use super::hibp::{fetch_hibp_range, run_hibp_breach_check_bounded, MAX_HIBP_CONCURRENCY};
use crate::events::UserEvent;
use aether_core::models::{now_millis, VaultBreachReport};
use serde_json::{json, Value};
use std::sync::atomic::Ordering;

fn submit_vault_bg_job(
    proxy: &tao::event_loop::EventLoopProxy<UserEvent>,
    ipc_id: &str,
    job: impl FnOnce() + Send + 'static,
) {
    if let Err(pool_err) = crate::browser::bg_pool::shared_bg_io_pool().submit(job) {
        let _ = proxy.send_event(UserEvent::ResolveIpc {
            id: ipc_id.to_string(),
            ok: false,
            payload: json!(format!("Vault background worker unavailable: {pool_err}")),
        });
    }
}

impl BrowserEngine {
    pub(in crate::browser) fn vault_status_payload(&mut self) -> Value {
        self.check_vault_auto_lock();
        let profile_dir = self.runtime.data_dir.clone();
        let vault = self.vault_lock();
        json!(enriched_vault_status(&profile_dir, &vault))
    }

    pub(super) fn ensure_vault_writable_under_lock(&self) -> Result<(), String> {
        if self
            .runtime
            .vault_pw_change_in_flight
            .load(Ordering::Acquire)
        {
            Err(VAULT_PW_CHANGE_BUSY_ERR.to_string())
        } else {
            Ok(())
        }
    }

    pub(super) fn handle_vault_setup_deferred(&self, msg: &IpcMessage) -> IpcReply {
        let mut pw = arg_str(&msg.args, 0);
        let vault = self.runtime.vault.clone();
        let kdf_lock = self.runtime.vault_kdf_lock.clone();
        let write_gen = self.runtime.vault_write_gen.clone();
        let proxy = self.proxy.clone();
        let ipc_id = msg.id.clone();
        let err_proxy = self.proxy.clone();
        let err_ipc_id = msg.id.clone();
        submit_vault_bg_job(&err_proxy, &err_ipc_id, move || {
            let _kdf_guard = kdf_lock.lock().unwrap_or_else(|e| e.into_inner());
            let (vault_path, auto_lock_min, start_gen, already_status) = {
                let guard = vault.lock().unwrap_or_else(|e| e.into_inner());
                let st = guard.status();
                (
                    guard.vault_file_path().to_path_buf(),
                    guard.auto_lock_minutes(),
                    write_gen.load(Ordering::Acquire),
                    st,
                )
            };
            if already_status.initialized {
                aether_vault::zeroize_string(&mut pw);
                let _ = proxy.send_event(UserEvent::ResolveIpc {
                    id: ipc_id,
                    ok: false,
                    payload: json!(
                        "Vault is already initialized. Unlock it or call reset_vault() explicitly."
                    ),
                });
                return;
            }
            let mut staged = aether_vault::PasswordVault::new(vault_path);
            staged.set_auto_lock_minutes(auto_lock_min);
            let res = staged.setup(&pw);
            aether_vault::zeroize_string(&mut pw);
            let status = {
                let mut guard = vault.lock().unwrap_or_else(|e| e.into_inner());
                if matches!(res, Ok(true)) && write_gen.load(Ordering::Acquire) == start_gen {
                    staged.set_auto_lock_minutes(guard.auto_lock_minutes());
                    *guard = staged;
                }
                let profile_dir = vault_profile_dir(guard.vault_file_path());
                enriched_vault_status(&profile_dir, &guard)
            };
            match res {
                Ok(ok) => {
                    if ok {
                        let _ = proxy.send_event(UserEvent::VaultStatusUpdated(status));
                    }
                    let _ = proxy.send_event(UserEvent::ResolveIpc {
                        id: ipc_id,
                        ok: true,
                        payload: json!(ok),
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

    pub(super) fn handle_vault_unlock_deferred(&self, msg: &IpcMessage) -> IpcReply {
        let mut pw = arg_str(&msg.args, 0);
        let vault = self.runtime.vault.clone();
        let kdf_lock = self.runtime.vault_kdf_lock.clone();
        let write_gen = self.runtime.vault_write_gen.clone();
        let proxy = self.proxy.clone();
        let ipc_id = msg.id.clone();
        let err_proxy = self.proxy.clone();
        let err_ipc_id = msg.id.clone();
        submit_vault_bg_job(&err_proxy, &err_ipc_id, move || {
            let _kdf_guard = kdf_lock.lock().unwrap_or_else(|e| e.into_inner());
            let (vault_path, auto_lock_min, start_gen, prev_salt) = {
                let guard = vault.lock().unwrap_or_else(|e| e.into_inner());
                (
                    guard.vault_file_path().to_path_buf(),
                    guard.auto_lock_minutes(),
                    write_gen.load(Ordering::Acquire),
                    guard.kdf_salt(),
                )
            };
            let mut staged = aether_vault::PasswordVault::new(vault_path);
            staged.set_auto_lock_minutes(auto_lock_min);
            let res = staged.unlock(&pw);
            aether_vault::zeroize_string(&mut pw);
            let status = {
                let mut guard = vault.lock().unwrap_or_else(|e| e.into_inner());
                let same_gen = write_gen.load(Ordering::Acquire) == start_gen;
                let profile_dir = vault_profile_dir(guard.vault_file_path());
                if should_apply_staged_unlock(guard.status().unlocked, &res, same_gen) {
                    if matches!(res, Ok(true))
                        && prev_salt.is_some()
                        && prev_salt != staged.kdf_salt()
                    {
                        wipe_vault_hello_state(&profile_dir);
                    }
                    staged.set_auto_lock_minutes(guard.auto_lock_minutes());
                    *guard = staged;
                }
                enriched_vault_status(&profile_dir, &guard)
            };
            let _ = proxy.send_event(UserEvent::VaultStatusUpdated(status));
            match res {
                Ok(ok) => {
                    let _ = proxy.send_event(UserEvent::ResolveIpc {
                        id: ipc_id,
                        ok: true,
                        payload: json!(ok),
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

    pub(super) fn handle_vault_change_password_deferred(&self, msg: &IpcMessage) -> IpcReply {
        let mut cur = arg_str(&msg.args, 0);
        let mut next = arg_str(&msg.args, 1);
        let vault = self.runtime.vault.clone();
        let kdf_lock = self.runtime.vault_kdf_lock.clone();
        let write_gen = self.runtime.vault_write_gen.clone();
        let pw_change_in_flight = self.runtime.vault_pw_change_in_flight.clone();
        let proxy = self.proxy.clone();
        let ipc_id = msg.id.clone();
        let err_proxy = self.proxy.clone();
        let err_ipc_id = msg.id.clone();
        submit_vault_bg_job(&err_proxy, &err_ipc_id, move || {
            let (res, status) = rotate_master_password_off_lock(
                &vault,
                &kdf_lock,
                &write_gen,
                &pw_change_in_flight,
                &cur,
                &next,
            );
            aether_vault::zeroize_string(&mut cur);
            aether_vault::zeroize_string(&mut next);
            let _ = proxy.send_event(UserEvent::VaultStatusUpdated(status));
            let payload = match res {
                Ok(()) => json!({ "ok": true }),
                Err(err) => json!({ "ok": false, "error": err }),
            };
            let _ = proxy.send_event(UserEvent::ResolveIpc {
                id: ipc_id,
                ok: true,
                payload,
            });
        });
        IpcReply::Deferred
    }

    pub(super) fn handle_vault_hello_status_deferred(&self, msg: &IpcMessage) -> IpcReply {
        let vault = self.runtime.vault.clone();
        let proxy = self.proxy.clone();
        let ipc_id = msg.id.clone();
        let err_proxy = self.proxy.clone();
        let err_ipc_id = msg.id.clone();
        submit_vault_bg_job(&err_proxy, &err_ipc_id, move || {
            let (profile_dir, initialized, is_v2, salt, locked_out) = {
                let guard = vault.lock().unwrap_or_else(|e| e.into_inner());
                let st = guard.status();
                let locked = st.locked_until.is_some_and(|u| u > now_millis());
                (
                    vault_profile_dir(guard.vault_file_path()),
                    st.initialized,
                    guard.is_v2_vault(),
                    guard.kdf_salt(),
                    locked,
                )
            };
            let os = crate::vault_hello::refresh_os_availability();
            let hello_status = crate::vault_hello::build_hello_status(
                &profile_dir,
                initialized,
                is_v2,
                salt.as_deref(),
                locked_out,
                &os,
            );
            let _ = proxy.send_event(UserEvent::ResolveIpc {
                id: ipc_id,
                ok: true,
                payload: enrich_hello_status_json(&hello_status, &profile_dir),
            });
        });
        IpcReply::Deferred
    }

    pub(super) fn handle_vault_hello_enable_deferred(&self, msg: &IpcMessage) -> IpcReply {
        let (mut master_password, clear_on_lock, require_hardware_hello) =
            if let Some(obj) = msg.args.first().and_then(|v| v.as_object()) {
                (
                    obj.get("masterPassword")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string(),
                    obj.get("clearOnLock")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false),
                    obj.get("requireHardwareHello")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false),
                )
            } else {
                (
                    arg_str(&msg.args, 0),
                    msg.args.get(1).and_then(|v| v.as_bool()).unwrap_or(false),
                    msg.args.get(2).and_then(|v| v.as_bool()).unwrap_or(false),
                )
            };
        let vault = self.runtime.vault.clone();
        let kdf_lock = self.runtime.vault_kdf_lock.clone();
        let write_gen = self.runtime.vault_write_gen.clone();
        let proxy = self.proxy.clone();
        let ipc_id = msg.id.clone();
        let err_proxy = self.proxy.clone();
        let err_ipc_id = msg.id.clone();
        submit_vault_bg_job(&err_proxy, &err_ipc_id, move || {
            run_vault_hello_enable_worker(
                &vault,
                &kdf_lock,
                &write_gen,
                &proxy,
                ipc_id,
                &mut master_password,
                HelloEnablePolicy {
                    clear_on_lock,
                    require_hardware_hello,
                },
            );
            aether_vault::zeroize_string(&mut master_password);
        });
        IpcReply::Deferred
    }

    pub(super) fn handle_vault_unlock_hello_deferred(&self, msg: &IpcMessage) -> IpcReply {
        let vault = self.runtime.vault.clone();
        let kdf_lock = self.runtime.vault_kdf_lock.clone();
        let write_gen = self.runtime.vault_write_gen.clone();
        let proxy = self.proxy.clone();
        let ipc_id = msg.id.clone();
        let err_proxy = self.proxy.clone();
        let err_ipc_id = msg.id.clone();
        submit_vault_bg_job(&err_proxy, &err_ipc_id, move || {
            run_vault_unlock_hello_worker(&vault, &kdf_lock, &write_gen, &proxy, ipc_id);
        });
        IpcReply::Deferred
    }

    pub(super) fn handle_vault_check_breaches_deferred(&mut self, msg: &IpcMessage) -> IpcReply {
        self.check_vault_auto_lock();
        let hashes_res = {
            let mut vault = self.vault_lock();
            vault.touch(now_millis());
            vault.entry_password_sha1_hashes()
        };
        let hashes: Vec<(String, String, String)> = match hashes_res {
            Ok(h) => h,
            Err(err) => {
                let report = VaultBreachReport {
                    checked_count: 0,
                    breached_entries: Vec::new(),
                    checked_at: now_millis(),
                    error: Some(err),
                };
                return IpcReply::Immediate(msg.id.clone(), true, json!(report));
            }
        };
        if hashes.is_empty() {
            let report = VaultBreachReport {
                checked_count: 0,
                breached_entries: Vec::new(),
                checked_at: now_millis(),
                error: None,
            };
            return IpcReply::Immediate(msg.id.clone(), true, json!(report));
        }
        let proxy_url = self.runtime.active_http_proxy_url();
        let proxy = self.proxy.clone();
        let ipc_id = msg.id.clone();
        let err_proxy = self.proxy.clone();
        let err_ipc_id = msg.id.clone();
        submit_vault_bg_job(&err_proxy, &err_ipc_id, move || {
            let agent = crate::translator::build_proxy_ureq_agent(proxy_url.as_deref(), 10, 0);
            let report = run_hibp_breach_check_bounded(hashes, MAX_HIBP_CONCURRENCY, |prefix| {
                fetch_hibp_range(&agent, prefix)
            });
            let _ = proxy.send_event(UserEvent::ResolveIpc {
                id: ipc_id,
                ok: true,
                payload: json!(report),
            });
        });
        IpcReply::Deferred
    }

    pub(super) fn handle_vault_setup_mode_deferred(&self, msg: &IpcMessage) -> IpcReply {
        let obj = msg.args.first().and_then(|v| v.as_object());
        let req = VaultSetupModeRequest {
            mode: obj
                .and_then(|o| o.get("mode").and_then(|v| v.as_str()))
                .unwrap_or("")
                .trim()
                .to_string(),
            master_password: obj
                .and_then(|o| o.get("masterPassword").and_then(|v| v.as_str()))
                .unwrap_or("")
                .to_string(),
            enable_hello: obj
                .and_then(|o| o.get("enableHello").and_then(|v| v.as_bool()))
                .unwrap_or(false),
            require_verify_on_reveal: obj
                .and_then(|o| o.get("requireVerifyOnReveal").and_then(|v| v.as_bool()))
                .unwrap_or(false),
            require_hardware_hello: obj
                .and_then(|o| o.get("requireHardwareHello").and_then(|v| v.as_bool()))
                .unwrap_or(false),
        };
        let configured_auto_lock = self.storage_lock().settings().vault_auto_lock_minutes;
        let vault = self.runtime.vault.clone();
        let kdf_lock = self.runtime.vault_kdf_lock.clone();
        let write_gen = self.runtime.vault_write_gen.clone();
        let proxy = self.proxy.clone();
        let ipc_id = msg.id.clone();
        let err_proxy = self.proxy.clone();
        let err_ipc_id = msg.id.clone();
        submit_vault_bg_job(&err_proxy, &err_ipc_id, move || {
            run_vault_setup_mode_worker(
                &vault,
                &kdf_lock,
                &write_gen,
                configured_auto_lock,
                &proxy,
                ipc_id,
                req,
            );
        });
        IpcReply::Deferred
    }

    pub(super) fn handle_vault_switch_mode_deferred(&self, msg: &IpcMessage) -> IpcReply {
        let obj = msg.args.first().and_then(|v| v.as_object());
        let req = VaultSwitchModeRequest {
            target_mode: obj
                .and_then(|o| o.get("targetMode").and_then(|v| v.as_str()))
                .unwrap_or("")
                .trim()
                .to_string(),
            current_password: obj
                .and_then(|o| o.get("currentPassword").and_then(|v| v.as_str()))
                .unwrap_or("")
                .to_string(),
            new_password: obj
                .and_then(|o| o.get("newPassword").and_then(|v| v.as_str()))
                .unwrap_or("")
                .to_string(),
            enable_hello: obj
                .and_then(|o| o.get("enableHello").and_then(|v| v.as_bool()))
                .unwrap_or(false),
            require_verify_on_reveal: obj
                .and_then(|o| o.get("requireVerifyOnReveal").and_then(|v| v.as_bool())),
            require_hardware_hello: obj
                .and_then(|o| o.get("requireHardwareHello").and_then(|v| v.as_bool())),
        };
        let configured_auto_lock = self.storage_lock().settings().vault_auto_lock_minutes;
        let vault = self.runtime.vault.clone();
        let kdf_lock = self.runtime.vault_kdf_lock.clone();
        let write_gen = self.runtime.vault_write_gen.clone();
        let pw_change_in_flight = self.runtime.vault_pw_change_in_flight.clone();
        let proxy = self.proxy.clone();
        let ipc_id = msg.id.clone();
        let err_proxy = self.proxy.clone();
        let err_ipc_id = msg.id.clone();
        submit_vault_bg_job(&err_proxy, &err_ipc_id, move || {
            run_vault_switch_mode_worker(
                &vault,
                &kdf_lock,
                &write_gen,
                &pw_change_in_flight,
                configured_auto_lock,
                &proxy,
                ipc_id,
                req,
            );
        });
        IpcReply::Deferred
    }

    pub(super) fn handle_vault_unlock_device_deferred(&self, msg: &IpcMessage) -> IpcReply {
        let recovery_key = match msg.args.first() {
            Some(Value::String(s)) => {
                let trimmed = s.trim();
                (!trimmed.is_empty()).then(|| trimmed.to_string())
            }
            Some(Value::Object(obj)) => obj
                .get("recoveryKey")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from),
            _ => None,
        };
        let vault = self.runtime.vault.clone();
        let kdf_lock = self.runtime.vault_kdf_lock.clone();
        let write_gen = self.runtime.vault_write_gen.clone();
        let proxy = self.proxy.clone();
        let ipc_id = msg.id.clone();
        let err_proxy = self.proxy.clone();
        let err_ipc_id = msg.id.clone();
        submit_vault_bg_job(&err_proxy, &err_ipc_id, move || {
            run_vault_unlock_device_worker(
                &vault,
                &kdf_lock,
                &write_gen,
                &proxy,
                ipc_id,
                recovery_key,
            );
        });
        IpcReply::Deferred
    }

    pub(super) fn handle_vault_export_passwords_deferred(&mut self, msg: &IpcMessage) -> IpcReply {
        self.check_vault_auto_lock();
        let format = msg
            .args
            .first()
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("csv")
            .to_ascii_lowercase();
        let vault = self.runtime.vault.clone();
        let proxy = self.proxy.clone();
        let ipc_id = msg.id.clone();
        let err_proxy = self.proxy.clone();
        let err_ipc_id = msg.id.clone();
        submit_vault_bg_job(&err_proxy, &err_ipc_id, move || {
            run_vault_export_passwords_worker(&vault, &proxy, ipc_id, format);
        });
        IpcReply::Deferred
    }

    pub(super) fn handle_vault_get_deferred(&mut self, msg: &IpcMessage) -> IpcReply {
        self.check_vault_auto_lock();
        let id = arg_str(&msg.args, 0);
        super::handlers_core::run_verified_vault_reply(
            self.runtime.vault.clone(),
            self.runtime.data_dir.clone(),
            self.proxy.clone(),
            msg.id.clone(),
            move |vault, profile_dir, invoke_prompt| {
                super::handlers_core::get_entry_with_verifier(vault, profile_dir, &id, || {
                    super::handlers_core::default_os_verify(invoke_prompt)
                })
            },
        )
    }

    pub(super) fn handle_vault_totp_deferred(&mut self, msg: &IpcMessage) -> IpcReply {
        self.check_vault_auto_lock();
        let id = arg_str(&msg.args, 0);
        let now_secs = now_millis() / 1000;
        super::handlers_core::run_verified_vault_reply(
            self.runtime.vault.clone(),
            self.runtime.data_dir.clone(),
            self.proxy.clone(),
            msg.id.clone(),
            move |vault, profile_dir, invoke_prompt| {
                super::handlers_core::get_totp_with_verifier(
                    vault,
                    profile_dir,
                    &id,
                    now_secs,
                    || super::handlers_core::default_os_verify(invoke_prompt),
                )
            },
        )
    }

    pub(super) fn handle_vault_ssh_sign_deferred(&mut self, msg: &IpcMessage) -> IpcReply {
        use base64::Engine as _;
        self.check_vault_auto_lock();
        let Some(obj) = msg.args.first().and_then(|v| v.as_object()) else {
            return IpcReply::Immediate(
                msg.id.clone(),
                false,
                json!("Expected object payload for vault:ssh-sign"),
            );
        };
        let Some(id) = obj
            .get("id")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from)
        else {
            return IpcReply::Immediate(msg.id.clone(), false, json!("SSH key id is required"));
        };
        let payload_bytes = if let Some(b64) = obj.get("dataB64").and_then(|v| v.as_str()) {
            match base64::engine::general_purpose::STANDARD.decode(b64.trim()) {
                Ok(bytes) => bytes,
                Err(e) => {
                    return IpcReply::Immediate(
                        msg.id.clone(),
                        false,
                        json!(format!("Invalid base64 dataB64 payload: {e}")),
                    );
                }
            }
        } else if let Some(message) = obj.get("message").and_then(|v| v.as_str()) {
            message.as_bytes().to_vec()
        } else {
            return IpcReply::Immediate(
                msg.id.clone(),
                false,
                json!("Expected 'dataB64' or 'message' for vault:ssh-sign"),
            );
        };
        let pw_in_flight = self.runtime.vault_pw_change_in_flight.clone();
        super::handlers_core::run_verified_vault_reply(
            self.runtime.vault.clone(),
            self.runtime.data_dir.clone(),
            self.proxy.clone(),
            msg.id.clone(),
            move |vault, profile_dir, invoke_prompt| {
                super::handlers_core::sign_ssh_with_verifier(
                    vault,
                    &pw_in_flight,
                    profile_dir,
                    &id,
                    &payload_bytes,
                    || super::handlers_core::default_os_verify(invoke_prompt),
                )
            },
        )
    }

    pub(super) fn handle_vault_api_secrets_get_deferred(&mut self, msg: &IpcMessage) -> IpcReply {
        self.check_vault_auto_lock();
        let Some(obj) = msg.args.first().and_then(|v| v.as_object()) else {
            return IpcReply::Immediate(
                msg.id.clone(),
                false,
                json!("Expected object payload for vault:api-secrets-get"),
            );
        };
        let Some(id) = obj
            .get("id")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from)
        else {
            return IpcReply::Immediate(msg.id.clone(), false, json!("API secret id is required"));
        };
        let Some(workspace_id) = obj
            .get("workspaceId")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from)
        else {
            return IpcReply::Immediate(
                msg.id.clone(),
                false,
                json!("workspaceId is required for vault:api-secrets-get"),
            );
        };
        super::handlers_core::run_verified_vault_reply(
            self.runtime.vault.clone(),
            self.runtime.data_dir.clone(),
            self.proxy.clone(),
            msg.id.clone(),
            move |vault, profile_dir, invoke_prompt| {
                super::handlers_core::get_api_secret_with_verifier(
                    vault,
                    profile_dir,
                    &id,
                    &workspace_id,
                    || super::handlers_core::default_os_verify(invoke_prompt),
                )
            },
        )
    }

    pub(super) fn handle_vault_api_secrets_export_env_deferred(
        &mut self,
        msg: &IpcMessage,
    ) -> IpcReply {
        self.check_vault_auto_lock();
        let Some(workspace_id) = msg
            .args
            .first()
            .and_then(|v| {
                v.as_str()
                    .or_else(|| v.get("workspaceId").and_then(|w| w.as_str()))
            })
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from)
        else {
            return IpcReply::Immediate(
                msg.id.clone(),
                false,
                json!("workspaceId is required for vault:api-secrets-export-env"),
            );
        };
        super::handlers_core::run_verified_vault_reply(
            self.runtime.vault.clone(),
            self.runtime.data_dir.clone(),
            self.proxy.clone(),
            msg.id.clone(),
            move |vault, profile_dir, invoke_prompt| {
                super::handlers_core::export_workspace_env_with_verifier(
                    vault,
                    profile_dir,
                    &workspace_id,
                    || super::handlers_core::default_os_verify(invoke_prompt),
                )
            },
        )
    }
}
