use hmac::{Hmac, Mac};
use rand::rngs::OsRng;
use rand::RngCore;
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use std::collections::HashMap;
use std::fmt;
use subtle::ConstantTimeEq;
use uuid::Uuid;
use zeroize::{Zeroize, Zeroizing};

type HmacSha256 = Hmac<Sha256>;

const MAX_CONSUMED_GRANTS: usize = 4096;

/// Browser action category classified into Risk Tiers 0–3.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ActionKind {
    /// Read sanitized AX-tree or visible text.
    ReadDom,
    /// Scroll viewport.
    Scroll,
    /// Navigate within the current origin.
    NavigateSameOrigin,
    /// Navigate to a different origin.
    NavigateCrossOrigin,
    /// Click a non-submitting UI control (e.g. tab/accordion).
    ClickSafe,
    /// Type into a non-sensitive input field.
    FormInput,
    /// Submit a form (`<form>` submit or primary action button).
    FormSubmit,
    /// Checkout / purchase / payment confirmation.
    PaymentCheckout,
    /// Sign-in / OAuth consent / password submit.
    LoginOAuth,
    /// Destructive delete/remove operation.
    DeleteResource,
    /// Upload local files.
    FileUpload,
    /// Download files to disk.
    FileDownload,
    /// Access Aether Vault credentials/passkeys.
    VaultAccess,
    /// Autonomous external network POST/webhook.
    ExternalNetworkPost,
}

/// 4-level risk classification for Pilot actions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum RiskTier {
    /// Tier 0: Read-only observation. No confirmation needed.
    Tier0ReadOnly = 0,
    /// Tier 1: Low-risk navigation or benign UI interaction.
    Tier1LowRisk = 1,
    /// Tier 2: Medium-risk state change (may require soft confirmation).
    Tier2MediumConfirm = 2,
    /// Tier 3: Hard Stop — requires privileged local HITL modal + HMAC grant + TOCTOU check.
    Tier3HardStop = 3,
}

/// Classifies an [`ActionKind`] into Risk Tiers 0–3.
pub fn classify_action(kind: ActionKind) -> RiskTier {
    match kind {
        ActionKind::ReadDom | ActionKind::Scroll => RiskTier::Tier0ReadOnly,
        ActionKind::NavigateSameOrigin | ActionKind::ClickSafe => RiskTier::Tier1LowRisk,
        ActionKind::NavigateCrossOrigin | ActionKind::FormInput => RiskTier::Tier2MediumConfirm,
        ActionKind::FormSubmit
        | ActionKind::PaymentCheckout
        | ActionKind::LoginOAuth
        | ActionKind::DeleteResource
        | ActionKind::FileUpload
        | ActionKind::FileDownload
        | ActionKind::VaultAccess
        | ActionKind::ExternalNetworkPost => RiskTier::Tier3HardStop,
    }
}

/// Errors produced during checkpoint grant verification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum CheckpointError {
    /// Grant has passed its expiration timestamp.
    Expired,
    /// Grant claims an `issued_at_unix` timestamp in the future.
    FutureTimestamp,
    /// Grant was already consumed (replay prevented).
    AlreadyConsumed,
    /// Consumed-grant replay cache is saturated with unexpired grants.
    ReplayCacheFull,
    /// Grant was issued for a different tab ID.
    TabMismatch,
    /// Grant was issued for a different canonical origin.
    OriginMismatch,
    /// Grant was issued for a different action kind.
    ActionMismatch,
    /// HMAC-SHA256 signature failed constant-time verification.
    InvalidSignature,
    /// Target DOM node changed between prompt approval and execution (TOCTOU swap blocked).
    ToctouDomNodeChanged,
}

impl fmt::Display for CheckpointError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Expired => write!(f, "checkpoint grant expired"),
            Self::FutureTimestamp => write!(f, "checkpoint grant issued in the future"),
            Self::AlreadyConsumed => write!(f, "checkpoint grant already consumed"),
            Self::ReplayCacheFull => {
                write!(f, "checkpoint replay cache full of unexpired grants")
            }
            Self::TabMismatch => write!(f, "checkpoint grant tab mismatch"),
            Self::OriginMismatch => write!(f, "checkpoint grant origin mismatch"),
            Self::ActionMismatch => write!(f, "checkpoint grant action mismatch"),
            Self::InvalidSignature => write!(f, "checkpoint grant HMAC signature invalid"),
            Self::ToctouDomNodeChanged => {
                write!(f, "TOCTOU check failed: target DOM node hash changed")
            }
        }
    }
}

