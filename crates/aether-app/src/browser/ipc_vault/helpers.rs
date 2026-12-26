use super::super::{PendingPasswordPrompt, TabWebView};
use aether_core::models::{VaultAddress, VaultCard, VaultEntry};
use serde_json::{json, Value};
use std::path::Path;

/// Zeroizes and removes `vault.hello.json` from `profile_dir` (used on disable, password rotation,
/// reset, `clearOnLock`, and `security:panic-burn`).
pub fn wipe_vault_hello_state(profile_dir: &Path) {
    crate::vault_hello::wipe_vault_hello_state(profile_dir);
}

/// Zeroizes and removes `vault.devicekey.json` from `profile_dir` (used on mode switch, reset,
/// and `security:panic-burn`).
pub fn wipe_vault_device_key_state(profile_dir: &Path) {
    crate::vault_hello::wipe_device_key_state(profile_dir);
}

pub(in crate::browser) fn is_vault_device_seamless(
    profile_dir: &Path,
    vault: &aether_vault::PasswordVault,
) -> bool {
    let salt = vault.kdf_salt();
    crate::vault_hello::is_device_key_enrolled(profile_dir, salt.as_deref())
}

pub(super) fn vault_protection_mode(
    profile_dir: &Path,
    vault: &aether_vault::PasswordVault,
) -> &'static str {
    let st = vault.status();
    let salt = vault.kdf_salt();
    crate::vault_hello::determine_protection_mode(profile_dir, st.initialized, salt.as_deref())
}

pub(super) fn generate_secret_from_args(
    vault: &aether_vault::PasswordVault,
    first: Option<&Value>,
    second: Option<&Value>,
) -> String {
    let (default_len, opts) = if let Some(obj) = first.and_then(|v| v.as_object()) {
        (
            obj.get("length").and_then(|v| v.as_u64()).unwrap_or(20) as usize,
            Value::Object(obj.clone()),
        )
    } else {
        (
            first.and_then(|v| v.as_u64()).unwrap_or(20) as usize,
            second.cloned().unwrap_or_else(|| json!({})),
        )
    };
    let nested_opts = opts.get("options").and_then(|v| v.as_object());
    let eff = match nested_opts {
        Some(map) => Value::Object(map.clone()),
        None => opts,
    };
    let mode = eff
        .get("mode")
        .and_then(|v| v.as_str())
        .unwrap_or("random")
        .trim()
        .to_ascii_lowercase();
    if mode == "passphrase" {
        let word_count = eff.get("wordCount").and_then(|v| v.as_u64()).unwrap_or(5) as usize;
        let separator = eff.get("separator").and_then(|v| v.as_str()).unwrap_or("-");
        let capitalize = eff
            .get("capitalize")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        let include_number = eff
            .get("includeNumber")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        return vault.generate_passphrase(word_count, separator, capitalize, include_number);
    }
    let len = eff
        .get("length")
        .and_then(|v| v.as_u64())
        .map(|n| n as usize)
        .unwrap_or(default_len);
    let symbols = eff.get("symbols").and_then(|v| v.as_bool()).unwrap_or(true);
    let numbers = eff.get("numbers").and_then(|v| v.as_bool()).unwrap_or(true);
    let upper = eff
        .get("uppercase")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let lower = eff
        .get("lowercase")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let exclude_ambiguous = eff
        .get("excludeAmbiguous")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    vault.generate_password_with_options(len, upper, lower, numbers, symbols, exclude_ambiguous)
}

/// Escapes a CSV cell per RFC 4180 and neutralizes spreadsheet formula injection
/// (prefixes values starting with `=`, `+`, `-`, `@`, `\t`, or `\r` with `'`).
pub(crate) fn csv_escape_safe(value: &str) -> String {
    let needs_prefix = value
        .chars()
        .next()
        .is_some_and(|c| matches!(c, '=' | '+' | '-' | '@' | '\t' | '\r'));
    let safe = if needs_prefix {
        let mut s = String::with_capacity(value.len() + 1);
        s.push('\'');
        s.push_str(value);
        s
    } else {
        value.to_string()
    };
    if safe.contains([',', '"', '\r', '\n']) {
        format!("\"{}\"", safe.replace('"', "\"\""))
    } else {
        safe
    }
}

