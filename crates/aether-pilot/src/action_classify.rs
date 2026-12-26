//! Multilingual and metadata-driven Pilot action risk classification.

use crate::agent_loop::PilotToolCall;
use crate::checkpoints::{classify_action, ActionKind};
use crate::firewall::canonical_origin;
use serde_json::{json, Value};
use url::Url;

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
