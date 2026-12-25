use crate::checkpoints::{classify_action, ActionKind, RiskTier};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use url::Url;

/// Canonical filename for the live MCP IPC discovery file inside `<data_dir>`.
pub const MCP_BRIDGE_FILE_NAME: &str = "mcp-bridge.json";

/// Session discovery metadata written atomically to `<data_dir>/mcp-bridge.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpBridgeConfig {
    /// Discovery schema version (currently `1`).
    pub version: u32,
    /// Named Pipe path (Windows) or Unix domain socket path.
    pub pipe_path: String,
    /// Ephemeral per-session CSPRNG bearer token.
    pub token: String,
    /// Owning `aether-browser` process ID.
    pub pid: u32,
    /// Owning browser data directory.
    #[serde(default)]
    pub data_dir: String,
    /// Unix timestamp (milliseconds) when the bridge file was created.
    #[serde(default)]
    pub created_at_ms: u64,
}

/// Wire error payload returned inside [`McpBridgeResponse`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpBridgeError {
    /// JSON-RPC / Aether bridge error code.
    pub code: i64,
    /// Human-readable error message.
    pub message: String,
    /// Optional structured error details (e.g. required risk tier).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

/// Wire response envelope serialized as a single JSON line across the local MCP bridge.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpBridgeResponse {
    /// Request correlation identifier.
    pub id: Value,
    /// `true` when the call succeeded.
    pub ok: bool,
    /// Structured result payload when `ok` is `true`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    /// Error object when `ok` is `false`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<McpBridgeError>,
}

impl McpBridgeResponse {
    /// Constructs a successful bridge response correlated to `id`.
    pub fn ok(id: Value, result: Value) -> Self {
        Self {
            id,
            ok: true,
            result: Some(result),
            error: None,
        }
    }

    /// Constructs a failed bridge response correlated to `id`.
    pub fn err(id: Value, code: i64, message: impl Into<String>, data: Option<Value>) -> Self {
        Self {
            id,
            ok: false,
            result: None,
            error: Some(McpBridgeError {
                code,
                message: message.into(),
                data,
            }),
        }
    }
}

/// Parses a workspace's configured `external_agent_policy` string into [`ExternalAgentPolicy`].
pub fn parse_external_agent_policy(raw: &str) -> ExternalAgentPolicy {
    match raw.trim().to_ascii_lowercase().as_str() {
        "blocked" => ExternalAgentPolicy::Blocked,
        "interactive" | "interactive-with-checkpoints" | "interactive_with_checkpoints" => {
            ExternalAgentPolicy::InteractiveWithCheckpoints
        }
        "autonomous-localhost" | "autonomous_localhost" | "localhost" => {
            ExternalAgentPolicy::AutonomousLocalhost
        }
        _ => ExternalAgentPolicy::ReadOnly,
    }
}

/// Computes the canonical 32-byte target hash binding [`crate::CheckpointGrant`]s for CLI/MCP actions.
pub fn compute_action_target_hash(target: &str) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(b"aether-cli:target:v1:");
    hasher.update(target.as_bytes());
    hasher.finalize().into()
}

/// Workspace permission policy governing external coding agents (`aether` CLI & `aether-mcp`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ExternalAgentPolicy {
    /// All external agent access is hard-blocked (mandatory for Private/Strict workspaces).
    Blocked,
    /// Only read-only inspection (`ax-tree`, `console`, `network`, `tabs-list`, `screenshot`).
    ReadOnly,
    /// Mutating commands allowed only after interactive HITL checkpoint approval.
    InteractiveWithCheckpoints,
    /// Autonomous mutations allowed for `localhost`/`127.0.0.1`/`[::1]`; HTTPS still gated by checkpoints.
    AutonomousLocalhost,
}

/// Workspace context passed to [`McpCommandRouter::authorize`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspacePolicyContext {
    /// Ephemeral private workspace.
    pub is_private: bool,
    /// Strict-isolation workspace.
    pub strict_isolation: bool,
    /// User-configured workspace external agent policy.
    pub configured_policy: ExternalAgentPolicy,
}

impl WorkspacePolicyContext {
    /// Returns the enforced policy. Private and Strict workspaces are hardcoded to [`ExternalAgentPolicy::Blocked`].
    pub fn effective_policy(&self) -> ExternalAgentPolicy {
        if self.is_private || self.strict_isolation {
            ExternalAgentPolicy::Blocked
        } else {
            self.configured_policy
        }
    }
}

/// Scoped `aether` CLI and `aether-mcp` server commands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum AetherCliCommand {
    /// Inspect sanitized AX-tree for a tab (`aether ax-tree`).
    AxTree {
        /// Target tab ID.
        tab_id: String,
    },
    /// Stream/read recent console logs (`aether console`).
    Console {
        /// Target tab ID.
        tab_id: String,
    },
    /// Inspect network log entries (`aether network`).
    Network {
        /// Target tab ID.
        tab_id: String,
    },
    /// List non-private tabs in the workspace.
    TabsList,
    /// Capture viewport screenshot.
    Screenshot {
        /// Target tab ID.
        tab_id: String,
    },
    /// Click an ephemeral handle (`aether click <eN>`).
    Click {
        /// Target tab ID.
        tab_id: String,
        /// Ephemeral AX handle (`e1`, `e2`, ...).
        handle: String,
        /// Current page URL of the tab.
        page_url: String,
        /// Action classification (e.g. `ClickSafe` vs `FormSubmit` / `DeleteResource`).
        action_kind: ActionKind,
    },
    /// Type text into an ephemeral handle.
    Type {
        /// Target tab ID.
        tab_id: String,
        /// Ephemeral AX handle.
        handle: String,
        /// Text to input.
        text: String,
        /// Current page URL of the tab.
        page_url: String,
    },
    /// Navigate a tab to `url`.
    Navigate {
        /// Target tab ID.
        tab_id: String,
        /// Destination URL.
        url: String,
    },
}

