//! MCP AX snapshot caching, server-side multilingual/metadata click risk derivation,
//! forgetful-domain privacy evaluation, and DOM action result parsing.

use super::bytes_to_hex;
use crate::browser::BrowserEngine;
use crate::mcp_bridge::{
    BRIDGE_ERR_INTERNAL as ERR_INTERNAL, BRIDGE_ERR_NOT_FOUND as ERR_NOT_FOUND,
    BRIDGE_ERR_POLICY_DENIED as ERR_POLICY_DENIED,
};
use aether_pilot::{
    canonical_origin, classify_click_action_from_meta, ActionKind, NodeBinding, PilotPosture,
    SanitizedAxTree,
};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::mpsc::Sender;
use std::sync::{LazyLock, Mutex};

#[allow(clippy::type_complexity)]
pub type McpBridgeResponder = Sender<Result<Value, (i64, String, Option<Value>)>>;

#[derive(Debug)]
pub enum DeferredMcpCommand {
    OpenUrl {
        url: String,
        ws_id: String,
        little: bool,
    },
    Navigate {
        tab_id: String,
        url: String,
    },
    Click {
        tab_id: String,
        handle: String,
        dom_hash: [u8; 32],
        tree_path: String,
    },
    Type {
        tab_id: String,
        handle: String,
        text: String,
        dom_hash: [u8; 32],
        tree_path: String,
    },
    TidyTabs {
        ws_filter: Option<String>,
    },
}

#[derive(Debug)]
pub struct DeferredMcpAction {
    pub command: DeferredMcpCommand,
    pub mcp_responder: McpBridgeResponder,
}

pub(in crate::browser) use aether_pilot::parse_external_agent_policy as parse_mcp_external_policy;

pub(super) fn compute_mcp_target_hash(target: &str) -> [u8; 32] {
    aether_pilot::compute_action_target_hash(target)
}

const MAX_CACHED_AX_SNAPSHOTS: usize = 32;

struct CachedAxSnapshot {
    tree: SanitizedAxTree,
}

#[derive(Default)]
struct BoundedAxSnapshotCache {
    map: HashMap<String, CachedAxSnapshot>,
    lru_order: VecDeque<String>,
}

impl BoundedAxSnapshotCache {
    fn touch(&mut self, tab_id: &str) {
        self.lru_order.retain(|id| id != tab_id);
        self.lru_order.push_back(tab_id.to_string());
    }

    fn insert(&mut self, tab_id: &str, tree: SanitizedAxTree) {
        if self.map.contains_key(tab_id) {
            self.map
                .insert(tab_id.to_string(), CachedAxSnapshot { tree });
            self.touch(tab_id);
            return;
        }
        while self.map.len() >= MAX_CACHED_AX_SNAPSHOTS {
            let Some(oldest) = self.lru_order.pop_front() else {
                break;
            };
            self.map.remove(&oldest);
            crate::webview2_hooks::cdp::ax_tree::clear_tab_ax_nonce(&oldest);
        }
        self.map
            .insert(tab_id.to_string(), CachedAxSnapshot { tree });
        self.lru_order.push_back(tab_id.to_string());
    }

    fn get(&mut self, tab_id: &str) -> Option<SanitizedAxTree> {
        let tree = self.map.get(tab_id).map(|s| s.tree.clone())?;
        self.touch(tab_id);
        Some(tree)
    }

    fn remove(&mut self, tab_id: &str) {
        self.map.remove(tab_id);
        self.lru_order.retain(|id| id != tab_id);
    }
}

static LAST_AX_SNAPSHOTS: LazyLock<Mutex<BoundedAxSnapshotCache>> =
    LazyLock::new(|| Mutex::new(BoundedAxSnapshotCache::default()));

pub(in crate::browser) fn cache_ax_snapshot(tab_id: &str, tree: SanitizedAxTree) {
    if let Ok(mut cache) = LAST_AX_SNAPSHOTS.lock() {
        cache.insert(tab_id, tree);
    }
}

/// Evicts the cached AX snapshot and per-tab ephemeral nonce key for `tab_id`.
pub(crate) fn clear_ax_snapshot(tab_id: &str) {
    if let Ok(mut cache) = LAST_AX_SNAPSHOTS.lock() {
        cache.remove(tab_id);
    }
    crate::webview2_hooks::cdp::ax_tree::clear_tab_ax_nonce(tab_id);
}

pub(in crate::browser) fn get_cached_ax_snapshot(tab_id: &str) -> Option<SanitizedAxTree> {
    LAST_AX_SNAPSHOTS.lock().ok()?.get(tab_id)
}

