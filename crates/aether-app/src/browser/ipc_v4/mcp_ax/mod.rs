//! External MCP bridge command dispatch, policy authorization, and async DOM execution.

mod handlers;

use super::mcp_classify::{
    compute_mcp_target_is_forgetful, parse_mcp_external_policy, DeferredMcpAction,
    DeferredMcpCommand, McpBridgeResponder,
};
use super::ERR_CHECKPOINT_REQUIRED;
use crate::browser::BrowserEngine;
use crate::mcp_bridge::{
    BRIDGE_ERR_INTERNAL as ERR_INTERNAL, BRIDGE_ERR_INVALID_PARAMS as ERR_INVALID_PARAMS,
    BRIDGE_ERR_NOT_FOUND as ERR_NOT_FOUND, BRIDGE_ERR_POLICY_DENIED as ERR_POLICY_DENIED,
};
use aether_core::models::now_millis;
use aether_pilot::{
    ActionKind, AetherCliCommand, AgentActor, CheckpointGrant, ExternalAgentPolicy, PilotPosture,
    TabPrivacyContext, UnifiedActionPolicy, UnifiedActionRequest, UnifiedPolicyDecision,
    WorkspacePolicyContext,
};
use serde_json::{json, Value};
use std::collections::HashSet;
use tao::window::Window;

pub(super) const ERR_METHOD_NOT_FOUND: i64 = -32601;

pub(super) type McpRpcError = (i64, String, Option<Value>);

pub(super) enum AuthorizeOutcome {
    Allowed,
    Deferred,
}

pub(super) struct McpAuthorizeInput<'a> {
    pub(super) ws_id: &'a str,
    pub(super) cmd: &'a AetherCliCommand,
    pub(super) grant: Option<&'a CheckpointGrant>,
    pub(super) scope_tab_id: &'a str,
    pub(super) action_kind: ActionKind,
    pub(super) target_hash: [u8; 32],
    pub(super) origin: &'a str,
    pub(super) summary: &'a str,
    pub(super) target_label: Option<String>,
    pub(super) deferred_mcp: Option<DeferredMcpAction>,
    pub(super) no_wait_checkpoint: bool,
}

