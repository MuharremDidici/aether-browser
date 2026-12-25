//! Site permissions, forgetful domains, cert bypass, site data clear, and security audit IPC handlers.

use super::super::{arg_str, BrowserEngine};
use super::helpers::{
    apply_permission_prompt_response, build_security_audit_payload,
    save_site_permission_in_stores_checked, toggle_forgetful_domain_and_persist,
};
use crate::webview2_hooks;
use aether_core::models::SitePermissionRecord;
use serde_json::{json, Value};

impl BrowserEngine {
    pub fn on_permission_prompt_requested(
        &mut self,
        request_id: &str,
        tab_id: &str,
        origin: &str,
        permission: &str,
        protocol_scheme: Option<&str>,
        target_app_name: Option<&str>,
    ) {
        let mut payload = json!({
            "requestId": request_id,
            "tabId": tab_id,
            "origin": origin,
            "permission": permission,
        });
        if let Some(obj) = payload.as_object_mut() {
            if let Some(scheme) = protocol_scheme.filter(|s| !s.is_empty()) {
                obj.insert("protocolScheme".to_string(), json!(scheme));
            }
            if let Some(app_name) = target_app_name.filter(|s| !s.is_empty()) {
                obj.insert("targetAppName".to_string(), json!(app_name));
            }
        }
        self.emit("event:permission-prompt", payload);
    }

    pub(super) fn handle_permissions_sync_ipc(
        &mut self,
        channel: &str,
        args: &[Value],
    ) -> Option<Result<Value, String>> {
        let res = match channel {
            "security:get-permissions" => {
                let origin = args.first().and_then(|v| v.as_str());
                let list: Vec<SitePermissionRecord> = self
                    .storage_lock()
                    .list_permissions(origin)
                    .into_iter()
                    .map(|p| SitePermissionRecord {
                        origin: p.origin,
                        permission: p.permission,
                        decision: p.setting,
                        updated_at: p.updated_at,
                    })
                    .collect();
                Ok(json!(list))
            }
            "security:set-permission" => {
                let origin = arg_str(args, 0);
                let permission = arg_str(args, 1);
                let decision = arg_str(args, 2);
                let mut storage = self.storage_lock();
                save_site_permission_in_stores_checked(
                    &mut storage,
                    &self.security.permissions_map,
                    &origin,
                    &permission,
                    &decision,
                )
                .map(|()| Value::Null)
            }
            "security:respond-permission-prompt" => {
                let obj = args.first().cloned().unwrap_or(json!({}));
                let request_id = obj.get("requestId").and_then(|v| v.as_str()).unwrap_or("");
                let decision = obj
                    .get("decision")
                    .and_then(|v| v.as_str())
                    .unwrap_or("deny");
                let remember = obj
                    .get("remember")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let mut storage = self.storage_lock();
                Ok(apply_permission_prompt_response(
                    &mut storage,
                    &self.security.permissions_map,
                    request_id,
                    decision,
                    remember,
                ))
            }
            "security:clear-permissions" => {
                let raw_origin = args.first().and_then(|v| v.as_str());
                let canon = raw_origin
                    .filter(|s| !s.trim().is_empty())
                    .and_then(webview2_hooks::permissions::canonical_permission_origin);
                let effective = match (raw_origin, canon.as_deref()) {
                    (Some(r), Some(c)) if !r.trim().is_empty() => Some(c.to_string()),
                    (Some(r), None) if !r.trim().is_empty() => Some(r.to_string()),
                    _ => None,
                };
                self.storage_lock().clear_permissions(effective.as_deref());
                if let Ok(mut map) = self.security.permissions_map.lock() {
                    match effective.as_deref() {
                        Some(orig) if !orig.is_empty() => map.retain(|(o, _), _| o != orig),
                        _ => map.clear(),
                    }
                }
                Ok(Value::Null)
            }
            _ => return None,
        };
        Some(res)
    }

    pub(super) fn handle_site_privacy_sync_ipc(
        &mut self,
        channel: &str,
        args: &[Value],
    ) -> Option<Result<Value, String>> {
        let res = match channel {
            "security:toggle-forgetful-domain" => {
                let raw_domain = args
                    .first()
                    .and_then(|v| {
                        v.get("domain")
                            .and_then(|d| d.as_str())
                            .or_else(|| v.as_str())
                    })
                    .unwrap_or("");
                let (domain, enabled, safe_saved) = {
                    let mut storage = self.storage_lock();
                    let (d, en, saved) =
                        toggle_forgetful_domain_and_persist(&mut storage, &self.shield, raw_domain);
                    let safe = Self::redact_settings_with_key_status(&storage, &saved);
                    (d, en, safe)
                };
                if !domain.is_empty() {
                    if enabled {
                        self.storage_lock().delete_history_matching_domain(&domain);
                        let forgetful = self
                            .storage_lock()
                            .settings_ref()
                            .shield
                            .forgetful_domains
                            .clone();
                        self.tab_state.closed_tabs.retain(|c| {
                            !super::super::forgetful::is_url_forgetful(&c.url, &forgetful)
                        });
                        self.persist_session();
                    }
                    self.emit("event:settings-updated", json!(&safe_saved));
                }
                Ok(json!({
                    "domain": domain,
                    "enabled": enabled,
                    "forgetfulDomains": safe_saved.shield.forgetful_domains,
                }))
            }
            "security:get-site-info" => {
                let url = arg_str(args, 0);
                let tab_id = args.get(1).and_then(|v| v.as_str());
                Ok(json!(self.site_security_with_permissions(&url, tab_id)))
            }
            "security:allow-cert-bypass" => self.handle_allow_cert_bypass_ipc(args),
            "security:clear-site-data" => self.handle_clear_site_data_ipc(args),
            "security:get-audit" => {
                let cfg = self
                    .shield
                    .read()
                    .map(|s| s.config().clone())
                    .unwrap_or_default();
                self.check_vault_auto_lock();
                let vault_status = self.vault_lock().status();
                Ok(build_security_audit_payload(
                    &cfg,
                    vault_status,
                    &self.runtime.data_dir,
                ))
            }
            _ => return None,
        };
        Some(res)
    }