/// Returns `true` when `binding` represents a password or sensitive-autocomplete field that
/// must never receive automated click or `type_text` actions.
pub(in crate::browser) fn is_password_ax_binding(binding: &NodeBinding) -> bool {
    aether_pilot::is_sensitive_ax_binding(binding)
}

/// Resolves the canonical `tree_path` for `binding`, walking `tree` if legacy snapshots omitted it.
pub(in crate::browser) fn resolve_binding_tree_path(
    tree: &SanitizedAxTree,
    handle: &str,
    binding: &NodeBinding,
) -> String {
    if !binding.tree_path.trim().is_empty() {
        return binding.tree_path.clone();
    }
    crate::browser::pilot_runner::find_handle_tree_path(tree, handle)
}

pub(super) fn derive_mcp_navigate_action_kind(current_url: &str, target_url: &str) -> ActionKind {
    if let (Ok(curr_origin), Ok(target_origin)) =
        (canonical_origin(current_url), canonical_origin(target_url))
    {
        if curr_origin == target_origin {
            return ActionKind::NavigateSameOrigin;
        }
    }
    ActionKind::NavigateCrossOrigin
}

/// Derives click `ActionKind` strictly server-side from verified AX node metadata:
/// `role`, `name`, `input_type`, `href`, `form_action`, plus multilingual EN/TR/DE/FR/ES/AR/HE/FA keywords.
pub(super) fn derive_mcp_click_action_kind_from_meta(
    role: &str,
    name: &str,
    input_type: Option<&str>,
    href: Option<&str>,
    form_action: Option<&str>,
) -> ActionKind {
    classify_click_action_from_meta(role, name, input_type, href, form_action)
}

pub(in crate::browser) fn derive_mcp_click_action_kind(binding: &NodeBinding) -> ActionKind {
    derive_mcp_click_action_kind_from_meta(
        &binding.role,
        &binding.name,
        binding.input_type.as_deref(),
        binding.href.as_deref(),
        binding.form_action.as_deref(),
    )
}

pub(super) fn compute_mcp_target_is_forgetful(
    origin: &str,
    target_url: Option<&str>,
    tab_url: Option<&str>,
    forgetful_domains: &[String],
) -> bool {
    if forgetful_domains.is_empty() {
        return false;
    }
    super::super::forgetful::is_url_forgetful(origin, forgetful_domains)
        || target_url
            .is_some_and(|u| super::super::forgetful::is_url_forgetful(u, forgetful_domains))
        || tab_url.is_some_and(|u| super::super::forgetful::is_url_forgetful(u, forgetful_domains))
}

pub(in crate::browser) fn parse_mcp_ax_action_result(
    raw: &str,
    action_name: &str,
    tab_id: &str,
    handle: &str,
    hash_hex: &str,
) -> Result<Value, (i64, String, Option<Value>)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "null" || trimmed == "undefined" {
        return Err((
            ERR_INTERNAL,
            format!("DOM {action_name} script returned empty or null result"),
            None,
        ));
    }
    let parsed: Value = serde_json::from_str(trimmed).map_err(|e| {
        (
            ERR_INTERNAL,
            format!("DOM {action_name} script returned invalid JSON: {e}"),
            None,
        )
    })?;
    let val = if let Some(inner) = parsed.as_str() {
        serde_json::from_str::<Value>(inner).map_err(|e| {
            (
                ERR_INTERNAL,
                format!("DOM {action_name} script returned invalid double-encoded JSON: {e}"),
                None,
            )
        })?
    } else {
        parsed
    };
    if val.get("ok").and_then(Value::as_bool) == Some(true) {
        return Ok(json!({
            "ok": true,
            "action": action_name,
            "tabId": tab_id,
            "handle": handle,
            "verifiedDomHash": hash_hex,
        }));
    }
    let err_code = val
        .get("error")
        .and_then(Value::as_str)
        .unwrap_or("unknown-dom-error");
    let decision = match err_code {
        "password-field-blocked" => "denied",
        "stale-node"
        | "toctou-hit-mismatch"
        | "toctou-name-changed"
        | "toctou-role-changed"
        | "toctou-href-changed"
        | "toctou-formaction-changed"
        | "toctou-inputtype-changed"
        | "toctou-autocomplete-changed"
        | "toctou-hidden"
        | "toctou-opacity-hidden"
        | "toctou-aria-hidden" => "checkpoint_invalid",
        _ => "failed",
    };
    Err((
        ERR_POLICY_DENIED,
        format!("DOM {action_name} action failed: {err_code}"),
        Some(json!({ "decision": decision, "error": err_code })),
    ))
}