impl std::error::Error for CheckpointError {}

/// Single-use cryptographic HITL approval grant signed inside the privileged shell.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckpointGrant {
    /// Unique grant identifier (UUID v4) for replay protection.
    pub grant_id: String,
    /// Tab ID bound to this grant.
    pub tab_id: String,
    /// Canonical origin (or internal `aether://` scope) bound to this grant.
    #[serde(default)]
    pub origin: String,
    /// Approved action kind.
    pub action_kind: ActionKind,
    /// Expected SHA-256 `dom_node_hash` of the target element at approval time.
    pub expected_dom_node_hash: [u8; 32],
    /// Unix timestamp (seconds) when approved.
    pub issued_at_unix: u64,
    /// Unix timestamp (seconds) when the grant expires.
    pub expires_at_unix: u64,
    /// HMAC-SHA256 tag binding all fields above.
    pub signature: [u8; 32],
}

/// Privileged shell authority issuing and verifying single-use [`CheckpointGrant`]s.
pub struct CheckpointAuthority {
    signing_key: Zeroizing<[u8; 32]>,
    consumed_grants: HashMap<String, u64>,
}

impl Default for CheckpointAuthority {
    fn default() -> Self {
        Self::new_ephemeral()
    }
}

impl CheckpointAuthority {
    /// Creates an authority with a fresh 256-bit CSPRNG signing key (`Zeroizing`).
    pub fn new_ephemeral() -> Self {
        let mut key = Zeroizing::new([0u8; 32]);
        OsRng.fill_bytes(&mut *key);
        Self {
            signing_key: key,
            consumed_grants: HashMap::new(),
        }
    }

    /// Creates an authority with an explicit 256-bit key (useful for deterministic tests).
    pub fn from_key(key: [u8; 32]) -> Self {
        Self {
            signing_key: Zeroizing::new(key),
            consumed_grants: HashMap::new(),
        }
    }

    /// Normalizes a checkpoint origin binding into canonical `scheme://host[:port]` form
    /// when it parses as a network origin, or trimmed lowercase for internal scopes.
    pub fn canonicalize_origin(origin: &str) -> String {
        let trimmed = origin.trim();
        if trimmed.is_empty() {
            return String::new();
        }
        if let Ok(canon) = crate::firewall::canonical_origin(trimmed) {
            return canon;
        }
        trimmed.to_ascii_lowercase()
    }

    /// Issues a single-use HMAC-SHA256 signed [`CheckpointGrant`] without an origin scope
    /// (legacy compatibility wrapper for callers not yet binding origins).
    pub fn issue_grant(
        &self,
        tab_id: &str,
        action_kind: ActionKind,
        expected_dom_node_hash: [u8; 32],
        now_unix: u64,
        ttl_secs: u64,
    ) -> CheckpointGrant {
        self.issue_grant_for_origin(
            tab_id,
            "",
            action_kind,
            expected_dom_node_hash,
            now_unix,
            ttl_secs,
        )
    }

    /// Issues a single-use HMAC-SHA256 signed [`CheckpointGrant`] cryptographically bound to
    /// `origin` (canonicalized before signing).
    pub fn issue_grant_for_origin(
        &self,
        tab_id: &str,
        origin: &str,
        action_kind: ActionKind,
        expected_dom_node_hash: [u8; 32],
        now_unix: u64,
        ttl_secs: u64,
    ) -> CheckpointGrant {
        let grant_id = Uuid::new_v4().to_string();
        let canonical = Self::canonicalize_origin(origin);
        let expires_at_unix = now_unix.saturating_add(ttl_secs);
        let signature = self.compute_mac(CheckpointMacInput {
            grant_id: &grant_id,
            tab_id,
            origin: &canonical,
            action_kind,
            dom_node_hash: &expected_dom_node_hash,
            issued_at_unix: now_unix,
            expires_at_unix,
        });
        CheckpointGrant {
            grant_id,
            tab_id: tab_id.to_string(),
            origin: canonical,
            action_kind,
            expected_dom_node_hash,
            issued_at_unix: now_unix,
            expires_at_unix,
            signature,
        }
    }