/// Serializes login (non-note) vault entries to RFC 4180 CSV or JSON array.
pub(crate) fn serialize_entries_export(entries: &[VaultEntry], format: &str) -> (String, usize) {
    let logins: Vec<&VaultEntry> = entries
        .iter()
        .filter(|e| e.category.as_deref() != Some("note"))
        .collect();
    let count = logins.len();
    if format.eq_ignore_ascii_case("json") {
        let items: Vec<Value> = logins
            .iter()
            .map(|e| {
                json!({
                    "name": e.title,
                    "url": e.origin,
                    "username": e.username,
                    "password": e.password,
                    "note": e.notes.as_deref().unwrap_or(""),
                    "totp": e.totp_secret.as_deref().unwrap_or(""),
                    "favorite": e.favorite,
                    "tags": e.tags,
                })
            })
            .collect();
        let out = serde_json::to_string_pretty(&items).unwrap_or_else(|_| "[]".to_string());
        (out, count)
    } else {
        let mut out = String::from("name,url,username,password,note,totp\r\n");
        for e in logins {
            out.push_str(&csv_escape_safe(&e.title));
            out.push(',');
            out.push_str(&csv_escape_safe(&e.origin));
            out.push(',');
            out.push_str(&csv_escape_safe(&e.username));
            out.push(',');
            out.push_str(&csv_escape_safe(&e.password));
            out.push(',');
            out.push_str(&csv_escape_safe(e.notes.as_deref().unwrap_or("")));
            out.push(',');
            out.push_str(&csv_escape_safe(e.totp_secret.as_deref().unwrap_or("")));
            out.push_str("\r\n");
        }
        (out, count)
    }
}

pub(super) fn zeroize_imported_credential(cred: &mut aether_core::models::ImportedCredential) {
    aether_vault::zeroize_string(&mut cred.title);
    aether_vault::zeroize_string(&mut cred.origin);
    aether_vault::zeroize_string(&mut cred.username);
    aether_vault::zeroize_string(&mut cred.password);
    if let Some(ref mut notes) = cred.notes {
        aether_vault::zeroize_string(notes);
    }
    if let Some(ref mut totp) = cred.totp_secret {
        aether_vault::zeroize_string(totp);
    }
}

pub(super) fn zeroize_vault_entry(entry: &mut VaultEntry) {
    aether_vault::zeroize_string(&mut entry.username);
    aether_vault::zeroize_string(&mut entry.password);
    if let Some(ref mut notes) = entry.notes {
        aether_vault::zeroize_string(notes);
    }
    if let Some(ref mut totp) = entry.totp_secret {
        aether_vault::zeroize_string(totp);
    }
    for tag in &mut entry.tags {
        aether_vault::zeroize_string(tag);
    }
    entry.tags.clear();
    if let Some(ref mut cat) = entry.category {
        aether_vault::zeroize_string(cat);
    }
}

pub(super) fn zeroize_vault_card(card: &mut VaultCard) {
    aether_vault::zeroize_string(&mut card.cardholder_name);
    aether_vault::zeroize_string(&mut card.card_number);
    aether_vault::zeroize_string(&mut card.cvc);
    aether_vault::zeroize_string(&mut card.last4);
    card.exp_month = 0;
    card.exp_year = 0;
}

pub(super) fn zeroize_vault_address(addr: &mut VaultAddress) {
    aether_vault::zeroize_string(&mut addr.full_name);
    aether_vault::zeroize_string(&mut addr.email);
    aether_vault::zeroize_string(&mut addr.phone);
    aether_vault::zeroize_string(&mut addr.line1);
    aether_vault::zeroize_string(&mut addr.line2);
    aether_vault::zeroize_string(&mut addr.city);
    aether_vault::zeroize_string(&mut addr.state);
    aether_vault::zeroize_string(&mut addr.postal_code);
    aether_vault::zeroize_string(&mut addr.country);
}

pub(super) fn vault_profile_dir(vault_file_path: &Path) -> std::path::PathBuf {
    vault_file_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
        .to_path_buf()
}

