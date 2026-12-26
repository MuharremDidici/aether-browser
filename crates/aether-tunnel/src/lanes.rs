use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::RwLock;

#[cfg(not(feature = "tor"))]
use crate::tor::IsolationToken;
#[cfg(feature = "tor")]
use arti_client::IsolationToken;
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine as _;
use serde::{Deserialize, Serialize};

use crate::security::{
    is_cloud_metadata_target, is_lan_or_local_host, is_valid_hostname, validate_non_tor_target,
    validate_tor_target, SecurityError,
};
use crate::tor::parse_exit_country;
use crate::upstream::{parse_upstream_proxy_url, sanitize_upstream_proxy_url};
use crate::TunnelMode;
use aether_core::net::is_ssrf_blocked_ip;

/// Canonical error message returned whenever a caller attempts to enable the unimplemented
/// WireGuard workspace route mode.
pub const WIREGUARD_UNIMPLEMENTED_ERR: &str =
    "WireGuard workspace route mode is not implemented yet; choose direct, doh3-only, dpi-ech-bypass, tor, or custom-proxy.";

/// Rejects unsupported workspace route modes (currently `WireGuard`) so all entry points
/// fail closed with the same canonical error.
pub fn validate_supported_route_mode(
    mode: WorkspaceRouteMode,
) -> Result<WorkspaceRouteMode, String> {
    if mode == WorkspaceRouteMode::WireGuard {
        return Err(WIREGUARD_UNIMPLEMENTED_ERR.to_string());
    }
    Ok(mode)
}

const MAX_WORKSPACE_BINDINGS: usize = 256;
const MAX_WORKSPACE_ISOLATION_ENTRIES: usize = 4096;

/// Per-workspace network transport lane mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WorkspaceRouteMode {
    /// Direct TCP/QUIC transport without tunnel proxying.
    #[default]
    Direct,
    /// Encrypted DNS using HTTP/1.1 DoH over TLS with strict certificate validation and direct
    /// transport. (Variant name is retained for config compatibility; DoH3/DoQ and TLS ECH wire
    /// encryption are not yet wired into outbound connectors.)
    Doh3Only,
    /// Plaintext TLS ClientHello SNI-splitting DPI mitigation + HTTP/1.1 DoH over TLS.
    /// (Variant name is retained for config compatibility; `EchConfigCache` stores validated
    /// HTTPS/SVCB ECH configs, while TLS ECH wire encryption and DoH3/DoQ are not yet wired.)
    DpiEchBypass,
    /// Embedded Arti/Tor circuit isolation + remote exit DNS + `.onion` v3.
    Tor,
    /// Unimplemented placeholder for a future userspace WireGuard exit lane; rejected fail-closed
    /// by `validate_supported_route_mode()` and `WorkspaceRoutePolicy::sanitized()`.
    WireGuard,
    /// User-configured SOCKS5 / HTTPS upstream proxy lane.
    CustomProxy,
}

impl WorkspaceRouteMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Direct => "direct",
            Self::Doh3Only => "doh3-only",
            Self::DpiEchBypass => "dpi-ech-bypass",
            Self::Tor => "tor",
            Self::WireGuard => "wire-guard",
            Self::CustomProxy => "custom-proxy",
        }
    }

    pub fn parse_str(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "direct" | "off" => Some(Self::Direct),
            "doh3-only" | "doh3" | "doh" => Some(Self::Doh3Only),
            "dpi-ech-bypass" | "dpi" | "fast-dpi" | "fastdpi" | "ech" => Some(Self::DpiEchBypass),
            "tor" => Some(Self::Tor),
            "wire-guard" | "wireguard" | "wg" => Some(Self::WireGuard),
            "custom-proxy" | "proxy" | "socks5" => Some(Self::CustomProxy),
            _ => None,
        }
    }

    /// Maps the workspace lane mode onto the legacy global `TunnelMode` switchboard variant.
    pub fn to_tunnel_mode(&self) -> TunnelMode {
        match self {
            Self::Direct => TunnelMode::Off,
            Self::Doh3Only => TunnelMode::Doh,
            Self::DpiEchBypass => TunnelMode::FastDpi,
            Self::Tor => TunnelMode::Tor,
            Self::WireGuard | Self::CustomProxy => TunnelMode::Proxy,
        }
    }

    /// Returns `true` when this lane enforces fail-closed WebRTC non-proxied UDP blocking.
    pub const fn requires_fail_closed_webrtc(&self) -> bool {
        matches!(self, Self::Tor | Self::WireGuard)
    }

    /// Returns `true` when this lane enforces fail-closed SSRF / LAN blocking by default.
    pub const fn requires_fail_closed_ssrf(&self) -> bool {
        matches!(self, Self::Tor | Self::WireGuard)
    }

    /// Returns `true` when this lane must never silently fall back to direct ISP routing.
    pub const fn is_fail_closed_by_default(&self) -> bool {
        !matches!(self, Self::Direct)
    }
}

/// WebRTC IP handling policy enforced on the browser engine context for a workspace.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WebRtcIpPolicy {
    #[default]
    Default,
    /// Forces `disable_non_proxied_udp` so ICE/STUN never leaks local/ISP IPs outside the lane.
    DisableNonProxiedUdp,
}

