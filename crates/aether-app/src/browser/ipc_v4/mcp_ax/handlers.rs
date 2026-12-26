//! Individual MCP bridge RPC handlers (`tabs_list`, `open_url`, `tidy_tabs`, AX, screenshot, actions).

use super::super::mcp_classify::{
    cache_ax_snapshot, compute_mcp_target_hash, derive_mcp_click_action_kind,
    derive_mcp_navigate_action_kind, get_cached_ax_snapshot, is_password_ax_binding,
    parse_mcp_external_policy, resolve_binding_tree_path, DeferredMcpAction, DeferredMcpCommand,
    McpBridgeResponder,
};
use super::{AuthorizeOutcome, McpAuthorizeInput, McpRpcError};
use crate::browser::BrowserEngine;
use crate::mcp_bridge::{
    BRIDGE_ERR_INTERNAL as ERR_INTERNAL, BRIDGE_ERR_INVALID_PARAMS as ERR_INVALID_PARAMS,
    BRIDGE_ERR_NOT_FOUND as ERR_NOT_FOUND, BRIDGE_ERR_POLICY_DENIED as ERR_POLICY_DENIED,
};
use aether_pilot::{
    classify_action, is_file_url, is_http_or_https_url, monotonic_action_kind,
    parse_action_kind_hint, sanitize_hidden_unicode_and_beacons, spotlight_untrusted_web_data,
    ActionKind, AetherCliCommand, CheckpointGrant, ExternalAgentPolicy, RiskTier, SanitizedAxNode,
};
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashSet};
use tao::window::Window;

fn parse_optional_action_kind_param(params: &Value) -> Result<Option<ActionKind>, McpRpcError> {
    let Some(raw_val) = params
        .get("action_kind")
        .or_else(|| params.get("actionKind"))
    else {
        return Ok(None);
    };
    if raw_val.is_null() {
        return Ok(None);
    }
    let Some(raw_str) = raw_val.as_str() else {
        return Err((
            ERR_INVALID_PARAMS,
            "Invalid 'action_kind' parameter; expected string".to_string(),
            None,
        ));
    };
    let trimmed = raw_str.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    parse_action_kind_hint(trimmed).map(Some).ok_or_else(|| {
        (
            ERR_INVALID_PARAMS,
            format!("Unknown 'action_kind' value: '{trimmed}'"),
            None,
        )
    })
}

fn is_internal_mcp_url(url: &str) -> bool {
    let trimmed = url.trim().to_ascii_lowercase();
    trimmed.is_empty()
        || trimmed.starts_with("aether://")
        || trimmed.starts_with("about:")
        || trimmed.starts_with("chrome:")
        || trimmed.starts_with("edge:")
}