pub(super) fn enriched_vault_status(
    profile_dir: &Path,
    vault: &aether_vault::PasswordVault,
) -> aether_core::models::VaultStatus {
    let salt = vault.kdf_salt();
    crate::vault_hello::enrich_vault_status(profile_dir, salt.as_deref(), vault.status())
}

pub(crate) fn enrich_hello_status_json(
    hello_status: &aether_core::models::VaultHelloStatus,
    profile_dir: &Path,
) -> Value {
    let mut val = json!(hello_status);
    if let Some(obj) = val.as_object_mut() {
        let hw = crate::vault_hello::is_hello_hardware_backed(profile_dir);
        let fallback = crate::vault_hello::is_hello_dpapi_fallback(profile_dir);
        obj.insert("hardwareBacked".to_string(), json!(hw));
        obj.insert("dpapiFallback".to_string(), json!(fallback));
        if let Some(protection) = crate::vault_hello::hello_protection_kind(profile_dir) {
            obj.insert("protection".to_string(), json!(protection));
        }
    }
    val
}

/// Ensures an already-unlocked in-memory vault is never clobbered by a wrong password or I/O error
/// on `vault:unlock`, while still propagating updated lockout counters when locked.
pub(crate) fn should_apply_staged_unlock(
    already_unlocked: bool,
    unlock_res: &Result<bool, String>,
    same_write_gen: bool,
) -> bool {
    same_write_gen && (matches!(unlock_res, Ok(true)) || !already_unlocked)
}

/// Returns `true` when autofill of `kind` is allowed on `raw_url`.
/// Password, payment card, and address autofill require `https://`, except loopback dev origins
/// (`http://localhost`, `http://127.0.0.1`, `http://[::1]`).
pub(crate) fn is_autofill_origin_allowed(raw_url: &str, kind: &str) -> bool {
    if !matches!(kind, "password" | "card" | "address") {
        return false;
    }
    let Ok(parsed) = url::Url::parse(raw_url.trim()) else {
        return false;
    };
    match parsed.scheme() {
        "https" => parsed.host_str().is_some_and(|h| !h.is_empty()),
        "http" => match parsed.host_str() {
            Some(h) => {
                let norm = h
                    .trim_matches(['[', ']'])
                    .trim_end_matches('.')
                    .to_ascii_lowercase();
                matches!(norm.as_str(), "localhost" | "127.0.0.1" | "::1")
            }
            None => false,
        },
        _ => false,
    }
}

pub(crate) fn validate_inline_autofill_request_context(
    tab_url: &str,
    tab_is_private: bool,
    tor_ephemeral_private: bool,
    requested_origin: &str,
    requested_kind: &str,
) -> Option<String> {
    if tab_is_private || tor_ephemeral_private {
        return None;
    }
    if !matches!(requested_kind, "password" | "card" | "address") {
        return None;
    }
    if !is_autofill_origin_allowed(tab_url, requested_kind) {
        return None;
    }
    let tab_origin = extract_origin_strict(tab_url)?;
    let req_origin = extract_origin_strict(requested_origin)?;
    (tab_origin == req_origin).then_some(tab_origin)
}

