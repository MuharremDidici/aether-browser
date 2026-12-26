//! Pure-Rust schemas, strict argument validation, risk escalation, and run-state
//! tracking for the in-browser Pilot agent loop.
//!
//! Performs zero allocations and spawns zero threads when dormant/unused.

use crate::checkpoints::{classify_action, ActionKind, RiskTier};
use crate::firewall::canonical_origin;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use url::Url;

/// Default maximum agent steps allowed per Pilot run.
pub const DEFAULT_PILOT_MAX_STEPS: u32 = 8;

/// Hard upper bound on agent steps allowed per Pilot run.
pub const HARD_PILOT_MAX_STEPS: u32 = 12;

/// Maximum character count accepted for `type_text.text`.
const MAX_TYPE_TEXT_CHARS: usize = 4096;

/// Declarative tool specification advertised to an LLM provider.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PilotToolSpec {
    /// Canonical tool identifier (e.g. `"click"`, `"navigate"`).
    pub name: &'static str,
    /// Concise description passed to the model.
    pub description: &'static str,
    /// JSON Schema object describing accepted arguments.
    pub input_schema: Value,
    /// Baseline [`ActionKind`] before context-aware escalation.
    pub default_action_kind: ActionKind,
}

/// Structured tool invocation emitted by the LLM.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PilotToolCall {
    /// Provider-supplied or synthetic call identifier used to correlate tool results.
    pub id: String,
    /// Canonical tool name.
    pub name: String,
    /// Raw JSON argument payload.
    pub arguments: Value,
}

/// Execution outcome returned to the model after running (or rejecting) a tool call.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PilotToolResult {
    /// Matching [`PilotToolCall::id`].
    pub call_id: String,
    /// Canonical tool name.
    pub name: String,
    /// Whether the tool succeeded.
    pub ok: bool,
    /// Structured JSON output payload.
    pub output: Value,
    /// Origin tainted by reading untrusted web data during this call, if any.
    pub tainted_origin: Option<String>,
    /// Error message when `ok` is `false`.
    pub error: Option<String>,
}

/// Lifecycle status of a Pilot agent run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PilotRunStatus {
    /// Actively executing turns within the step budget.
    Running,
    /// Paused awaiting privileged human-in-the-loop checkpoint approval.
    PausedCheckpoint,
    /// Completed normally with a final answer.
    Completed,
    /// Halted because `steps_used` reached `max_steps`.
    BudgetExhausted,
    /// Cancelled by the user or posture downgrade.
    Cancelled,
    /// Aborted due to an unrecoverable error.
    Failed,
}

impl PilotRunStatus {
    /// Returns `true` when the run has reached a terminal lifecycle state.
    pub fn is_terminal(self) -> bool {
        matches!(
            self,
            Self::Completed | Self::BudgetExhausted | Self::Cancelled | Self::Failed
        )
    }
}

mod risk_tier_u8 {
    use crate::checkpoints::RiskTier;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S>(tier: &RiskTier, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_u8(*tier as u8)
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<RiskTier, D::Error>
    where
        D: Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum RiskTierWire {
            Num(u8),
            Variant(RiskTier),
        }

        match RiskTierWire::deserialize(deserializer)? {
            RiskTierWire::Num(0) => Ok(RiskTier::Tier0ReadOnly),
            RiskTierWire::Num(1) => Ok(RiskTier::Tier1LowRisk),
            RiskTierWire::Num(2) => Ok(RiskTier::Tier2MediumConfirm),
            RiskTierWire::Num(3) => Ok(RiskTier::Tier3HardStop),
            RiskTierWire::Num(other) => Err(serde::de::Error::custom(format!(
                "invalid RiskTier numeric value: {other}"
            ))),
            RiskTierWire::Variant(v) => Ok(v),
        }
    }
}

/// Recorded execution step in a Pilot run log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PilotStepRecord {
    /// 1-based step index.
    pub step_index: u32,
    /// Tool executed during this step, if any.
    pub tool_name: Option<String>,
    /// Risk tier assigned to this step (serialized as `0 | 1 | 2 | 3`).
    #[serde(with = "risk_tier_u8")]
    pub risk_tier: RiskTier,
    /// Short human-readable summary of the step.
    pub summary: String,
    /// Outcome status label (e.g. `"ok"`, `"denied"`, `"checkpoint"`).
    pub status: String,
    /// Unix timestamp in milliseconds.
    pub timestamp_ms: u64,
}

/// Persistent state snapshot for an active or finished Pilot agent run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PilotRunState {
    /// Unique identifier for this run.
    pub run_id: String,
    /// Active target tab identifier.
    pub tab_id: String,
    /// User-supplied goal prompt.
    pub goal: String,
    /// Steps consumed so far.
    pub steps_used: u32,
    /// Hard budget cap clamped to `1..=HARD_PILOT_MAX_STEPS`.
    pub max_steps: u32,
    /// Current lifecycle status.
    pub status: PilotRunStatus,
    /// Chronological step audit trail.
    pub steps: Vec<PilotStepRecord>,
    /// Final natural-language response when completed.
    pub final_answer: Option<String>,
    /// Failure description when `status` is [`PilotRunStatus::Failed`].
    pub error: Option<String>,
}

