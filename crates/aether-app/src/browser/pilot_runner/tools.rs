//! UI STA thread Pilot tool dispatcher enforcing privacy, taint escalation, HITL checkpoints,
//! and live pre-action TOCTOU probes.

use super::super::forgetful;
use super::super::ipc_v4::{
    bytes_to_hex, cache_ax_snapshot, get_cached_ax_snapshot, parse_mcp_external_policy,
    DeferredMcpAction, DeferredMcpCommand,
};
use super::super::{BrowserEngine, TabWebView};
use super::policy::{
    build_pilot_actor, ensure_pilot_posture_allows_runner, escalate_action_kind_for_tier,
    find_handle_tree_path, is_tool_allowed,
};
use super::{
    compute_target_hash, is_run_cancelled, record_verified_toctou, run_constraints,
    set_last_dispatch_risk_tier, take_verified_toctou, PilotToolDispatchRequest, ERR_INTERNAL,
    ERR_INVALID_PARAMS, ERR_METHOD_NOT_FOUND, ERR_NOT_FOUND, ERR_POLICY_DENIED,
};
use crate::events::UserEvent;
use crate::webview2_hooks::cdp::ax_tree::{
    build_click_handle_script, build_type_handle_script, extract_ax_tree_async,
    verify_handle_live_async,
};
use crate::webview2_hooks::AsWebViewRef;
use aether_pilot::agent_loop::{
    classify_pilot_tool_action, validate_tool_call_arguments, PilotToolCall,
};
use aether_pilot::{
    canonical_origin, classify_action, enforce_llm_policy, is_http_or_https_url,
    ExternalAgentPolicy, TabPrivacyContext, UnifiedActionPolicy, UnifiedActionRequest,
    UnifiedPolicyDecision,
};
use serde_json::{json, Value};
use std::collections::HashSet;
use tao::window::Window;

