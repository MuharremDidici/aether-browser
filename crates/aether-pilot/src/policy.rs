//! Unified policy engine governing internal Pilot runs, declarative Skills,
//! bounded headless Scheduled Tasks, and external MCP/CLI agents.

use crate::checkpoints::{classify_action, ActionKind, RiskTier};
use crate::firewall::{canonical_origin, TabPrivacyContext, TaintTracker};
use crate::mcp::{AetherCliCommand, McpCommandRouter, McpDecision, WorkspacePolicyContext};
use crate::rag::is_http_or_https_url;
use crate::skills::effective_skill_risk_tier;
use crate::PilotPosture;
use serde::{Deserialize, Serialize};

/// Identity and static authorization scope of an agent actor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum AgentActor {
    /// Interactive in-browser Pilot agent loop.
    InternalPilot,
    /// Declarative Pilot skill with strict tool allowlist and monotonic tier floor.
    Skill {
        /// Skill identifier.
        skill_id: String,
        /// Canonical Pilot tool names allowed for this skill.
        allowed_tools: Vec<String>,
        /// Optional monotonic minimum risk tier override (never lowers `Tier3HardStop`).
        min_tier_override: Option<RiskTier>,
    },
    /// Bounded scheduled task running autonomously or headless.
    ScheduledTask {
        /// Scheduled task identifier.
        task_id: String,
        /// Allowed destination origins for outbound/mutating actions.
        allowed_origins: Vec<String>,
    },
    /// External coding agent connected through `aether` CLI / `aether-mcp`.
    ExternalMcp {
        /// External client label (e.g. `"claude-code"`, `"codex"`).
        client_name: String,
    },
}

/// Complete policy evaluation input shared across internal and external agents.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnifiedActionRequest {
    /// Acting identity and bounds.
    pub actor: AgentActor,
    /// Current browser AI posture.
    pub posture: PilotPosture,
    /// Target workspace external-agent policy and privacy flags.
    pub workspace: WorkspacePolicyContext,
    /// Target tab privacy flags.
    pub tab_privacy: TabPrivacyContext,
    /// Classified browser action kind.
    pub action_kind: ActionKind,
    /// Canonical tool name being invoked.
    pub tool_name: String,
    /// Optional target URL (checked for origin allowlists and Layer-3 taint escalation).
    pub target_url: Option<String>,
    /// `true` when executing without an interactive user (never silently auto-approves Tier-2/3).
    pub headless: bool,
}

/// Authorization outcome returned by [`UnifiedActionPolicy::evaluate`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum UnifiedPolicyDecision {
    /// Action may execute immediately.
    Allowed,
    /// Interactive action requires a signed HITL checkpoint modal.
    RequiresCheckpoint {
        /// Effective risk tier requiring approval.
        tier: RiskTier,
        /// User-facing explanation.
        reason: String,
    },
    /// Headless action must pause immediately until a human reviews and approves.
    PauseForCheckpoint {
        /// Effective risk tier requiring approval.
        tier: RiskTier,
        /// User-facing explanation.
        reason: String,
    },
    /// Action is hard-denied.
    Denied {
        /// Denial explanation.
        reason: String,
    },
}

/// Stateless unified authorization evaluator for all Aether agent surfaces.
#[derive(Debug, Default)]
pub struct UnifiedActionPolicy;