pub(super) fn build_fill_card_script(card: &VaultCard, expected_origin: &str) -> String {
    let mut expected_origin_json =
        serde_json::to_string(expected_origin).unwrap_or_else(|_| "\"\"".into());
    let mut name_json =
        serde_json::to_string(&card.cardholder_name).unwrap_or_else(|_| "\"\"".into());
    let mut num_json = serde_json::to_string(&card.card_number).unwrap_or_else(|_| "\"\"".into());
    let mut exp_mm_raw = format!("{:02}", card.exp_month);
    let mut exp_mm_json = serde_json::to_string(&exp_mm_raw).unwrap_or_else(|_| "\"\"".into());
    let mut exp_yy_raw = if card.exp_year > 0 {
        format!("{}", card.exp_year)
    } else {
        String::new()
    };
    let mut exp_yy_json = if !exp_yy_raw.is_empty() {
        serde_json::to_string(&exp_yy_raw).unwrap_or_else(|_| "\"\"".into())
    } else {
        "\"\"".to_string()
    };
    let mut exp_mmyy_raw = if card.exp_month > 0 && card.exp_year > 0 {
        format!("{:02}/{:02}", card.exp_month, card.exp_year % 100)
    } else {
        String::new()
    };
    let mut exp_mmyy_json = if !exp_mmyy_raw.is_empty() {
        serde_json::to_string(&exp_mmyy_raw).unwrap_or_else(|_| "\"\"".into())
    } else {
        "\"\"".to_string()
    };
    let mut cvc_json = serde_json::to_string(&card.cvc).unwrap_or_else(|_| "\"\"".into());
    let script = format!(
        r#"(() => {{
  if (window !== window.top) return false;
  const expectedOrigin = {expected_origin_json};
  if (!expectedOrigin || window.location.origin !== expectedOrigin) return false;
  const isVisible = (el) => {{
    if (!el || el.disabled || el.readOnly) return false;
    if (el.tagName === 'INPUT' && (el.type || '').toLowerCase() === 'hidden') return false;
    if (el.hidden || el.getAttribute('aria-hidden') === 'true') return false;
    const style = window.getComputedStyle(el);
    if (!style || style.display === 'none' || style.visibility === 'hidden') return false;
    const op = parseFloat(style.opacity);
    if (Number.isFinite(op) && op <= 0.01) return false;
    const r = el.getBoundingClientRect();
    return r.width > 4 && r.height > 4;
  }};
  const setVal = (el, val) => {{
    if (!val || !isVisible(el)) return;
    const proto = el.tagName === 'SELECT' ? window.HTMLSelectElement.prototype : window.HTMLInputElement.prototype;
    const desc = Object.getOwnPropertyDescriptor(proto, 'value');
    if (desc && typeof desc.set === 'function') desc.set.call(el, val);
    else el.value = val;
    el.dispatchEvent(new Event('input', {{ bubbles: true }}));
    el.dispatchEvent(new Event('change', {{ bubbles: true }}));
  }};
  const map = [
    ['cc-name', {name_json}],
    ['cc-number', {num_json}],
    ['cc-exp', {exp_mmyy_json}],
    ['cc-exp-month', {exp_mm_json}],
    ['cc-exp-year', {exp_yy_json}],
    ['cc-csc', {cvc_json}],
  ];
  const els = document.querySelectorAll('input, select');
  for (const el of els) {{
    if (!isVisible(el)) continue;
    const ac = (el.getAttribute('autocomplete') || '').toLowerCase();
    const nm = ((el.name || '') + ' ' + (el.id || '')).toLowerCase();
    for (const [token, val] of map) {{
      if (!val) continue;
      if (ac.includes(token) || (token === 'cc-number' && /card.?num|cc.?num/i.test(nm)) || (token === 'cc-csc' && /cvv|cvc|csc/i.test(nm))) {{
        setVal(el, val);
        break;
      }}
    }}
  }}
  return true;
}})()"#
    );
    aether_vault::zeroize_string(&mut expected_origin_json);
    aether_vault::zeroize_string(&mut name_json);
    aether_vault::zeroize_string(&mut num_json);
    aether_vault::zeroize_string(&mut exp_mm_raw);
    aether_vault::zeroize_string(&mut exp_mm_json);
    aether_vault::zeroize_string(&mut exp_yy_raw);
    aether_vault::zeroize_string(&mut exp_yy_json);
    aether_vault::zeroize_string(&mut exp_mmyy_raw);
    aether_vault::zeroize_string(&mut exp_mmyy_json);
    aether_vault::zeroize_string(&mut cvc_json);
    script
}

pub(super) fn fill_card_in_tab(wv: &TabWebView, card: &VaultCard, expected_origin: &str) {
    let mut script = build_fill_card_script(card, expected_origin);
    let _ = wv.evaluate_script(&script);
    aether_vault::zeroize_string(&mut script);
}