impl BrowserEngine {
    pub(super) fn mcp_handle_tabs_list(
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
        let forgetful_domains = self
            .storage_lock()
            .settings_ref()
            .shield
            .forgetful_domains
            .clone();
        let tabs: Vec<Value> = self
            .tabs
            .iter()
            .filter(|t| {
                if t.is_private
                    || t.workspace_id == "ws-private"
                    || locked.contains(t.workspace_id.as_str())
                    || crate::browser::forgetful::is_url_forgetful(&t.url, &forgetful_domains)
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

    pub(super) fn mcp_handle_open_url(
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
        let explicit_ws_id = params
            .get("workspace_id")
            .or_else(|| params.get("workspaceId"))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from);
        let ws_id = if let Some(explicit) = explicit_ws_id {
            explicit
        } else {
            let active_ws = self.tab_state.active_workspace_id.clone();
            match self.evaluate_space_route_for_url(&clean_url, &active_ws, None) {
                aether_core::space_router::SpaceRouteDecision::Route {
                    target_workspace_id,
                    ..
                } => target_workspace_id,
                _ => active_ws,
            }
        };
        let action_kind_hint = parse_optional_action_kind_param(params)?;
        let effective_action =
            monotonic_action_kind(ActionKind::NavigateCrossOrigin, action_kind_hint);
        let grant = params
            .get("checkpoint_grant")
            .and_then(|v| serde_json::from_value::<CheckpointGrant>(v.clone()).ok());
        let scope_id = format!("open:{ws_id}");
        let cmd = match classify_action(effective_action) {
            RiskTier::Tier3HardStop => AetherCliCommand::Click {
                tab_id: scope_id.clone(),
                handle: "open".to_string(),
                page_url: clean_url.clone(),
                action_kind: effective_action,
            },
            _ => AetherCliCommand::Navigate {
                tab_id: scope_id.clone(),
                url: clean_url.clone(),
            },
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
                action_kind: effective_action,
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
                .handle_glance_open(
                    &[json!({
                        "url": clean_url,
                        "workspaceId": ws_id,
                    })],
                    window,
                )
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

    pub(super) fn mcp_handle_tidy_tabs(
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
            let action_kind_hint = parse_optional_action_kind_param(params)?;
            let effective_action =
                monotonic_action_kind(ActionKind::DeleteResource, action_kind_hint);
            let mut target_workspaces = BTreeSet::new();
            if let Some(ref ws_id) = ws_filter {
                target_workspaces.insert(ws_id.clone());
            } else {
                for tab in &self.tabs {
                    if tab.is_private
                        || tab.workspace_id == "ws-private"
                        || locked.contains(tab.workspace_id.as_str())
                        || crate::browser::forgetful::is_url_forgetful(&tab.url, &forgetful_domains)
                    {
                        continue;
                    }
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
                    if !ws_blocked {
                        target_workspaces.insert(tab.workspace_id.clone());
                    }
                }
                if target_workspaces.is_empty() {
                    target_workspaces.insert(self.tab_state.active_workspace_id.clone());
                }
            }

            // Pre-check EVERY distinct affected workspace before issuing/consuming a grant
            // or mutating any tab groups (matching offline aether-cli parity).
            for ws_scope in &target_workspaces {
                if ws_scope == "ws-private" || locked.contains(ws_scope.as_str()) {
                    return Err((
                        ERR_POLICY_DENIED,
                        format!("external agents are hard-blocked in '{ws_scope}'"),
                        Some(json!({ "decision": "denied" })),
                    ));
                }
                let Some(ws) = self.tab_state.workspaces.iter().find(|w| &w.id == ws_scope) else {
                    return Err((
                        ERR_NOT_FOUND,
                        format!("workspace '{ws_scope}' not found"),
                        None,
                    ));
                };
                let policy = parse_mcp_external_policy(&ws.external_agent_policy);
                if ws.is_private
                    || ws.strict_isolation
                    || matches!(
                        policy,
                        ExternalAgentPolicy::Blocked | ExternalAgentPolicy::ReadOnly
                    )
                {
                    return Err((
                        ERR_POLICY_DENIED,
                        format!(
                            "workspace '{ws_scope}' policy {policy:?} forbids mutating tidy_tabs(apply=true)"
                        ),
                        Some(json!({ "decision": "denied" })),
                    ));
                }
            }

            let scope_id = match ws_filter.as_deref() {
                Some(ws_id) => format!("tidy:{ws_id}"),
                None => "tidy:all".to_string(),
            };
            let auth_ws = ws_filter
                .clone()
                .or_else(|| target_workspaces.iter().next().cloned())
                .unwrap_or_else(|| self.tab_state.active_workspace_id.clone());
            let grant = params
                .get("checkpoint_grant")
                .and_then(|v| serde_json::from_value::<CheckpointGrant>(v.clone()).ok());
            let cmd = AetherCliCommand::Click {
                tab_id: scope_id.clone(),
                handle: "tidy".to_string(),
                page_url: "https://aether.local/tidy".to_string(),
                action_kind: effective_action,
            };
            let deferred = DeferredMcpAction {
                command: DeferredMcpCommand::TidyTabs {
                    ws_filter: ws_filter.clone(),
                },
                mcp_responder: responder,
            };
            if matches!(
                self.authorize_mcp_request(McpAuthorizeInput {
                    ws_id: &auth_ws,
                    cmd: &cmd,
                    grant: grant.as_ref(),
                    scope_tab_id: &scope_id,
                    action_kind: effective_action,
                    target_hash: compute_mcp_target_hash(&scope_id),
                    origin: "https://aether.local/tidy",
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

    pub(super) fn mcp_handle_space_route_test(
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

    pub(super) fn mcp_handle_read_ax_tree(
        &mut self,
        params: &Value,
        locked: &HashSet<String>,
        responder: McpBridgeResponder,
        no_wait: bool,
    ) -> Result<Option<Value>, McpRpcError> {
        let tab = self.require_mcp_tab(params, locked)?;
        if is_internal_mcp_url(&tab.url) {
            return Err((
                ERR_POLICY_DENIED,
                "Reading AX tree of internal browser pages is blocked".to_string(),
                Some(json!({ "decision": "denied" })),
            ));
        }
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
                    if is_http_or_https_url(&tab_url) || is_file_url(&tab_url) {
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
                            let safe_href = b.href.as_deref().and_then(|u| {
                                let (clean, _, _) = sanitize_hidden_unicode_and_beacons(u);
                                aether_core::net::is_http_or_https_url(&clean).then_some(clean)
                            });
                            let safe_form_action = b.form_action.as_deref().and_then(|u| {
                                let (clean, _, _) = sanitize_hidden_unicode_and_beacons(u);
                                aether_core::net::is_http_or_https_url(&clean).then_some(clean)
                            });
                            (
                                h.clone(),
                                json!({
                                    "handle": b.handle,
                                    "role": b.role,
                                    "name": clean_name,
                                    "inputType": b.input_type,
                                    "href": safe_href,
                                    "formAction": safe_form_action,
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

    pub(super) fn mcp_handle_screenshot(
        &mut self,
        params: &Value,
        locked: &HashSet<String>,
        responder: McpBridgeResponder,
        no_wait: bool,
    ) -> Result<Option<Value>, McpRpcError> {
        let tab = self.require_mcp_tab(params, locked)?;
        if is_internal_mcp_url(&tab.url) {
            return Err((
                ERR_POLICY_DENIED,
                "Capturing screenshots of internal browser pages is blocked".to_string(),
                Some(json!({ "decision": "denied" })),
            ));
        }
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
            let validated =
                crate::browser::ipc_media_ai::parse_captured_viewport_png(raw_opt, &tid, false);
            if validated.get("ok").and_then(Value::as_bool) != Some(true) {
                let err_msg = validated
                    .get("error")
                    .and_then(Value::as_str)
                    .unwrap_or("Failed to validate captured PNG screenshot")
                    .to_string();
                let _ = responder.send(Err((ERR_INTERNAL, err_msg, None)));
                return;
            }
            let b64 = validated
                .get("attachment")
                .and_then(|a| a.get("base64Data"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            if is_http_or_https_url(&tab_url) || is_file_url(&tab_url) {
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

    pub(super) fn mcp_handle_navigate(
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
        let action_kind_hint = parse_optional_action_kind_param(params)?;
        let action_kind = monotonic_action_kind(
            derive_mcp_navigate_action_kind(&tab.url, &clean_url),
            action_kind_hint,
        );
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

    pub(super) fn mcp_handle_click_or_type(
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
        if is_password_ax_binding(&binding) {
            let verb = if is_click { "Clicking" } else { "Typing into" };
            return Err((
                ERR_POLICY_DENIED,
                format!("{verb} password fields is hard-blocked"),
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
            let hint = parse_optional_action_kind_param(params)?;
            monotonic_action_kind(derive_mcp_click_action_kind(&binding), hint)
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