impl UnifiedActionPolicy {
    /// Evaluates `req` against posture, workspace, privacy, actor scope, and Layer-3 taint rules.
    pub fn evaluate(
        req: &UnifiedActionRequest,
        taint_tracker: &TaintTracker,
    ) -> UnifiedPolicyDecision {
        if req.posture == PilotPosture::Pure {
            return UnifiedPolicyDecision::Denied {
                reason: "All agent actions are denied in Pure mode".to_string(),
            };
        }

        let base_tier = classify_action(req.action_kind);
        let is_read_only = base_tier == RiskTier::Tier0ReadOnly;

        let base_decision = match &req.actor {
            AgentActor::ExternalMcp { client_name } => {
                Self::evaluate_mcp(req, client_name, is_read_only)
            }
            AgentActor::InternalPilot => {
                if req.posture != PilotPosture::Pilot && !is_read_only {
                    UnifiedPolicyDecision::Denied {
                        reason: "Mutating Pilot actions require Pilot posture".to_string(),
                    }
                } else {
                    decision_for_tier(
                        base_tier,
                        req.headless,
                        format!(
                            "Pilot action {:?} requires {base_tier:?} checkpoint",
                            req.action_kind
                        ),
                    )
                }
            }
            AgentActor::Skill {
                skill_id,
                allowed_tools,
                min_tier_override,
            } => {
                let tool = req.tool_name.trim();
                if tool.is_empty() || !allowed_tools.iter().any(|t| t.trim() == tool) {
                    return UnifiedPolicyDecision::Denied {
                        reason: format!(
                            "Skill '{skill_id}' is not authorized to invoke tool '{tool}'"
                        ),
                    };
                }
                if req.posture != PilotPosture::Pilot && !is_read_only {
                    return UnifiedPolicyDecision::Denied {
                        reason: format!(
                            "Skill '{skill_id}' requires Pilot posture for mutating tool '{tool}'"
                        ),
                    };
                }
                let effective_tier = effective_skill_risk_tier(base_tier, *min_tier_override);
                decision_for_tier(
                    effective_tier,
                    req.headless,
                    format!(
                        "Skill '{skill_id}' tool '{tool}' requires {effective_tier:?} checkpoint"
                    ),
                )
            }
            AgentActor::ScheduledTask {
                task_id,
                allowed_origins,
            } => Self::evaluate_scheduled_task(
                req,
                task_id,
                allowed_origins,
                base_tier,
                is_read_only,
            ),
        };

        if matches!(base_decision, UnifiedPolicyDecision::Denied { .. }) {
            return base_decision;
        }

        // Layer-3 taint escalation applies to ALL non-passive actions when taint is active,
        // including empty, missing, or non-http(s) target URLs (fail closed).
        if !matches!(req.action_kind, ActionKind::ReadDom | ActionKind::Scroll)
            && !taint_tracker.tainted_origins().is_empty()
        {
            let target_trimmed = req.target_url.as_deref().map(str::trim).unwrap_or("");
            if target_trimmed.is_empty() {
                return checkpoint_decision(
                    RiskTier::Tier3HardStop,
                    req.headless,
                    "Layer-3 taint firewall escalated outbound action with empty/missing target URL to Tier-3 checkpoint".to_string(),
                );
            }
            if !is_http_or_https_url(target_trimmed) {
                return checkpoint_decision(
                    RiskTier::Tier3HardStop,
                    req.headless,
                    format!(
                        "Layer-3 taint firewall escalated non-HTTP(S) outbound action '{target_trimmed}' to Tier-3 checkpoint"
                    ),
                );
            }
            match canonical_origin(target_trimmed) {
                Ok(origin) => {
                    if let Err(violation) = taint_tracker.check_outbound_action(&origin) {
                        let reason = format!(
                            "Layer-3 taint firewall escalated cross-origin action to Tier-3 checkpoint: {violation}"
                        );
                        return checkpoint_decision(RiskTier::Tier3HardStop, req.headless, reason);
                    }
                }
                Err(violation) => {
                    return checkpoint_decision(
                        RiskTier::Tier3HardStop,
                        req.headless,
                        format!(
                            "Layer-3 taint firewall escalated invalid target URL to Tier-3 checkpoint: {violation}"
                        ),
                    );
                }
            }
        }

        base_decision
    }