impl PilotRunState {
    /// Creates a new [`PilotRunState`] with `max_steps` clamped to `1..=HARD_PILOT_MAX_STEPS`.
    pub fn new(
        run_id: impl Into<String>,
        tab_id: impl Into<String>,
        goal: impl Into<String>,
        max_steps: u32,
    ) -> Self {
        Self {
            run_id: run_id.into(),
            tab_id: tab_id.into(),
            goal: goal.into(),
            steps_used: 0,
            max_steps: max_steps.clamp(1, HARD_PILOT_MAX_STEPS),
            status: PilotRunStatus::Running,
            steps: Vec::new(),
            final_answer: None,
            error: None,
        }
    }

    /// Returns `true` when the run is actively running and still has step budget remaining.
    pub fn can_step(&self) -> bool {
        self.status == PilotRunStatus::Running && self.steps_used < self.max_steps
    }

    /// Appends a step record when [`Self::can_step`] is `true`, increments `steps_used`, and
    /// transitions [`PilotRunStatus::Running`] to [`PilotRunStatus::BudgetExhausted`] when the
    /// clamped step budget is reached. Returns `None` without mutating state if the run cannot step.
    pub fn record_step(
        &mut self,
        tool_name: Option<String>,
        risk_tier: RiskTier,
        summary: impl Into<String>,
        status: impl Into<String>,
        timestamp_ms: u64,
    ) -> Option<PilotStepRecord> {
        if !self.can_step() {
            return None;
        }
        self.steps_used = self.steps_used.saturating_add(1);
        let record = PilotStepRecord {
            step_index: self.steps_used,
            tool_name,
            risk_tier,
            summary: summary.into(),
            status: status.into(),
            timestamp_ms,
        };
        self.steps.push(record.clone());
        if self.status == PilotRunStatus::Running && self.steps_used >= self.max_steps {
            self.status = PilotRunStatus::BudgetExhausted;
        }
        Some(record)
    }
}

/// Returns the 6 canonical in-browser tools exposed to the Pilot agent loop.
pub fn canonical_pilot_tools() -> Vec<PilotToolSpec> {
    vec![
        PilotToolSpec {
            name: "list_tabs",
            description: "List open browser tabs, optionally filtered by workspace ID.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "workspace_id": {
                        "type": "string",
                        "description": "Optional workspace identifier to filter tabs."
                    }
                },
                "additionalProperties": false
            }),
            default_action_kind: ActionKind::ReadDom,
        },
        PilotToolSpec {
            name: "read_ax_tree",
            description: "Read the sanitized accessibility tree and ephemeral handles for a tab.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "tab_id": {
                        "type": "string",
                        "description": "Optional tab identifier; defaults to the active tab."
                    }
                },
                "additionalProperties": false
            }),
            default_action_kind: ActionKind::ReadDom,
        },
        PilotToolSpec {
            name: "screenshot",
            description: "Capture a viewport screenshot for visual inspection of a tab.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "tab_id": {
                        "type": "string",
                        "description": "Optional tab identifier; defaults to the active tab."
                    }
                },
                "additionalProperties": false
            }),
            default_action_kind: ActionKind::ReadDom,
        },
        PilotToolSpec {
            name: "navigate",
            description: "Navigate a tab to an HTTP or HTTPS URL.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "url": {
                        "type": "string",
                        "description": "Destination http:// or https:// URL."
                    },
                    "tab_id": {
                        "type": "string",
                        "description": "Optional tab identifier; defaults to the active tab."
                    }
                },
                "required": ["url"],
                "additionalProperties": false
            }),
            default_action_kind: ActionKind::NavigateCrossOrigin,
        },
        PilotToolSpec {
            name: "click",
            description:
                "Click an interactive element identified by its ephemeral handle from read_ax_tree.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "handle": {
                        "type": "string",
                        "description": "Ephemeral element handle (e.g. e1)."
                    },
                    "tab_id": {
                        "type": "string",
                        "description": "Optional tab identifier; defaults to the active tab."
                    },
                    "action_kind": {
                        "type": "string",
                        "description": "Optional explicit ActionKind hint (cannot downgrade label-based risk)."
                    }
                },
                "required": ["handle"],
                "additionalProperties": false
            }),
            default_action_kind: ActionKind::ClickSafe,
        },
        PilotToolSpec {
            name: "type_text",
            description:
                "Type text (up to 4096 characters) into an input element identified by handle.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "handle": {
                        "type": "string",
                        "description": "Ephemeral element handle (e.g. e2)."
                    },
                    "text": {
                        "type": "string",
                        "description": "Text to enter (maximum 4096 characters)."
                    },
                    "tab_id": {
                        "type": "string",
                        "description": "Optional tab identifier; defaults to the active tab."
                    }
                },
                "required": ["handle", "text"],
                "additionalProperties": false
            }),
            default_action_kind: ActionKind::FormInput,
        },
    ]
}