pub(super) fn build_fill_address_script(addr: &VaultAddress, expected_origin: &str) -> String {
    let mut expected_origin_json =
        serde_json::to_string(expected_origin).unwrap_or_else(|_| "\"\"".into());
    let payload = json!({
        "name": addr.full_name,
        "email": addr.email,
        "tel": addr.phone,
        "street-address": addr.line1,
        "address-line1": addr.line1,
        "address-line2": addr.line2,
        "address-level2": addr.city,
        "address-level1": addr.state,
        "postal-code": addr.postal_code,
        "country": addr.country,
    });
    let mut map_json = serde_json::to_string(&payload).unwrap_or_else(|_| "{}".into());
    let script = format!(
        r#"(() => {{
  if (window !== window.top) return false;
  const expectedOrigin = {expected_origin_json};
  if (!expectedOrigin || window.location.origin !== expectedOrigin) return false;
  const MAP = {map_json};
  const isVisible = (el) => {{
    if (!el || el.disabled || el.readOnly) return false;
    if (el.tagName === 'INPUT' && (el.type || '').toLowerCase() === 'hidden') return false;
    if (el.hidden || el.getAttribute('aria-hidden') === 'true') return false;
    const style = window.getComputedStyle(el);
    if (!style || style.display === 'none' || style.visibility === 'hidden') return false;
    const op = parseFloat(style.opacity);
    if (Number.isFinite(op) && op <= 0.01) return false;
    const r = el.getBoundingClientRect();
    return r.width > 4 && r.height > 4;
  }};
  const setVal = (el, val) => {{
    if (!val || !isVisible(el)) return;
    const proto = el.tagName === 'SELECT'
      ? window.HTMLSelectElement.prototype
      : el.tagName === 'TEXTAREA'
        ? window.HTMLTextAreaElement.prototype
        : window.HTMLInputElement.prototype;
    const desc = Object.getOwnPropertyDescriptor(proto, 'value');
    if (desc && typeof desc.set === 'function') desc.set.call(el, val);
    else el.value = val;
    el.dispatchEvent(new Event('input', {{ bubbles: true }}));
    el.dispatchEvent(new Event('change', {{ bubbles: true }}));
  }};
  const els = document.querySelectorAll('input, select, textarea');
  for (const el of els) {{
    if (!isVisible(el)) continue;
    const ac = (el.getAttribute('autocomplete') || '').toLowerCase().trim();
    if (ac && Object.prototype.hasOwnProperty.call(MAP, ac) && MAP[ac]) {{
      setVal(el, MAP[ac]);
    }}
  }}
  return true;
}})()"#
    );
    aether_vault::zeroize_string(&mut expected_origin_json);
    aether_vault::zeroize_string(&mut map_json);
    script
}

pub(super) fn fill_address_in_tab(wv: &TabWebView, addr: &VaultAddress, expected_origin: &str) {
    let mut script = build_fill_address_script(addr, expected_origin);
    let _ = wv.evaluate_script(&script);
    aether_vault::zeroize_string(&mut script);
}

pub(super) fn zeroize_existing_pairs(pairs: &mut Vec<(String, String, String)>) {
    for (id, user, pass) in pairs.iter_mut() {
        aether_vault::zeroize_string(id);
        aether_vault::zeroize_string(user);
        aether_vault::zeroize_string(pass);
    }
    pairs.clear();
}

/// Extracts canonical `scheme://host[:port]` origin for `http`/`https` URLs only.
pub fn extract_origin_strict(raw_url: &str) -> Option<String> {
    let parsed = url::Url::parse(raw_url.trim()).ok()?;
    let scheme = parsed.scheme();
    if scheme != "http" && scheme != "https" {
        return None;
    }
    let host = parsed.host_str()?;
    match parsed.port() {
        Some(port) => Some(format!("{scheme}://{host}:{port}")),
        None => Some(format!("{scheme}://{host}")),
    }
}

