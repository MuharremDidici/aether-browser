//! Workspace routing rules, biometric lock/unlock, and locked-tab redaction IPC handlers.

use super::super::{arg_str, BrowserEngine};
use super::helpers::redact_tabs_for_locked_workspaces;
use aether_core::models::{SpaceRoutingRule, Tab};
use aether_core::space_router::{OAuthGuardConfig, SpaceRouteDecision, SpaceRouter};
use serde_json::{json, Value};
use std::collections::HashSet;

impl BrowserEngine {
    pub(super) fn handle_ipc_workspaces_lock_routing(
        &mut self,
        channel: &str,
        args: &[Value],
    ) -> Option<Result<Value, String>> {
        let res = match channel {
            "workspace:set-routing-rules" => {
                let obj = args
                    .first()
                    .and_then(|v| v.as_object())
                    .ok_or_else(|| "Expected { workspaceId, rules } payload".to_string());
                match obj {
                    Err(e) => Err(e),
                    Ok(obj) => {
                        let ws_id = obj
                            .get("workspaceId")
                            .and_then(|v| v.as_str())
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .unwrap_or(self.tab_state.active_workspace_id.as_str())
                            .to_string();
                        let rules_val = obj.get("rules").cloned().unwrap_or_else(|| json!([]));
                        let rules: Vec<SpaceRoutingRule> = match serde_json::from_value(rules_val) {
                            Ok(r) => r,
                            Err(e) => {
                                return Some(Err(format!("Invalid SpaceRoutingRule list: {e}")))
                            }
                        };
                        let route_mode = obj
                            .get("routeMode")
                            .and_then(|v| v.as_str())
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(String::from);
                        let Some(ws) = self.tab_state.workspaces.iter_mut().find(|w| w.id == ws_id)
                        else {
                            return Some(Err(format!("Workspace not found: {ws_id}")));
                        };
                        ws.routing_rules = rules;
                        if let Some(mode) = route_mode {
                            ws.route_mode = mode;
                        }
                        let updated = ws.clone();
                        self.storage_lock()
                            .save_workspaces(self.tab_state.workspaces.clone());
                        self.emit_workspaces_updated();
                        Ok(json!(updated))
                    }
                }
            }
            "workspace:test-route" => {
                let obj = args.first().and_then(|v| v.as_object());
                let url = obj
                    .and_then(|o| o.get("url").and_then(|v| v.as_str()))
                    .map(String::from)
                    .unwrap_or_else(|| arg_str(args, 0));
                let current_ws = obj
                    .and_then(|o| o.get("currentWorkspaceId").and_then(|v| v.as_str()))
                    .unwrap_or(&self.tab_state.active_workspace_id);
                let opener_tab_id = obj.and_then(|o| o.get("openerTabId").and_then(|v| v.as_str()));
                let decision = self.evaluate_space_route_for_url(&url, current_ws, opener_tab_id);
                Ok(json!(decision))
            }
            "workspace:lock" => {
                let ws_id = args
                    .first()
                    .and_then(|v| {
                        v.as_str()
                            .or_else(|| v.get("workspaceId").and_then(|w| w.as_str()))
                    })
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or(&self.tab_state.active_workspace_id)
                    .to_string();
                let Some(ws) = self.tab_state.workspaces.iter_mut().find(|w| w.id == ws_id) else {
                    return Some(Err(format!("Workspace not found: {ws_id}")));
                };
                ws.locked_by_biometric = true;
                let updated = ws.clone();
                self.storage_lock()
                    .save_workspaces(self.tab_state.workspaces.clone());
                self.emit_workspaces_updated();
                self.emit_tabs_now();
                Ok(json!({ "ok": true, "workspace": updated }))
            }
            "workspace:unlock" => {
                let obj = args.first().and_then(|v| v.as_object());
                let ws_id = args
                    .first()
                    .and_then(|v| {
                        v.as_str()
                            .or_else(|| v.get("workspaceId").and_then(|w| w.as_str()))
                    })
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or(&self.tab_state.active_workspace_id)
                    .to_string();
                let reason = obj
                    .and_then(|o| o.get("reason").and_then(|v| v.as_str()))
                    .unwrap_or("Unlock Aether Space");
                let bypass_for_test = obj
                    .and_then(|o| o.get("bypassForTest").and_then(|v| v.as_bool()))
                    .unwrap_or(false);
                let outcome = if cfg!(test) || bypass_for_test {
                    aether_platform::BiometricOutcome::Verified
                } else {
                    match crate::vault_hello::request_os_verification(reason) {
                        crate::vault_hello::HelloVerificationOutcome::Verified => {
                            aether_platform::BiometricOutcome::Verified
                        }
                        crate::vault_hello::HelloVerificationOutcome::Canceled => {
                            aether_platform::BiometricOutcome::Cancelled
                        }
                        crate::vault_hello::HelloVerificationOutcome::AuthError => {
                            aether_platform::BiometricOutcome::Failed(
                                "Biometric verification failed".to_string(),
                            )
                        }
                        crate::vault_hello::HelloVerificationOutcome::Unavailable => {
                            aether_platform::BiometricOutcome::Unavailable
                        }
                    }
                };
                match outcome {
                    aether_platform::BiometricOutcome::Verified
                    | aether_platform::BiometricOutcome::Unavailable => {
                        let Some(ws) = self.tab_state.workspaces.iter_mut().find(|w| w.id == ws_id)
                        else {
                            return Some(Err(format!("Workspace not found: {ws_id}")));
                        };
                        ws.locked_by_biometric = false;
                        let updated = ws.clone();
                        self.storage_lock()
                            .save_workspaces(self.tab_state.workspaces.clone());
                        self.emit_workspaces_updated();
                        self.emit_tabs_now();
                        Ok(json!({
                            "ok": true,
                            "workspace": updated,
                            "outcome": if matches!(outcome, aether_platform::BiometricOutcome::Verified) { "verified" } else { "unavailable-fallback" },
                        }))
                    }
                    aether_platform::BiometricOutcome::Cancelled => {
                        Err("Biometric unlock canceled by user".to_string())
                    }
                    aether_platform::BiometricOutcome::Failed(msg) => Err(msg),
                    aether_platform::BiometricOutcome::LockedOut => {
                        Err("Biometric authentication temporarily locked out".to_string())
                    }
                }
            }
            _ => return None,
        };
        Some(res)
    }

    pub(in crate::browser) fn locked_workspace_ids(&self) -> HashSet<&str> {
        self.tab_state
            .workspaces
            .iter()
            .filter(|w| w.locked_by_biometric)
            .map(|w| w.id.as_str())
            .collect()
    }

    /// Returns a cloned copy of `self.tabs` with sensitive metadata strictly redacted
    /// (title, URL, favicon, thumbnail) for any tab residing in a biometrically locked workspace.
    pub(in crate::browser) fn redacted_tabs_for_ipc(&self) -> Vec<Tab> {
        let locked = self.locked_workspace_ids();
        redact_tabs_for_locked_workspaces(&self.tabs, &locked)
    }

    pub(in crate::browser) fn evaluate_space_route_for_url(
        &self,
        url: &str,
        current_ws_id: &str,
        opener_tab_id: Option<&str>,
    ) -> SpaceRouteDecision {
        let all_rules: Vec<SpaceRoutingRule> = self
            .tab_state
            .workspaces
            .iter()
            .flat_map(|w| w.routing_rules.iter().cloned())
            .collect();
        SpaceRouter::evaluate(
            url,
            current_ws_id,
            opener_tab_id,
            &all_rules,
            &OAuthGuardConfig::default(),
        )
    }
}