/// Authorization outcome returned by [`McpCommandRouter`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum McpDecision {
    /// Command may execute immediately.
    Allowed,
    /// Command requires a signed HITL checkpoint before execution.
    RequiresCheckpoint {
        /// Risk tier requiring confirmation.
        tier: RiskTier,
        /// Explanation shown in the privileged shell dialog.
        reason: String,
    },
    /// Command is denied by workspace policy.
    Denied {
        /// Reason for denial.
        reason: String,
    },
}

/// Scoped command router enforcing workspace policies on `aether` CLI and `aether-mcp`.
#[derive(Debug, Default)]
pub struct McpCommandRouter;

impl McpCommandRouter {
    /// Evaluates whether `cmd` is allowed under `ctx`.
    pub fn authorize(ctx: &WorkspacePolicyContext, cmd: &AetherCliCommand) -> McpDecision {
        let policy = ctx.effective_policy();
        if policy == ExternalAgentPolicy::Blocked {
            return McpDecision::Denied {
                reason: "external agents are blocked in Private, Strict, or Blocked workspaces"
                    .to_string(),
            };
        }

        let (is_read_only, target_url, action_kind) = match cmd {
            AetherCliCommand::AxTree { .. }
            | AetherCliCommand::Console { .. }
            | AetherCliCommand::Network { .. }
            | AetherCliCommand::TabsList
            | AetherCliCommand::Screenshot { .. } => (true, None, ActionKind::ReadDom),
            AetherCliCommand::Click {
                page_url,
                action_kind,
                ..
            } => (false, Some(page_url.as_str()), *action_kind),
            AetherCliCommand::Type { page_url, .. } => {
                (false, Some(page_url.as_str()), ActionKind::FormInput)
            }
            AetherCliCommand::Navigate { url, .. } => {
                (false, Some(url.as_str()), ActionKind::NavigateCrossOrigin)
            }
        };

        if is_read_only {
            return McpDecision::Allowed;
        }

        match policy {
            ExternalAgentPolicy::Blocked => McpDecision::Denied {
                reason: "external agents blocked".to_string(),
            },
            ExternalAgentPolicy::ReadOnly => McpDecision::Denied {
                reason: "workspace policy is ReadOnly; mutating commands are forbidden".to_string(),
            },
            ExternalAgentPolicy::InteractiveWithCheckpoints => McpDecision::RequiresCheckpoint {
                tier: classify_action(action_kind).max(RiskTier::Tier2MediumConfirm),
                reason:
                    "InteractiveWithCheckpoints policy requires HITL confirmation for mutations"
                        .to_string(),
            },
            ExternalAgentPolicy::AutonomousLocalhost => {
                let tier = classify_action(action_kind);
                let is_local = target_url.is_some_and(is_loopback_http_url);
                if is_local && tier < RiskTier::Tier3HardStop {
                    McpDecision::Allowed
                } else if !is_local {
                    McpDecision::RequiresCheckpoint {
                        tier: tier.max(RiskTier::Tier2MediumConfirm),
                        reason:
                            "AutonomousLocalhost requires HITL checkpoint for non-localhost origins"
                                .to_string(),
                    }
                } else {
                    McpDecision::RequiresCheckpoint {
                        tier,
                        reason:
                            "Tier-3 hard-stop action requires HITL checkpoint even on localhost"
                                .to_string(),
                    }
                }
            }
        }
    }
}

/// Returns `true` if `raw_url` uses `http`/`https`, contains no userinfo/control/backslash
/// obfuscation, and strictly targets loopback (`127.0.0.1`, `::1`, or `localhost` resolving
/// solely to loopback addresses).
pub fn is_loopback_http_url(raw_url: &str) -> bool {
    let trimmed = raw_url.trim();
    if trimmed.is_empty()
        || trimmed.chars().any(char::is_control)
        || trimmed.contains('\\')
    {
        return false;
    }
    let Ok(parsed) = Url::parse(trimmed) else {
        return false;
    };
    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return false;
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return false;
    }
    match parsed.host() {
        Some(url::Host::Ipv4(ip)) => ip == std::net::Ipv4Addr::LOCALHOST,
        Some(url::Host::Ipv6(ip)) => ip == std::net::Ipv6Addr::LOCALHOST,
        Some(url::Host::Domain(domain)) => {
            if !domain.eq_ignore_ascii_case("localhost") {
                return false;
            }
            // Reject hosts-file poisoning where `localhost` resolves to a non-loopback address.
            use std::net::ToSocketAddrs;
            let port = parsed.port_or_known_default().unwrap_or(80);
            let Ok(addrs) = (domain, port).to_socket_addrs() else {
                return false;
            };
            let mut saw_any = false;
            for addr in addrs {
                saw_any = true;
                if !addr.ip().is_loopback() {
                    return false;
                }
            }
            saw_any
        }
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loopback_http_url_rejects_userinfo_backslash_and_non_loopback() {
        assert!(is_loopback_http_url("http://127.0.0.1:5173/app"));
        assert!(is_loopback_http_url("https://[::1]:3000/"));
        assert!(is_loopback_http_url("http://localhost:8080/api"));
        assert!(!is_loopback_http_url("http://user:pass@127.0.0.1:5173/"));
        assert!(!is_loopback_http_url("http://127.0.0.1\\@evil.example/"));
        assert!(!is_loopback_http_url("http://localhost./"));
        assert!(!is_loopback_http_url("http://127.0.0.2/"));
        assert!(!is_loopback_http_url("ftp://127.0.0.1/file"));
    }
}