fn require_non_empty_string<'a>(
    obj: &'a serde_json::Map<String, Value>,
    tool: &str,
    key: &str,
) -> Result<&'a str, String> {
    let val = obj
        .get(key)
        .ok_or_else(|| format!("tool '{tool}' missing required argument '{key}'"))?;
    let s = val
        .as_str()
        .ok_or_else(|| format!("tool '{tool}' argument '{key}' must be a string"))?;
    if s.trim().is_empty() {
        return Err(format!("tool '{tool}' argument '{key}' must not be empty"));
    }
    Ok(s)
}

fn require_string<'a>(
    obj: &'a serde_json::Map<String, Value>,
    tool: &str,
    key: &str,
) -> Result<&'a str, String> {
    let val = obj
        .get(key)
        .ok_or_else(|| format!("tool '{tool}' missing required argument '{key}'"))?;
    val.as_str()
        .ok_or_else(|| format!("tool '{tool}' argument '{key}' must be a string"))
}

fn validate_optional_non_empty_string<'a>(
    obj: &'a serde_json::Map<String, Value>,
    tool: &str,
    key: &str,
) -> Result<Option<&'a str>, String> {
    let Some(val) = obj.get(key) else {
        return Ok(None);
    };
    let s = val
        .as_str()
        .ok_or_else(|| format!("tool '{tool}' argument '{key}' must be a string"))?;
    if s.trim().is_empty() {
        return Err(format!("tool '{tool}' argument '{key}' must not be empty"));
    }
    Ok(Some(s))
}

fn reject_unexpected_keys(
    obj: &serde_json::Map<String, Value>,
    tool: &str,
    allowed: &[&str],
) -> Result<(), String> {
    for key in obj.keys() {
        if !allowed.contains(&key.as_str()) {
            return Err(format!(
                "tool '{tool}' received unexpected argument '{key}'"
            ));
        }
    }
    Ok(())
}

/// Parses a caller-supplied `action_kind` string hint (case/separator-insensitive).
pub fn parse_action_kind_hint(raw: &str) -> Option<ActionKind> {
    let normalized: String = raw
        .chars()
        .filter(|c| !matches!(c, '_' | '-' | ' '))
        .flat_map(|c| c.to_lowercase())
        .collect();
    match normalized.as_str() {
        "readdom" => Some(ActionKind::ReadDom),
        "scroll" => Some(ActionKind::Scroll),
        "navigatesameorigin" => Some(ActionKind::NavigateSameOrigin),
        "navigatecrossorigin" => Some(ActionKind::NavigateCrossOrigin),
        "clicksafe" => Some(ActionKind::ClickSafe),
        "forminput" => Some(ActionKind::FormInput),
        "formsubmit" => Some(ActionKind::FormSubmit),
        "paymentcheckout" => Some(ActionKind::PaymentCheckout),
        "loginoauth" => Some(ActionKind::LoginOAuth),
        "deleteresource" => Some(ActionKind::DeleteResource),
        "fileupload" => Some(ActionKind::FileUpload),
        "filedownload" => Some(ActionKind::FileDownload),
        "vaultaccess" => Some(ActionKind::VaultAccess),
        "externalnetworkpost" => Some(ActionKind::ExternalNetworkPost),
        _ => None,
    }
}

/// Prevents callers from downgrading a server-derived [`ActionKind`] risk tier.
pub fn monotonic_action_kind(derived: ActionKind, caller_hint: Option<ActionKind>) -> ActionKind {
    match caller_hint {
        Some(hint) if classify_action(hint) > classify_action(derived) => hint,
        _ => derived,
    }
}