impl BrowserEngine {
    /// Executes a single Pilot tool invocation on the UI STA thread, enforcing privacy,
    /// Layer-3 taint escalation, HITL `CheckpointModal` pauses, and live TOCTOU probes.
    pub(crate) fn handle_pilot_tool_dispatch(
        &mut self,
        req: PilotToolDispatchRequest,
        window: &Window,
    ) {
        if is_run_cancelled(&req.run_id) {
            let _ = req.responder.send(Err((
                ERR_POLICY_DENIED,
                "Pilot run cancelled".to_string(),
                Some(json!({ "decision": "cancelled" })),
            )));
            return;
        }
        let (is_dormant, posture) = self.pilot_dormant_and_posture();
        if let Err(err) = ensure_pilot_posture_allows_runner(is_dormant, posture) {
            let _ = req.responder.send(Err((
                ERR_POLICY_DENIED,
                err,
                Some(json!({ "decision": "denied" })),
            )));
            return;
        }
        if self.is_private_window_context() {
            let _ = req.responder.send(Err((
                ERR_POLICY_DENIED,
                "Pilot tools are hard-blocked in private windows and ws-private".to_string(),
                Some(json!({ "decision": "denied" })),
            )));
            return;
        }

        let (allowed_tools, min_tier_override) = run_constraints(&req.run_id);
        if !is_tool_allowed(allowed_tools.as_ref(), &req.tool_name) {
            let _ = req.responder.send(Err((
                ERR_POLICY_DENIED,
                format!(
                    "Tool '{}' is not permitted by the active skill manifest",
                    req.tool_name
                ),
                Some(json!({ "decision": "denied" })),
            )));
            return;
        }

        let call = PilotToolCall {
            id: req.run_id.clone(),
            name: req.tool_name.clone(),
            arguments: req.arguments.clone(),
        };
        if let Err(err) = validate_tool_call_arguments(&call) {
            let _ = req.responder.send(Err((ERR_INVALID_PARAMS, err, None)));
            return;
        }

        let forgetful_domains = self
            .storage_lock()
            .settings_ref()
            .shield
            .forgetful_domains
            .clone();
        let (_provider, _endpoint, _model, _api_key, endpoint_kind) =
            self.active_llm_endpoint_kind();

        let target_tab_id = req
            .arguments
            .get("tab_id")
            .and_then(|v| v.as_str())
            .map(String::from)
            .unwrap_or_else(|| req.default_tab_id.clone());

        match req.tool_name.as_str() {
            "list_tabs" => {
                let ws_filter = req
                    .arguments
                    .get("workspace_id")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                if let Some(ws_id) = ws_filter {
                    let locked = self.locked_workspace_ids();
                    if ws_id == "ws-private" || locked.contains(ws_id) {
                        let _ = req.responder.send(Err((
                            ERR_POLICY_DENIED,
                            format!("Workspace '{ws_id}' blocks Pilot agent access"),
                            Some(json!({ "decision": "denied" })),
                        )));
                        return;
                    }
                }
                let locked: HashSet<String> = self
                    .locked_workspace_ids()
                    .into_iter()
                    .map(String::from)
                    .collect();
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
                        if ws_filter.is_some_and(|ws| t.workspace_id != ws) {
                            return false;
                        }
                        let Some(ws) = self
                            .tab_state
                            .workspaces
                            .iter()
                            .find(|w| w.id == t.workspace_id)
                        else {
                            return false;
                        };
                        if ws.is_private
                            || parse_mcp_external_policy(&ws.external_agent_policy)
                                == ExternalAgentPolicy::Blocked
                        {
                            return false;
                        }
                        let privacy = TabPrivacyContext {
                            is_private: false,
                            is_forgetful: forgetful::is_url_forgetful(
                                &t.url,
                                &forgetful_domains,
                            ),
                            strict_isolation: ws.strict_isolation,
                        };
                        enforce_llm_policy(&privacy, endpoint_kind).is_ok()
                    })
                    .map(|t| {
                        json!({
                            "id": t.id,
                            "workspaceId": t.workspace_id,
                            "url": t.url,
                            "title": t.title,
                        })
                    })
                    .collect();
                let _ = req.responder.send(Ok(json!({ "ok": true, "tabs": tabs })));
            }
            "read_ax_tree" => {
                let (tab, tab_privacy) =
                    match self.tab_privacy_and_blocked(&target_tab_id, &forgetful_domains) {
                        Ok(pair) => pair,
                        Err(err) => {
                            let _ = req.responder.send(Err(err));
                            return;
                        }
                    };
                if enforce_llm_policy(&tab_privacy, endpoint_kind).is_err() {
                    let _ = req.responder.send(Err((
                        ERR_POLICY_DENIED,
                        "Strict-isolation or forgetful tab blocked for cloud LLM".to_string(),
                        Some(json!({ "decision": "denied" })),
                    )));
                    return;
                }
                let Some(wv) = self.tab_state.tab_webviews.get(&tab.id) else {
                    let _ = req.responder.send(Err((
                        ERR_NOT_FOUND,
                        format!("tab '{}' has no active WebView", tab.id),
                        None,
                    )));
                    return;
                };
                let tx = req.responder;
                let tid = tab.id.clone();
                let tab_url = tab.url.clone();
                extract_ax_tree_async(wv, 500, move |res| match res {
                    Ok(tree) => {
                        if is_http_or_https_url(&tab_url) {
                            let url_for_taint = tab_url.clone();
                            BrowserEngine::ai_with_session_firewall(|fw| {
                                let _ = fw.taint_tracker.mark_tainted(&url_for_taint);
                            });
                        }
                        let outline = tree.render_outline();
                        let stripped_count = tree.stripped_count;
                        let node_count = tree.handle_table.len();
                        cache_ax_snapshot(&tid, tree);
                        let _ = tx.send(Ok(json!({
                            "ok": true,
                            "tabId": tid,
                            "url": tab_url,
                            "outline": outline,
                            "strippedCount": stripped_count,
                            "nodeCount": node_count,
                        })));
                    }
                    Err(e) => {
                        let _ = tx.send(Err((ERR_INTERNAL, e, None)));
                    }
                });
            }
            "screenshot" => {
                let (tab, tab_privacy) =
                    match self.tab_privacy_and_blocked(&target_tab_id, &forgetful_domains) {
                        Ok(pair) => pair,
                        Err(err) => {
                            let _ = req.responder.send(Err(err));
                            return;
                        }
                    };
                if enforce_llm_policy(&tab_privacy, endpoint_kind).is_err() {
                    let _ = req.responder.send(Err((
                        ERR_POLICY_DENIED,
                        "Strict-isolation or forgetful tab blocked for cloud LLM".to_string(),
                        Some(json!({ "decision": "denied" })),
                    )));
                    return;
                }
                let Some(wv) = self.tab_state.tab_webviews.get(&tab.id) else {
                    let _ = req.responder.send(Err((
                        ERR_NOT_FOUND,
                        format!("tab '{}' has no active WebView", tab.id),
                        None,
                    )));
                    return;
                };
                let tx = req.responder;
                let tid = tab.id.clone();
                let tab_url = tab.url.clone();
                crate::webview2_hooks::cdp::capture_fullpage_screenshot_raw_cdp(
                    wv,
                    move |raw_opt| {
                        let Some(raw) = raw_opt else {
                            let _ = tx.send(Err((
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
                            let _ = tx.send(Err((
                                ERR_INTERNAL,
                                "CDP Page.captureScreenshot returned empty image data".to_string(),
                                None,
                            )));
                            return;
                        }
                        let _ = tx.send(Ok(json!({
                            "ok": true,
                            "tabId": tid,
                            "url": tab_url,
                            "format": "png",
                            "dataUrl": format!("data:image/png;base64,{b64}"),
                            "base64": b64,
                        })));
                    },
                );
            }
            "navigate" => {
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
                let (tab, tab_privacy) =
                    match self.tab_privacy_and_blocked(&target_tab_id, &forgetful_domains) {
                        Ok(pair) => pair,
                        Err(err) => {
                            let _ = req.responder.send(Err(err));
                            return;
                        }
                    };
                if enforce_llm_policy(&tab_privacy, endpoint_kind).is_err() {
                    let _ = req.responder.send(Err((
                        ERR_POLICY_DENIED,
                        "Strict-isolation or forgetful tab blocked for cloud LLM".to_string(),
                        Some(json!({ "decision": "denied" })),
                    )));
                    return;
                }
                let current_origin = canonical_origin(&tab.url).ok();
                let base_kind = classify_pilot_tool_action(&call, current_origin.as_deref(), None);
                let ws_ctx = self.workspace_policy_context(&tab.workspace_id);
                let actor = build_pilot_actor(allowed_tools.as_ref(), min_tier_override);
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
            "click" | "type_text" => {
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

                let (tab, tab_privacy) =
                    match self.tab_privacy_and_blocked(&target_tab_id, &forgetful_domains) {
                        Ok(pair) => pair,
                        Err(err) => {
                            let _ = req.responder.send(Err(err));
                            return;
                        }
                    };
                if enforce_llm_policy(&tab_privacy, endpoint_kind).is_err() {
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
                let hash_hex = bytes_to_hex(&binding.dom_node_hash);
                let tree_path = find_handle_tree_path(&tree, &handle);

                if !take_verified_toctou(&req.run_id, &tab.id, &handle, binding.dom_node_hash) {
                    let Some(TabWebView::Aether(awv)) = self.tab_state.tab_webviews.get(&tab.id)
                    else {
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
                    verify_handle_live_async(
                        awv,
                        tree,
                        handle,
                        binding,
                        tree_path,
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

                let current_origin = canonical_origin(&tab.url).ok();
                let base_action_kind = classify_pilot_tool_action(
                    &call,
                    current_origin.as_deref(),
                    Some(&binding.name),
                );
                let ws_ctx = self.workspace_policy_context(&tab.workspace_id);
                let actor = build_pilot_actor(allowed_tools.as_ref(), min_tier_override);
                let policy_req = UnifiedActionRequest {
                    actor,
                    posture: self.pilot_posture(),
                    workspace: ws_ctx,
                    tab_privacy,
                    action_kind: base_action_kind,
                    tool_name: req.tool_name.clone(),
                    target_url: Some(tab.url.clone()),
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
                                }
                            } else {
                                DeferredMcpCommand::Type {
                                    tab_id: tab.id.clone(),
                                    handle: handle.clone(),
                                    text,
                                    dom_hash: binding.dom_node_hash,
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
                        build_click_handle_script(&binding, &hash_hex, &tree_path),
                    )
                } else {
                    (
                        "type",
                        build_type_handle_script(&binding, &hash_hex, &tree_path, &text),
                    )
                };
                match AsWebViewRef::wv_eval(wv, &script) {
                    Ok(()) => {
                        let _ = req.responder.send(Ok(json!({
                            "ok": true,
                            "action": action_name,
                            "tabId": tab.id,
                            "handle": handle,
                            "verifiedDomHash": hash_hex,
                        })));
                    }
                    Err(e) => {
                        let _ = req.responder.send(Err((ERR_INTERNAL, e, None)));
                    }
                }
            }
            other => {
                let _ = req.responder.send(Err((
                    ERR_METHOD_NOT_FOUND,
                    format!("Unknown Pilot tool: {other}"),
                    None,
                )));
            }
        }
    }
}
