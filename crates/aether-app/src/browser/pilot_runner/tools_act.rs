//! Mutating Pilot tool handlers (`navigate`, `click`, `type_text`) with policy & TOCTOU checks.

use super::super::ipc_v4::{
    bytes_to_hex, derive_mcp_click_action_kind, get_cached_ax_snapshot, is_password_ax_binding,
    parse_mcp_ax_action_result, resolve_binding_tree_path, DeferredMcpAction, DeferredMcpCommand,
};
use super::super::{BrowserEngine, TabWebView};
use super::policy::{build_pilot_actor, enforce_allowed_origins, escalate_action_kind_for_tier};
use super::{
    compute_target_hash, is_run_cancelled, record_verified_toctou, set_last_dispatch_risk_tier,
    take_verified_toctou, PilotRunConstraints, PilotToolDispatchRequest, ERR_INTERNAL,
    ERR_INVALID_PARAMS, ERR_NOT_FOUND, ERR_POLICY_DENIED,
};
use crate::events::UserEvent;
use crate::webview2_hooks::cdp::ax_tree::{
    build_click_handle_script_with_key, build_type_handle_script_with_key, get_tab_ax_nonce,
    verify_and_execute_handle_action_async, verify_handle_live_async_with_key,
};
use aether_pilot::agent_loop::{classify_pilot_tool_action, PilotToolCall};
use aether_pilot::{
    canonical_origin, classify_action, enforce_llm_policy, is_file_url, LlmEndpointKind,
    UnifiedActionPolicy, UnifiedActionRequest, UnifiedPolicyDecision,
};
use serde_json::json;
use tao::window::Window;

pub(super) struct PilotToolExecCtx<'a> {
    pub(super) target_tab_id: &'a str,
    pub(super) forgetful_domains: &'a [String],
    pub(super) endpoint_kind: LlmEndpointKind,
    pub(super) constraints: &'a PilotRunConstraints,
}