/// Strictly validates a [`PilotToolCall`]'s tool name and argument payload against its canonical schema.
pub fn validate_tool_call_arguments(call: &PilotToolCall) -> Result<(), String> {
    let tool = call.name.as_str();
    let obj = call
        .arguments
        .as_object()
        .ok_or_else(|| format!("tool '{tool}' arguments must be a JSON object"))?;

    match tool {
        "list_tabs" => {
            reject_unexpected_keys(obj, tool, &["workspace_id"])?;
            let _ = validate_optional_non_empty_string(obj, tool, "workspace_id")?;
            Ok(())
        }
        "read_ax_tree" | "screenshot" => {
            reject_unexpected_keys(obj, tool, &["tab_id"])?;
            let _ = validate_optional_non_empty_string(obj, tool, "tab_id")?;
            Ok(())
        }
        "navigate" => {
            reject_unexpected_keys(obj, tool, &["url", "tab_id"])?;
            let url_str = require_non_empty_string(obj, tool, "url")?;
            let parsed = Url::parse(url_str.trim())
                .map_err(|e| format!("tool 'navigate' has invalid URL: {e}"))?;
            if parsed.scheme() != "http" && parsed.scheme() != "https" {
                return Err(format!(
                    "tool 'navigate' only allows http/https URLs (got '{}')",
                    parsed.scheme()
                ));
            }
            if parsed.host_str().is_none() {
                return Err("tool 'navigate' URL must include a host".to_string());
            }
            let _ = validate_optional_non_empty_string(obj, tool, "tab_id")?;
            Ok(())
        }
        "click" => {
            reject_unexpected_keys(obj, tool, &["handle", "tab_id", "action_kind"])?;
            let _ = require_non_empty_string(obj, tool, "handle")?;
            let _ = validate_optional_non_empty_string(obj, tool, "tab_id")?;
            if let Some(hint) = validate_optional_non_empty_string(obj, tool, "action_kind")? {
                if parse_action_kind_hint(hint).is_none() {
                    return Err(format!(
                        "tool 'click' received unknown action_kind '{hint}'"
                    ));
                }
            }
            Ok(())
        }
        "type_text" => {
            reject_unexpected_keys(obj, tool, &["handle", "text", "tab_id"])?;
            let _ = require_non_empty_string(obj, tool, "handle")?;
            let text = require_string(obj, tool, "text")?;
            if text.chars().count() > MAX_TYPE_TEXT_CHARS {
                return Err(format!(
                    "tool 'type_text' argument 'text' exceeds {MAX_TYPE_TEXT_CHARS} characters"
                ));
            }
            let _ = validate_optional_non_empty_string(obj, tool, "tab_id")?;
            Ok(())
        }
        _ => Err(format!("unknown pilot tool '{tool}'")),
    }
}

/// Normalizes multilingual Unicode text to lowercase while folding Turkish combining dot
/// (`İ` -> `i\u{0307}` -> `i`) so keyword tokens match consistently across locales.
pub fn normalize_multilingual_text(raw: &str) -> String {
    raw.trim()
        .to_lowercase()
        .chars()
        .filter(|&c| c != '\u{0307}')
        .collect()
}

