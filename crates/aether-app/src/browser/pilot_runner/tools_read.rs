//! Read-only Pilot tool handlers (`list_tabs`, `read_ax_tree`, `screenshot`).

use super::super::forgetful;
use super::super::ipc_v4::{cache_ax_snapshot, parse_mcp_external_policy};
use super::super::BrowserEngine;
use super::{PilotToolDispatchRequest, ERR_INTERNAL, ERR_NOT_FOUND, ERR_POLICY_DENIED};
use crate::webview2_hooks::cdp::ax_tree::{extract_ax_tree_async_with_key, rotate_tab_ax_nonce};
use aether_pilot::{
    enforce_llm_policy, is_http_or_https_url, ExternalAgentPolicy, LlmEndpointKind,
    TabPrivacyContext,
};
use serde_json::{json, Value};
use std::collections::HashSet;

impl BrowserEngine {
    pub(super) fn pilot_tool_list_tabs(
        &self,
        req: PilotToolDispatchRequest,
        forgetful_domains: &[String],
        endpoint_kind: LlmEndpointKind,
    ) {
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
                                forgetful_domains,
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

    pub(super) fn pilot_tool_read_ax_tree(
        &self,
        req: PilotToolDispatchRequest,
        target_tab_id: &str,
        forgetful_domains: &[String],
        endpoint_kind: LlmEndpointKind,
    ) {
                let (tab, tab_privacy) =
                    match self.tab_privacy_and_blocked(target_tab_id, forgetful_domains) {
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
                let nonce_key = rotate_tab_ax_nonce(&tid);
                extract_ax_tree_async_with_key(wv, 500, &nonce_key, move |res| match res {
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

    pub(super) fn pilot_tool_screenshot(
        &self,
        req: PilotToolDispatchRequest,
        target_tab_id: &str,
        forgetful_domains: &[String],
        endpoint_kind: LlmEndpointKind,
    ) {
                let (tab, tab_privacy) =
                    match self.tab_privacy_and_blocked(target_tab_id, forgetful_domains) {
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
                        if is_http_or_https_url(&tab_url) {
                            let url_for_taint = tab_url.clone();
                            BrowserEngine::ai_with_session_firewall(|fw| {
                                let _ = fw.taint_tracker.mark_tainted(&url_for_taint);
                            });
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
}