    /// Verifies signature (`subtle::ConstantTimeEq`), expiry, single-use replay, and TOCTOU DOM
    /// hash (rejecting origin-bound grants if called without an expected origin).
    pub fn verify_and_consume(
        &mut self,
        grant: &CheckpointGrant,
        expected_tab_id: &str,
        expected_action: ActionKind,
        live_dom_node_hash: &[u8; 32],
        now_unix: u64,
    ) -> Result<(), CheckpointError> {
        self.verify_and_consume_for_origin(
            grant,
            expected_tab_id,
            "",
            expected_action,
            live_dom_node_hash,
            now_unix,
        )
    }

    /// Verifies signature, timestamps (including rejecting future `issued_at_unix`), single-use
    /// replay (refusing new entries when 4096 unexpired entries exist), tab, canonical origin,
    /// action kind, and TOCTOU DOM hash.
    pub fn verify_and_consume_for_origin(
        &mut self,
        grant: &CheckpointGrant,
        expected_tab_id: &str,
        expected_origin: &str,
        expected_action: ActionKind,
        live_dom_node_hash: &[u8; 32],
        now_unix: u64,
    ) -> Result<(), CheckpointError> {
        self.prune_consumed(now_unix);
        if self.consumed_grants.contains_key(&grant.grant_id) {
            return Err(CheckpointError::AlreadyConsumed);
        }
        if now_unix < grant.issued_at_unix {
            return Err(CheckpointError::FutureTimestamp);
        }
        if now_unix > grant.expires_at_unix {
            return Err(CheckpointError::Expired);
        }
        if grant.tab_id != expected_tab_id {
            return Err(CheckpointError::TabMismatch);
        }
        let expected_canon_origin = Self::canonicalize_origin(expected_origin);
        if grant.origin != expected_canon_origin {
            return Err(CheckpointError::OriginMismatch);
        }
        if grant.action_kind != expected_action {
            return Err(CheckpointError::ActionMismatch);
        }

        let expected_mac = self.compute_mac(CheckpointMacInput {
            grant_id: &grant.grant_id,
            tab_id: &grant.tab_id,
            origin: &grant.origin,
            action_kind: grant.action_kind,
            dom_node_hash: &grant.expected_dom_node_hash,
            issued_at_unix: grant.issued_at_unix,
            expires_at_unix: grant.expires_at_unix,
        });
        if !bool::from(grant.signature.ct_eq(&expected_mac)) {
            return Err(CheckpointError::InvalidSignature);
        }
        if !bool::from(grant.expected_dom_node_hash.ct_eq(live_dom_node_hash)) {
            return Err(CheckpointError::ToctouDomNodeChanged);
        }

        // Refuse to record new grants when the replay map is completely full of unexpired entries
        // so unexpired grant IDs can never be evicted to open a replay window.
        if self.consumed_grants.len() >= MAX_CONSUMED_GRANTS {
            return Err(CheckpointError::ReplayCacheFull);
        }
        self.consumed_grants
            .insert(grant.grant_id.clone(), grant.expires_at_unix);
        Ok(())
    }

    fn prune_consumed(&mut self, now_unix: u64) {
        self.consumed_grants.retain(|_, exp| *exp >= now_unix);
    }

    /// Returns `true` if `MAX_CONSUMED_GRANTS` unexpired consumed grants are currently tracked.
    pub fn is_replay_cache_full(&mut self, now_unix: u64) -> bool {
        self.prune_consumed(now_unix);
        self.consumed_grants.len() >= MAX_CONSUMED_GRANTS
    }

    /// Clears consumed grant history and rotates the ephemeral signing key so previously issued
    /// grants cannot be replayed after a reset.
    pub fn reset(&mut self) {
        self.consumed_grants.clear();
        self.signing_key.zeroize();
        OsRng.fill_bytes(&mut *self.signing_key);
    }

    fn compute_mac(&self, input: CheckpointMacInput<'_>) -> [u8; 32] {
        let Ok(mut mac) = HmacSha256::new_from_slice(&*self.signing_key) else {
            return [0u8; 32];
        };
        mac.update(b"aether-pilot:checkpoint-grant:v2:");
        mac.update(input.grant_id.as_bytes());
        mac.update(&[0]);
        mac.update(input.tab_id.as_bytes());
        mac.update(&[0]);
        mac.update(input.origin.as_bytes());
        mac.update(&[0]);
        mac.update(&[classify_action(input.action_kind) as u8]);
        let action_tag = serde_json::to_vec(&input.action_kind).unwrap_or_default();
        mac.update(&action_tag);
        mac.update(&[0]);
        mac.update(input.dom_node_hash);
        mac.update(&input.issued_at_unix.to_le_bytes());
        mac.update(&input.expires_at_unix.to_le_bytes());
        mac.finalize().into_bytes().into()
    }
}