    fn handle_allow_cert_bypass_ipc(&self, args: &[Value]) -> Result<Value, String> {
        let (url, explicit_tab_id, explicit_fp) =
            if let Some(obj) = args.first().and_then(|v| v.as_object()) {
                (
                    obj.get("url")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string(),
                    obj.get("tabId").and_then(|v| v.as_str()).map(String::from),
                    obj.get("fingerprint")
                        .and_then(|v| v.as_str())
                        .map(String::from),
                )
            } else {
                (
                    arg_str(args, 0),
                    args.get(1).and_then(|v| v.as_str()).map(String::from),
                    args.get(2).and_then(|v| v.as_str()).map(String::from),
                )
            };
        let target_tab_id = explicit_tab_id.or_else(|| self.tab_state.active_tab_id.clone());
        let fingerprint = explicit_fp
            .filter(|f| !f.trim().is_empty())
            .or_else(|| {
                target_tab_id
                    .as_deref()
                    .and_then(|tid| self.security.tab_certificates.get(tid))
                    .map(|c| c.fingerprint.clone())
            })
            .unwrap_or_default();
        let scope = if let Some(tab) = target_tab_id
            .as_deref()
            .and_then(|tid| self.tabs.iter().find(|t| t.id == tid))
        {
            let part = self.workspace_partition(&tab.workspace_id);
            webview2_hooks::security_cert::cert_scope_for_tab(tab.is_private, &part)
        } else {
            let active_ws_private = self
                .tab_state
                .workspaces
                .iter()
                .find(|w| w.id == self.tab_state.active_workspace_id)
                .map(|w| w.is_private)
                .unwrap_or(false);
            let part = self.workspace_partition(&self.tab_state.active_workspace_id);
            webview2_hooks::security_cert::cert_scope_for_tab(active_ws_private, &part)
        };
        let ok = webview2_hooks::security_cert::allow_temp_cert_bypass_scoped(
            &scope,
            &url,
            &fingerprint,
        );
        Ok(json!({ "ok": ok }))
    }

    fn handle_clear_site_data_ipc(&self, args: &[Value]) -> Result<Value, String> {
        let raw_origin = arg_str(args, 0);
        let Some(canonical_origin) = super::super::ipc_vault::extract_origin_strict(&raw_origin)
        else {
            return Ok(json!(false));
        };
        let target_part = args
            .get(1)
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| self.workspace_partition(&self.tab_state.active_workspace_id));
        let mut dispatched = false;
        for tab in &self.tabs {
            let Some(wv) = self.tab_state.tab_webviews.get(&tab.id) else {
                continue;
            };
            let tab_part = if tab.is_private {
                "private:ephemeral".to_string()
            } else {
                self.workspace_partition(&tab.workspace_id)
            };
            if tab_part == target_part {
                let _ = webview2_hooks::clear_origin_storage_cdp(wv, &canonical_origin);
                dispatched = true;
                break;
            }
        }
        if !dispatched && !target_part.starts_with("private:") {
            let data_dir = self.storage_lock().data_dir().to_path_buf();
            super::super::forgetful::enqueue_pending_origin_burns(
                &data_dir,
                &[super::super::forgetful::PendingOriginBurn {
                    partition: target_part,
                    origin: canonical_origin,
                }],
            );
        }
        Ok(json!(true))
    }

    pub(in crate::browser) fn site_security_with_permissions(
        &self,
        url: &str,
        tab_id: Option<&str>,
    ) -> aether_core::models::SiteSecurityInfo {
        let cert = tab_id
            .and_then(|id| self.security.tab_certificates.get(id))
            .cloned()
            .filter(|_| url.starts_with("https://"));
        let mut info = self
            .shield
            .read()
            .map(|s| s.site_security_info_with_cert(url, tab_id, cert))
            .unwrap_or_else(|_| aether_core::models::SiteSecurityInfo::from_url(url));
        info.permissions = self
            .storage_lock()
            .list_permissions(Some(&info.origin))
            .into_iter()
            .map(|p| SitePermissionRecord {
                origin: p.origin,
                permission: p.permission,
                decision: p.setting,
                updated_at: p.updated_at,
            })
            .collect();
        info
    }
}
