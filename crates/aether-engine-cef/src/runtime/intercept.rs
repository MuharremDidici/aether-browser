//! CEF IO-thread `ShieldEngine` network interception and `OnContextCreated` scriptlet payload.

use aether_engine_api::{
    EngineError, NetworkInterceptDecision, NetworkInterceptor, NetworkRequestContext,
    NetworkResourceType,
};
use aether_shield::scriptlets::build_anti_fingerprint_script_with_exclusions;
use aether_shield::ShieldEngine;
use serde::{Deserialize, Serialize};
use std::sync::{Arc, RwLock};

/// Extended CEF IO-thread network interception decision including optional `$redirect` surrogate bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CefInterceptOutcome {
    /// Canonical `aether-engine-api` decision (`Allow` / `Block` / `Redirect` / `StripHeaders`).
    pub decision: NetworkInterceptDecision,
    /// Optional matched category (`ad`, `tracker`, `malware`, `cryptominer`, `cookie`).
    pub category: Option<String>,
    /// Optional surrogate MIME type (from `adblock` `$redirect`).
    pub surrogate_mime: Option<String>,
    /// Optional surrogate response body bytes (from `adblock` `$redirect`).
    pub surrogate_bytes: Option<Vec<u8>>,
}

/// Thread-safe, hot-swappable `ShieldEngine` IO-thread interceptor hook for CEF's
/// `CefResourceRequestHandler::OnBeforeResourceLoad`.
pub struct CefNetworkInterceptor {
    engine: RwLock<Arc<ShieldEngine>>,
}

impl CefNetworkInterceptor {
    /// Wraps an existing `Arc<ShieldEngine>`.
    pub fn new(engine: Arc<ShieldEngine>) -> Self {
        Self {
            engine: RwLock::new(engine),
        }
    }

    /// Atomically replaces the active `ShieldEngine` snapshot (e.g., after filter update or config change).
    pub fn swap_engine(&self, next: Arc<ShieldEngine>) -> Result<(), EngineError> {
        let mut guard = self
            .engine
            .write()
            .map_err(|e| EngineError::BackendFailure(format!("shield RwLock poisoned: {e}")))?;
        *guard = next;
        Ok(())
    }

    /// Returns a cloned handle to the current `ShieldEngine` snapshot.
    pub fn current_engine(&self) -> Result<Arc<ShieldEngine>, EngineError> {
        self.engine
            .read()
            .map(|g| Arc::clone(&g))
            .map_err(|e| EngineError::BackendFailure(format!("shield RwLock poisoned: {e}")))
    }

    /// Evaluates a request and also returns any `$redirect` surrogate payload for CEF `ResourceHandler`.
    /// Fails closed if the shield `RwLock` is poisoned.
    pub fn evaluate_cef(&self, request: &NetworkRequestContext) -> CefInterceptOutcome {
        let Ok(shield) = self.current_engine() else {
            return CefInterceptOutcome {
                decision: NetworkInterceptDecision::Block {
                    rule: Some("shield-lock-poisoned".to_string()),
                },
                category: Some("internal-error".to_string()),
                surrogate_mime: None,
                surrogate_bytes: None,
            };
        };

        let (resource_str, is_main_frame) = map_resource_type(request.resource_type);
        let block = shield.check_request_with_frame(
            &request.url,
            resource_str,
            &request.first_party_url,
            Some(&request.tab_id),
            is_main_frame,
        );

        if !block.blocked {
            return CefInterceptOutcome {
                decision: NetworkInterceptDecision::Allow,
                category: None,
                surrogate_mime: None,
                surrogate_bytes: None,
            };
        }

        let surrogate_bytes = block.redirect_bytes();
        CefInterceptOutcome {
            decision: NetworkInterceptDecision::Block { rule: block.rule },
            category: block.category,
            surrogate_mime: block.redirect_mime,
            surrogate_bytes,
        }
    }
}

impl NetworkInterceptor for CefNetworkInterceptor {
    fn evaluate(&self, request: &NetworkRequestContext) -> NetworkInterceptDecision {
        self.evaluate_cef(request).decision
    }
}

fn map_resource_type(rt: NetworkResourceType) -> (&'static str, bool) {
    match rt {
        NetworkResourceType::Document => ("document", true),
        NetworkResourceType::SubFrame => ("subdocument", false),
        NetworkResourceType::Script => ("script", false),
        NetworkResourceType::Stylesheet => ("stylesheet", false),
        NetworkResourceType::Image => ("image", false),
        NetworkResourceType::Fetch => ("xhr", false),
        NetworkResourceType::WebSocket => ("websocket", false),
        NetworkResourceType::Other => ("other", false),
    }
}

/// Injection timing inside CEF's renderer `OnContextCreated`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ScriptRunAt {
    /// Inject immediately on `CefRenderProcessHandler::OnContextCreated` before page scripts run.
    DocumentStart,
}

/// Payload descriptor for injecting `aether-shield::scriptlets` anti-fingerprinting
/// into `CefRenderProcessHandler::OnContextCreated` (both main frame and iframes).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AntiFingerprintInjectionDescriptor {
    /// Session farbling seed from `ShieldEngine`.
    pub session_seed: u64,
    /// Hostnames excluded from prototype wrapping (whitelisted / auth / CAPTCHA).
    pub excluded_hosts: Vec<String>,
    /// Always `true` so cross-origin & nested iframes are also protected.
    pub inject_in_all_frames: bool,
    /// Timing in frame lifecycle.
    pub run_at: ScriptRunAt,
    /// Target frame URL evaluated.
    pub frame_url: String,
    /// Whether the target frame is the top-level main frame.
    pub is_main_frame: bool,
    /// JavaScript payload generated by `aether_shield::scriptlets`.
    pub script_source: String,
}

/// Builds the anti-fingerprinting injection descriptor for `OnContextCreated`,
/// returning `None` for privileged internal schemes and `view-source:` frames.
pub fn build_anti_fingerprint_payload(
    session_seed: u64,
    excluded_hosts: &[String],
    frame_url: &str,
    is_main_frame: bool,
) -> Option<AntiFingerprintInjectionDescriptor> {
    let trimmed = frame_url.trim();
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("aether://")
        || lower.starts_with("aether-chrome://")
        || lower.starts_with("chrome://")
        || lower.starts_with("chrome-extension://")
        || lower.starts_with("edge://")
        || lower.starts_with("devtools://")
        || lower.starts_with("view-source:")
    {
        return None;
    }
    let script_source = build_anti_fingerprint_script_with_exclusions(session_seed, excluded_hosts);
    Some(AntiFingerprintInjectionDescriptor {
        session_seed,
        excluded_hosts: excluded_hosts.to_vec(),
        inject_in_all_frames: true,
        run_at: ScriptRunAt::DocumentStart,
        frame_url: trimmed.to_string(),
        is_main_frame,
        script_source,
    })
}