/// Canonical per-workspace routing, isolation, and fail-closed security policy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceRoutePolicy {
    pub workspace_id: String,
    pub mode: WorkspaceRouteMode,
    pub isolation_key: String,
    pub block_lan_ssrf: bool,
    pub disable_non_proxied_udp: bool,
    pub fail_closed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom_proxy_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tor_exit_country: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lane_port: Option<u16>,
}

impl WorkspaceRoutePolicy {
    /// Constructs a new `WorkspaceRoutePolicy` with safe fail-closed defaults for `mode`.
    pub fn new(workspace_id: impl AsRef<str>, mode: WorkspaceRouteMode) -> Result<Self, String> {
        let normalized_id = normalize_workspace_id(workspace_id.as_ref())?;
        let isolation_key = isolation_key_for_workspace(&normalized_id);
        Ok(Self {
            workspace_id: normalized_id,
            mode,
            isolation_key,
            block_lan_ssrf: true,
            disable_non_proxied_udp: mode.requires_fail_closed_webrtc(),
            fail_closed: mode.is_fail_closed_by_default(),
            custom_proxy_url: None,
            tor_exit_country: None,
            lane_port: None,
        })
    }

    /// Normalizes fields and enforces mandatory fail-closed invariants for Tor/WireGuard lanes.
    /// Rejects unimplemented `WireGuard` lanes fail-closed so callers can never fall through to
    /// an unrelated global upstream proxy.
    pub fn sanitized(mut self) -> Result<Self, String> {
        validate_supported_route_mode(self.mode)?;
        self.workspace_id = normalize_workspace_id(&self.workspace_id)?;
        self.isolation_key = isolation_key_for_workspace(&self.workspace_id);

        if self.mode.requires_fail_closed_ssrf() {
            self.block_lan_ssrf = true;
        }
        if self.mode.requires_fail_closed_webrtc() {
            self.disable_non_proxied_udp = true;
        }
        if self.mode.is_fail_closed_by_default() {
            self.fail_closed = true;
        }

        if let Some(ref raw_proxy) = self.custom_proxy_url {
            let trimmed = raw_proxy.trim();
            if trimmed.is_empty() {
                self.custom_proxy_url = None;
            } else {
                let clean = sanitize_upstream_proxy_url(trimmed);
                if clean.is_empty() {
                    return Err("invalid custom proxy URL for workspace lane".into());
                }
                let parsed = parse_upstream_proxy_url(&clean)?;
                if is_cloud_metadata_target(&parsed.host)
                    || (self.block_lan_ssrf && is_lan_or_local_host(&parsed.host))
                {
                    return Err(
                        "custom proxy URL cannot target loopback, LAN, or cloud metadata".into(),
                    );
                }
                self.custom_proxy_url = Some(clean);
            }
        }
        if self.mode == WorkspaceRouteMode::CustomProxy && self.custom_proxy_url.is_none() {
            return Err("custom-proxy workspace lane requires a valid custom_proxy_url".into());
        }

        if let Some(ref cc_raw) = self.tor_exit_country {
            let cc = parse_exit_country(cc_raw)?;
            self.tor_exit_country = if cc.is_empty() { None } else { Some(cc) };
        }

        if matches!(self.lane_port, Some(0)) {
            self.lane_port = None;
        }

        Ok(self)
    }

    /// Returns the per-workspace proxy username (`ws-<id>`) for `Proxy-Authorization` lane binding.
    pub fn proxy_auth_username(&self) -> &str {
        &self.isolation_key
    }

    /// Returns the WebRTC IP handling policy required for this workspace lane.
    pub fn webrtc_policy(&self) -> WebRtcIpPolicy {
        if self.disable_non_proxied_udp || self.mode.requires_fail_closed_webrtc() {
            WebRtcIpPolicy::DisableNonProxiedUdp
        } else {
            WebRtcIpPolicy::Default
        }
    }

    /// Returns `true` when this workspace is allowed to connect without a tunnel.
    pub fn allows_direct_fallback(&self) -> bool {
        self.mode == WorkspaceRouteMode::Direct && !self.fail_closed
    }

    /// Validates an outbound target `(host, port)` against this workspace's SSRF, `.onion`,
    /// and fail-closed lane policies before any socket or DNS operation occurs.
    pub fn validate_target(&self, host: &str, port: u16) -> Result<(), SecurityError> {
        if self.mode == WorkspaceRouteMode::Tor {
            return validate_tor_target(host, port, self.block_lan_ssrf);
        }

        if port == 0 {
            return Err(SecurityError::InvalidTarget("port 0 is not allowed".into()));
        }

        validate_non_tor_target(host)?;

        let clean = host
            .trim()
            .trim_start_matches('[')
            .trim_end_matches(']')
            .trim_end_matches('.');
        if clean.is_empty() {
            return Err(SecurityError::InvalidTarget("empty target host".into()));
        }

        if let Ok(ip) = clean.parse::<IpAddr>() {
            if is_cloud_metadata_target(clean) || (self.block_lan_ssrf && is_ssrf_blocked_ip(ip)) {
                return Err(SecurityError::BlockedTarget(
                    "target IP blocked by workspace SSRF fail-closed policy".into(),
                ));
            }
            return Ok(());
        }

        if !is_valid_hostname(clean) {
            return Err(SecurityError::InvalidTarget(
                "invalid target hostname".into(),
            ));
        }

        if is_cloud_metadata_target(clean) || (self.block_lan_ssrf && is_lan_or_local_host(clean)) {
            return Err(SecurityError::BlockedTarget(
                "local/LAN or cloud metadata host blocked by workspace SSRF fail-closed policy"
                    .into(),
            ));
        }

        Ok(())
    }
}

