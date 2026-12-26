//! Standalone `aether` CLI parser, policy-gated browser bridge, and JSON-RPC 2.0 MCP server.

mod args;
pub mod bridge_client;
mod mcp;
#[cfg(test)]
mod tests;

pub use args::{
    cli_help_text, parse_cli_args, resolve_sibling_browser_exe, CliCommand, CliError, CliInvocation,
};
pub use bridge_client::{
    resolve_bridge_config_path, BridgeClient, BridgeConfig, BridgeErrorPayload, BridgeResponse,
    MCP_BRIDGE_FILE_NAME,
};
pub use mcp::{
    dispatch_jsonrpc_line, dispatch_jsonrpc_line_with_bridge, mcp_tool_definitions, serve_stdio,
    serve_stdio_with_bridge, serve_stdio_with_reloading_bridge, JsonRpcError, JsonRpcRequest,
    JsonRpcResponse, JSONRPC_CHECKPOINT_REQUIRED, JSONRPC_INVALID_PARAMS, JSONRPC_INVALID_REQUEST,
    JSONRPC_METHOD_NOT_FOUND, JSONRPC_NOT_FOUND, JSONRPC_PARSE_ERROR, JSONRPC_POLICY_DENIED,
    JSONRPC_UNAUTHORIZED, MCP_PROTOCOL_VERSION,
};

use aether_core::models::{default_workspaces, SpaceRoutingRule, TabGroup, Workspace};
use aether_core::space_router::{OAuthGuardConfig, SpaceRouteDecision, SpaceRouter};
use aether_pilot::agent_loop::{classify_click_action_from_meta, monotonic_action_kind};
use aether_pilot::checkpoints::{
    classify_action, ActionKind, CheckpointAuthority, CheckpointGrant, RiskTier,
};
use aether_pilot::firewall::canonical_origin;
pub use aether_pilot::mcp::{compute_action_target_hash, parse_external_agent_policy};
use aether_pilot::mcp::{
    AetherCliCommand, ExternalAgentPolicy, McpCommandRouter, McpDecision, WorkspacePolicyContext,
};
use aether_pilot::perception::{RawAxNode, SanitizeConfig, SanitizedAxTree};
pub use aether_pilot::tidy_boost::TidyGroupSummary;
use aether_pilot::tidy_boost::{
    build_tidy_payloads, tidy_group_color, tidy_group_display_name, RawTabMetadata, TidyTabPayload,
};
use args::validate_routable_url;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;

struct AuthCommandContext<'a> {
    workspace_id: &'a str,
    cmd: &'a AetherCliCommand,
    grant: Option<&'a CheckpointGrant>,
    expected_tab_id: &'a str,
    expected_origin: &'a str,
    expected_action: ActionKind,
    target_hash: &'a [u8; 32],
}

/// Builds a [`WorkspacePolicyContext`] ensuring `ws-private`, `is_private`, and
/// `strict_isolation` are always enforced as [`ExternalAgentPolicy::Blocked`].
pub fn policy_context_for_workspace(ws: &Workspace) -> WorkspacePolicyContext {
    let is_private = ws.is_private || ws.id == "ws-private";
    WorkspacePolicyContext {
        is_private,
        strict_isolation: ws.strict_isolation,
        configured_policy: parse_external_agent_policy(&ws.external_agent_policy),
    }
}

/// Tab entry managed by the CLI/MCP runtime state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CliTab {
    pub id: String,
    pub workspace_id: String,
    pub url: String,
    pub title: String,
    #[serde(default)]
    pub is_private: bool,
    #[serde(default)]
    pub little_window: bool,
    #[serde(default)]
    pub has_auth_cookies: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dom_snippet: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group_id: Option<String>,
}

/// Serializable state snapshot consumed by `aether` CLI and `aether mcp-serve`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CliStateSnapshot {
    pub workspaces: Vec<Workspace>,
    pub tabs: Vec<CliTab>,
    pub tab_groups: Vec<TabGroup>,
    pub routing_rules: Vec<SpaceRoutingRule>,
    pub oauth_guard: OAuthGuardConfig,
    pub ax_trees: HashMap<String, Vec<RawAxNode>>,
}

impl Default for CliStateSnapshot {
    fn default() -> Self {
        Self {
            workspaces: default_workspaces(),
            tabs: Vec::new(),
            tab_groups: Vec::new(),
            routing_rules: Vec::new(),
            oauth_guard: OAuthGuardConfig::default(),
            ax_trees: HashMap::new(),
        }
    }
}