impl BrowserEngine {
    pub(super) fn pilot_tool_navigate(
        &mut self,
        req: PilotToolDispatchRequest,
        call: &PilotToolCall,
        exec_ctx: &PilotToolExecCtx<'_>,
        window: &Window,
    ) {
        let raw_url = req
            .arguments
            .get("url")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let Some(clean_url) = self.sanitize_and_validate_url(raw_url.to_string()) else {
            let _ = req.responder.send(Err((
                ERR_INVALID_PARAMS,
                "Invalid or blocked URL".to_string(),
                None,
            )));
            return;
        };
        if let Err(err) =
            enforce_allowed_origins(exec_ctx.constraints.allowed_origins.as_deref(), &clean_url)
        {
            let _ = req.responder.send(Err(err));
            return;
        }
        let (tab, mut tab_privacy) = match self
            .tab_privacy_and_blocked(exec_ctx.target_tab_id, exec_ctx.forgetful_domains)
        {
            Ok(pair) => pair,
            Err(err) => {
                let _ = req.responder.send(Err(err));
                return;
            }
        };
        // Evaluate forgetful status on destination clean_url as well as the current tab URL.
        if super::super::forgetful::is_url_forgetful(&clean_url, exec_ctx.forgetful_domains) {
            tab_privacy.is_forgetful = true;
        }
        if (is_file_url(&tab.url) || is_file_url(&clean_url))
            && !exec_ctx.endpoint_kind.is_local_only()
        {
            let _ = req.responder.send(Err((
                ERR_POLICY_DENIED,
                "Local file:// navigation is blocked for cloud LLM endpoints".to_string(),
                Some(json!({ "decision": "denied" })),
            )));
            return;
        }
        if enforce_llm_policy(&tab_privacy, exec_ctx.endpoint_kind).is_err() {
            let _ = req.responder.send(Err((
                ERR_POLICY_DENIED,
                "Strict-isolation or forgetful tab/destination blocked for cloud LLM".to_string(),
                Some(json!({ "decision": "denied" })),
            )));
            return;
        }
        let current_origin = canonical_origin(&tab.url).ok();
        let base_kind = classify_pilot_tool_action(call, current_origin.as_deref(), None);
        let ws_ctx = self.workspace_policy_context(&tab.workspace_id);
        let actor = build_pilot_actor(exec_ctx.constraints);
        let policy_req = UnifiedActionRequest {
            actor,
            posture: self.pilot_posture(),
            workspace: ws_ctx,
            tab_privacy,
            action_kind: base_kind,
            tool_name: "navigate".to_string(),
            target_url: Some(clean_url.clone()),
            headless: false,
        };
        let decision = Self::ai_with_session_firewall(|fw| {
            UnifiedActionPolicy::evaluate(&policy_req, &fw.taint_tracker)
        });
        match decision {
            UnifiedPolicyDecision::Denied { reason } => {
                let _ = req.responder.send(Err((
                    ERR_POLICY_DENIED,
                    reason,
                    Some(json!({ "decision": "denied" })),
                )));
                return;
            }
            UnifiedPolicyDecision::RequiresCheckpoint { tier, reason }
            | UnifiedPolicyDecision::PauseForCheckpoint { tier, reason } => {
                let effective_kind = escalate_action_kind_for_tier(base_kind, tier);
                set_last_dispatch_risk_tier(&req.run_id, tier);
                self.pause_run_for_checkpoint(&req.run_id);
                let target_hash = compute_target_hash(&clean_url);
                let deferred = DeferredMcpAction {
                    command: DeferredMcpCommand::Navigate {
                        tab_id: tab.id.clone(),
                        url: clean_url.clone(),
                    },
                    mcp_responder: req.responder.clone(),
                };
                match self.request_pilot_checkpoint(
                    &tab.id,
                    &clean_url,
                    effective_kind,
                    target_hash,
                    &reason,
                    Some(clean_url.clone()),
                    60,
                    None,
                    Some(deferred),
                ) {
                    Ok(challenge) => {
                        self.attach_run_id_to_checkpoint(&challenge, &req.run_id);
                    }
                    Err(err) => {
                        let _ = req.responder.send(Err((
                            ERR_POLICY_DENIED,
                            err,
                            Some(json!({ "decision": "denied" })),
                        )));
                    }
                }
                return;
            }
            UnifiedPolicyDecision::Allowed => {
                set_last_dispatch_risk_tier(&req.run_id, classify_action(base_kind));
            }
        }
        self.navigate(&tab.id, &clean_url, window);
        let _ = req
            .responder
            .send(Ok(json!({ "ok": true, "tabId": tab.id, "url": clean_url })));
    }