/// Manages simultaneous per-workspace route bindings, `ws-<id>` isolation keys,
/// per-workspace Arti `IsolationToken`s, and SSRF/WebRTC fail-closed policies.
pub struct WorkspaceLaneRouter {
    bindings: RwLock<HashMap<String, WorkspaceRoutePolicy>>,
    fail_closed_workspaces: RwLock<HashMap<String, String>>,
    workspace_tokens: RwLock<HashMap<String, IsolationToken>>,
    site_tokens: RwLock<HashMap<(String, String), IsolationToken>>,
    lane_ports: RwLock<HashMap<WorkspaceRouteMode, u16>>,
    circuit_epoch: AtomicU64,
}

impl Default for WorkspaceLaneRouter {
    fn default() -> Self {
        Self::new()
    }
}

impl WorkspaceLaneRouter {
    pub fn new() -> Self {
        Self {
            bindings: RwLock::new(HashMap::new()),
            fail_closed_workspaces: RwLock::new(HashMap::new()),
            workspace_tokens: RwLock::new(HashMap::new()),
            site_tokens: RwLock::new(HashMap::new()),
            lane_ports: RwLock::new(HashMap::new()),
            circuit_epoch: AtomicU64::new(1),
        }
    }

    /// Marks `workspace_id` as fail-closed blocked (never falling back to `Direct` clearnet)
    /// until explicitly rebound with a valid policy or unbound.
    pub fn bind_blocked_workspace(
        &self,
        workspace_id: &str,
        reason: impl Into<String>,
    ) -> Result<(), String> {
        let id = normalize_workspace_id(workspace_id)?;
        let reason_str = reason.into();
        if let Ok(mut guard) = self.bindings.write() {
            guard.remove(&id);
        }
        if let Ok(mut blocked) = self.fail_closed_workspaces.write() {
            if blocked.len() >= MAX_WORKSPACE_BINDINGS && !blocked.contains_key(&id) {
                return Err(format!(
                    "workspace lane binding limit ({MAX_WORKSPACE_BINDINGS}) reached"
                ));
            }
            blocked.insert(id.clone(), reason_str);
        }
        self.clear_workspace_tokens(&id);
        Ok(())
    }

    /// Returns the fail-closed block reason for `workspace_id`, if currently blocked.
    pub fn blocked_reason_for(&self, workspace_id: &str) -> Option<String> {
        let id = normalize_workspace_id(workspace_id).ok()?;
        self.fail_closed_workspaces.read().ok()?.get(&id).cloned()
    }

    /// Returns the fail-closed block reason for an exact workspace ID decoded from `ws-<id>`.
    pub fn blocked_reason_for_isolation_id(&self, extracted_id: &str) -> Option<String> {
        self.blocked_reason_for(extracted_id)
    }

    /// Lists all fail-closed blocked `(workspace_id, reason)` entries, sorted by `workspace_id`.
    pub fn blocked_workspaces(&self) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = self
            .fail_closed_workspaces
            .read()
            .map(|g| g.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
            .unwrap_or_default();
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    }

    /// Registers or updates a workspace route binding after validating invariants.
    pub fn bind_workspace(
        &self,
        policy: WorkspaceRoutePolicy,
    ) -> Result<WorkspaceRoutePolicy, String> {
        let mut clean = policy.sanitized()?;
        if clean.lane_port.is_none() {
            clean.lane_port = self.lane_port_for_mode(clean.mode);
        }

        let prev_mode = self
            .bindings
            .read()
            .ok()
            .and_then(|g| g.get(&clean.workspace_id).map(|p| p.mode));

        if let Ok(mut guard) = self.bindings.write() {
            if guard.len() >= MAX_WORKSPACE_BINDINGS && !guard.contains_key(&clean.workspace_id) {
                return Err(format!(
                    "workspace lane binding limit ({MAX_WORKSPACE_BINDINGS}) reached"
                ));
            }
            guard.insert(clean.workspace_id.clone(), clean.clone());
        }
        if let Ok(mut blocked) = self.fail_closed_workspaces.write() {
            blocked.remove(&clean.workspace_id);
        }

        // Ensure an isolation token exists, rotating if the workspace switched privacy lanes.
        if prev_mode.is_some_and(|m| m != clean.mode) {
            self.rotate_workspace_circuit(&clean.workspace_id);
        } else {
            let _ = self.isolation_token_for(&clean.workspace_id);
        }

        Ok(clean)
    }