impl BrowserEngine {
    pub(super) fn execute_deferred_mcp_action(
        &mut self,
        command: DeferredMcpCommand,
        window: &Window,
    ) -> Result<Value, McpRpcError> {
        if self.pilot_posture() != PilotPosture::Pilot {
            return Err((
                ERR_POLICY_DENIED,
                "Deferred MCP action requires Pilot posture".to_string(),
                Some(json!({ "decision": "denied" })),
            ));
        }
        let locked: HashSet<String> = self
            .locked_workspace_ids()
            .into_iter()
            .map(String::from)
            .collect();
        let forgetful_domains = self
            .storage_lock()
            .settings_ref()
            .shield
            .forgetful_domains
            .clone();
        match command {
            DeferredMcpCommand::OpenUrl { url, ws_id, little } => {
                if ws_id == "ws-private" || locked.contains(ws_id.as_str()) {
                    return Err((
                        ERR_POLICY_DENIED,
                        format!("external agents are hard-blocked in '{ws_id}'"),
                        Some(json!({ "decision": "denied" })),
                    ));
                }
                let ws_blocked = self
                    .tab_state
                    .workspaces
                    .iter()
                    .find(|w| w.id == ws_id)
                    .is_none_or(|w| {
                        w.is_private
                            || w.strict_isolation
                            || parse_mcp_external_policy(&w.external_agent_policy)
                                == ExternalAgentPolicy::Blocked
                    });
                if ws_blocked
                    || compute_mcp_target_is_forgetful(&url, Some(&url), None, &forgetful_domains)
                {
                    return Err((
                        ERR_POLICY_DENIED,
                        format!("workspace '{ws_id}' or target URL no longer allows external agent actions"),
                        Some(json!({ "decision": "denied" })),
                    ));
                }
                if little {
                    let glance_res = self
                        .handle_glance_open(
                            &[json!({
                                "url": url,
                                "workspaceId": ws_id,
                            })],
                            window,
                        )
                        .map_err(|e| (ERR_INTERNAL, e, None))?;
                    return Ok(glance_res);
                }
                let tab = self.create_tab(
                    Some(url),
                    Some(ws_id),
                    None,
                    true,
                    false,
                    Some(false),
                    None,
                    window,
                );
                Ok(json!({ "ok": true, "tab": tab }))
            }
            DeferredMcpCommand::Navigate { tab_id, url } => {
                let Some(tab) = self.tabs.iter().find(|t| t.id == tab_id).cloned() else {
                    return Err((ERR_NOT_FOUND, format!("tab '{tab_id}' not found"), None));
                };
                let ws_blocked = self
                    .tab_state
                    .workspaces
                    .iter()
                    .find(|w| w.id == tab.workspace_id)
                    .is_none_or(|w| {
                        w.is_private
                            || w.strict_isolation
                            || parse_mcp_external_policy(&w.external_agent_policy)
                                == ExternalAgentPolicy::Blocked
                    });
                if tab.is_private
                    || tab.workspace_id == "ws-private"
                    || locked.contains(tab.workspace_id.as_str())
                    || ws_blocked
                    || compute_mcp_target_is_forgetful(
                        &url,
                        Some(&url),
                        Some(&tab.url),
                        &forgetful_domains,
                    )
                {
                    return Err((
                        ERR_POLICY_DENIED,
                        "external agents are hard-blocked on private, forgetful, strict, locked, or blocked tabs"
                            .to_string(),
                        Some(json!({ "decision": "denied" })),
                    ));
                }
                self.navigate(&tab.id, &url, window);
                Ok(json!({ "ok": true, "tabId": tab.id, "url": url }))
            }
            DeferredMcpCommand::Click { .. } | DeferredMcpCommand::Type { .. } => Err((
                ERR_INTERNAL,
                "Click/Type deferred commands must execute asynchronously".to_string(),
                None,
            )),
            DeferredMcpCommand::TidyTabs { ws_filter } => {
                let target_ws: Vec<String> = if let Some(ref ws_id) = ws_filter {
                    vec![ws_id.clone()]
                } else {
                    self.tabs
                        .iter()
                        .filter(|t| {
                            !t.is_private
                                && t.workspace_id != "ws-private"
                                && !locked.contains(t.workspace_id.as_str())
                                && !crate::browser::forgetful::is_url_forgetful(
                                    &t.url,
                                    &forgetful_domains,
                                )
                        })
                        .map(|t| t.workspace_id.clone())
                        .collect()
                };
                for ws_id in target_ws {
                    let ws_forbidden = self
                        .tab_state
                        .workspaces
                        .iter()
                        .find(|w| w.id == ws_id)
                        .is_none_or(|w| {
                            w.is_private
                                || w.strict_isolation
                                || matches!(
                                    parse_mcp_external_policy(&w.external_agent_policy),
                                    ExternalAgentPolicy::Blocked | ExternalAgentPolicy::ReadOnly
                                )
                        });
                    if ws_id == "ws-private" || locked.contains(ws_id.as_str()) || ws_forbidden {
                        return Err((
                            ERR_POLICY_DENIED,
                            format!("workspace '{ws_id}' no longer allows mutating tidy_tabs"),
                            Some(json!({ "decision": "denied" })),
                        ));
                    }
                }
                self.tidy_tabs_with_apply(ws_filter.as_deref(), true)
                    .map_err(|e| (ERR_INTERNAL, e, None))
            }
        }
    }

