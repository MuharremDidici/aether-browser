//! UI STA thread Pilot tool dispatcher enforcing posture, privacy, and tool allowlists.

use super::super::BrowserEngine;
use super::policy::{ensure_pilot_posture_allows_runner, is_tool_allowed};
use super::{
    is_run_cancelled, run_constraints, PilotToolDispatchRequest, ERR_INVALID_PARAMS,
    ERR_METHOD_NOT_FOUND, ERR_POLICY_DENIED,
};
use aether_pilot::agent_loop::{validate_tool_call_arguments, PilotToolCall};
use serde_json::json;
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
            "list_tabs" => self.pilot_tool_list_tabs(req, &forgetful_domains, endpoint_kind),
            "read_ax_tree" => {
                self.pilot_tool_read_ax_tree(req, &target_tab_id, &forgetful_domains, endpoint_kind)
            }
            "screenshot" => {
                self.pilot_tool_screenshot(req, &target_tab_id, &forgetful_domains, endpoint_kind)
            }
            "navigate" => self.pilot_tool_navigate(
                req,
                &call,
                &target_tab_id,
                &forgetful_domains,
                endpoint_kind,
                allowed_tools.as_ref(),
                min_tier_override,
                window,
            ),
            "click" | "type_text" => self.pilot_tool_click_or_type(
                req,
                &target_tab_id,
                &forgetful_domains,
                endpoint_kind,
                allowed_tools.as_ref(),
                min_tier_override,
            ),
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