    pub(super) fn pilot_tool_click_or_type(
        &mut self,
        req: PilotToolDispatchRequest,
        exec_ctx: &PilotToolExecCtx<'_>,
    ) {
        let is_click = req.tool_name == "click";
        let handle = req
            .arguments
            .get("handle")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let text = req
            .arguments
            .get("text")
            .and_then(|v| v.as_str())
            .map(String::from)
            .unwrap_or_default();

        let (tab, mut tab_privacy) = match self
            .tab_privacy_and_blocked(exec_ctx.target_tab_id, exec_ctx.forgetful_domains)
        {
            Ok(pair) => pair,
            Err(err) => {
                let _ = req.responder.send(Err(err));
                return;
            }
        };
        if let Err(err) =
            enforce_allowed_origins(exec_ctx.constraints.allowed_origins.as_deref(), &tab.url)
        {
            let _ = req.responder.send(Err(err));
            return;
        }
        if is_file_url(&tab.url) && !exec_ctx.endpoint_kind.is_local_only() {
            let _ = req.responder.send(Err((
                ERR_POLICY_DENIED,
                "Local file:// interactions are blocked for cloud LLM endpoints".to_string(),
                Some(json!({ "decision": "denied" })),
            )));
            return;
        }
        if enforce_llm_policy(&tab_privacy, exec_ctx.endpoint_kind).is_err() {
            let _ = req.responder.send(Err((
                ERR_POLICY_DENIED,
                "Strict-isolation or forgetful tab blocked for cloud LLM".to_string(),
                Some(json!({ "decision": "denied" })),
            )));
            return;
        }
        let Some(tree) = get_cached_ax_snapshot(&tab.id) else {
            let _ = req.responder.send(Err((
                ERR_NOT_FOUND,
                format!(
                    "No AX snapshot cached for tab '{}'; call read_ax_tree first",
                    tab.id
                ),
                None,
            )));
            return;
        };
        let Some(binding) = tree.resolve(&handle).cloned() else {
            let _ = req.responder.send(Err((
                ERR_NOT_FOUND,
                format!(
                    "Unknown AX handle '{handle}' for tab '{}'; call read_ax_tree first",
                    tab.id
                ),
                None,
            )));
            return;
        };
        if is_password_ax_binding(&binding) {
            let verb = if is_click { "Clicking" } else { "Typing into" };
            let _ = req.responder.send(Err((
                ERR_POLICY_DENIED,
                format!("{verb} password fields is hard-blocked"),
                Some(json!({ "decision": "denied" })),
            )));
            return;
        }
        // Use the real outbound target href/form_action so tainted cross-origin,
        // non-HTTP(S), or forgetful links/forms are enforced before TOCTOU probe (SEC-09).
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
        if let Err(err) =
            enforce_allowed_origins(exec_ctx.constraints.allowed_origins.as_deref(), &target_url)
        {
            let _ = req.responder.send(Err(err));
            return;
        }
        if super::super::forgetful::is_url_forgetful(&target_url, exec_ctx.forgetful_domains) {
            tab_privacy.is_forgetful = true;
            if enforce_llm_policy(&tab_privacy, exec_ctx.endpoint_kind).is_err() {
                let _ = req.responder.send(Err((
                    ERR_POLICY_DENIED,
                    "Outbound target URL matches a forgetful domain and is blocked".to_string(),
                    Some(json!({ "decision": "denied" })),
                )));
                return;
            }
        }
        let hash_hex = bytes_to_hex(&binding.dom_node_hash);
        let tree_path = resolve_binding_tree_path(&tree, &handle, &binding);
        let store_key = get_tab_ax_nonce(&tab.id);

        if !take_verified_toctou(&req.run_id, &tab.id, &handle, binding.dom_node_hash) {
            let Some(TabWebView::Aether(awv)) = self.tab_state.tab_webviews.get(&tab.id) else {
                let _ = req.responder.send(Err((
                    ERR_NOT_FOUND,
                    format!("tab '{}' has no active WebView", tab.id),
                    None,
                )));
                return;
            };
            let proxy = self.proxy.clone();
            let expected_hash = binding.dom_node_hash;
            let run_id_cb = req.run_id.clone();
            let tab_id_cb = tab.id.clone();
            let handle_cb = handle.clone();
            verify_handle_live_async_with_key(
                awv,
                tree,
                handle,
                binding,
                tree_path,
                &store_key,
                move |verify_res| {
                    if is_run_cancelled(&run_id_cb) {
                        let _ = req.responder.send(Err((
                            ERR_POLICY_DENIED,
                            "Pilot run cancelled".to_string(),
                            Some(json!({ "decision": "cancelled" })),
                        )));
                        return;
                    }
                    match verify_res {
                        Ok(()) => {
                            record_verified_toctou(
                                &run_id_cb,
                                &tab_id_cb,
                                &handle_cb,
                                expected_hash,
                            );
                            let _ = proxy.send_event(UserEvent::PilotToolRequest(req));
                        }
                        Err(err) => {
                            let _ = req.responder.send(Err((
                                ERR_POLICY_DENIED,
                                err,
                                Some(json!({ "decision": "toctou_rejected" })),
                            )));
                        }
                    }
                },
            );
            return;
        }

        let base_action_kind = if is_click {
            derive_mcp_click_action_kind(&binding)
        } else {
            aether_pilot::ActionKind::FormInput
        };
        let ws_ctx = self.workspace_policy_context(&tab.workspace_id);
        let actor = build_pilot_actor(exec_ctx.constraints);
        let policy_req = UnifiedActionRequest {
            actor,
            posture: self.pilot_posture(),
            workspace: ws_ctx,
            tab_privacy,
            action_kind: base_action_kind,
            tool_name: req.tool_name.clone(),
            target_url: Some(target_url),
            headless: false,
        };
        let decision = Self::ai_with_session_firewall(|fw| {
            UnifiedActionPolicy::evaluate(&policy_req, &fw.taint_tracker)
        });
        match decision {
            UnifiedPolicyDecision::Denied { reason } => {
                let _ = req.responder.send(Err((
                    ERR_POLICY_DENIED,
                    reason,
                    Some(json!({ "decision": "denied" })),
                )));
                return;
            }
            UnifiedPolicyDecision::RequiresCheckpoint { tier, reason }
            | UnifiedPolicyDecision::PauseForCheckpoint { tier, reason } => {
                let action_kind = escalate_action_kind_for_tier(base_action_kind, tier);
                set_last_dispatch_risk_tier(&req.run_id, tier);
                self.pause_run_for_checkpoint(&req.run_id);
                let verb = if is_click { "Click" } else { "Type into" };
                let summary = if reason.contains("taint firewall") {
                    reason
                } else {
                    format!("{verb} [{handle}] {}", binding.name)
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
                            text,
                            dom_hash: binding.dom_node_hash,
                            tree_path: tree_path.clone(),
                        }
                    },
                    mcp_responder: req.responder.clone(),
                };
                match self.request_pilot_checkpoint(
                    &tab.id,
                    &tab.url,
                    action_kind,
                    binding.dom_node_hash,
                    &summary,
                    Some(binding.name),
                    60,
                    None,
                    Some(deferred),
                ) {
                    Ok(challenge) => {
                        self.attach_run_id_to_checkpoint(&challenge, &req.run_id);
                    }
                    Err(err) => {
                        let _ = req.responder.send(Err((
                            ERR_POLICY_DENIED,
                            err,
                            Some(json!({ "decision": "denied" })),
                        )));
                    }
                }
                return;
            }
            UnifiedPolicyDecision::Allowed => {
                set_last_dispatch_risk_tier(&req.run_id, classify_action(base_action_kind));
            }
        }

        let Some(wv) = self.tab_state.tab_webviews.get(&tab.id) else {
            let _ = req.responder.send(Err((
                ERR_NOT_FOUND,
                format!("tab '{}' has no active WebView", tab.id),
                None,
            )));
            return;
        };
        let (action_name, script) = if is_click {
            (
                "click",
                build_click_handle_script_with_key(&binding, &hash_hex, &tree_path, &store_key),
            )
        } else {
            (
                "type",
                build_type_handle_script_with_key(
                    &binding, &hash_hex, &tree_path, &text, &store_key,
                ),
            )
        };
        let tid = tab.id.clone();
        let h = handle.clone();
        let action = action_name.to_string();
        let responder = req.responder;
        verify_and_execute_handle_action_async(
            wv,
            tree,
            handle,
            binding,
            tree_path,
            store_key,
            script,
            move |res| {
                let rpc_res = match res {
                    Ok(raw) => parse_mcp_ax_action_result(&raw, &action, &tid, &h, &hash_hex),
                    Err((true, msg)) => Err((
                        ERR_POLICY_DENIED,
                        msg,
                        Some(json!({ "decision": "checkpoint_invalid" })),
                    )),
                    Err((false, msg)) => Err((ERR_INTERNAL, msg, None)),
                };
                let _ = responder.send(rpc_res);
            },
        );
    }
}