/// Result returned when opening a URL via `aether open` / `aether_open_url`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenUrlOutcome {
    pub tab: CliTab,
    pub routed_by_space_router: bool,
    pub effective_policy: ExternalAgentPolicy,
}

/// Result returned by `aether_tidy_tabs`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TidyTabsOutcome {
    pub workspace_id: Option<String>,
    pub applied: bool,
    #[serde(default)]
    pub groups: Vec<TidyGroupSummary>,
    pub payloads: Vec<TidyTabPayload>,
}

/// Stateful runtime powering both CLI commands and the JSON-RPC 2.0 MCP server.
pub struct CliRuntime {
    pub state: CliStateSnapshot,
    pub checkpoint_authority: CheckpointAuthority,
    clock_override_unix: Option<u64>,
}

impl Default for CliRuntime {
    fn default() -> Self {
        Self::new(
            CliStateSnapshot::default(),
            CheckpointAuthority::new_ephemeral(),
        )
    }
}

impl CliRuntime {
    /// Creates a new [`CliRuntime`] from explicit state and checkpoint authority.
    pub fn new(state: CliStateSnapshot, checkpoint_authority: CheckpointAuthority) -> Self {
        Self {
            state,
            checkpoint_authority,
            clock_override_unix: None,
        }
    }

    /// Loads state from a JSON file at `path`.
    pub fn load_from_path(path: &Path) -> Result<Self, CliError> {
        let bytes = std::fs::read(path)
            .map_err(|e| CliError::Io(format!("failed to read '{}': {e}", path.display())))?;
        let state: CliStateSnapshot = serde_json::from_slice(&bytes)
            .map_err(|e| CliError::Io(format!("invalid JSON state '{}': {e}", path.display())))?;
        Ok(Self::new(state, CheckpointAuthority::new_ephemeral()))
    }

    /// Overrides the Unix clock used when verifying [`CheckpointGrant`] expiration in tests.
    #[cfg(test)]
    pub fn set_clock_unix_for_test(&mut self, now_unix: u64) {
        self.clock_override_unix = Some(now_unix);
    }