    pub(super) fn authorize_mcp_request(
        &mut self,
        input: McpAuthorizeInput<'_>,
    ) -> Result<AuthorizeOutcome, McpRpcError> {
        if input.ws_id == "ws-private" {
            return Err((
                ERR_POLICY_DENIED,
                "external agents are hard-blocked in 'ws-private'".to_string(),
                Some(json!({ "decision": "denied" })),
            ));
        }
        let Some(ws) = self
            .tab_state
            .workspaces
            .iter()
            .find(|w| w.id == input.ws_id)
        else {
            return Err((
                ERR_NOT_FOUND,
                format!("workspace '{}' not found", input.ws_id),
                None,
            ));
        };
        let ctx = WorkspacePolicyContext {
            is_private: ws.is_private || ws.id.eq_ignore_ascii_case("ws-private"),
            strict_isolation: ws.strict_isolation,
            configured_policy: parse_mcp_external_policy(&ws.external_agent_policy),
        };
        let (tool_name, target_url) = match input.cmd {
            AetherCliCommand::TabsList => ("list_tabs", None),
            AetherCliCommand::AxTree { .. } => ("read_ax_tree", None),
            AetherCliCommand::Screenshot { .. } => ("screenshot", None),
            AetherCliCommand::Console { .. } => ("console", None),
            AetherCliCommand::Network { .. } => ("network", None),
            AetherCliCommand::Navigate { url, .. } => ("navigate", Some(url.clone())),
            AetherCliCommand::Click { page_url, .. } => {
                if input.origin.starts_with("aether://") {
                    ("click", None)
                } else {
                    ("click", Some(page_url.clone()))
                }
            }
            AetherCliCommand::Type { page_url, .. } => ("type_text", Some(page_url.clone())),
        };
        let tab_url = self
            .tabs
            .iter()
            .find(|t| t.id == input.scope_tab_id)
            .map(|t| t.url.clone());
        let is_forgetful = {
            let storage = self.storage_lock();
            compute_mcp_target_is_forgetful(
                input.origin,
                target_url.as_deref(),
                tab_url.as_deref(),
                &storage.settings_ref().shield.forgetful_domains,
            )
        };
        let policy_req = UnifiedActionRequest {
            actor: AgentActor::ExternalMcp {
                client_name: "aether-mcp".to_string(),
            },
            posture: self.pilot_posture(),
            workspace: ctx,
            tab_privacy: TabPrivacyContext {
                is_private: ctx.is_private,
                is_forgetful,
                strict_isolation: ctx.strict_isolation,
            },
            action_kind: input.action_kind,
            tool_name: tool_name.to_string(),
            target_url,
            headless: false,
        };
        let decision = BrowserEngine::ai_with_session_firewall(|fw| {
            UnifiedActionPolicy::evaluate(&policy_req, &fw.taint_tracker)
        });
        match decision {
            UnifiedPolicyDecision::Allowed => Ok(AuthorizeOutcome::Allowed),
            UnifiedPolicyDecision::Denied { reason } => Err((
                ERR_POLICY_DENIED,
                reason,
                Some(json!({ "decision": "denied" })),
            )),
            UnifiedPolicyDecision::RequiresCheckpoint { tier, reason }
            | UnifiedPolicyDecision::PauseForCheckpoint { tier, reason } => {
                let effective_action_kind =
                    super::super::pilot_runner::escalate_action_kind_for_tier(
                        input.action_kind,
                        tier,
                    );
                if let Some(g) = input.grant {
                    let now_secs = now_millis() / 1000;
                    self.pilot_lock()
                        .runtime_mut()
                        .ok_or_else(|| {
                            (
                                ERR_POLICY_DENIED,
                                "Aether Pilot is dormant".to_string(),
                                None,
                            )
                        })?
                        .checkpoint_authority
                        .verify_and_consume_for_origin(
                            g,
                            input.scope_tab_id,
                            input.origin,
                            effective_action_kind,
                            &input.target_hash,
                            now_secs,
                        )
                        .map_err(|e| {
                            (
                                ERR_POLICY_DENIED,
                                e.to_string(),
                                Some(json!({ "decision": "checkpoint_invalid" })),
                            )
                        })?;
                    return Ok(AuthorizeOutcome::Allowed);
                }
                if !input.no_wait_checkpoint {
                    if let Some(deferred) = input.deferred_mcp {
                        self.request_pilot_checkpoint(
                            input.scope_tab_id,
                            input.origin,
                            effective_action_kind,
                            input.target_hash,
                            input.summary,
                            input.target_label,
                            60,
                            None,
                            Some(deferred),
                        )
                        .map_err(|err_msg| {
                            (
                                ERR_POLICY_DENIED,
                                err_msg,
                                Some(json!({ "decision": "denied" })),
                            )
                        })?;
                        return Ok(AuthorizeOutcome::Deferred);
                    }
                }
                let challenge = self
                    .request_pilot_checkpoint(
                        input.scope_tab_id,
                        input.origin,
                        effective_action_kind,
                        input.target_hash,
                        input.summary,
                        input.target_label,
                        60,
                        None,
                        None,
                    )
                    .ok();
                Err((
                    ERR_CHECKPOINT_REQUIRED,
                    reason,
                    Some(json!({
                        "decision": "requires_checkpoint",
                        "tier": tier,
                        "challenge": challenge,
                    })),
                ))
            }
        }
    }