struct CheckpointMacInput<'a> {
    grant_id: &'a str,
    tab_id: &'a str,
    origin: &'a str,
    action_kind: ActionKind,
    dom_node_hash: &'a [u8; 32],
    issued_at_unix: u64,
    expires_at_unix: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reset_rotates_signing_key_and_prevents_replay_and_prunes_expired() {
        let mut auth = CheckpointAuthority::from_key([0x11; 32]);
        let dom_hash = [0x22; 32];
        let g1 = auth.issue_grant("tab-1", ActionKind::FormSubmit, dom_hash, 100, 10);
        auth.verify_and_consume(&g1, "tab-1", ActionKind::FormSubmit, &dom_hash, 105)
            .unwrap();
        assert_eq!(auth.consumed_grants.len(), 1);

        // Once expired, verifying another grant prunes the old entry.
        let g2 = auth.issue_grant("tab-1", ActionKind::FormSubmit, dom_hash, 200, 30);
        auth.verify_and_consume(&g2, "tab-1", ActionKind::FormSubmit, &dom_hash, 210)
            .unwrap();
        assert_eq!(auth.consumed_grants.len(), 1);
        assert!(!auth.consumed_grants.contains_key(&g1.grant_id));

        // Reset rotates signing key so previously issued unconsumed grant fails verification.
        let g3 = auth.issue_grant("tab-1", ActionKind::FormSubmit, dom_hash, 210, 60);
        auth.reset();
        assert!(auth.consumed_grants.is_empty());
        assert_eq!(
            auth.verify_and_consume(&g3, "tab-1", ActionKind::FormSubmit, &dom_hash, 220),
            Err(CheckpointError::InvalidSignature)
        );
    }

    #[test]
    fn origin_binding_future_timestamp_and_replay_cache_full_fail_closed() {
        let mut auth = CheckpointAuthority::from_key([0x33; 32]);
        let dom_hash = [0x44; 32];
        let g = auth.issue_grant_for_origin(
            "tab-1",
            "HTTPS://bank.example/transfer",
            ActionKind::FormSubmit,
            dom_hash,
            1000,
            60,
        );
        assert_eq!(g.origin, "https://bank.example");

        // Future timestamp rejected.
        assert_eq!(
            auth.verify_and_consume_for_origin(
                &g,
                "tab-1",
                "https://bank.example",
                ActionKind::FormSubmit,
                &dom_hash,
                999,
            ),
            Err(CheckpointError::FutureTimestamp)
        );

        // Origin mismatch rejected (including calling origin-less wrapper).
        assert_eq!(
            auth.verify_and_consume_for_origin(
                &g,
                "tab-1",
                "https://evil.example",
                ActionKind::FormSubmit,
                &dom_hash,
                1005,
            ),
            Err(CheckpointError::OriginMismatch)
        );
        assert_eq!(
            auth.verify_and_consume(&g, "tab-1", ActionKind::FormSubmit, &dom_hash, 1005),
            Err(CheckpointError::OriginMismatch)
        );

        // Tampered origin breaks HMAC even if caller supplies matching tampered origin.
        let mut tampered = g.clone();
        tampered.origin = "https://evil.example".to_string();
        assert_eq!(
            auth.verify_and_consume_for_origin(
                &tampered,
                "tab-1",
                "https://evil.example",
                ActionKind::FormSubmit,
                &dom_hash,
                1005,
            ),
            Err(CheckpointError::InvalidSignature)
        );

        // Fill replay cache with MAX_CONSUMED_GRANTS unexpired entries; refuse new grant without evicting.
        for i in 0..MAX_CONSUMED_GRANTS {
            auth.consumed_grants.insert(format!("used-{i}"), 2000);
        }
        assert!(auth.is_replay_cache_full(1005));
        assert_eq!(
            auth.verify_and_consume_for_origin(
                &g,
                "tab-1",
                "https://bank.example/other-path",
                ActionKind::FormSubmit,
                &dom_hash,
                1005,
            ),
            Err(CheckpointError::ReplayCacheFull)
        );
        assert_eq!(auth.consumed_grants.len(), MAX_CONSUMED_GRANTS);
    }
}