    fn now_unix(&self) -> u64 {
        self.clock_override_unix.unwrap_or_else(|| {
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0)
        })
    }

    fn find_workspace(&self, workspace_id: &str) -> Result<&Workspace, CliError> {
        self.state
            .workspaces
            .iter()
            .find(|ws| ws.id == workspace_id)
            .ok_or_else(|| CliError::NotFound(format!("workspace '{workspace_id}' not found")))
    }

    fn authorize_workspace_command(
        &mut self,
        auth: AuthCommandContext<'_>,
    ) -> Result<ExternalAgentPolicy, CliError> {
        if auth.workspace_id == "ws-private" {
            return Err(CliError::PolicyDenied(
                "external agents are hard-blocked in 'ws-private'".to_string(),
            ));
        }
        let ws = self.find_workspace(auth.workspace_id)?;
        let ctx = policy_context_for_workspace(ws);
        let effective = ctx.effective_policy();
        let decision = McpCommandRouter::authorize(&ctx, auth.cmd);

        // Enforce Tier-3 hard stop regardless of command shape if caller requests a Tier-3 action.
        let requested_tier = classify_action(auth.expected_action);
        let effective_decision =
            if requested_tier == RiskTier::Tier3HardStop && decision == McpDecision::Allowed {
                McpDecision::RequiresCheckpoint {
                    tier: RiskTier::Tier3HardStop,
                    reason: "Tier-3 mutation requires a signed CheckpointGrant".to_string(),
                }
            } else {
                decision
            };

        match effective_decision {
            McpDecision::Allowed => Ok(effective),
            McpDecision::Denied { reason } => Err(CliError::PolicyDenied(reason)),
            McpDecision::RequiresCheckpoint { tier, reason } => {
                let Some(grant) = auth.grant else {
                    return Err(CliError::CheckpointRequired { tier, reason });
                };
                let now = self.now_unix();
                self.checkpoint_authority
                    .verify_and_consume_for_origin(
                        grant,
                        auth.expected_tab_id,
                        auth.expected_origin,
                        auth.expected_action,
                        auth.target_hash,
                        now,
                    )
                    .map_err(CliError::CheckpointInvalid)?;
                Ok(effective)
            }
        }
    }

    /// Lists visible non-private tabs, optionally filtered by `workspace_id`.
    pub fn list_tabs(&mut self, workspace_id: Option<&str>) -> Result<Vec<CliTab>, CliError> {
        if let Some(ws_id) = workspace_id {
            let zero_hash = [0u8; 32];
            self.authorize_workspace_command(AuthCommandContext {
                workspace_id: ws_id,
                cmd: &AetherCliCommand::TabsList,
                grant: None,
                expected_tab_id: "",
                expected_origin: "",
                expected_action: ActionKind::ReadDom,
                target_hash: &zero_hash,
            })?;
        }

        let blocked_workspaces: HashMap<&str, bool> = self
            .state
            .workspaces
            .iter()
            .map(|ws| {
                let blocked = policy_context_for_workspace(ws).effective_policy()
                    == ExternalAgentPolicy::Blocked;
                (ws.id.as_str(), blocked)
            })
            .collect();

        let tabs = self
            .state
            .tabs
            .iter()
            .filter(|tab| {
                if tab.is_private || tab.workspace_id == "ws-private" {
                    return false;
                }
                if blocked_workspaces
                    .get(tab.workspace_id.as_str())
                    .copied()
                    .unwrap_or(true)
                {
                    return false;
                }
                workspace_id.is_none_or(|ws| tab.workspace_id == ws)
            })
            .cloned()
            .collect();
        Ok(tabs)
    }

    /// Opens `raw_url` in `workspace_id` (or Space-Router target / `ws-default`), enforcing
    /// [`ExternalAgentPolicy`] and [`CheckpointGrant`] verification for gated/Tier-3 mutations.
    pub fn open_url(
        &mut self,
        raw_url: &str,
        workspace_id: Option<&str>,
        little: bool,
        action_kind: Option<ActionKind>,
        checkpoint_grant: Option<&CheckpointGrant>,
    ) -> Result<OpenUrlOutcome, CliError> {
        let parsed = validate_routable_url(raw_url)?;
        let canonical_url = parsed.to_string();

        let (target_ws_id, routed) = if let Some(explicit) = workspace_id {
            (explicit.to_string(), false)
        } else {
            let mut rules = self.state.routing_rules.clone();
            for ws in &self.state.workspaces {
                if policy_context_for_workspace(ws).effective_policy()
                    != ExternalAgentPolicy::Blocked
                {
                    rules.extend(ws.routing_rules.clone());
                }
            }
            match SpaceRouter::evaluate(
                &canonical_url,
                "ws-default",
                None,
                &rules,
                &self.state.oauth_guard,
            ) {
                SpaceRouteDecision::Route {
                    target_workspace_id,
                    ..
                } => (target_workspace_id, true),
                _ => ("ws-default".to_string(), false),
            }
        };

        let effective_action = monotonic_action_kind(ActionKind::NavigateCrossOrigin, action_kind);
        let scope_tab_id = format!("open:{target_ws_id}");
        let target_hash = compute_action_target_hash(&canonical_url);
        let cmd = match classify_action(effective_action) {
            RiskTier::Tier3HardStop => AetherCliCommand::Click {
                tab_id: scope_tab_id.clone(),
                handle: "open".to_string(),
                page_url: canonical_url.clone(),
                action_kind: effective_action,
            },
            _ => AetherCliCommand::Navigate {
                tab_id: scope_tab_id.clone(),
                url: canonical_url.clone(),
            },
        };

        let effective_policy = self.authorize_workspace_command(AuthCommandContext {
            workspace_id: &target_ws_id,
            cmd: &cmd,
            grant: checkpoint_grant,
            expected_tab_id: &scope_tab_id,
            expected_origin: &canonical_url,
            expected_action: effective_action,
            target_hash: &target_hash,
        })?;

        let tab = CliTab {
            id: format!("tab-{}", Uuid::new_v4()),
            workspace_id: target_ws_id,
            url: canonical_url.clone(),
            title: parsed.host_str().unwrap_or("New Tab").to_string(),
            is_private: false,
            little_window: little,
            has_auth_cookies: false,
            dom_snippet: None,
            group_id: None,
        };
        self.state.tabs.push(tab.clone());
        Ok(OpenUrlOutcome {
            tab,
            routed_by_space_router: routed,
            effective_policy,
        })
    }

    /// Reads and sanitizes the accessibility tree for `tab_id` via `SanitizedAxTree::from_raw`.
    pub fn read_ax_tree(&mut self, tab_id: &str) -> Result<SanitizedAxTree, CliError> {
        let tab = self
            .state
            .tabs
            .iter()
            .find(|t| t.id == tab_id)
            .ok_or_else(|| CliError::NotFound(format!("tab '{tab_id}' not found")))?
            .clone();

        if tab.is_private {
            return Err(CliError::PolicyDenied(
                "external agents are hard-blocked on private tabs".to_string(),
            ));
        }

        let zero_hash = [0u8; 32];
        self.authorize_workspace_command(AuthCommandContext {
            workspace_id: &tab.workspace_id,
            cmd: &AetherCliCommand::AxTree {
                tab_id: tab.id.clone(),
            },
            grant: None,
            expected_tab_id: &tab.id,
            expected_origin: &tab.url,
            expected_action: ActionKind::ReadDom,
            target_hash: &zero_hash,
        })?;

        let raw_nodes = self
            .state
            .ax_trees
            .get(&tab.id)
            .cloned()
            .unwrap_or_default();
        Ok(SanitizedAxTree::from_raw(
            &raw_nodes,
            &SanitizeConfig::default(),
        ))
    }

    /// Produces privacy-preserving `{ tabId, origin, title }` tidy payloads for non-private tabs.
    ///
    /// When `apply` is `true`, every distinct workspace affected by `visible_tabs` (or `workspace_id`)
    /// is authorized before mutating state so `ReadOnly` workspaces cannot be mutated via `None`.
    pub fn tidy_tabs(
        &mut self,
        workspace_id: Option<&str>,
        apply: bool,
        action_kind: Option<ActionKind>,
        checkpoint_grant: Option<&CheckpointGrant>,
    ) -> Result<TidyTabsOutcome, CliError> {
        let visible_tabs = self.list_tabs(workspace_id)?;
        if apply {
            let effective_action = monotonic_action_kind(ActionKind::DeleteResource, action_kind);
            let mut target_workspaces = BTreeSet::new();
            if let Some(ws_id) = workspace_id {
                target_workspaces.insert(ws_id.to_string());
            } else {
                for tab in &visible_tabs {
                    target_workspaces.insert(tab.workspace_id.clone());
                }
                if target_workspaces.is_empty() {
                    target_workspaces.insert("ws-default".to_string());
                }
            }

            // Pre-check every distinct workspace policy so a ReadOnly/Blocked workspace fails before
            // consuming any checkpoint grant or mutating another workspace.
            for ws_scope in &target_workspaces {
                if ws_scope == "ws-private" {
                    return Err(CliError::PolicyDenied(
                        "external agents are hard-blocked in 'ws-private'".to_string(),
                    ));
                }
                let ws = self.find_workspace(ws_scope)?;
                let ctx = policy_context_for_workspace(ws);
                if matches!(
                    ctx.effective_policy(),
                    ExternalAgentPolicy::Blocked | ExternalAgentPolicy::ReadOnly
                ) {
                    return Err(CliError::PolicyDenied(format!(
                        "workspace '{ws_scope}' policy {:?} forbids mutating tidy_tabs(apply=true)",
                        ctx.effective_policy()
                    )));
                }
            }

            let scope_id = match workspace_id {
                Some(ws_id) => format!("tidy:{ws_id}"),
                None => "tidy:all".to_string(),
            };
            let target_hash = compute_action_target_hash(&scope_id);
            let auth_ws = workspace_id
                .map(str::to_string)
                .or_else(|| target_workspaces.iter().next().cloned())
                .unwrap_or_else(|| "ws-default".to_string());
            self.authorize_workspace_command(AuthCommandContext {
                workspace_id: &auth_ws,
                cmd: &AetherCliCommand::Click {
                    tab_id: scope_id.clone(),
                    handle: "tidy".to_string(),
                    page_url: "https://aether.local/tidy".to_string(),
                    action_kind: effective_action,
                },
                grant: checkpoint_grant,
                expected_tab_id: &scope_id,
                expected_origin: "https://aether.local/tidy",
                expected_action: effective_action,
                target_hash: &target_hash,
            })?;
        }

        let raw_meta: Vec<RawTabMetadata> = visible_tabs
            .iter()
            .map(|t| RawTabMetadata {
                tab_id: t.id.clone(),
                full_url: t.url.clone(),
                title: t.title.clone(),
                dom_snippet: t.dom_snippet.clone(),
                has_auth_cookies: t.has_auth_cookies,
            })
            .collect();
        let payloads = build_tidy_payloads(&raw_meta);
        let tab_ws_map: HashMap<String, String> = visible_tabs
            .iter()
            .map(|t| (t.id.clone(), t.workspace_id.clone()))
            .collect();
        let mut grouped: BTreeMap<(String, String), Vec<String>> = BTreeMap::new();
        for item in &payloads {
            let ws_id = tab_ws_map
                .get(&item.tab_id)
                .cloned()
                .unwrap_or_else(|| "ws-default".to_string());
            let name = tidy_group_display_name(&item.origin);
            grouped
                .entry((ws_id, name))
                .or_default()
                .push(item.tab_id.clone());
        }

        let mut groups = Vec::with_capacity(grouped.len());
        for ((ws_id, name), tab_ids) in grouped {
            let color = tidy_group_color(&name).to_string();
            groups.push(TidyGroupSummary {
                name: name.clone(),
                color: color.clone(),
                tab_ids: tab_ids.clone(),
            });
            if apply && !tab_ids.is_empty() {
                let group_id = if let Some(existing) = self
                    .state
                    .tab_groups
                    .iter()
                    .find(|g| g.workspace_id == ws_id && g.name.eq_ignore_ascii_case(&name))
                {
                    existing.id.clone()
                } else {
                    let gid = Uuid::new_v4().to_string();
                    self.state.tab_groups.push(TabGroup {
                        id: gid.clone(),
                        name: name.clone(),
                        color,
                        collapsed: false,
                        workspace_id: ws_id.clone(),
                    });
                    gid
                };
                for tab in &mut self.state.tabs {
                    if tab.workspace_id == ws_id && tab_ids.iter().any(|id| id == &tab.id) {
                        tab.group_id = Some(group_id.clone());
                    }
                }
            }
        }

        Ok(TidyTabsOutcome {
            workspace_id: workspace_id.map(str::to_string),
            applied: apply,
            groups,
            payloads,
        })
    }

    /// Validates policy for `screenshot` and reports that live CDP capture requires `--bridge`.
    pub fn screenshot(&mut self, tab_id: &str) -> Result<Value, CliError> {
        let tab = self
            .state
            .tabs
            .iter()
            .find(|t| t.id == tab_id)
            .ok_or_else(|| CliError::NotFound(format!("tab '{tab_id}' not found")))?
            .clone();
        if tab.is_private {
            return Err(CliError::PolicyDenied(
                "external agents are hard-blocked on private tabs".to_string(),
            ));
        }
        let zero_hash = [0u8; 32];
        self.authorize_workspace_command(AuthCommandContext {
            workspace_id: &tab.workspace_id,
            cmd: &AetherCliCommand::Screenshot {
                tab_id: tab.id.clone(),
            },
            grant: None,
            expected_tab_id: &tab.id,
            expected_origin: &tab.url,
            expected_action: ActionKind::ReadDom,
            target_hash: &zero_hash,
        })?;
        Err(CliError::MethodNotFound(
            "screenshot requires a live browser bridge (--bridge <mcp-bridge.json>); offline mode does not capture rendered pixels"
                .to_string(),
        ))
    }

    /// Navigates `tab_id` to `raw_url` in offline state mode, enforcing policy and checkpoints.
    pub fn navigate(
        &mut self,
        tab_id: &str,
        raw_url: &str,
        action_kind: Option<ActionKind>,
        checkpoint_grant: Option<&CheckpointGrant>,
    ) -> Result<Value, CliError> {
        let parsed = validate_routable_url(raw_url)?;
        let canonical = parsed.to_string();
        let tab = self
            .state
            .tabs
            .iter()
            .find(|t| t.id == tab_id)
            .ok_or_else(|| CliError::NotFound(format!("tab '{tab_id}' not found")))?
            .clone();
        if tab.is_private {
            return Err(CliError::PolicyDenied(
                "external agents are hard-blocked on private tabs".to_string(),
            ));
        }
        let derived_action = match (canonical_origin(&tab.url), canonical_origin(&canonical)) {
            (Ok(curr), Ok(dest)) if curr == dest => ActionKind::NavigateSameOrigin,
            _ => ActionKind::NavigateCrossOrigin,
        };
        let eff_action = monotonic_action_kind(derived_action, action_kind);
        let hash = compute_action_target_hash(&canonical);
        self.authorize_workspace_command(AuthCommandContext {
            workspace_id: &tab.workspace_id,
            cmd: &AetherCliCommand::Navigate {
                tab_id: tab.id.clone(),
                url: canonical.clone(),
            },
            grant: checkpoint_grant,
            expected_tab_id: &tab.id,
            expected_origin: &canonical,
            expected_action: eff_action,
            target_hash: &hash,
        })?;
        if let Some(mut_tab) = self.state.tabs.iter_mut().find(|t| t.id == tab_id) {
            mut_tab.url = canonical.clone();
        }
        Ok(serde_json::json!({
            "ok": true,
            "tabId": tab.id,
            "url": canonical,
        }))
    }

    /// Clicks an ephemeral AX handle in offline state mode with policy/checkpoint/hash checks.
    pub fn click_handle(
        &mut self,
        tab_id: &str,
        handle: &str,
        action_kind: Option<ActionKind>,
        checkpoint_grant: Option<&CheckpointGrant>,
    ) -> Result<Value, CliError> {
        let tree = self.read_ax_tree(tab_id)?;
        let binding = tree
            .resolve(handle)
            .ok_or_else(|| {
                CliError::NotFound(format!("AX handle '{handle}' not found in tab '{tab_id}'"))
            })?
            .clone();
        if binding
            .input_type
            .as_deref()
            .is_some_and(|t| t.trim().eq_ignore_ascii_case("password"))
            || binding.role.trim().eq_ignore_ascii_case("password")
        {
            return Err(CliError::PolicyDenied(
                "clicking password inputs via external agents is hard-blocked".to_string(),
            ));
        }
        let tab = self
            .state
            .tabs
            .iter()
            .find(|t| t.id == tab_id)
            .ok_or_else(|| CliError::NotFound(format!("tab '{tab_id}' not found")))?
            .clone();
        let target_url = binding
            .href
            .clone()
            .or_else(|| binding.form_action.clone())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| tab.url.clone());
        let derived_action = classify_click_action_from_meta(
            &binding.role,
            &binding.name,
            binding.input_type.as_deref(),
            binding.href.as_deref(),
            binding.form_action.as_deref(),
        );
        let eff_action = monotonic_action_kind(derived_action, action_kind);
        self.authorize_workspace_command(AuthCommandContext {
            workspace_id: &tab.workspace_id,
            cmd: &AetherCliCommand::Click {
                tab_id: tab.id.clone(),
                handle: handle.to_string(),
                page_url: target_url,
                action_kind: eff_action,
            },
            grant: checkpoint_grant,
            expected_tab_id: &tab.id,
            expected_origin: &tab.url,
            expected_action: eff_action,
            target_hash: &binding.dom_node_hash,
        })?;
        Err(CliError::MethodNotFound(
            "click requires a live browser bridge (--bridge <mcp-bridge.json>); offline mode validated policy and AX handle only"
                .to_string(),
        ))
    }

    /// Types text into an ephemeral AX handle in offline state mode with policy/checkpoint checks.
    pub fn type_handle(
        &mut self,
        tab_id: &str,
        handle: &str,
        text: &str,
        checkpoint_grant: Option<&CheckpointGrant>,
    ) -> Result<Value, CliError> {
        let tree = self.read_ax_tree(tab_id)?;
        let binding = tree
            .resolve(handle)
            .ok_or_else(|| {
                CliError::NotFound(format!("AX handle '{handle}' not found in tab '{tab_id}'"))
            })?
            .clone();
        if binding
            .input_type
            .as_deref()
            .is_some_and(|t| t.trim().eq_ignore_ascii_case("password"))
            || binding.role.trim().eq_ignore_ascii_case("password")
        {
            return Err(CliError::PolicyDenied(
                "typing into password inputs via external agents is hard-blocked".to_string(),
            ));
        }
        let tab = self
            .state
            .tabs
            .iter()
            .find(|t| t.id == tab_id)
            .ok_or_else(|| CliError::NotFound(format!("tab '{tab_id}' not found")))?
            .clone();
        let target_url = binding
            .form_action
            .clone()
            .or_else(|| binding.href.clone())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| tab.url.clone());
        self.authorize_workspace_command(AuthCommandContext {
            workspace_id: &tab.workspace_id,
            cmd: &AetherCliCommand::Type {
                tab_id: tab.id.clone(),
                handle: handle.to_string(),
                text: text.to_string(),
                page_url: target_url,
            },
            grant: checkpoint_grant,
            expected_tab_id: &tab.id,
            expected_origin: &tab.url,
            expected_action: ActionKind::FormInput,
            target_hash: &binding.dom_node_hash,
        })?;
        Err(CliError::MethodNotFound(
            "type requires a live browser bridge (--bridge <mcp-bridge.json>); offline mode validated policy and AX handle only"
                .to_string(),
        ))
    }

    /// Tests Space Router URL routing rules with OAuth/SSO loop protection.
    pub fn space_route_test(
        &mut self,
        raw_url: &str,
        current_workspace_id: Option<&str>,
        opener_tab_id: Option<&str>,
    ) -> Result<SpaceRouteDecision, CliError> {
        let _ = validate_routable_url(raw_url)?;
        let current_ws = current_workspace_id.unwrap_or("ws-default");
        if current_ws == "ws-private" {
            return Err(CliError::PolicyDenied(
                "external agents are hard-blocked in 'ws-private'".to_string(),
            ));
        }
        let ws = self.find_workspace(current_ws)?;
        let ctx = policy_context_for_workspace(ws);
        if ctx.effective_policy() == ExternalAgentPolicy::Blocked {
            return Err(CliError::PolicyDenied(
                "external agents are blocked in Private, Strict, or Blocked workspaces".to_string(),
            ));
        }

        let mut rules = self.state.routing_rules.clone();
        for candidate_ws in &self.state.workspaces {
            if policy_context_for_workspace(candidate_ws).effective_policy()
                != ExternalAgentPolicy::Blocked
            {
                rules.extend(candidate_ws.routing_rules.clone());
            }
        }
        Ok(SpaceRouter::evaluate(
            raw_url,
            current_ws,
            opener_tab_id,
            &rules,
            &self.state.oauth_guard,
        ))
    }

    /// Executes a non-MCP CLI subcommand and returns formatted JSON output.
    pub fn execute_cli(&mut self, command: CliCommand) -> Result<Value, CliError> {
        match command {
            CliCommand::TabsList { workspace_id } => {
                let tabs = self.list_tabs(workspace_id.as_deref())?;
                serde_json::to_value(tabs).map_err(|e| CliError::Io(e.to_string()))
            }
            CliCommand::Tidy {
                workspace_id,
                apply,
            } => {
                let out = self.tidy_tabs(workspace_id.as_deref(), apply, None, None)?;
                serde_json::to_value(out).map_err(|e| CliError::Io(e.to_string()))
            }
            CliCommand::Open {
                url,
                workspace_id,
                little,
            } => {
                let outcome = self.open_url(&url, workspace_id.as_deref(), little, None, None)?;
                serde_json::to_value(outcome).map_err(|e| CliError::Io(e.to_string()))
            }
            CliCommand::AxTree { tab_id } => {
                let tree = self.read_ax_tree(&tab_id)?;
                serde_json::to_value(tree).map_err(|e| CliError::Io(e.to_string()))
            }
            CliCommand::RouteTest {
                url,
                workspace_id,
                opener_tab_id,
            } => {
                let decision =
                    self.space_route_test(&url, workspace_id.as_deref(), opener_tab_id.as_deref())?;
                serde_json::to_value(decision).map_err(|e| CliError::Io(e.to_string()))
            }
            CliCommand::Screenshot { tab_id } => self.screenshot(&tab_id),
            CliCommand::Navigate { tab_id, url } => self.navigate(&tab_id, &url, None, None),
            CliCommand::Click { tab_id, handle } => self.click_handle(&tab_id, &handle, None, None),
            CliCommand::Type {
                tab_id,
                handle,
                text,
            } => self.type_handle(&tab_id, &handle, &text, None),
            CliCommand::Help | CliCommand::Version | CliCommand::McpServe => {
                Err(CliError::InvalidArgs(
                    "meta/serve commands must be handled by CLI runner".to_string(),
                ))
            }
        }
    }
}