    /// Convenience helper to bind or switch a workspace to `mode` with fail-closed defaults.
    pub fn set_workspace_mode(
        &self,
        workspace_id: &str,
        mode: WorkspaceRouteMode,
    ) -> Result<WorkspaceRoutePolicy, String> {
        let policy = WorkspaceRoutePolicy::new(workspace_id, mode)?;
        self.bind_workspace(policy)
    }

    /// Removes a workspace route binding and purges its cached circuit isolation tokens.
    pub fn unbind_workspace(&self, workspace_id: &str) -> bool {
        let Ok(id) = normalize_workspace_id(workspace_id) else {
            return false;
        };
        let removed_binding = self
            .bindings
            .write()
            .map(|mut g| g.remove(&id).is_some())
            .unwrap_or(false);
        let removed_blocked = self
            .fail_closed_workspaces
            .write()
            .map(|mut g| g.remove(&id).is_some())
            .unwrap_or(false);
        self.clear_workspace_tokens(&id);
        removed_binding || removed_blocked
    }

    /// Returns the explicit route binding for `workspace_id`, if registered.
    pub fn get_policy(&self, workspace_id: &str) -> Option<WorkspaceRoutePolicy> {
        let id = normalize_workspace_id(workspace_id).ok()?;
        let mut policy = self.bindings.read().ok()?.get(&id)?.clone();
        if policy.lane_port.is_none() {
            policy.lane_port = self.lane_port_for_mode(policy.mode);
        }
        Some(policy)
    }

    /// Resolves an explicit workspace route binding from the exact workspace identifier decoded
    /// out of a `Proxy-Authorization` `ws-<id>` username (e.g. `"ws-work"` from `"ws-ws-work"`,
    /// or `"work"` from `"ws-work"`). Never falls back across `"ws-"` boundaries so distinct
    /// workspaces `"work"` and `"ws-work"` (or `"default"` and `"ws-default"`) cannot collide.
    pub fn get_policy_for_isolation_id(&self, extracted_id: &str) -> Option<WorkspaceRoutePolicy> {
        let id = normalize_workspace_id(extracted_id).ok()?;
        self.get_policy(&id)
    }

    /// Returns `true` when at least one workspace has an explicit non-`Direct` lane bound
    /// or is marked fail-closed blocked.
    pub fn has_active_non_direct_lane(&self) -> bool {
        let any_bound = self
            .bindings
            .read()
            .map(|g| g.values().any(|p| p.mode != WorkspaceRouteMode::Direct))
            .unwrap_or(true);
        let any_blocked = self
            .fail_closed_workspaces
            .read()
            .map(|g| !g.is_empty())
            .unwrap_or(true);
        any_bound || any_blocked
    }

    /// Returns `true` when at least one workspace has an explicit `Tor` or `CustomProxy` lane bound
    /// or is marked fail-closed blocked.
    pub fn has_active_tor_or_proxy_lane(&self) -> bool {
        let any_bound = self
            .bindings
            .read()
            .map(|g| {
                g.values().any(|p| {
                    matches!(
                        p.mode,
                        WorkspaceRouteMode::Tor | WorkspaceRouteMode::CustomProxy
                    )
                })
            })
            .unwrap_or(true);
        let any_blocked = self
            .fail_closed_workspaces
            .read()
            .map(|g| !g.is_empty())
            .unwrap_or(true);
        any_bound || any_blocked
    }

    /// Returns `true` when at least one workspace has an explicit binding for `mode`.
    pub fn has_active_mode(&self, mode: WorkspaceRouteMode) -> bool {
        self.bindings
            .read()
            .map(|g| g.values().any(|p| p.mode == mode))
            .unwrap_or(false)
    }

    /// Returns the effective `WorkspaceRoutePolicy` for `workspace_id`, returning a fail-closed
    /// blocked policy if hydration failed, or a safe `Direct` policy (`block_lan_ssrf = true`)
    /// if not explicitly bound.
    pub fn policy_for(&self, workspace_id: &str) -> WorkspaceRoutePolicy {
        if self.blocked_reason_for(workspace_id).is_some() {
            let norm = normalize_workspace_id(workspace_id).unwrap_or_else(|_| "default".into());
            let iso = isolation_key_for_workspace(&norm);
            return WorkspaceRoutePolicy {
                workspace_id: norm,
                mode: WorkspaceRouteMode::CustomProxy,
                isolation_key: iso,
                block_lan_ssrf: true,
                disable_non_proxied_udp: true,
                fail_closed: true,
                custom_proxy_url: None,
                tor_exit_country: None,
                lane_port: self.lane_port_for_mode(WorkspaceRouteMode::CustomProxy),
            };
        }
        if let Some(bound) = self.get_policy(workspace_id) {
            return bound;
        }
        WorkspaceRoutePolicy::new(workspace_id, WorkspaceRouteMode::Direct).unwrap_or_else(|_| {
            WorkspaceRoutePolicy {
                workspace_id: "default".into(),
                mode: WorkspaceRouteMode::Direct,
                isolation_key: "ws-default".into(),
                block_lan_ssrf: true,
                disable_non_proxied_udp: false,
                fail_closed: false,
                custom_proxy_url: None,
                tor_exit_country: None,
                lane_port: self.lane_port_for_mode(WorkspaceRouteMode::Direct),
            }
        })
    }