/// Classifies a submitted `(username, password)` pair against decrypted matching-origin vault
/// entries `(id, username, password)`.
/// Returns:
/// - `None` if identical `(username, password)` already exists (no prompt needed),
/// - `Some(("update", Some(id)))` if the username matches (or a single entry exists for password-only change) with a new password,
/// - `Some(("save", None))` otherwise.
pub fn classify_password_prompt(
    existing: &[(String, String, String)],
    username: &str,
    password: &str,
) -> Option<(String, Option<String>)> {
    let trimmed_user = username.trim();
    if let Some((id, _, saved_pass)) = existing
        .iter()
        .find(|(_, u, _)| u.trim().eq_ignore_ascii_case(trimmed_user))
    {
        if saved_pass == password {
            return None;
        }
        return Some(("update".to_string(), Some(id.clone())));
    }
    if trimmed_user.is_empty() && existing.len() == 1 {
        let (id, _, saved_pass) = &existing[0];
        if saved_pass == password {
            return None;
        }
        return Some(("update".to_string(), Some(id.clone())));
    }
    if existing.iter().any(|(_, _, p)| p == password) && trimmed_user.is_empty() {
        return None;
    }
    Some(("save".to_string(), None))
}

/// Only auto-open the autofill account picker when the user focuses a login field on a
/// non-private tab, the vault is already unlocked, and multiple credentials exist to choose from.
pub fn should_auto_show_autofill_picker(
    focused: bool,
    is_private: bool,
    vault_unlocked: bool,
    matching_entries: usize,
) -> bool {
    focused && !is_private && vault_unlocked && matching_entries > 1
}

pub(super) fn zeroize_pending_prompt(mut prompt: PendingPasswordPrompt) {
    aether_vault::zeroize_string(&mut prompt.username);
    aether_vault::zeroize_string(&mut prompt.password);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn card_and_address_fill_scripts_enforce_origin_visibility_and_non_hidden_inputs() {
        let card = VaultCard {
            id: "c1".into(),
            label: "Visa".into(),
            cardholder_name: "Jane Doe".into(),
            brand: "visa".into(),
            last4: "4242".into(),
            card_number: "4242424242424242".into(),
            exp_month: 8,
            exp_year: 2029,
            cvc: "123".into(),
            created_at: 0,
            updated_at: 0,
        };
        let card_js = build_fill_card_script(&card, "https://checkout.example");
        assert!(card_js.contains("if (window !== window.top) return false;"));
        assert!(card_js.contains("window.location.origin !== expectedOrigin"));
        assert!(card_js.contains("\"https://checkout.example\""));
        assert!(card_js.contains("const isVisible ="));
        assert!(card_js.contains("(el.type || '').toLowerCase() === 'hidden'"));
        assert!(card_js.contains("if (!isVisible(el)) continue;"));

        let addr = VaultAddress {
            id: "a1".into(),
            label: "Home".into(),
            full_name: "Jane Doe".into(),
            email: "jane@example.com".into(),
            phone: "+15551234567".into(),
            line1: "123 Main St".into(),
            line2: String::new(),
            city: "Metropolis".into(),
            state: "NY".into(),
            postal_code: "10001".into(),
            country: "US".into(),
            created_at: 0,
            updated_at: 0,
        };
        let addr_js = build_fill_address_script(&addr, "https://shop.example");
        assert!(addr_js.contains("if (window !== window.top) return false;"));
        assert!(addr_js.contains("window.location.origin !== expectedOrigin"));
        assert!(addr_js.contains("\"https://shop.example\""));
        assert!(addr_js.contains("const isVisible ="));
        assert!(addr_js.contains("(el.type || '').toLowerCase() === 'hidden'"));
        assert!(addr_js.contains("if (!isVisible(el)) continue;"));
        assert!(addr_js.contains("Object.prototype.hasOwnProperty.call(MAP, ac)"));
    }

    #[test]
    fn address_autofill_blocks_non_loopback_plaintext_http() {
        assert!(is_autofill_origin_allowed(
            "https://shop.example/checkout",
            "address"
        ));
        assert!(is_autofill_origin_allowed(
            "http://localhost:3000/checkout",
            "address"
        ));
        assert!(is_autofill_origin_allowed(
            "http://127.0.0.1:8080/checkout",
            "address"
        ));
        assert!(is_autofill_origin_allowed(
            "http://[::1]:8080/checkout",
            "address"
        ));
        assert!(!is_autofill_origin_allowed(
            "http://shop.example/checkout",
            "address"
        ));
    }
}