    pub(super) fn require_mcp_tab(
        &self,
        params: &Value,
        locked: &HashSet<String>,
    ) -> Result<aether_core::models::Tab, McpRpcError> {
        let tab_id = params
            .get("tab_id")
            .or_else(|| params.get("tabId"))
            .and_then(|v| v.as_str())
            .ok_or_else(|| {
                (
                    ERR_INVALID_PARAMS,
                    "Missing 'tab_id' parameter".to_string(),
                    None,
                )
            })?;
        let tab = self
            .tabs
            .iter()
            .find(|t| t.id == tab_id)
            .cloned()
            .ok_or_else(|| (ERR_NOT_FOUND, format!("tab '{tab_id}' not found"), None))?;
        if tab.is_private || locked.contains(tab.workspace_id.as_str()) {
            return Err((
                ERR_POLICY_DENIED,
                "external agents are hard-blocked on private or locked tabs".to_string(),
                Some(json!({ "decision": "denied" })),
            ));
        }
        Ok(tab)
    }

    /// Handles a live authenticated MCP bridge command dispatched from `mcp_bridge::McpBridgeHandle`
    /// via `UserEvent::McpBridgeRequest`.
    #[allow(clippy::type_complexity)]
    pub fn handle_mcp_bridge_command(
        &mut self,
        method: &str,
        params: &Value,
        responder: McpBridgeResponder,
        window: &Window,
    ) {
        if self.pilot_is_dormant() || self.pilot_posture() != PilotPosture::Pilot {
            let _ = responder.send(Err((
                ERR_POLICY_DENIED,
                "External MCP bridge requires Pilot posture".to_string(),
                Some(json!({ "decision": "denied" })),
            )));
            return;
        }
        let no_wait = params.get("no_wait_checkpoint").and_then(|v| v.as_bool()) == Some(true);
        let locked: HashSet<String> = self
            .locked_workspace_ids()
            .into_iter()
            .map(String::from)
            .collect();

        let sync_res: Result<Option<Value>, McpRpcError> = match method {
            "tabs_list" => self.mcp_handle_tabs_list(params, &locked, no_wait),
            "open_url" => self.mcp_handle_open_url(params, responder.clone(), no_wait, window),
            "tidy_tabs" => self.mcp_handle_tidy_tabs(params, responder.clone(), no_wait),
            "space_route_test" => self.mcp_handle_space_route_test(params, &locked, no_wait),
            "read_ax_tree" => {
                self.mcp_handle_read_ax_tree(params, &locked, responder.clone(), no_wait)
            }
            "screenshot" => self.mcp_handle_screenshot(params, &locked, responder.clone(), no_wait),
            "navigate" => {
                self.mcp_handle_navigate(params, &locked, responder.clone(), no_wait, window)
            }
            "click" | "type" => self.mcp_handle_click_or_type(
                method == "click",
                params,
                &locked,
                responder.clone(),
                no_wait,
            ),
            other => Err((
                ERR_METHOD_NOT_FOUND,
                format!("Unknown MCP bridge method: {other}"),
                None,
            )),
        };

        match sync_res {
            Ok(Some(val)) => {
                let _ = responder.send(Ok(val));
            }
            Ok(None) => {}
            Err(err) => {
                let _ = responder.send(Err(err));
            }
        }
    }
}
