//! MCP AX snapshot caching, server-side multilingual/metadata click risk derivation,
//! forgetful-domain privacy evaluation, and DOM action result parsing.

use super::bytes_to_hex;
use crate::browser::BrowserEngine;
use crate::mcp_bridge::{
    BRIDGE_ERR_INTERNAL as ERR_INTERNAL, BRIDGE_ERR_NOT_FOUND as ERR_NOT_FOUND,
    BRIDGE_ERR_POLICY_DENIED as ERR_POLICY_DENIED,
};
use aether_pilot::agent_loop::{classify_pilot_tool_action, PilotToolCall};
use aether_pilot::{
    canonical_origin, ActionKind, ExternalAgentPolicy, NodeBinding, SanitizedAxTree,
};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::Sender;
use std::sync::{Arc, LazyLock, Mutex};

#[allow(clippy::type_complexity)]
pub type McpBridgeResponder = Sender<Result<Value, (i64, String, Option<Value>)>>;

#[derive(Debug)]
pub enum DeferredMcpCommand {
    OpenUrl {
        url: String,
        ws_id: String,
    },
    Navigate {
        tab_id: String,
        url: String,
    },
    Click {
        tab_id: String,
        handle: String,
        dom_hash: [u8; 32],
    },
    Type {
        tab_id: String,
        handle: String,
        text: String,
        dom_hash: [u8; 32],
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

pub(in crate::browser) fn parse_mcp_external_policy(raw: &str) -> ExternalAgentPolicy {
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

pub(super) fn compute_mcp_target_hash(target: &str) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(b"aether-cli:target:v1:");
    hasher.update(target.as_bytes());
    hasher.finalize().into()
}

struct CachedAxSnapshot {
    tree: SanitizedAxTree,
}

static LAST_AX_SNAPSHOTS: LazyLock<Mutex<HashMap<String, CachedAxSnapshot>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub(in crate::browser) fn cache_ax_snapshot(tab_id: &str, tree: SanitizedAxTree) {
    if let Ok(mut map) = LAST_AX_SNAPSHOTS.lock() {
        map.insert(tab_id.to_string(), CachedAxSnapshot { tree });
    }
}

pub(in crate::browser) fn get_cached_ax_snapshot(tab_id: &str) -> Option<SanitizedAxTree> {
    LAST_AX_SNAPSHOTS
        .lock()
        .ok()?
        .get(tab_id)
        .map(|s| s.tree.clone())
}

pub(super) fn get_cached_ax_binding(tab_id: &str, handle: &str) -> Option<(NodeBinding, String)> {
    let map = LAST_AX_SNAPSHOTS.lock().ok()?;
    let snap = map.get(tab_id)?;
    let binding = snap.tree.resolve(handle)?.clone();
    let hash_hex = bytes_to_hex(&binding.dom_node_hash);
    Some((binding, hash_hex))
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

/// Normalizes multilingual Unicode text to lowercase while folding Turkish combining dot
/// (`İ` -> `i\u{0307}` -> `i`) so keyword tokens match consistently across locales.
fn normalize_multilingual_text(raw: &str) -> String {
    raw.trim()
        .to_lowercase()
        .chars()
        .filter(|&c| c != '\u{0307}')
        .collect()
}

fn classify_multilingual_label(name: &str) -> Option<ActionKind> {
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

fn classify_sensitive_url_target(raw_url: &str, is_form_action: bool) -> Option<ActionKind> {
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

    let path_and_query = url::Url::parse(trimmed)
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

/// Derives click `ActionKind` strictly server-side from verified AX node metadata:
/// `role`, `name`, `input_type`, `href`, `form_action`, plus multilingual EN/TR/DE/FR/ES/AR/HE/FA keywords.
pub(super) fn derive_mcp_click_action_kind_from_meta(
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

    if let Some(multi) = classify_multilingual_label(name) {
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

pub(super) fn derive_mcp_click_action_kind(binding: &NodeBinding) -> ActionKind {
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

pub(super) fn parse_mcp_ax_action_result(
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
        "stale-node" | "toctou-hit-mismatch" | "toctou-name-changed" | "toctou-role-changed" => {
            "checkpoint_invalid"
        }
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
        responder: McpBridgeResponder,
    ) {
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
        if tab.is_private || locked.contains(tab.workspace_id.as_str()) {
            let _ = responder.send(Err((
                ERR_POLICY_DENIED,
                "external agents are hard-blocked on private or locked tabs".to_string(),
                Some(json!({ "decision": "denied" })),
            )));
            return;
        }
        let Some((binding, hash_hex)) = get_cached_ax_binding(&tab.id, handle) else {
            let _ = responder.send(Err((
                ERR_NOT_FOUND,
                format!(
                    "Unknown AX handle '{handle}' for tab '{tab_id}'; call aether_read_ax_tree first"
                ),
                None,
            )));
            return;
        };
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
        let (action_name, script) = match text {
            None => (
                "click",
                crate::webview2_hooks::cdp::ax_tree::build_click_handle_script(
                    &binding, &hash_hex, "0",
                ),
            ),
            Some(input_text) => (
                "type",
                crate::webview2_hooks::cdp::ax_tree::build_type_handle_script(
                    &binding, &hash_hex, "0", input_text,
                ),
            ),
        };
        #[cfg(target_os = "windows")]
        {
            use webview2_com::ExecuteScriptCompletedHandler;
            use windows::core::HSTRING;

            let Some(core) = crate::webview2_hooks::AsWebViewRef::wv_core(wv) else {
                let _ = responder.send(Err((
                    ERR_INTERNAL,
                    "WebView2 CoreWebView2 unavailable; cannot verify AX action result".to_string(),
                    None,
                )));
                return;
            };
            let script_h = HSTRING::from(script);
            let slot = Arc::new(Mutex::new(Some(responder)));
            let cb_slot = Arc::clone(&slot);
            let tid = tab.id.clone();
            let h = handle.to_string();
            let action = action_name.to_string();
            // SAFETY: Executes the TOCTOU-checked AX action script on a live `ICoreWebView2` on the UI STA thread.
            unsafe {
                let handler = ExecuteScriptCompletedHandler::create(Box::new(move |hr, raw| {
                    let res = if hr.is_ok() {
                        parse_mcp_ax_action_result(&raw, &action, &tid, &h, &hash_hex)
                    } else {
                        Err((
                            ERR_INTERNAL,
                            format!("ExecuteScript failed for {action}: {hr:?}"),
                            None,
                        ))
                    };
                    if let Some(tx) = cb_slot.lock().ok().and_then(|mut g| g.take()) {
                        let _ = tx.send(res);
                    }
                    Ok(())
                }));
                if core.ExecuteScript(&script_h, &handler).is_err() {
                    if let Some(tx) = slot.lock().ok().and_then(|mut g| g.take()) {
                        let _ = tx.send(Err((
                            ERR_INTERNAL,
                            "ExecuteScript COM call failed; cannot verify AX action result"
                                .to_string(),
                            None,
                        )));
                    }
                }
            }
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = (wv, action_name, script, hash_hex);
            let _ = responder.send(Err((
                ERR_INTERNAL,
                "AX action result verification requires the Windows WebView2 runtime".to_string(),
                None,
            )));
        }
    }
}