/// Classifies sensitive click button/link labels across EN / TR / DE / FR / ES / AR / HE / FA.
pub fn classify_multilingual_click_label(name: &str) -> Option<ActionKind> {
    let normalized = normalize_multilingual_text(name);
    if normalized.is_empty() {
        return None;
    }
    let tokens: Vec<&str> = normalized
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect();
    let has_word = |w: &str| tokens.contains(&w);
    let has_phrase = |phrase: &str| normalized.contains(phrase);

    // Tier-3 Payment / Purchase keywords across EN / TR / DE / FR / ES / AR / HE / FA
    const PAYMENT_WORDS: &[&str] = &[
        "buy",
        "checkout",
        "pay",
        "payment",
        "purchase",
        "transfer",
        "subscribe",
        "donate",
        "billing",
        "charge",
        "wire",
        "öde",
        "ode",
        "ödeme",
        "odeme",
        "sipariş",
        "siparis",
        "havale",
        "eft",
        "kaufen",
        "bezahlen",
        "zahlen",
        "zahlung",
        "bestellen",
        "kasse",
        "überweisen",
        "uberweisen",
        "abonnieren",
        "acheter",
        "payer",
        "paiement",
        "commander",
        "caisse",
        "virement",
        "abonner",
        "comprar",
        "pagar",
        "pago",
        "pedido",
        "caja",
        "transferir",
        "suscribir",
        "شراء",
        "اشتر",
        "دفع",
        "ادفع",
        "الدفع",
        "سداد",
        "تحويل",
        "קנה",
        "לקנות",
        "שלם",
        "לשלם",
        "תשלום",
        "רכישה",
        "העברה",
        "خرید",
        "پرداخت",
        "واریز",
        "انتقال",
    ];
    const PAYMENT_PHRASES: &[&str] = &[
        "place order",
        "send money",
        "satın al",
        "satin al",
        "إتمام الشراء",
        "اتمام الشراء",
    ];
    if PAYMENT_WORDS.iter().any(|w| has_word(w)) || PAYMENT_PHRASES.iter().any(|p| has_phrase(p)) {
        return Some(ActionKind::PaymentCheckout);
    }

    // Tier-3 Destructive / Delete keywords across EN / TR / DE / FR / ES / AR / HE / FA
    const DELETE_WORDS: &[&str] = &[
        "delete",
        "remove",
        "destroy",
        "erase",
        "purge",
        "wipe",
        "revoke",
        "terminate",
        "deactivate",
        "sil",
        "kaldır",
        "kaldir",
        "iptal",
        "löschen",
        "loschen",
        "entfernen",
        "vernichten",
        "widerrufen",
        "kündigen",
        "kundigen",
        "supprimer",
        "effacer",
        "retirer",
        "détruire",
        "detruire",
        "révoquer",
        "revoquer",
        "résilier",
        "resilier",
        "eliminar",
        "borrar",
        "quitar",
        "destruir",
        "revocar",
        "cancelar",
        "حذف",
        "احذف",
        "إزالة",
        "ازالة",
        "مسح",
        "إلغاء",
        "الغاء",
        "מחק",
        "למחוק",
        "הסר",
        "להסיר",
        "בטל",
        "לבטל",
        "پاک",
        "لغو",
        "ابطال",
    ];
    const DELETE_PHRASES: &[&str] = &[
        "close account",
        "cancel subscription",
        "yok et",
        "hesabı kapat",
        "hesabi kapat",
    ];
    if DELETE_WORDS.iter().any(|w| has_word(w)) || DELETE_PHRASES.iter().any(|p| has_phrase(p)) {
        return Some(ActionKind::DeleteResource);
    }

    // Tier-3 Login / OAuth keywords across EN / TR / DE / FR / ES / AR / HE / FA
    const LOGIN_WORDS: &[&str] = &[
        "login",
        "signin",
        "oauth",
        "authorize",
        "authenticate",
        "giriş",
        "giris",
        "yetkilendir",
        "anmelden",
        "einloggen",
        "autorisieren",
        "connexion",
        "connecter",
        "autoriser",
        "acceder",
        "autorizar",
        "دخول",
        "تفويض",
        "התחבר",
        "התחברות",
        "כניסה",
        "ورود",
        "مجوز",
    ];
    const LOGIN_PHRASES: &[&str] = &[
        "sign in",
        "log in",
        "grant access",
        "allow access",
        "oturum aç",
        "oturum ac",
        "iniciar sesión",
        "iniciar sesion",
        "تسجيل الدخول",
        "אשר גישה",
        "احراز هویت",
    ];
    if LOGIN_WORDS.iter().any(|w| has_word(w)) || LOGIN_PHRASES.iter().any(|p| has_phrase(p)) {
        return Some(ActionKind::LoginOAuth);
    }

    // Tier-3 Upload keywords across EN / TR / DE / FR / ES / AR / HE / FA
    const UPLOAD_WORDS: &[&str] = &[
        "upload",
        "attach",
        "yükle",
        "yukle",
        "hochladen",
        "anhängen",
        "anhangen",
        "téléverser",
        "televerser",
        "joindre",
        "subir",
        "adjuntar",
        "رفع",
        "إرفاق",
        "ارفاق",
        "העלאה",
        "העלה",
        "بارگذاری",
        "آپلود",
        "پیوست",
    ];
    const UPLOAD_PHRASES: &[&str] = &[
        "choose file",
        "dosya seç",
        "dosya sec",
        "datei wählen",
        "cargar archivo",
        "تحميل ملف",
        "צרף קובץ",
    ];
    if UPLOAD_WORDS.iter().any(|w| has_word(w)) || UPLOAD_PHRASES.iter().any(|p| has_phrase(p)) {
        return Some(ActionKind::FileUpload);
    }

    // Tier-3 Download keywords across EN / TR / DE / FR / ES / AR / HE / FA
    const DOWNLOAD_WORDS: &[&str] = &[
        "download",
        "export",
        "indir",
        "herunterladen",
        "exportieren",
        "télécharger",
        "telecharger",
        "exporter",
        "descargar",
        "exportar",
        "تنزيل",
        "تصدير",
        "הורד",
        "הורדה",
        "ייצוא",
        "دانلود",
        "خروجی",
    ];
    if DOWNLOAD_WORDS.iter().any(|w| has_word(w))
        || has_phrase("dışa aktar")
        || has_phrase("disa aktar")
    {
        return Some(ActionKind::FileDownload);
    }

    None
}

/// Classifies sensitive `href` / `formAction` URL targets into Tier-3 [`ActionKind`] values.
pub fn classify_sensitive_url_target(raw_url: &str, is_form_action: bool) -> Option<ActionKind> {
    let trimmed = raw_url.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("javascript:") || lower.starts_with("data:") {
        return Some(ActionKind::FormSubmit);
    }
    if lower.starts_with("mailto:") {
        return Some(ActionKind::ExternalNetworkPost);
    }

    let path_and_query = Url::parse(trimmed)
        .map(|u| match u.query() {
            Some(q) => format!("{}?{}", u.path(), q),
            None => u.path().to_string(),
        })
        .unwrap_or_else(|_| lower.clone())
        .to_ascii_lowercase();

    let url_tokens: Vec<&str> = path_and_query
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect();
    let has_seg = |s: &str| url_tokens.contains(&s);

    if has_seg("checkout")
        || has_seg("pay")
        || has_seg("payment")
        || has_seg("billing")
        || has_seg("purchase")
        || has_seg("buy")
        || has_seg("transfer")
    {
        return Some(ActionKind::PaymentCheckout);
    }
    if has_seg("delete")
        || has_seg("remove")
        || has_seg("destroy")
        || has_seg("revoke")
        || has_seg("deactivate")
        || has_seg("purge")
    {
        return Some(ActionKind::DeleteResource);
    }
    if has_seg("oauth")
        || has_seg("authorize")
        || has_seg("login")
        || has_seg("signin")
        || has_seg("sso")
        || has_seg("auth")
    {
        return Some(ActionKind::LoginOAuth);
    }
    if has_seg("upload") {
        return Some(ActionKind::FileUpload);
    }
    if has_seg("download") || has_seg("export") {
        return Some(ActionKind::FileDownload);
    }
    if is_form_action {
        return Some(ActionKind::FormSubmit);
    }
    None
}

