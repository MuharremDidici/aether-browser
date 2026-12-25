//! External MCP bridge command dispatch, policy authorization, and async DOM execution.

use super::mcp_classify::{
    cache_ax_snapshot, compute_mcp_target_hash, compute_mcp_target_is_forgetful,
    derive_mcp_click_action_kind, derive_mcp_navigate_action_kind, get_cached_ax_snapshot,
    is_password_ax_binding, parse_mcp_external_policy, resolve_binding_tree_path,
    DeferredMcpAction, DeferredMcpCommand, McpBridgeResponder,
};
use super::ERR_CHECKPOINT_REQUIRED;
use crate::browser::BrowserEngine;
use crate::mcp_bridge::{
    BRIDGE_ERR_INTERNAL as ERR_INTERNAL, BRIDGE_ERR_INVALID_PARAMS as ERR_INVALID_PARAMS,
    BRIDGE_ERR_NOT_FOUND as ERR_NOT_FOUND, BRIDGE_ERR_POLICY_DENIED as ERR_POLICY_DENIED,
};
use aether_core::models::now_millis;
use aether_pilot::{
    is_http_or_https_url, sanitize_hidden_unicode_and_beacons, spotlight_untrusted_web_data,
    ActionKind, AetherCliCommand, AgentActor, CheckpointGrant, ExternalAgentPolicy, PilotPosture,
    SanitizedAxNode, TabPrivacyContext, UnifiedActionPolicy, UnifiedActionRequest,
    UnifiedPolicyDecision, WorkspacePolicyContext,
};
use serde_json::{json, Value};
use std::collections::HashSet;
use tao::window::Window;

const ERR_METHOD_NOT_FOUND: i64 = -32601;

type McpRpcError = (i64, String, Option<Value>);

enum AuthorizeOutcome {
    Allowed,
    Deferred,
}