    fn evaluate_mcp(
        req: &UnifiedActionRequest,
        client_name: &str,
        is_read_only: bool,
    ) -> UnifiedPolicyDecision {
        if req.posture != PilotPosture::Pilot {
            return UnifiedPolicyDecision::Denied {
                reason: format!("[mcp:{client_name}] External MCP access requires Pilot posture"),
            };
        }
        if req.tab_privacy.is_forgetful {
            return UnifiedPolicyDecision::Denied {
                reason: format!(
                    "[mcp:{client_name}] External MCP access is blocked on forgetful tabs/domains"
                ),
            };
        }
        let effective_ws = WorkspacePolicyContext {
            is_private: req.workspace.is_private || req.tab_privacy.is_private,
            strict_isolation: req.workspace.strict_isolation || req.tab_privacy.strict_isolation,
            configured_policy: req.workspace.configured_policy,
        };
        let target_url = req.target_url.clone().unwrap_or_default();
        let cmd = if is_read_only {
            AetherCliCommand::AxTree {
                tab_id: String::new(),
            }
        } else if req.action_kind == ActionKind::FormInput {
            AetherCliCommand::Type {
                tab_id: String::new(),
                handle: String::new(),
                text: String::new(),
                page_url: target_url,
            }
        } else if matches!(
            req.action_kind,
            ActionKind::NavigateSameOrigin | ActionKind::NavigateCrossOrigin
        ) {
            AetherCliCommand::Navigate {
                tab_id: String::new(),
                url: target_url,
            }
        } else {
            AetherCliCommand::Click {
                tab_id: String::new(),
                handle: String::new(),
                page_url: target_url,
                action_kind: req.action_kind,
            }
        };

        match McpCommandRouter::authorize(&effective_ws, &cmd) {
            McpDecision::Allowed => UnifiedPolicyDecision::Allowed,
            McpDecision::Denied { reason } => UnifiedPolicyDecision::Denied {
                reason: format!("[mcp:{client_name}] {reason}"),
            },
            McpDecision::RequiresCheckpoint { tier, reason } => {
                checkpoint_decision(tier, req.headless, format!("[mcp:{client_name}] {reason}"))
            }
        }
    }

    fn evaluate_scheduled_task(
        req: &UnifiedActionRequest,
        task_id: &str,
        allowed_origins: &[String],
        base_tier: RiskTier,
        is_read_only: bool,
    ) -> UnifiedPolicyDecision {
        if req.posture != PilotPosture::Pilot {
            return UnifiedPolicyDecision::Denied {
                reason: format!("Scheduled task '{task_id}' requires Pilot posture"),
            };
        }
        if req.tab_privacy.is_private
            || req.tab_privacy.strict_isolation
            || req.tab_privacy.is_forgetful
            || req.workspace.is_private
            || req.workspace.strict_isolation
        {
            return UnifiedPolicyDecision::Denied {
                reason: format!(
                    "Scheduled task '{task_id}' is blocked in private, forgetful, or strict-isolation contexts"
                ),
            };
        }

        let normalized_allowed: Vec<String> = allowed_origins
            .iter()
            .filter_map(|raw| canonical_origin(raw.trim()).ok())
            .collect();

        if normalized_allowed.is_empty() && (!is_read_only || req.headless) {
            return UnifiedPolicyDecision::Denied {
                reason: format!(
                    "Scheduled task '{task_id}' cannot execute {} action with empty allowed_origins",
                    if req.headless && is_read_only {
                        "headless read-only"
                    } else {
                        "mutating"
                    }
                ),
            };
        }

        if let Some(raw_url) = req
            .target_url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            if !is_http_or_https_url(raw_url) {
                return UnifiedPolicyDecision::Denied {
                    reason: format!(
                        "Scheduled task '{task_id}' target URL must use http:// or https://"
                    ),
                };
            }
            let Ok(origin) = canonical_origin(raw_url) else {
                return UnifiedPolicyDecision::Denied {
                    reason: format!("Scheduled task '{task_id}' received invalid target URL"),
                };
            };
            if !normalized_allowed.is_empty() && !normalized_allowed.contains(&origin) {
                return UnifiedPolicyDecision::Denied {
                    reason: format!(
                        "Scheduled task '{task_id}' origin '{origin}' is not in allowed_origins"
                    ),
                };
            }
        } else if !is_read_only || req.headless {
            return UnifiedPolicyDecision::Denied {
                reason: format!(
                    "Scheduled task '{task_id}' requires target_url matching allowed_origins"
                ),
            };
        }

        decision_for_tier(
            base_tier,
            req.headless,
            format!(
                "Scheduled task '{task_id}' action {:?} requires {base_tier:?} HITL checkpoint",
                req.action_kind
            ),
        )
    }
}

fn checkpoint_decision(tier: RiskTier, headless: bool, reason: String) -> UnifiedPolicyDecision {
    if headless {
        UnifiedPolicyDecision::PauseForCheckpoint { tier, reason }
    } else {
        UnifiedPolicyDecision::RequiresCheckpoint { tier, reason }
    }
}