    /// Returns the canonical `ws-<id>` circuit/proxy isolation key for `workspace_id`.
    pub fn isolation_key_for(&self, workspace_id: &str) -> String {
        normalize_workspace_id(workspace_id)
            .map(|id| isolation_key_for_workspace(&id))
            .unwrap_or_else(|_| "ws-default".into())
    }

    /// Returns the workspace-scoped `IsolationToken` (`ws-<id>`), allocating one if absent.
    pub fn isolation_token_for(&self, workspace_id: &str) -> IsolationToken {
        let key = self.isolation_key_for(workspace_id);
        if let Ok(guard) = self.workspace_tokens.read() {
            if let Some(&tok) = guard.get(&key) {
                return tok;
            }
        }
        if let Ok(mut guard) = self.workspace_tokens.write() {
            if let Some(&tok) = guard.get(&key) {
                return tok;
            }
            if guard.len() >= MAX_WORKSPACE_ISOLATION_ENTRIES {
                // Evict a bounded quarter of entries instead of resetting every workspace token.
                let evict_count = (MAX_WORKSPACE_ISOLATION_ENTRIES / 4).max(1);
                let to_remove: Vec<_> = guard.keys().take(evict_count).cloned().collect();
                for k in to_remove {
                    guard.remove(&k);
                }
            }
            let tok = IsolationToken::new();
            guard.insert(key, tok);
            return tok;
        }
        IsolationToken::new()
    }

    /// Returns an `IsolationToken` scoped jointly to `(ws-<id>, first_party_or_host)` so
    /// two workspaces visiting the same destination site never share Tor circuits.
    pub fn isolation_token_for_site(
        &self,
        workspace_id: &str,
        dest_host: &str,
        first_party: Option<&str>,
    ) -> IsolationToken {
        let ws_key = self.isolation_key_for(workspace_id);
        let site_key = normalize_site_key(dest_host, first_party);
        let composite = (ws_key, site_key);

        if let Ok(guard) = self.site_tokens.read() {
            if let Some(&tok) = guard.get(&composite) {
                return tok;
            }
        }
        if let Ok(mut guard) = self.site_tokens.write() {
            if let Some(&tok) = guard.get(&composite) {
                return tok;
            }
            if guard.len() >= MAX_WORKSPACE_ISOLATION_ENTRIES {
                // Evict a bounded quarter of entries instead of resetting every workspace token.
                let evict_count = (MAX_WORKSPACE_ISOLATION_ENTRIES / 4).max(1);
                let to_remove: Vec<_> = guard.keys().take(evict_count).cloned().collect();
                for k in to_remove {
                    guard.remove(&k);
                }
            }
            let tok = IsolationToken::new();
            guard.insert(composite, tok);
            return tok;
        }
        IsolationToken::new()
    }

    /// Rotates all circuit isolation tokens belonging to `workspace_id` without disturbing
    /// any other workspace's circuits.
    pub fn rotate_workspace_circuit(&self, workspace_id: &str) -> u64 {
        if let Ok(id) = normalize_workspace_id(workspace_id) {
            self.clear_workspace_tokens(&id);
        }
        self.circuit_epoch.fetch_add(1, Ordering::AcqRel) + 1
    }

    /// Rotates circuit isolation tokens across all workspaces.
    pub fn rotate_all_circuits(&self) -> u64 {
        if let Ok(mut guard) = self.workspace_tokens.write() {
            guard.clear();
        }
        if let Ok(mut guard) = self.site_tokens.write() {
            guard.clear();
        }
        self.circuit_epoch.fetch_add(1, Ordering::AcqRel) + 1
    }

    pub fn circuit_epoch(&self) -> u64 {
        self.circuit_epoch.load(Ordering::Acquire)
    }

    /// Associates a bound local loopback proxy port with a `WorkspaceRouteMode` lane.
    pub fn bind_lane_port(&self, mode: WorkspaceRouteMode, port: u16) {
        if let Ok(mut guard) = self.lane_ports.write() {
            if port == 0 {
                guard.remove(&mode);
            } else {
                guard.insert(mode, port);
            }
        }
    }

    pub fn lane_port_for_mode(&self, mode: WorkspaceRouteMode) -> Option<u16> {
        self.lane_ports
            .read()
            .ok()
            .and_then(|g| g.get(&mode).copied())
    }

    pub fn lane_port_for_workspace(&self, workspace_id: &str) -> Option<u16> {
        let policy = self.policy_for(workspace_id);
        policy
            .lane_port
            .or_else(|| self.lane_port_for_mode(policy.mode))
    }

    /// Enforces SSRF / LAN / `.onion` fail-closed rules for `workspace_id` against `(host, port)`.
    pub fn check_target_allowed(
        &self,
        workspace_id: &str,
        host: &str,
        port: u16,
    ) -> Result<(), SecurityError> {
        self.policy_for(workspace_id).validate_target(host, port)
    }

    /// Returns the WebRTC IP handling policy for `workspace_id`.
    pub fn webrtc_policy_for(&self, workspace_id: &str) -> WebRtcIpPolicy {
        self.policy_for(workspace_id).webrtc_policy()
    }

