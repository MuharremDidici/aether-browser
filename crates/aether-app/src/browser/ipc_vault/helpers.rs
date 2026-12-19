use super::super::{PendingPasswordPrompt, TabWebView};
use aether_core::models::{VaultAddress, VaultCard, VaultEntry};
use serde_json::{json, Value};
use std::path::Path;

/// Zeroizes and removes `vault.hello.json` from `profile_dir` (used on disable, password rotation,
/// reset, `clearOnLock`, and `security:panic-burn`).
pub fn wipe_vault_hello_state(profile_dir: &Path) {
    crate::vault_hello::wipe_vault_hello_state(profile_dir);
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
        obj.insert(
            "hardwareBacked".to_string(),
            json!(crate::vault_hello::is_hello_hardware_backed(profile_dir)),
        );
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
    let tab_origin = extract_origin_strict(tab_url)?;
    let req_origin = extract_origin_strict(requested_origin)?;
    aether_vault::origins_match(&tab_origin, &req_origin).then_some(tab_origin)
}

pub(super) fn fill_card_in_tab(wv: &TabWebView, card: &VaultCard) {
    let name_json = serde_json::to_string(&card.cardholder_name).unwrap_or_else(|_| "\"\"".into());
    let num_json = serde_json::to_string(&card.card_number).unwrap_or_else(|_| "\"\"".into());
    let exp_mm_json =
        serde_json::to_string(&format!("{:02}", card.exp_month)).unwrap_or_else(|_| "\"\"".into());
    let exp_yy_json = if card.exp_year > 0 {
        serde_json::to_string(&format!("{}", card.exp_year)).unwrap_or_else(|_| "\"\"".into())
    } else {
        "\"\"".to_string()
    };
    let exp_mmyy_json = if card.exp_month > 0 && card.exp_year > 0 {
        serde_json::to_string(&format!("{:02}/{:02}", card.exp_month, card.exp_year % 100))
            .unwrap_or_else(|_| "\"\"".into())
    } else {
        "\"\"".to_string()
    };
    let cvc_json = serde_json::to_string(&card.cvc).unwrap_or_else(|_| "\"\"".into());
    let script = format!(
        r#"(() => {{
  if (window !== window.top) return false;
  const setVal = (el, val) => {{
    if (!el || !val || el.disabled || el.readOnly) return;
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
    let _ = wv.evaluate_script(&script);
}

pub(super) fn fill_address_in_tab(wv: &TabWebView, addr: &VaultAddress) {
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
    let map_json = serde_json::to_string(&payload).unwrap_or_else(|_| "{}".into());
    let script = format!(
        r#"(() => {{
  if (window !== window.top) return false;
  const MAP = {map_json};
  const setVal = (el, val) => {{
    if (!el || !val || el.disabled || el.readOnly) return;
    const proto = el.tagName === 'SELECT' ? window.HTMLSelectElement.prototype : window.HTMLInputElement.prototype;
    const desc = Object.getOwnPropertyDescriptor(proto, 'value');
    if (desc && typeof desc.set === 'function') desc.set.call(el, val);
    else el.value = val;
    el.dispatchEvent(new Event('input', {{ bubbles: true }}));
    el.dispatchEvent(new Event('change', {{ bubbles: true }}));
  }};
  const els = document.querySelectorAll('input, select, textarea');
  for (const el of els) {{
    const ac = (el.getAttribute('autocomplete') || '').toLowerCase().trim();
    if (ac && MAP[ac]) {{
      setVal(el, MAP[ac]);
    }}
  }}
  return true;
}})()"#
    );
    let _ = wv.evaluate_script(&script);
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