fn decision_for_tier(tier: RiskTier, headless: bool, reason: String) -> UnifiedPolicyDecision {
    if tier >= RiskTier::Tier2MediumConfirm {
        checkpoint_decision(tier, headless, reason)
    } else {
        UnifiedPolicyDecision::Allowed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mcp::ExternalAgentPolicy;

    fn public_ws(policy: ExternalAgentPolicy) -> WorkspacePolicyContext {
        WorkspacePolicyContext {
            is_private: false,
            strict_isolation: false,
            configured_policy: policy,
        }
    }

    fn public_tab() -> TabPrivacyContext {
        TabPrivacyContext {
            is_private: false,
            is_forgetful: false,
            strict_isolation: false,
        }
    }

    #[test]
    fn pure_mode_denies_every_actor() {
        let taint = TaintTracker::new();
        for actor in [
            AgentActor::InternalPilot,
            AgentActor::Skill {
                skill_id: "s1".into(),
                allowed_tools: vec!["read_ax_tree".into()],
                min_tier_override: None,
            },
            AgentActor::ScheduledTask {
                task_id: "t1".into(),
                allowed_origins: vec!["https://example.com".into()],
            },
            AgentActor::ExternalMcp {
                client_name: "cli".into(),
            },
        ] {
            let decision = UnifiedActionPolicy::evaluate(
                &UnifiedActionRequest {
                    actor,
                    posture: PilotPosture::Pure,
                    workspace: public_ws(ExternalAgentPolicy::AutonomousLocalhost),
                    tab_privacy: public_tab(),
                    action_kind: ActionKind::ReadDom,
                    tool_name: "read_ax_tree".into(),
                    target_url: None,
                    headless: false,
                },
                &taint,
            );
            assert!(matches!(decision, UnifiedPolicyDecision::Denied { .. }));
        }
    }

    #[test]
    fn external_mcp_preserves_workspace_policy_and_localhost_rules() {
        let taint = TaintTracker::new();
        let blocked = UnifiedActionPolicy::evaluate(
            &UnifiedActionRequest {
                actor: AgentActor::ExternalMcp {
                    client_name: "codex".into(),
                },
                posture: PilotPosture::Pilot,
                workspace: WorkspacePolicyContext {
                    is_private: true,
                    strict_isolation: false,
                    configured_policy: ExternalAgentPolicy::AutonomousLocalhost,
                },
                tab_privacy: public_tab(),
                action_kind: ActionKind::ReadDom,
                tool_name: "read_ax_tree".into(),
                target_url: None,
                headless: false,
            },
            &taint,
        );
        assert!(matches!(blocked, UnifiedPolicyDecision::Denied { .. }));

        let local_ok = UnifiedActionPolicy::evaluate(
            &UnifiedActionRequest {
                actor: AgentActor::ExternalMcp {
                    client_name: "codex".into(),
                },
                posture: PilotPosture::Pilot,
                workspace: public_ws(ExternalAgentPolicy::AutonomousLocalhost),
                tab_privacy: public_tab(),
                action_kind: ActionKind::ClickSafe,
                tool_name: "click".into(),
                target_url: Some("http://127.0.0.1:5173/app".into()),
                headless: false,
            },
            &taint,
        );
        assert_eq!(local_ok, UnifiedPolicyDecision::Allowed);

        let local_tier3 = UnifiedActionPolicy::evaluate(
            &UnifiedActionRequest {
                actor: AgentActor::ExternalMcp {
                    client_name: "codex".into(),
                },
                posture: PilotPosture::Pilot,
                workspace: public_ws(ExternalAgentPolicy::AutonomousLocalhost),
                tab_privacy: public_tab(),
                action_kind: ActionKind::PaymentCheckout,
                tool_name: "click".into(),
                target_url: Some("http://localhost:3000/pay".into()),
                headless: false,
            },
            &taint,
        );
        assert!(matches!(
            local_tier3,
            UnifiedPolicyDecision::RequiresCheckpoint {
                tier: RiskTier::Tier3HardStop,
                ..
            }
        ));

        let readonly_denied = UnifiedActionPolicy::evaluate(
            &UnifiedActionRequest {
                actor: AgentActor::ExternalMcp {
                    client_name: "codex".into(),
                },
                posture: PilotPosture::Pilot,
                workspace: public_ws(ExternalAgentPolicy::ReadOnly),
                tab_privacy: public_tab(),
                action_kind: ActionKind::FormInput,
                tool_name: "type_text".into(),
                target_url: Some("http://localhost:3000".into()),
                headless: false,
            },
            &taint,
        );
        assert!(matches!(
            readonly_denied,
            UnifiedPolicyDecision::Denied { .. }
        ));
    }

    #[test]
    fn skill_enforces_allowlist_and_monotonic_tier_override() {
        let taint = TaintTracker::new();
        let denied = UnifiedActionPolicy::evaluate(
            &UnifiedActionRequest {
                actor: AgentActor::Skill {
                    skill_id: "reader".into(),
                    allowed_tools: vec!["read_ax_tree".into()],
                    min_tier_override: None,
                },
                posture: PilotPosture::Pilot,
                workspace: public_ws(ExternalAgentPolicy::ReadOnly),
                tab_privacy: public_tab(),
                action_kind: ActionKind::ClickSafe,
                tool_name: "click".into(),
                target_url: Some("https://example.com".into()),
                headless: false,
            },
            &taint,
        );
        assert!(matches!(denied, UnifiedPolicyDecision::Denied { .. }));

        // Cannot downgrade Tier3HardStop via min_tier_override = Tier0ReadOnly.
        let tier3 = UnifiedActionPolicy::evaluate(
            &UnifiedActionRequest {
                actor: AgentActor::Skill {
                    skill_id: "helper".into(),
                    allowed_tools: vec!["click".into()],
                    min_tier_override: Some(RiskTier::Tier0ReadOnly),
                },
                posture: PilotPosture::Pilot,
                workspace: public_ws(ExternalAgentPolicy::ReadOnly),
                tab_privacy: public_tab(),
                action_kind: ActionKind::DeleteResource,
                tool_name: "click".into(),
                target_url: Some("https://example.com".into()),
                headless: false,
            },
            &taint,
        );
        assert!(matches!(
            tier3,
            UnifiedPolicyDecision::RequiresCheckpoint {
                tier: RiskTier::Tier3HardStop,
                ..
            }
        ));

        // Escalates Tier0ReadOnly to Tier2MediumConfirm.
        let escalated = UnifiedActionPolicy::evaluate(
            &UnifiedActionRequest {
                actor: AgentActor::Skill {
                    skill_id: "strict".into(),
                    allowed_tools: vec!["read_ax_tree".into()],
                    min_tier_override: Some(RiskTier::Tier2MediumConfirm),
                },
                posture: PilotPosture::Pilot,
                workspace: public_ws(ExternalAgentPolicy::ReadOnly),
                tab_privacy: public_tab(),
                action_kind: ActionKind::ReadDom,
                tool_name: "read_ax_tree".into(),
                target_url: None,
                headless: true,
            },
            &taint,
        );
        assert!(matches!(
            escalated,
            UnifiedPolicyDecision::PauseForCheckpoint {
                tier: RiskTier::Tier2MediumConfirm,
                ..
            }
        ));
    }

    #[test]
    fn scheduled_task_pauses_headless_and_enforces_origins_and_privacy() {
        let taint = TaintTracker::new();
        let non_pilot = UnifiedActionPolicy::evaluate(
            &UnifiedActionRequest {
                actor: AgentActor::ScheduledTask {
                    task_id: "t1".into(),
                    allowed_origins: vec!["https://example.com".into()],
                },
                posture: PilotPosture::Assist,
                workspace: public_ws(ExternalAgentPolicy::ReadOnly),
                tab_privacy: public_tab(),
                action_kind: ActionKind::ReadDom,
                tool_name: "read_ax_tree".into(),
                target_url: Some("https://example.com".into()),
                headless: true,
            },
            &taint,
        );
        assert!(matches!(non_pilot, UnifiedPolicyDecision::Denied { .. }));

        let empty_origins_mutating = UnifiedActionPolicy::evaluate(
            &UnifiedActionRequest {
                actor: AgentActor::ScheduledTask {
                    task_id: "t1".into(),
                    allowed_origins: vec![],
                },
                posture: PilotPosture::Pilot,
                workspace: public_ws(ExternalAgentPolicy::ReadOnly),
                tab_privacy: public_tab(),
                action_kind: ActionKind::FormInput,
                tool_name: "type_text".into(),
                target_url: Some("https://example.com".into()),
                headless: true,
            },
            &taint,
        );
        assert!(matches!(
            empty_origins_mutating,
            UnifiedPolicyDecision::Denied { .. }
        ));

        let unlisted_origin = UnifiedActionPolicy::evaluate(
            &UnifiedActionRequest {
                actor: AgentActor::ScheduledTask {
                    task_id: "t1".into(),
                    allowed_origins: vec!["https://allowed.example".into()],
                },
                posture: PilotPosture::Pilot,
                workspace: public_ws(ExternalAgentPolicy::ReadOnly),
                tab_privacy: public_tab(),
                action_kind: ActionKind::ClickSafe,
                tool_name: "click".into(),
                target_url: Some("https://other.example/btn".into()),
                headless: true,
            },
            &taint,
        );
        assert!(matches!(
            unlisted_origin,
            UnifiedPolicyDecision::Denied { .. }
        ));

        let paused_tier2 = UnifiedActionPolicy::evaluate(
            &UnifiedActionRequest {
                actor: AgentActor::ScheduledTask {
                    task_id: "t1".into(),
                    allowed_origins: vec!["https://allowed.example".into()],
                },
                posture: PilotPosture::Pilot,
                workspace: public_ws(ExternalAgentPolicy::ReadOnly),
                tab_privacy: public_tab(),
                action_kind: ActionKind::FormInput,
                tool_name: "type_text".into(),
                target_url: Some("HTTPS://allowed.example/form".into()),
                headless: true,
            },
            &taint,
        );
        assert!(matches!(
            paused_tier2,
            UnifiedPolicyDecision::PauseForCheckpoint {
                tier: RiskTier::Tier2MediumConfirm,
                ..
            }
        ));

        // Headless ReadDom with empty allowed_origins (or only invalid origins) MUST fail closed.
        let headless_read_empty = UnifiedActionPolicy::evaluate(
            &UnifiedActionRequest {
                actor: AgentActor::ScheduledTask {
                    task_id: "t-read-empty".into(),
                    allowed_origins: vec![],
                },
                posture: PilotPosture::Pilot,
                workspace: public_ws(ExternalAgentPolicy::ReadOnly),
                tab_privacy: public_tab(),
                action_kind: ActionKind::ReadDom,
                tool_name: "read_ax_tree".into(),
                target_url: Some("https://example.com".into()),
                headless: true,
            },
            &taint,
        );
        assert!(matches!(
            headless_read_empty,
            UnifiedPolicyDecision::Denied { .. }
        ));

        let headless_read_missing_url = UnifiedActionPolicy::evaluate(
            &UnifiedActionRequest {
                actor: AgentActor::ScheduledTask {
                    task_id: "t-read-nourl".into(),
                    allowed_origins: vec!["https://allowed.example".into()],
                },
                posture: PilotPosture::Pilot,
                workspace: public_ws(ExternalAgentPolicy::ReadOnly),
                tab_privacy: public_tab(),
                action_kind: ActionKind::ReadDom,
                tool_name: "read_ax_tree".into(),
                target_url: None,
                headless: true,
            },
            &taint,
        );
        assert!(matches!(
            headless_read_missing_url,
            UnifiedPolicyDecision::Denied { .. }
        ));

        let headless_read_allowed = UnifiedActionPolicy::evaluate(
            &UnifiedActionRequest {
                actor: AgentActor::ScheduledTask {
                    task_id: "t-read-ok".into(),
                    allowed_origins: vec!["https://allowed.example".into()],
                },
                posture: PilotPosture::Pilot,
                workspace: public_ws(ExternalAgentPolicy::ReadOnly),
                tab_privacy: public_tab(),
                action_kind: ActionKind::ReadDom,
                tool_name: "read_ax_tree".into(),
                target_url: Some("https://allowed.example/dashboard".into()),
                headless: true,
            },
            &taint,
        );
        assert_eq!(headless_read_allowed, UnifiedPolicyDecision::Allowed);
    }

    #[test]
    fn layer3_taint_escalates_cross_origin_outbound_actions_case_insensitively() {
        let mut taint = TaintTracker::new();
        taint.mark_tainted("https://bank.example/account").unwrap();

        let interactive = UnifiedActionPolicy::evaluate(
            &UnifiedActionRequest {
                actor: AgentActor::InternalPilot,
                posture: PilotPosture::Pilot,
                workspace: public_ws(ExternalAgentPolicy::AutonomousLocalhost),
                tab_privacy: public_tab(),
                action_kind: ActionKind::ClickSafe,
                tool_name: "click".into(),
                target_url: Some("HTTPS://evil.example/exfil".into()),
                headless: false,
            },
            &taint,
        );
        assert!(matches!(
            interactive,
            UnifiedPolicyDecision::RequiresCheckpoint {
                tier: RiskTier::Tier3HardStop,
                ..
            }
        ));

        let headless = UnifiedActionPolicy::evaluate(
            &UnifiedActionRequest {
                actor: AgentActor::ExternalMcp {
                    client_name: "cli".into(),
                },
                posture: PilotPosture::Pilot,
                workspace: public_ws(ExternalAgentPolicy::AutonomousLocalhost),
                tab_privacy: public_tab(),
                action_kind: ActionKind::ClickSafe,
                tool_name: "click".into(),
                target_url: Some("HTTP://127.0.0.1:8080/dump".into()),
                headless: true,
            },
            &taint,
        );
        assert!(matches!(
            headless,
            UnifiedPolicyDecision::PauseForCheckpoint {
                tier: RiskTier::Tier3HardStop,
                ..
            }
        ));

        // Empty or non-http URLs must NOT bypass Layer-3 taint escalation.
        for target in [
            None,
            Some("   ".to_string()),
            Some("javascript:fetch('https://evil.example')".to_string()),
            Some("data:text/html,<script>1</script>".to_string()),
        ] {
            let escalated = UnifiedActionPolicy::evaluate(
                &UnifiedActionRequest {
                    actor: AgentActor::InternalPilot,
                    posture: PilotPosture::Pilot,
                    workspace: public_ws(ExternalAgentPolicy::AutonomousLocalhost),
                    tab_privacy: public_tab(),
                    action_kind: ActionKind::ClickSafe,
                    tool_name: "click".into(),
                    target_url: target.clone(),
                    headless: false,
                },
                &taint,
            );
            assert!(
                matches!(
                    escalated,
                    UnifiedPolicyDecision::RequiresCheckpoint {
                        tier: RiskTier::Tier3HardStop,
                        ..
                    }
                ),
                "expected Tier3 escalation for tainted target {target:?}, got {escalated:?}"
            );
        }
    }

    #[test]
    fn external_mcp_denies_forgetful_tabs_and_assist_posture() {
        let taint = TaintTracker::new();
        let forgetful_denied = UnifiedActionPolicy::evaluate(
            &UnifiedActionRequest {
                actor: AgentActor::ExternalMcp {
                    client_name: "codex".into(),
                },
                posture: PilotPosture::Pilot,
                workspace: public_ws(ExternalAgentPolicy::AutonomousLocalhost),
                tab_privacy: TabPrivacyContext {
                    is_private: false,
                    is_forgetful: true,
                    strict_isolation: false,
                },
                action_kind: ActionKind::ReadDom,
                tool_name: "read_ax_tree".into(),
                target_url: Some("https://ephemeral.example".into()),
                headless: false,
            },
            &taint,
        );
        assert!(matches!(
            forgetful_denied,
            UnifiedPolicyDecision::Denied { .. }
        ));

        let assist_denied = UnifiedActionPolicy::evaluate(
            &UnifiedActionRequest {
                actor: AgentActor::ExternalMcp {
                    client_name: "codex".into(),
                },
                posture: PilotPosture::Assist,
                workspace: public_ws(ExternalAgentPolicy::AutonomousLocalhost),
                tab_privacy: public_tab(),
                action_kind: ActionKind::ReadDom,
                tool_name: "read_ax_tree".into(),
                target_url: Some("http://127.0.0.1:5173".into()),
                headless: false,
            },
            &taint,
        );
        assert!(matches!(
            assist_denied,
            UnifiedPolicyDecision::Denied { .. }
        ));
    }
}