    /// Returns a snapshot of all registered workspace route policies, sorted by `workspace_id`.
    pub fn list_bindings(&self) -> Vec<WorkspaceRoutePolicy> {
        let mut out: Vec<WorkspaceRoutePolicy> = self
            .bindings
            .read()
            .map(|g| g.values().cloned().collect())
            .unwrap_or_default();
        out.sort_by(|a, b| a.workspace_id.cmp(&b.workspace_id));
        out
    }

    /// Returns the deduplicated set of active `WorkspaceRouteMode` lanes currently bound.
    pub fn active_lane_modes(&self) -> Vec<WorkspaceRouteMode> {
        let mut modes = Vec::new();
        if let Ok(guard) = self.bindings.read() {
            for policy in guard.values() {
                if !modes.contains(&policy.mode) {
                    modes.push(policy.mode);
                }
            }
        }
        modes
    }

    fn clear_workspace_tokens(&self, normalized_id: &str) {
        let ws_key = isolation_key_for_workspace(normalized_id);
        if let Ok(mut guard) = self.workspace_tokens.write() {
            guard.remove(&ws_key);
        }
        if let Ok(mut guard) = self.site_tokens.write() {
            guard.retain(|(wk, _), _| wk != &ws_key);
        }
    }
}

/// Parses a `ws-<id>` isolation username into the canonical workspace identifier `<id>`.
pub fn parse_workspace_isolation_key(username: &str) -> Option<String> {
    let trimmed = username.trim();
    let rest = trimmed
        .strip_prefix("ws-")
        .or_else(|| trimmed.strip_prefix("WS-"))?;
    normalize_workspace_id(rest).ok()
}

/// Extracts the `ws-<id>` workspace identifier from an HTTP `Proxy-Authorization: Basic <b64>`
/// header value (`<username>:<password>`), returning `None` if absent or malformed.
pub fn extract_workspace_from_proxy_auth_header(header_value: &str) -> Option<String> {
    let mut parts = header_value.trim().splitn(2, char::is_whitespace);
    let scheme = parts.next()?;
    let encoded = parts.next()?.trim();
    if !scheme.eq_ignore_ascii_case("basic") || encoded.is_empty() {
        return None;
    }
    let decoded_bytes = zeroize::Zeroizing::new(B64.decode(encoded).ok()?);
    let decoded = std::str::from_utf8(&decoded_bytes).ok()?;
    let username = decoded.split(':').next()?;
    parse_workspace_isolation_key(username)
}

fn normalize_workspace_id(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("workspace_id cannot be empty".into());
    }
    if trimmed.len() > 64 {
        return Err("workspace_id exceeds 64-character limit".into());
    }
    if !trimmed
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        return Err(
            "workspace_id must contain only ASCII alphanumeric characters, '-' or '_'".into(),
        );
    }
    Ok(trimmed.to_ascii_lowercase())
}

fn isolation_key_for_workspace(normalized_id: &str) -> String {
    // Unconditionally prefix every workspace ID so distinct workspaces such as
    // `"default"` ("ws-default") and `"ws-default"` ("ws-ws-default") never collide.
    format!("ws-{normalized_id}")
}