struct McpAuthorizeInput<'a> {
    ws_id: &'a str,
    cmd: &'a AetherCliCommand,
    grant: Option<&'a CheckpointGrant>,
    scope_tab_id: &'a str,
    action_kind: ActionKind,
    target_hash: [u8; 32],
    origin: &'a str,
    summary: &'a str,
    target_label: Option<String>,
    deferred_mcp: Option<DeferredMcpAction>,
    no_wait_checkpoint: bool,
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
                        .handle_glance_open(&[json!({
                            "url": url,
                            "workspaceId": ws_id,
                        })])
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
                if let Some(ref ws_id) = ws_filter {
                    let ws_blocked = self
                        .tab_state
                        .workspaces
                        .iter()
                        .find(|w| &w.id == ws_id)
                        .is_none_or(|w| {
                            w.is_private
                                || w.strict_isolation
                                || parse_mcp_external_policy(&w.external_agent_policy)
                                    == ExternalAgentPolicy::Blocked
                        });
                    if ws_id == "ws-private" || locked.contains(ws_id.as_str()) || ws_blocked {
                        return Err((
                            ERR_POLICY_DENIED,
                            format!("workspace '{ws_id}' no longer allows external agent actions"),
                            Some(json!({ "decision": "denied" })),
                        ));
                    }
                }
                self.tidy_tabs_with_apply(ws_filter.as_deref(), true)
                    .map_err(|e| (ERR_INTERNAL, e, None))
            }
        }
    }

    fn authorize_mcp_request(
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

    fn require_mcp_tab(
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

    fn mcp_handle_tabs_list(
        &mut self,
        params: &Value,
        locked: &HashSet<String>,
        no_wait: bool,
    ) -> Result<Option<Value>, McpRpcError> {
        let ws_filter = params
            .get("workspace_id")
            .or_else(|| params.get("workspaceId"))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty());
        if let Some(ws_id) = ws_filter {
            self.authorize_mcp_request(McpAuthorizeInput {
                ws_id,
                cmd: &AetherCliCommand::TabsList,
                grant: None,
                scope_tab_id: "",
                action_kind: ActionKind::ReadDom,
                target_hash: [0u8; 32],
                origin: "aether://tabs",
                summary: "List tabs",
                target_label: None,
                deferred_mcp: None,
                no_wait_checkpoint: no_wait,
            })?;
        }
        let tabs: Vec<Value> = self
            .tabs
            .iter()
            .filter(|t| {
                if t.is_private
                    || t.workspace_id == "ws-private"
                    || locked.contains(t.workspace_id.as_str())
                {
                    return false;
                }
                let ws_blocked = self
                    .tab_state
                    .workspaces
                    .iter()
                    .find(|w| w.id == t.workspace_id)
                    .is_none_or(|w| {
                        w.is_private
                            || w.strict_isolation
                            || parse_mcp_external_policy(&w.external_agent_policy)
                                == ExternalAgentPolicy::Blocked
                    });
                !ws_blocked && ws_filter.is_none_or(|ws| t.workspace_id == ws)
            })
            .map(|t| {
                json!({
                    "id": t.id,
                    "workspaceId": t.workspace_id,
                    "url": t.url,
                    "title": t.title,
                    "isPrivate": t.is_private,
                    "groupId": t.group_id,
                })
            })
            .collect();
        Ok(Some(json!(tabs)))
    }

    fn mcp_handle_open_url(
        &mut self,
        params: &Value,
        responder: McpBridgeResponder,
        no_wait: bool,
        window: &Window,
    ) -> Result<Option<Value>, McpRpcError> {
        let raw_url = params.get("url").and_then(|v| v.as_str()).ok_or_else(|| {
            (
                ERR_INVALID_PARAMS,
                "Missing 'url' parameter".to_string(),
                None,
            )
        })?;
        let clean_url = self
            .sanitize_and_validate_url(raw_url.to_string())
            .ok_or_else(|| {
                (
                    ERR_INVALID_PARAMS,
                    "Invalid or blocked URL".to_string(),
                    None,
                )
            })?;
        let little = params
            .get("little")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let requested_ws_id = params
            .get("workspace_id")
            .or_else(|| params.get("workspaceId"))
            .and_then(|v| v.as_str())
            .map(String::from)
            .unwrap_or_else(|| self.tab_state.active_workspace_id.clone());
        let ws_id = match self.evaluate_space_route_for_url(&clean_url, &requested_ws_id, None) {
            aether_core::space_router::SpaceRouteDecision::Route {
                target_workspace_id,
                ..
            } => target_workspace_id,
            _ => requested_ws_id,
        };
        let grant = params
            .get("checkpoint_grant")
            .and_then(|v| serde_json::from_value::<CheckpointGrant>(v.clone()).ok());
        let scope_id = format!("open:{ws_id}");
        let cmd = AetherCliCommand::Navigate {
            tab_id: scope_id.clone(),
            url: clean_url.clone(),
        };
        let deferred = DeferredMcpAction {
            command: DeferredMcpCommand::OpenUrl {
                url: clean_url.clone(),
                ws_id: ws_id.clone(),
                little,
            },
            mcp_responder: responder,
        };
        if matches!(
            self.authorize_mcp_request(McpAuthorizeInput {
                ws_id: &ws_id,
                cmd: &cmd,
                grant: grant.as_ref(),
                scope_tab_id: &scope_id,
                action_kind: ActionKind::NavigateCrossOrigin,
                target_hash: compute_mcp_target_hash(&clean_url),
                origin: &clean_url,
                summary: &format!("Open URL {clean_url}"),
                target_label: None,
                deferred_mcp: Some(deferred),
                no_wait_checkpoint: no_wait,
            })?,
            AuthorizeOutcome::Deferred
        ) {
            return Ok(None);
        }
        if little {
            let glance_res = self
                .handle_glance_open(&[json!({
                    "url": clean_url,
                    "workspaceId": ws_id,
                })])
                .map_err(|e| (ERR_INTERNAL, e, None))?;
            return Ok(Some(glance_res));
        }
        let tab = self.create_tab(
            Some(clean_url),
            Some(ws_id),
            None,
            true,
            false,
            Some(false),
            None,
            window,
        );
        Ok(Some(json!({ "ok": true, "tab": tab })))
    }

    fn mcp_handle_tidy_tabs(
        &mut self,
        params: &Value,
        responder: McpBridgeResponder,
        no_wait: bool,
    ) -> Result<Option<Value>, McpRpcError> {
        let ws_filter = params
            .get("workspace_id")
            .or_else(|| params.get("workspaceId"))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from);
        let apply = params
            .get("apply")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        if apply {
            let ws_scope = ws_filter
                .clone()
                .unwrap_or_else(|| self.tab_state.active_workspace_id.clone());
            let grant = params
                .get("checkpoint_grant")
                .and_then(|v| serde_json::from_value::<CheckpointGrant>(v.clone()).ok());
            let scope_id = format!("tidy:{ws_scope}");
            let cmd = AetherCliCommand::Click {
                tab_id: scope_id.clone(),
                handle: "tidy".to_string(),
                page_url: "https://aether.local/tidy".to_string(),
                action_kind: ActionKind::ClickSafe,
            };
            let deferred = DeferredMcpAction {
                command: DeferredMcpCommand::TidyTabs {
                    ws_filter: ws_filter.clone(),
                },
                mcp_responder: responder,
            };
            if matches!(
                self.authorize_mcp_request(McpAuthorizeInput {
                    ws_id: &ws_scope,
                    cmd: &cmd,
                    grant: grant.as_ref(),
                    scope_tab_id: &scope_id,
                    action_kind: ActionKind::ClickSafe,
                    target_hash: compute_mcp_target_hash(&scope_id),
                    origin: "aether://tabs",
                    summary: "Apply tab tidy grouping",
                    target_label: Some("Tidy Tabs".to_string()),
                    deferred_mcp: Some(deferred),
                    no_wait_checkpoint: no_wait,
                })?,
                AuthorizeOutcome::Deferred
            ) {
                return Ok(None);
            }
        }
        self.tidy_tabs_with_apply(ws_filter.as_deref(), apply)
            .map(Some)
            .map_err(|e| (ERR_INTERNAL, e, None))
    }

    fn mcp_handle_space_route_test(
        &mut self,
        params: &Value,
        locked: &HashSet<String>,
        no_wait: bool,
    ) -> Result<Option<Value>, McpRpcError> {
        let raw_url = params.get("url").and_then(|v| v.as_str()).ok_or_else(|| {
            (
                ERR_INVALID_PARAMS,
                "Missing 'url' parameter".to_string(),
                None,
            )
        })?;
        let ws_id = params
            .get("workspace_id")
            .or_else(|| params.get("workspaceId"))
            .and_then(|v| v.as_str())
            .map(String::from)
            .unwrap_or_else(|| self.tab_state.active_workspace_id.clone());
        let cmd = AetherCliCommand::TabsList;
        self.authorize_mcp_request(McpAuthorizeInput {
            ws_id: &ws_id,
            cmd: &cmd,
            grant: None,
            scope_tab_id: "",
            action_kind: ActionKind::ReadDom,
            target_hash: [0u8; 32],
            origin: "aether://space-router",
            summary: "Test space route",
            target_label: None,
            deferred_mcp: None,
            no_wait_checkpoint: no_wait,
        })?;
        let opener = params
            .get("opener_tab_id")
            .or_else(|| params.get("openerTabId"))
            .and_then(|v| v.as_str());
        let mut rules = Vec::new();
        for ws in &self.tab_state.workspaces {
            let blocked = ws.is_private
                || ws.strict_isolation
                || ws.id == "ws-private"
                || locked.contains(ws.id.as_str())
                || parse_mcp_external_policy(&ws.external_agent_policy)
                    == ExternalAgentPolicy::Blocked;
            if !blocked {
                rules.extend(ws.routing_rules.clone());
            }
        }
        let decision = aether_core::space_router::SpaceRouter::evaluate(
            raw_url,
            &ws_id,
            opener,
            &rules,
            &aether_core::space_router::OAuthGuardConfig::default(),
        );
        serde_json::to_value(decision)
            .map(Some)
            .map_err(|e| (ERR_INTERNAL, e.to_string(), None))
    }

    fn sanitize_ax_nodes_for_mcp(
        nodes: &[SanitizedAxNode],
    ) -> (Vec<SanitizedAxNode>, usize, usize) {
        let mut total_unicode = 0usize;
        let mut total_beacons = 0usize;
        let mut out = Vec::with_capacity(nodes.len());
        for node in nodes {
            let (clean_name, nu, nb) = sanitize_hidden_unicode_and_beacons(&node.name);
            total_unicode += nu;
            total_beacons += nb;
            let clean_value = node.value.as_deref().map(|v| {
                let (cv, vu, vb) = sanitize_hidden_unicode_and_beacons(v);
                total_unicode += vu;
                total_beacons += vb;
                cv
            });
            let (children, cu, cb) = Self::sanitize_ax_nodes_for_mcp(&node.children);
            total_unicode += cu;
            total_beacons += cb;
            out.push(SanitizedAxNode {
                handle: node.handle.clone(),
                role: node.role.clone(),
                name: clean_name,
                value: clean_value,
                bounds: node.bounds,
                children,
            });
        }
        (out, total_unicode, total_beacons)
    }

    fn mcp_handle_read_ax_tree(
        &mut self,
        params: &Value,
        locked: &HashSet<String>,
        responder: McpBridgeResponder,
        no_wait: bool,
    ) -> Result<Option<Value>, McpRpcError> {
        let tab = self.require_mcp_tab(params, locked)?;
        let cmd = AetherCliCommand::AxTree {
            tab_id: tab.id.clone(),
        };
        self.authorize_mcp_request(McpAuthorizeInput {
            ws_id: &tab.workspace_id,
            cmd: &cmd,
            grant: None,
            scope_tab_id: &tab.id,
            action_kind: ActionKind::ReadDom,
            target_hash: [0u8; 32],
            origin: &tab.url,
            summary: "Read sanitized AX tree",
            target_label: None,
            deferred_mcp: None,
            no_wait_checkpoint: no_wait,
        })?;
        let Some(wv) = self.tab_state.tab_webviews.get(&tab.id) else {
            return Err((
                ERR_NOT_FOUND,
                format!("tab '{}' has no active WebView", tab.id),
                None,
            ));
        };
        let tid = tab.id.clone();
        let tab_url = tab.url.clone();
        let nonce_key = crate::webview2_hooks::cdp::ax_tree::rotate_tab_ax_nonce(&tid);
        crate::webview2_hooks::cdp::ax_tree::extract_ax_tree_async_with_key(
            wv,
            500,
            &nonce_key,
            move |res| match res {
                Ok(tree) => {
                    if is_http_or_https_url(&tab_url) {
                        let taint_url = tab_url.clone();
                        BrowserEngine::ai_with_session_firewall(|fw| {
                            let _ = fw.taint_tracker.mark_tainted(&taint_url);
                        });
                    }
                    let (sanitized_nodes, extra_unicode, extra_beacons) =
                        Self::sanitize_ax_nodes_for_mcp(&tree.nodes);
                    let raw_outline = tree.render_outline();
                    let spotlight = spotlight_untrusted_web_data(&raw_outline);
                    let sanitized_handles: serde_json::Map<String, Value> = tree
                        .handle_table
                        .iter()
                        .map(|(h, b)| {
                            let (clean_name, _, _) = sanitize_hidden_unicode_and_beacons(&b.name);
                            (
                                h.clone(),
                                json!({
                                    "handle": b.handle,
                                    "role": b.role,
                                    "name": clean_name,
                                    "inputType": b.input_type,
                                    "href": b.href,
                                    "formAction": b.form_action,
                                }),
                            )
                        })
                        .collect();
                    let val = json!({
                        "nodes": sanitized_nodes,
                        "handleTable": sanitized_handles,
                        "strippedCount": tree.stripped_count,
                        "spotlight": {
                            "nonce": spotlight.nonce,
                            "wrappedOutline": spotlight.wrapped_payload,
                            "strippedUnicodeChars": spotlight.stripped_unicode_chars + extra_unicode,
                            "strippedBeacons": spotlight.stripped_beacons + extra_beacons,
                            "neutralizedBreakoutTags": spotlight.neutralized_breakout_tags,
                        }
                    });
                    cache_ax_snapshot(&tid, tree);
                    let _ = responder.send(Ok(val));
                }
                Err(e) => {
                    let _ = responder.send(Err((ERR_INTERNAL, e, None)));
                }
            },
        );
        Ok(None)
    }

    fn mcp_handle_screenshot(
        &mut self,
        params: &Value,
        locked: &HashSet<String>,
        responder: McpBridgeResponder,
        no_wait: bool,
    ) -> Result<Option<Value>, McpRpcError> {
        let tab = self.require_mcp_tab(params, locked)?;
        let cmd = AetherCliCommand::Screenshot {
            tab_id: tab.id.clone(),
        };
        self.authorize_mcp_request(McpAuthorizeInput {
            ws_id: &tab.workspace_id,
            cmd: &cmd,
            grant: None,
            scope_tab_id: &tab.id,
            action_kind: ActionKind::ReadDom,
            target_hash: [0u8; 32],
            origin: &tab.url,
            summary: "Capture tab screenshot",
            target_label: None,
            deferred_mcp: None,
            no_wait_checkpoint: no_wait,
        })?;
        let Some(wv) = self.tab_state.tab_webviews.get(&tab.id) else {
            return Err((
                ERR_NOT_FOUND,
                format!("tab '{}' has no active WebView", tab.id),
                None,
            ));
        };
        let tid = tab.id.clone();
        let tab_url = tab.url.clone();
        crate::webview2_hooks::cdp::capture_fullpage_screenshot_raw_cdp(wv, move |raw_opt| {
            let Some(raw) = raw_opt else {
                let _ = responder.send(Err((
                    ERR_INTERNAL,
                    "CDP Page.captureScreenshot returned no payload".to_string(),
                    None,
                )));
                return;
            };
            let parsed: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
            let b64 = parsed
                .get("data")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            if b64.is_empty() {
                let _ = responder.send(Err((
                    ERR_INTERNAL,
                    "CDP Page.captureScreenshot returned empty image data".to_string(),
                    None,
                )));
                return;
            }
            if is_http_or_https_url(&tab_url) {
                let taint_url = tab_url.clone();
                BrowserEngine::ai_with_session_firewall(|fw| {
                    let _ = fw.taint_tracker.mark_tainted(&taint_url);
                });
            }
            let _ = responder.send(Ok(json!({
                "ok": true,
                "tabId": tid,
                "format": "png",
                "dataUrl": format!("data:image/png;base64,{b64}"),
                "base64": b64,
            })));
        });
        Ok(None)
    }

    fn mcp_handle_navigate(
        &mut self,
        params: &Value,
        locked: &HashSet<String>,
        responder: McpBridgeResponder,
        no_wait: bool,
        window: &Window,
    ) -> Result<Option<Value>, McpRpcError> {
        let tab = self.require_mcp_tab(params, locked)?;
        let raw_url = params.get("url").and_then(|v| v.as_str()).ok_or_else(|| {
            (
                ERR_INVALID_PARAMS,
                "Missing 'url' parameter".to_string(),
                None,
            )
        })?;
        let clean_url = self
            .sanitize_and_validate_url(raw_url.to_string())
            .ok_or_else(|| {
                (
                    ERR_INVALID_PARAMS,
                    "Invalid or blocked URL".to_string(),
                    None,
                )
            })?;
        let action_kind = derive_mcp_navigate_action_kind(&tab.url, &clean_url);
        let grant = params
            .get("checkpoint_grant")
            .and_then(|v| serde_json::from_value::<CheckpointGrant>(v.clone()).ok());
        let cmd = AetherCliCommand::Navigate {
            tab_id: tab.id.clone(),
            url: clean_url.clone(),
        };
        let deferred = DeferredMcpAction {
            command: DeferredMcpCommand::Navigate {
                tab_id: tab.id.clone(),
                url: clean_url.clone(),
            },
            mcp_responder: responder,
        };
        if matches!(
            self.authorize_mcp_request(McpAuthorizeInput {
                ws_id: &tab.workspace_id,
                cmd: &cmd,
                grant: grant.as_ref(),
                scope_tab_id: &tab.id,
                action_kind,
                target_hash: compute_mcp_target_hash(&clean_url),
                origin: &clean_url,
                summary: &format!("Navigate tab to {clean_url}"),
                target_label: None,
                deferred_mcp: Some(deferred),
                no_wait_checkpoint: no_wait,
            })?,
            AuthorizeOutcome::Deferred
        ) {
            return Ok(None);
        }
        self.navigate(&tab.id, &clean_url, window);
        Ok(Some(
            json!({ "ok": true, "tabId": tab.id, "url": clean_url }),
        ))
    }

    fn mcp_handle_click_or_type(
        &mut self,
        is_click: bool,
        params: &Value,
        locked: &HashSet<String>,
        responder: McpBridgeResponder,
        no_wait: bool,
    ) -> Result<Option<Value>, McpRpcError> {
        let tab = self.require_mcp_tab(params, locked)?;
        let handle = params
            .get("handle")
            .and_then(|v| v.as_str())
            .map(String::from)
            .ok_or_else(|| {
                (
                    ERR_INVALID_PARAMS,
                    "Missing 'handle' parameter".to_string(),
                    None,
                )
            })?;
        let text = if is_click {
            String::new()
        } else {
            params
                .get("text")
                .and_then(|v| v.as_str())
                .map(String::from)
                .ok_or_else(|| {
                    (
                        ERR_INVALID_PARAMS,
                        "Missing 'text' parameter".to_string(),
                        None,
                    )
                })?
        };
        let Some(tree) = get_cached_ax_snapshot(&tab.id) else {
            return Err((
                ERR_NOT_FOUND,
                format!(
                    "Unknown AX handle '{handle}' for tab '{}'; call aether_read_ax_tree first",
                    tab.id
                ),
                None,
            ));
        };
        let Some(binding) = tree.resolve(&handle).cloned() else {
            return Err((
                ERR_NOT_FOUND,
                format!(
                    "Unknown AX handle '{handle}' for tab '{}'; call aether_read_ax_tree first",
                    tab.id
                ),
                None,
            ));
        };
        if !is_click && is_password_ax_binding(&binding) {
            return Err((
                ERR_POLICY_DENIED,
                "Typing into password fields is hard-blocked".to_string(),
                Some(json!({ "decision": "denied" })),
            ));
        }
        let tree_path = resolve_binding_tree_path(&tree, &handle, &binding);
        // Resolve the real outbound target URL from href/form_action (fail closed for non-HTTP(S)
        // targets when tainted) instead of blindly comparing tab.url against itself (SEC-09).
        let target_url = if is_click {
            binding
                .href
                .clone()
                .or_else(|| binding.form_action.clone())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| tab.url.clone())
        } else {
            binding
                .form_action
                .clone()
                .or_else(|| binding.href.clone())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| tab.url.clone())
        };
        let action_kind = if is_click {
            derive_mcp_click_action_kind(&binding)
        } else {
            ActionKind::FormInput
        };
        let grant = params
            .get("checkpoint_grant")
            .and_then(|v| serde_json::from_value::<CheckpointGrant>(v.clone()).ok());
        let cmd = if is_click {
            AetherCliCommand::Click {
                tab_id: tab.id.clone(),
                handle: handle.clone(),
                page_url: target_url.clone(),
                action_kind,
            }
        } else {
            AetherCliCommand::Type {
                tab_id: tab.id.clone(),
                handle: handle.clone(),
                text: text.clone(),
                page_url: target_url.clone(),
            }
        };
        let deferred = DeferredMcpAction {
            command: if is_click {
                DeferredMcpCommand::Click {
                    tab_id: tab.id.clone(),
                    handle: handle.clone(),
                    dom_hash: binding.dom_node_hash,
                    tree_path: tree_path.clone(),
                }
            } else {
                DeferredMcpCommand::Type {
                    tab_id: tab.id.clone(),
                    handle: handle.clone(),
                    text: text.clone(),
                    dom_hash: binding.dom_node_hash,
                    tree_path: tree_path.clone(),
                }
            },
            mcp_responder: responder.clone(),
        };
        if matches!(
            self.authorize_mcp_request(McpAuthorizeInput {
                ws_id: &tab.workspace_id,
                cmd: &cmd,
                grant: grant.as_ref(),
                scope_tab_id: &tab.id,
                action_kind,
                target_hash: binding.dom_node_hash,
                origin: &tab.url,
                summary: &format!(
                    "{} [{handle}] {}",
                    if is_click { "Click" } else { "Type into" },
                    binding.name
                ),
                target_label: Some(binding.name.clone()),
                deferred_mcp: Some(deferred),
                no_wait_checkpoint: no_wait,
            })?,
            AuthorizeOutcome::Deferred
        ) {
            return Ok(None);
        }
        self.execute_mcp_ax_action_async(
            &tab.id,
            &handle,
            binding.dom_node_hash,
            if is_click { None } else { Some(text.as_str()) },
            Some(&tree_path),
            responder,
        );
        Ok(None)
    }
}