impl BrowserEngine {
    pub(super) fn execute_mcp_ax_action_async(
        &self,
        tab_id: &str,
        handle: &str,
        expected_dom_hash: [u8; 32],
        text: Option<&str>,
        tree_path_override: Option<&str>,
        responder: McpBridgeResponder,
    ) {
        if self.pilot_posture() != PilotPosture::Pilot {
            let _ = responder.send(Err((
                ERR_POLICY_DENIED,
                "AX action requires Pilot posture".to_string(),
                Some(json!({ "decision": "denied" })),
            )));
            return;
        }
        let locked: HashSet<String> = self
            .locked_workspace_ids()
            .into_iter()
            .map(String::from)
            .collect();
        let Some(tab) = self.tabs.iter().find(|t| t.id == tab_id) else {
            let _ = responder.send(Err((
                ERR_NOT_FOUND,
                format!("tab '{tab_id}' not found"),
                None,
            )));
            return;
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
                        == aether_pilot::ExternalAgentPolicy::Blocked
            });
        let forgetful_domains = self
            .storage_lock()
            .settings_ref()
            .shield
            .forgetful_domains
            .clone();
        let is_forgetful =
            compute_mcp_target_is_forgetful(&tab.url, None, Some(&tab.url), &forgetful_domains);
        if tab.is_private
            || tab.workspace_id == "ws-private"
            || locked.contains(tab.workspace_id.as_str())
            || ws_blocked
            || is_forgetful
        {
            let _ = responder.send(Err((
                ERR_POLICY_DENIED,
                "external agents are hard-blocked on private, forgetful, strict, locked, or blocked tabs"
                    .to_string(),
                Some(json!({ "decision": "denied" })),
            )));
            return;
        }
        let Some(tree) = get_cached_ax_snapshot(&tab.id) else {
            let _ = responder.send(Err((
                ERR_NOT_FOUND,
                format!("Unknown AX snapshot for tab '{tab_id}'; call aether_read_ax_tree first"),
                None,
            )));
            return;
        };
        let Some(binding) = tree.resolve(handle).cloned() else {
            let _ = responder.send(Err((
                ERR_NOT_FOUND,
                format!(
                    "Unknown AX handle '{handle}' for tab '{tab_id}'; call aether_read_ax_tree first"
                ),
                None,
            )));
            return;
        };
        if is_password_ax_binding(&binding) {
            let verb = if text.is_some() {
                "Typing into"
            } else {
                "Clicking"
            };
            let _ = responder.send(Err((
                ERR_POLICY_DENIED,
                format!("{verb} password or sensitive fields is hard-blocked"),
                Some(json!({ "decision": "denied" })),
            )));
            return;
        }
        if binding.dom_node_hash != expected_dom_hash {
            let _ = responder.send(Err((
                ERR_POLICY_DENIED,
                "TOCTOU check failed: target DOM node hash changed".to_string(),
                Some(json!({ "decision": "checkpoint_invalid" })),
            )));
            return;
        }
        let Some(wv) = self.tab_state.tab_webviews.get(&tab.id) else {
            let _ = responder.send(Err((
                ERR_NOT_FOUND,
                format!("tab '{tab_id}' has no active WebView"),
                None,
            )));
            return;
        };
        let hash_hex = bytes_to_hex(&binding.dom_node_hash);
        let tree_path = tree_path_override
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from)
            .unwrap_or_else(|| resolve_binding_tree_path(&tree, handle, &binding));
        let store_key = crate::webview2_hooks::cdp::ax_tree::get_tab_ax_nonce(&tab.id);
        let (action_name, script) = match text {
            None => (
                "click",
                crate::webview2_hooks::cdp::ax_tree::build_click_handle_script_with_key(
                    &binding, &hash_hex, &tree_path, &store_key,
                ),
            ),
            Some(input_text) => (
                "type",
                crate::webview2_hooks::cdp::ax_tree::build_type_handle_script_with_key(
                    &binding, &hash_hex, &tree_path, input_text, &store_key,
                ),
            ),
        };
        let tid = tab.id.clone();
        let h = handle.to_string();
        let action = action_name.to_string();
        crate::webview2_hooks::cdp::ax_tree::verify_and_execute_handle_action_async(
            wv,
            tree,
            handle.to_string(),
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