fn normalize_site_key(dest_host: &str, first_party: Option<&str>) -> String {
    let candidate = first_party
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(dest_host.trim());
    let host_only = if candidate.contains("://") {
        url::Url::parse(candidate)
            .ok()
            .and_then(|u| u.host_str().map(str::to_string))
            .unwrap_or_default()
    } else if let Some(rest) = candidate.strip_prefix('[') {
        rest.split(']').next().unwrap_or("").to_string()
    } else if let Some((h, p)) = candidate.rsplit_once(':') {
        if !h.contains(':') && !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) {
            h.to_string()
        } else {
            candidate.to_string()
        }
    } else {
        candidate.to_string()
    };
    let clean = host_only
        .trim()
        .trim_matches(['[', ']'])
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if clean.is_empty() || clean.parse::<IpAddr>().is_ok() {
        return clean;
    }
    aether_core::net::registrable_domain(&clean).unwrap_or(clean)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspace_route_mode_roundtrips_and_enforces_fail_closed_flags() {
        for (raw, expected) in [
            ("direct", WorkspaceRouteMode::Direct),
            ("doh3-only", WorkspaceRouteMode::Doh3Only),
            ("dpi-ech-bypass", WorkspaceRouteMode::DpiEchBypass),
            ("tor", WorkspaceRouteMode::Tor),
            ("wire-guard", WorkspaceRouteMode::WireGuard),
            ("wireguard", WorkspaceRouteMode::WireGuard),
            ("custom-proxy", WorkspaceRouteMode::CustomProxy),
        ] {
            assert_eq!(WorkspaceRouteMode::parse_str(raw), Some(expected));
        }

        let tor_pol = WorkspaceRoutePolicy::new("Research", WorkspaceRouteMode::Tor).unwrap();
        assert_eq!(tor_pol.workspace_id, "research");
        assert_eq!(tor_pol.isolation_key, "ws-research");
        assert!(tor_pol.block_lan_ssrf);
        assert!(tor_pol.disable_non_proxied_udp);
        assert!(tor_pol.fail_closed);
        assert_eq!(
            tor_pol.webrtc_policy(),
            WebRtcIpPolicy::DisableNonProxiedUdp
        );
        assert!(!tor_pol.allows_direct_fallback());

        // Even if a caller attempts to weaken Tor/WireGuard fail-closed flags, sanitized() restores them.
        let mut weakened = tor_pol.clone();
        weakened.block_lan_ssrf = false;
        weakened.disable_non_proxied_udp = false;
        weakened.fail_closed = false;
        let hardened = weakened.sanitized().unwrap();
        assert!(hardened.block_lan_ssrf);
        assert!(hardened.disable_non_proxied_udp);
        assert!(hardened.fail_closed);

        let wg_pol = WorkspaceRoutePolicy::new("ws-work", WorkspaceRouteMode::WireGuard).unwrap();
        assert_eq!(wg_pol.isolation_key, "ws-ws-work");
        assert_eq!(wg_pol.webrtc_policy(), WebRtcIpPolicy::DisableNonProxiedUdp);
        assert!(!wg_pol.allows_direct_fallback());
        assert_eq!(wg_pol.sanitized().unwrap_err(), WIREGUARD_UNIMPLEMENTED_ERR);
        assert_eq!(
            validate_supported_route_mode(WorkspaceRouteMode::WireGuard).unwrap_err(),
            WIREGUARD_UNIMPLEMENTED_ERR
        );
        assert_eq!(
            validate_supported_route_mode(WorkspaceRouteMode::Tor).unwrap(),
            WorkspaceRouteMode::Tor
        );

        // CustomProxy requires a valid non-LAN proxy URL
        let bad_proxy = WorkspaceRoutePolicy::new("dev", WorkspaceRouteMode::CustomProxy).unwrap();
        assert!(bad_proxy.sanitized().is_err());

        let mut lan_proxy =
            WorkspaceRoutePolicy::new("dev", WorkspaceRouteMode::CustomProxy).unwrap();
        lan_proxy.custom_proxy_url = Some("socks5://127.0.0.1:1080".into());
        assert!(lan_proxy.sanitized().is_err());

        let mut ok_proxy =
            WorkspaceRoutePolicy::new("dev", WorkspaceRouteMode::CustomProxy).unwrap();
        ok_proxy.custom_proxy_url = Some("socks5h://proxy.example.net:1080".into());
        assert!(ok_proxy.sanitized().is_ok());
    }

    #[test]
    fn router_isolates_workspaces_circuits_ports_and_ssrf_targets() {
        let router = WorkspaceLaneRouter::new();
        router.bind_lane_port(WorkspaceRouteMode::Tor, 47201);
        router.bind_lane_port(WorkspaceRouteMode::DpiEchBypass, 47202);

        let p_work = router
            .set_workspace_mode("work", WorkspaceRouteMode::DpiEchBypass)
            .unwrap();
        let p_priv = router
            .set_workspace_mode("private", WorkspaceRouteMode::Tor)
            .unwrap();
        assert_eq!(p_work.lane_port, Some(47202));
        assert_eq!(p_priv.lane_port, Some(47201));
        assert_eq!(router.lane_port_for_workspace("work"), Some(47202));
        assert_eq!(router.lane_port_for_workspace("private"), Some(47201));

        // Same site in two workspaces gets distinct Arti IsolationTokens
        let tok_work = router.isolation_token_for_site(
            "work",
            "cdn.example.net",
            Some("https://news.ycombinator.com"),
        );
        let tok_priv = router.isolation_token_for_site(
            "private",
            "cdn.example.net",
            Some("https://news.ycombinator.com"),
        );
        assert_ne!(tok_work, tok_priv);

        // Rotating one workspace circuit leaves the other workspace's tokens intact
        let ws_tok_work_before = router.isolation_token_for("work");
        let ws_tok_priv_before = router.isolation_token_for("private");
        router.rotate_workspace_circuit("private");
        assert_eq!(router.isolation_token_for("work"), ws_tok_work_before);
        assert_ne!(router.isolation_token_for("private"), ws_tok_priv_before);
        assert_ne!(
            router.isolation_token_for_site(
                "private",
                "cdn.example.net",
                Some("https://news.ycombinator.com")
            ),
            tok_priv
        );

        // SSRF & .onion fail-closed enforcement per workspace
        assert!(router
            .check_target_allowed("work", "169.254.169.254", 80)
            .is_err());
        assert!(router
            .check_target_allowed("work", "192.168.1.10", 443)
            .is_err());
        assert!(router
            .check_target_allowed(
                "work",
                "duckduckgogg42xjoc72x3sjasowoarfbgcmvfimaftt6twagswzczad.onion",
                443
            )
            .is_err());
        assert!(router
            .check_target_allowed(
                "private",
                "duckduckgogg42xjoc72x3sjasowoarfbgcmvfimaftt6twagswzczad.onion",
                443
            )
            .is_ok());
        assert!(router
            .check_target_allowed("private", "127.0.0.1", 8080)
            .is_err());

        // Proxy-Authorization ws-<id> extraction
        let auth_hdr = format!("Basic {}", B64.encode("ws-private:ignored"));
        assert_eq!(
            extract_workspace_from_proxy_auth_header(&auth_hdr).as_deref(),
            Some("private")
        );
        assert_eq!(
            parse_workspace_isolation_key("ws-work").as_deref(),
            Some("work")
        );
        assert!(parse_workspace_isolation_key("bad user").is_none());
    }

    #[test]
    fn isolation_lookup_and_active_lane_queries_handle_ws_prefixed_ids() {
        let router = WorkspaceLaneRouter::new();
        assert!(!router.has_active_non_direct_lane());
        assert!(!router.has_active_tor_or_proxy_lane());

        router
            .set_workspace_mode("ws-default", WorkspaceRouteMode::Direct)
            .unwrap();
        assert!(!router.has_active_non_direct_lane());
        assert!(!router.has_active_tor_or_proxy_lane());

        router
            .set_workspace_mode("ws-work", WorkspaceRouteMode::Doh3Only)
            .unwrap();
        assert!(router.has_active_non_direct_lane());
        assert!(!router.has_active_tor_or_proxy_lane());

        // Distinct IDs `"work"` vs `"ws-work"` and `"default"` vs `"ws-default"` never collide.
        assert_eq!(router.isolation_key_for("default"), "ws-default");
        assert_eq!(router.isolation_key_for("ws-default"), "ws-ws-default");
        assert_ne!(
            router.isolation_token_for("default"),
            router.isolation_token_for("ws-default")
        );
        assert_ne!(
            router.isolation_token_for_site("default", "example.com", None),
            router.isolation_token_for_site("ws-default", "example.com", None)
        );
        assert_eq!(
            router
                .get_policy_for_isolation_id("ws-work")
                .map(|p| p.mode),
            Some(WorkspaceRouteMode::Doh3Only)
        );
        // Unbound `"work"` must NOT fall back to `"ws-work"`.
        assert_eq!(router.get_policy_for_isolation_id("work"), None);

        // When both `"work"` and `"ws-work"` exist, each resolves strictly to its own policy.
        router
            .set_workspace_mode("work", WorkspaceRouteMode::Tor)
            .unwrap();
        assert!(router.has_active_tor_or_proxy_lane());
        assert!(router.has_active_mode(WorkspaceRouteMode::Tor));
        assert_eq!(
            router.get_policy_for_isolation_id("work").map(|p| p.mode),
            Some(WorkspaceRouteMode::Tor)
        );
        assert_eq!(
            router
                .get_policy_for_isolation_id("ws-work")
                .map(|p| p.mode),
            Some(WorkspaceRouteMode::Doh3Only)
        );
        // Rotating or unbinding `"work"` leaves `"ws-work"` intact.
        let ws_work_tok = router.isolation_token_for("ws-work");
        router.rotate_workspace_circuit("work");
        assert_eq!(router.isolation_token_for("ws-work"), ws_work_tok);
        assert!(router.unbind_workspace("work"));
        assert_eq!(router.isolation_token_for("ws-work"), ws_work_tok);
        assert_eq!(
            router
                .get_policy_for_isolation_id("ws-work")
                .map(|p| p.mode),
            Some(WorkspaceRouteMode::Doh3Only)
        );
        assert_eq!(router.get_policy_for_isolation_id("work"), None);

        let double_prefixed = format!("Basic {}", B64.encode("ws-ws-work:secret"));
        assert_eq!(
            extract_workspace_from_proxy_auth_header(&double_prefixed).as_deref(),
            Some("ws-work")
        );
    }

    #[test]
    fn fail_closed_blocked_workspace_never_falls_back_to_direct() {
        let router = WorkspaceLaneRouter::new();
        router
            .set_workspace_mode("ws-broken", WorkspaceRouteMode::Tor)
            .unwrap();
        router
            .bind_blocked_workspace("ws-broken", "persisted custom-proxy URL invalid")
            .unwrap();

        assert!(router.has_active_non_direct_lane());
        assert!(router.has_active_tor_or_proxy_lane());
        assert_eq!(
            router.blocked_reason_for_isolation_id("ws-broken"),
            Some("persisted custom-proxy URL invalid".to_string())
        );
        // Distinct workspace `"broken"` must NOT inherit `"ws-broken"` block.
        assert_eq!(router.blocked_reason_for_isolation_id("broken"), None);

        let effective = router.policy_for("ws-broken");
        assert!(effective.fail_closed);
        assert!(effective.block_lan_ssrf);
        assert!(effective.disable_non_proxied_udp);
        assert!(!effective.allows_direct_fallback());
        assert_eq!(effective.custom_proxy_url, None);

        // Rebinding a valid policy clears the blocked state.
        router
            .set_workspace_mode("ws-broken", WorkspaceRouteMode::Doh3Only)
            .unwrap();
        assert_eq!(router.blocked_reason_for("ws-broken"), None);
        assert!(router.blocked_workspaces().is_empty());

        // Unbinding a blocked workspace also clears it cleanly.
        router
            .bind_blocked_workspace("ws-temp", "startup failure")
            .unwrap();
        assert!(router.unbind_workspace("ws-temp"));
        assert_eq!(router.blocked_reason_for("ws-temp"), None);
    }
}