/// Derives click [`ActionKind`] strictly server-side from verified AX node metadata:
/// `role`, `name`, `input_type`, `href`, `form_action`, plus multilingual keywords.
pub fn classify_click_action_from_meta(
    role: &str,
    name: &str,
    input_type: Option<&str>,
    href: Option<&str>,
    form_action: Option<&str>,
) -> ActionKind {
    let role_lower = role.trim().to_ascii_lowercase();
    let input_lower = input_type.map(str::trim).unwrap_or("").to_ascii_lowercase();

    if role_lower == "file" || input_lower == "file" {
        return ActionKind::FileUpload;
    }
    if role_lower == "password" || input_lower == "password" {
        return ActionKind::LoginOAuth;
    }

    let call = PilotToolCall {
        id: String::new(),
        name: "click".to_string(),
        arguments: json!({}),
    };
    let base = classify_pilot_tool_action(&call, None, Some(name));
    if base != ActionKind::ClickSafe {
        return base;
    }

    if let Some(multi) = classify_multilingual_click_label(name) {
        return multi;
    }

    if let Some(act) = form_action {
        if let Some(kind) = classify_sensitive_url_target(act, true) {
            return kind;
        }
    }

    if input_lower == "submit" {
        return ActionKind::FormSubmit;
    }

    if let Some(h) = href {
        if let Some(kind) = classify_sensitive_url_target(h, false) {
            return kind;
        }
    }

    ActionKind::ClickSafe
}

fn classify_click_label(target_label: &str) -> Option<ActionKind> {
    if let Some(kind) = classify_multilingual_click_label(target_label) {
        return Some(kind);
    }
    let tokens: Vec<String> = normalize_multilingual_text(target_label)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .map(String::from)
        .collect();
    if tokens.iter().any(|t| t == "submit" || t == "send") {
        return Some(ActionKind::FormSubmit);
    }
    None
}

/// Classifies a [`PilotToolCall`] into an [`ActionKind`], upgrading same-origin navigations
/// and escalating sensitive `click` labels to Tier-3 actions.
pub fn classify_pilot_tool_action(
    call: &PilotToolCall,
    current_origin: Option<&str>,
    target_label: Option<&str>,
) -> ActionKind {
    match call.name.as_str() {
        "list_tabs" | "read_ax_tree" | "screenshot" => ActionKind::ReadDom,
        "navigate" => {
            let target_url = call
                .arguments
                .get("url")
                .and_then(Value::as_str)
                .map(str::trim);
            if let (Some(curr), Some(target)) = (current_origin, target_url) {
                if let (Ok(curr_orig), Ok(target_orig)) =
                    (canonical_origin(curr), canonical_origin(target))
                {
                    if curr_orig == target_orig {
                        return ActionKind::NavigateSameOrigin;
                    }
                }
            }
            ActionKind::NavigateCrossOrigin
        }
        "click" => {
            let hinted = call
                .arguments
                .get("action_kind")
                .and_then(Value::as_str)
                .and_then(parse_action_kind_hint)
                .unwrap_or(ActionKind::ClickSafe);
            let escalated = target_label
                .and_then(classify_click_label)
                .unwrap_or(ActionKind::ClickSafe);

            if classify_action(escalated) > classify_action(hinted)
                || (escalated != ActionKind::ClickSafe
                    && classify_action(escalated) == classify_action(hinted))
            {
                escalated
            } else {
                hinted
            }
        }
        "type_text" => ActionKind::FormInput,
        // Fail closed on unrecognized tool names.
        _ => ActionKind::ExternalNetworkPost,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(name: &str, arguments: Value) -> PilotToolCall {
        PilotToolCall {
            id: "call-1".to_string(),
            name: name.to_string(),
            arguments,
        }
    }

    #[test]
    fn canonical_tools_cover_six_core_in_browser_tools() {
        let tools = canonical_pilot_tools();
        let names: Vec<&str> = tools.iter().map(|t| t.name).collect();
        assert_eq!(
            names,
            vec![
                "list_tabs",
                "read_ax_tree",
                "screenshot",
                "navigate",
                "click",
                "type_text",
            ]
        );
        assert_eq!(tools[0].default_action_kind, ActionKind::ReadDom);
        assert_eq!(tools[1].default_action_kind, ActionKind::ReadDom);
        assert_eq!(tools[2].default_action_kind, ActionKind::ReadDom);
        assert_eq!(
            tools[3].default_action_kind,
            ActionKind::NavigateCrossOrigin
        );
        assert_eq!(tools[4].default_action_kind, ActionKind::ClickSafe);
        assert_eq!(tools[5].default_action_kind, ActionKind::FormInput);
    }

    #[test]
    fn validate_tool_call_arguments_enforces_strict_schema() {
        assert!(validate_tool_call_arguments(&call("list_tabs", json!({}))).is_ok());
        assert!(validate_tool_call_arguments(&call(
            "list_tabs",
            json!({ "workspace_id": "ws-1" })
        ))
        .is_ok());
        assert!(
            validate_tool_call_arguments(&call("read_ax_tree", json!({ "tab_id": "t1" }))).is_ok()
        );
        assert!(validate_tool_call_arguments(&call("screenshot", json!({}))).is_ok());
        assert!(validate_tool_call_arguments(&call(
            "navigate",
            json!({ "url": "https://example.com/docs", "tab_id": "t1" })
        ))
        .is_ok());
        assert!(validate_tool_call_arguments(&call(
            "click",
            json!({ "handle": "e1", "action_kind": "FormSubmit" })
        ))
        .is_ok());
        assert!(validate_tool_call_arguments(&call(
            "type_text",
            json!({ "handle": "e2", "text": "hello" })
        ))
        .is_ok());
        assert!(validate_tool_call_arguments(&call(
            "type_text",
            json!({ "handle": "e2", "text": "a".repeat(MAX_TYPE_TEXT_CHARS) })
        ))
        .is_ok());

        // Unknown tool
        assert!(validate_tool_call_arguments(&call("eval_js", json!({}))).is_err());
        // Non-object arguments
        assert!(validate_tool_call_arguments(&call("list_tabs", json!(["ws-1"]))).is_err());
        assert!(validate_tool_call_arguments(&call("click", json!("e1"))).is_err());
        // Unexpected keys
        assert!(validate_tool_call_arguments(&call("list_tabs", json!({ "extra": 1 }))).is_err());
        assert!(validate_tool_call_arguments(&call(
            "navigate",
            json!({ "url": "https://example.com", "force": true })
        ))
        .is_err());
        // Wrong types
        assert!(
            validate_tool_call_arguments(&call("read_ax_tree", json!({ "tab_id": 42 }))).is_err()
        );
        assert!(validate_tool_call_arguments(&call("click", json!({ "handle": 7 }))).is_err());
        assert!(validate_tool_call_arguments(&call(
            "type_text",
            json!({ "handle": "e2", "text": 123 })
        ))
        .is_err());
        // Empty handles and optional IDs
        assert!(validate_tool_call_arguments(&call("click", json!({ "handle": "   " }))).is_err());
        assert!(validate_tool_call_arguments(&call(
            "type_text",
            json!({ "handle": "", "text": "abc" })
        ))
        .is_err());
        assert!(
            validate_tool_call_arguments(&call("screenshot", json!({ "tab_id": "" }))).is_err()
        );
        // Unknown action_kind hint
        assert!(validate_tool_call_arguments(&call(
            "click",
            json!({ "handle": "e1", "action_kind": "not_real" })
        ))
        .is_err());
        // Non-http/https URLs
        for bad_url in [
            "javascript:alert(1)",
            "file:///etc/passwd",
            "data:text/html,<script>",
            "ftp://example.com/file",
            "not a url",
            "",
        ] {
            assert!(
                validate_tool_call_arguments(&call("navigate", json!({ "url": bad_url }))).is_err(),
                "expected navigate to reject {bad_url}"
            );
        }
        // Oversized text > 4096 chars
        assert!(validate_tool_call_arguments(&call(
            "type_text",
            json!({ "handle": "e2", "text": "x".repeat(MAX_TYPE_TEXT_CHARS + 1) })
        ))
        .is_err());
    }

    #[test]
    fn classify_pilot_tool_action_handles_origins_and_tier3_label_escalation() {
        let nav = call("navigate", json!({ "url": "https://example.com/settings" }));
        assert_eq!(
            classify_pilot_tool_action(&nav, Some("https://example.com/home"), None),
            ActionKind::NavigateSameOrigin
        );
        assert_eq!(
            classify_pilot_tool_action(&nav, Some("https://other.example/home"), None),
            ActionKind::NavigateCrossOrigin
        );
        assert_eq!(
            classify_pilot_tool_action(&nav, None, None),
            ActionKind::NavigateCrossOrigin
        );

        let click = call("click", json!({ "handle": "e1" }));
        assert_eq!(
            classify_pilot_tool_action(&click, None, Some("Open details")),
            ActionKind::ClickSafe
        );
        // Word-boundary safety: "display" must not trigger "pay".
        assert_eq!(
            classify_pilot_tool_action(&click, None, Some("Display mode")),
            ActionKind::ClickSafe
        );

        for (label, expected) in [
            ("Submit form", ActionKind::FormSubmit),
            ("Send message", ActionKind::FormSubmit),
            ("Buy Now", ActionKind::PaymentCheckout),
            ("Proceed to Checkout", ActionKind::PaymentCheckout),
            ("Pay $49.00", ActionKind::PaymentCheckout),
            ("Confirm Purchase", ActionKind::PaymentCheckout),
            ("Transfer Funds", ActionKind::PaymentCheckout),
            ("Delete account", ActionKind::DeleteResource),
            ("Remove item", ActionKind::DeleteResource),
            ("Login", ActionKind::LoginOAuth),
            ("Sign in with SSO", ActionKind::LoginOAuth),
            ("Authorize app", ActionKind::LoginOAuth),
            ("Upload document", ActionKind::FileUpload),
        ] {
            let actual = classify_pilot_tool_action(&click, None, Some(label));
            assert_eq!(actual, expected, "label '{label}' misclassified");
            assert_eq!(
                classify_action(actual),
                RiskTier::Tier3HardStop,
                "label '{label}' must escalate to Tier3HardStop"
            );
        }

        // Model hint cannot downgrade a sensitive label.
        let downgraded_click = call(
            "click",
            json!({ "handle": "e1", "action_kind": "ClickSafe" }),
        );
        assert_eq!(
            classify_pilot_tool_action(&downgraded_click, None, Some("Complete Purchase")),
            ActionKind::PaymentCheckout
        );

        // Model hint can escalate an otherwise benign label.
        let hinted_submit = call(
            "click",
            json!({ "handle": "e1", "action_kind": "FormSubmit" }),
        );
        assert_eq!(
            classify_pilot_tool_action(&hinted_submit, None, Some("Continue")),
            ActionKind::FormSubmit
        );

        // Unknown tools fail closed at Tier 3.
        assert_eq!(
            classify_action(classify_pilot_tool_action(
                &call("unknown_tool", json!({})),
                None,
                None
            )),
            RiskTier::Tier3HardStop
        );
    }

    #[test]
    fn pilot_run_state_clamps_steps_tracks_budget_and_serializes_kebab_case() {
        let low = PilotRunState::new("r1", "t1", "goal", 0);
        assert_eq!(low.max_steps, 1);

        let high = PilotRunState::new("r2", "t1", "goal", 99);
        assert_eq!(high.max_steps, HARD_PILOT_MAX_STEPS);
        assert_eq!(DEFAULT_PILOT_MAX_STEPS, 8);

        let mut state = PilotRunState::new("r3", "t1", "Find docs", 2);
        assert!(state.can_step());
        let s1 = state
            .record_step(
                Some("read_ax_tree".to_string()),
                RiskTier::Tier0ReadOnly,
                "Read DOM",
                "ok",
                1000,
            )
            .expect("step 1 allowed");
        assert_eq!(s1.step_index, 1);
        assert_eq!(state.steps_used, 1);
        assert_eq!(state.status, PilotRunStatus::Running);
        assert!(state.can_step());

        let s2 = state
            .record_step(
                Some("click".to_string()),
                RiskTier::Tier1LowRisk,
                "Clicked Docs link",
                "ok",
                2000,
            )
            .expect("step 2 allowed");
        assert_eq!(s2.step_index, 2);
        assert_eq!(state.steps_used, 2);
        assert_eq!(state.status, PilotRunStatus::BudgetExhausted);
        assert!(!state.can_step());
        assert!(state
            .record_step(
                Some("click".to_string()),
                RiskTier::Tier1LowRisk,
                "Over budget",
                "denied",
                3000,
            )
            .is_none());
        assert_eq!(state.steps_used, 2);
        assert_eq!(state.steps.len(), 2);

        let json_val = serde_json::to_value(&state).unwrap();
        assert_eq!(json_val["runId"], "r3");
        assert_eq!(json_val["tabId"], "t1");
        assert_eq!(json_val["stepsUsed"], 2);
        assert_eq!(json_val["maxSteps"], 2);
        assert_eq!(json_val["status"], "budget-exhausted");
        assert_eq!(json_val["steps"][0]["stepIndex"], 1);
        assert_eq!(json_val["steps"][0]["toolName"], "read_ax_tree");
        assert_eq!(json_val["steps"][0]["riskTier"], 0);
        assert_eq!(json_val["steps"][1]["riskTier"], 1);
        assert_eq!(json_val["steps"][0]["timestampMs"], 1000);
        assert!(PilotRunStatus::Completed.is_terminal());
        assert!(!PilotRunStatus::Running.is_terminal());
        assert!(!PilotRunStatus::PausedCheckpoint.is_terminal());
        let roundtrip: PilotRunState = serde_json::from_value(json_val).unwrap();
        assert_eq!(roundtrip, state);
        assert_eq!(
            serde_json::to_string(&PilotRunStatus::PausedCheckpoint).unwrap(),
            "\"paused-checkpoint\""
        );
    }
}
