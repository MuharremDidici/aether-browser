use super::{arg_str, BrowserEngine, IpcMessage, IpcReply, PendingPasswordPrompt};
use crate::events::UserEvent;
use crate::webview2_hooks;
use aether_core::models::{
    now_millis, VaultAddress, VaultBreachEntry, VaultBreachReport, VaultCard, VaultEntry,
    APP_VERSION,
};
use serde_json::{json, Value};
use std::collections::{BTreeMap, VecDeque};
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use uuid::Uuid;

const MAX_HIBP_CONCURRENCY: usize = 4;

/// Zeroizes and removes `vault.hello.json` from `profile_dir` (used on disable, password rotation,
/// reset, `clearOnLock`, and `security:panic-burn`).
pub fn wipe_vault_hello_state(profile_dir: &Path) {
    crate::vault_hello::wipe_vault_hello_state(profile_dir);
}

fn vault_profile_dir(vault_file_path: &Path) -> std::path::PathBuf {
    vault_file_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
        .to_path_buf()
}

fn enriched_vault_status(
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

fn fill_card_in_tab(wv: &super::TabWebView, card: &VaultCard) {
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

fn fill_address_in_tab(wv: &super::TabWebView, addr: &VaultAddress) {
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

fn zeroize_vault_entry(entry: &mut VaultEntry) {
    aether_vault::zeroize_string(&mut entry.username);
    aether_vault::zeroize_string(&mut entry.password);
    if let Some(ref mut notes) = entry.notes {
        aether_vault::zeroize_string(notes);
    }
    if let Some(ref mut totp) = entry.totp_secret {
        aether_vault::zeroize_string(totp);
    }
}

fn zeroize_existing_pairs(pairs: &mut Vec<(String, String, String)>) {
    for (id, user, pass) in pairs.iter_mut() {
        aether_vault::zeroize_string(id);
        aether_vault::zeroize_string(user);
        aether_vault::zeroize_string(pass);
    }
    pairs.clear();
}

/// Parses HIBP `range/{prefix}` response body (`SUFFIX:COUNT` lines), ignoring `Add-Padding` zero counts.
pub(crate) fn parse_hibp_range_suffixes(body: &str) -> std::collections::HashMap<String, u64> {
    let mut map = std::collections::HashMap::new();
    for line in body.lines() {
        let trimmed = line.trim();
        let Some((suffix, count_str)) = trimmed.split_once(':') else {
            continue;
        };
        let Ok(count) = count_str.trim().parse::<u64>() else {
            continue;
        };
        if count == 0 {
            continue;
        }
        let norm_suffix = suffix.trim().to_ascii_uppercase();
        if norm_suffix.len() == 35 {
            map.insert(norm_suffix, count);
        }
    }
    map
}

/// Executes k-anonymity HIBP breach check over `(entry_id, title, sha1_upper_hex)` tuples using `fetcher`,
/// deduplicating 5-char prefixes and zeroizing all temporary hash/prefix/suffix strings.
#[cfg(test)]
pub(crate) fn run_hibp_breach_check_with_fetcher<F>(
    mut hashes: Vec<(String, String, String)>,
    mut fetcher: F,
) -> VaultBreachReport
where
    F: FnMut(&str) -> Result<String, String>,
{
    let checked_count = hashes.len();
    if checked_count == 0 {
        return VaultBreachReport {
            checked_count: 0,
            breached_entries: Vec::new(),
            checked_at: now_millis(),
            error: None,
        };
    }

    let mut prefix_groups: BTreeMap<String, Vec<(String, String, String)>> = BTreeMap::new();
    for (id, title, mut hex) in hashes.drain(..) {
        if hex.len() == 40 {
            let prefix = hex[..5].to_string();
            let suffix = hex[5..].to_string();
            prefix_groups
                .entry(prefix)
                .or_default()
                .push((id, title, suffix));
        }
        aether_vault::zeroize_string(&mut hex);
    }

    let mut breached_entries = Vec::new();
    let mut first_error: Option<String> = None;

    for (mut prefix, mut items) in prefix_groups {
        match fetcher(&prefix) {
            Ok(body) => {
                let suffix_counts = parse_hibp_range_suffixes(&body);
                for (id, title, mut suffix) in items.drain(..) {
                    if let Some(&count) = suffix_counts.get(&suffix) {
                        breached_entries.push(VaultBreachEntry { id, title, count });
                    }
                    aether_vault::zeroize_string(&mut suffix);
                }
            }
            Err(err) => {
                if first_error.is_none() {
                    first_error = Some(err);
                }
                for (_, _, mut suffix) in items.drain(..) {
                    aether_vault::zeroize_string(&mut suffix);
                }
            }
        }
        aether_vault::zeroize_string(&mut prefix);
    }

    VaultBreachReport {
        checked_count,
        breached_entries,
        checked_at: now_millis(),
        error: first_error,
    }
}

/// Bounded-concurrency HIBP k-anonymity check deduplicating prefixes across at most
/// `MAX_HIBP_CONCURRENCY` worker threads and zeroizing all intermediate secrets.
pub(crate) fn run_hibp_breach_check_bounded<F>(
    mut hashes: Vec<(String, String, String)>,
    max_concurrency: usize,
    fetcher: F,
) -> VaultBreachReport
where
    F: Fn(&str) -> Result<String, String> + Send + Sync,
{
    let checked_count = hashes.len();
    if checked_count == 0 {
        return VaultBreachReport {
            checked_count: 0,
            breached_entries: Vec::new(),
            checked_at: now_millis(),
            error: None,
        };
    }

    let mut prefix_groups: BTreeMap<String, Vec<(String, String, String)>> = BTreeMap::new();
    for (id, title, mut hex) in hashes.drain(..) {
        if hex.len() == 40 {
            let prefix = hex[..5].to_string();
            let suffix = hex[5..].to_string();
            prefix_groups
                .entry(prefix)
                .or_default()
                .push((id, title, suffix));
        }
        aether_vault::zeroize_string(&mut hex);
    }

    let unique_prefixes: Vec<String> = prefix_groups.keys().cloned().collect();
    let worker_count = max_concurrency
        .clamp(1, MAX_HIBP_CONCURRENCY)
        .min(unique_prefixes.len().max(1));
    let queue = Arc::new(Mutex::new(VecDeque::from(unique_prefixes)));
    let results = Arc::new(Mutex::new(BTreeMap::<String, Result<String, String>>::new()));

    std::thread::scope(|scope| {
        for _ in 0..worker_count {
            let queue_ref = Arc::clone(&queue);
            let results_ref = Arc::clone(&results);
            let fetcher_ref = &fetcher;
            scope.spawn(move || loop {
                let next_prefix = queue_ref.lock().ok().and_then(|mut q| q.pop_front());
                let Some(mut prefix) = next_prefix else {
                    break;
                };
                let res = fetcher_ref(&prefix);
                if let Ok(mut map) = results_ref.lock() {
                    map.insert(prefix.clone(), res);
                }
                aether_vault::zeroize_string(&mut prefix);
            });
        }
    });

    let mut fetched_map = results
        .lock()
        .map(|mut g| std::mem::take(&mut *g))
        .unwrap_or_default();

    let mut breached_entries = Vec::new();
    let mut first_error: Option<String> = None;

    for (mut prefix, mut items) in prefix_groups {
        match fetched_map.remove(&prefix) {
            Some(Ok(body)) => {
                let suffix_counts = parse_hibp_range_suffixes(&body);
                for (id, title, mut suffix) in items.drain(..) {
                    if let Some(&count) = suffix_counts.get(&suffix) {
                        breached_entries.push(VaultBreachEntry { id, title, count });
                    }
                    aether_vault::zeroize_string(&mut suffix);
                }
            }
            Some(Err(err)) => {
                if first_error.is_none() {
                    first_error = Some(err);
                }
                for (_, _, mut suffix) in items.drain(..) {
                    aether_vault::zeroize_string(&mut suffix);
                }
            }
            None => {
                for (_, _, mut suffix) in items.drain(..) {
                    aether_vault::zeroize_string(&mut suffix);
                }
            }
        }
        aether_vault::zeroize_string(&mut prefix);
    }

    VaultBreachReport {
        checked_count,
        breached_entries,
        checked_at: now_millis(),
        error: first_error,
    }
}

fn fetch_hibp_range(agent: &ureq::Agent, prefix: &str) -> Result<String, String> {
    let url = format!("https://api.pwnedpasswords.com/range/{prefix}");
    let resp = agent
        .get(&url)
        .set("Add-Padding", "true")
        .set("User-Agent", &format!("AetherBrowser/{APP_VERSION}"))
        .call()
        .map_err(|e| format!("HIBP request failed: {e}"))?;
    resp.into_string()
        .map_err(|e| format!("Failed to read HIBP response: {e}"))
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

fn zeroize_pending_prompt(mut prompt: PendingPasswordPrompt) {
    aether_vault::zeroize_string(&mut prompt.username);
    aether_vault::zeroize_string(&mut prompt.password);
}

impl BrowserEngine {
    pub(super) fn try_build_autofill_state_payload(
        &mut self,
        tab_id: Option<&str>,
    ) -> Option<Value> {
        let target_tab = tab_id
            .or(self.active_tab_id.as_deref())
            .and_then(|id| self.tabs.iter().find(|t| t.id == id))
            .cloned();
        let origin = target_tab
            .as_ref()
            .and_then(|tab| extract_origin_strict(&tab.url));

        let (auto_locked, status, entries) = {
            let mut vault = self.try_vault_lock()?;
            let locked_now = vault.check_auto_lock(now_millis());
            let st = vault.status();
            let list = match (st.unlocked, target_tab.as_ref(), origin.as_ref()) {
                (true, Some(tab), Some(orig)) if !tab.is_private => vault.list(Some(orig)),
                _ => Vec::new(),
            };
            (locked_now, st, list)
        };
        if auto_locked {
            if let Some(p) = self.pending_password_prompt.take() {
                zeroize_pending_prompt(p);
                self.emit("event:vault-password-prompt", Value::Null);
            }
            self.emit("event:vault-status", json!(status));
        }

        let Some(tab) = target_tab else {
            return Some(json!({
                "tabId": Value::Null,
                "origin": Value::Null,
                "hasForm": false,
                "locked": !status.unlocked,
                "initialized": status.initialized,
                "hasAnyEntries": status.entry_count > 0,
                "entries": [],
                "autoFilled": false,
                "showPicker": false,
            }));
        };

        let has_form = self.password_form_tabs.contains(&tab.id);
        Some(json!({
            "tabId": tab.id,
            "origin": origin,
            "hasForm": has_form,
            "locked": !status.unlocked,
            "initialized": status.initialized,
            "hasAnyEntries": status.entry_count > 0,
            "entries": entries,
            "autoFilled": false,
            "showPicker": false,
        }))
    }

    pub(super) fn build_autofill_state_payload(&mut self, tab_id: Option<&str>) -> Value {
        if let Some(payload) = self.try_build_autofill_state_payload(tab_id) {
            return payload;
        }
        let target_tab = tab_id
            .or(self.active_tab_id.as_deref())
            .and_then(|id| self.tabs.iter().find(|t| t.id == id));
        let origin = target_tab.and_then(|t| extract_origin_strict(&t.url));
        json!({
            "tabId": target_tab.map(|t| t.id.as_str()),
            "origin": origin,
            "hasForm": target_tab.is_some_and(|t| self.password_form_tabs.contains(&t.id)),
            "locked": true,
            "initialized": true,
            "hasAnyEntries": false,
            "entries": [],
            "autoFilled": false,
            "showPicker": false,
        })
    }

    /// Checks idle auto-lock; when transitioning unlocked -> locked, clears pending prompts
    /// and notifies the Chrome UI so its lock badge stays synced even when the Vault tab is closed.
    /// Uses `try_vault_lock()` so background UI-thread sweeps never block on Scrypt KDF.
    pub fn check_vault_auto_lock(&mut self) -> bool {
        let profile_dir = self.runtime.data_dir.clone();
        let Some((locked_now, status)) = self.try_vault_lock().map(|mut vault| {
            let locked = vault.check_auto_lock_monotonic();
            if locked && crate::vault_hello::should_clear_on_lock(&profile_dir) {
                wipe_vault_hello_state(&profile_dir);
            }
            (locked, enriched_vault_status(&profile_dir, &vault))
        }) else {
            return false;
        };
        if locked_now {
            if let Some(p) = self.pending_password_prompt.take() {
                zeroize_pending_prompt(p);
                self.emit("event:vault-password-prompt", Value::Null);
            }
            self.emit_autofill_state_for_active_tab(false);
            self.emit("event:vault-status", json!(status));
            true
        } else {
            false
        }
    }

    pub fn emit_autofill_state_for_active_tab(&mut self, _auto_fill_if_single: bool) {
        let active_id = self.active_tab_id.clone();
        if let Some(payload) = self.try_build_autofill_state_payload(active_id.as_deref()) {
            self.emit("event:vault-autofill-state", payload);
        }
    }

    pub fn on_password_form_detected(&mut self, tab_id: String, origin: String, focused: bool) {
        let Some(tab) = self.tabs.iter().find(|t| t.id == tab_id).cloned() else {
            return;
        };
        let Some(tab_origin) = extract_origin_strict(&tab.url) else {
            return;
        };
        if tab_origin != origin && !aether_vault::origins_match(&origin, &tab_origin) {
            return;
        }
        self.password_form_tabs.insert(tab_id.clone());
        let Some((auto_locked, status, entries)) = self.try_vault_lock().map(|mut vault| {
            let locked_now = vault.check_auto_lock_monotonic();
            let st = vault.status();
            let list = if st.unlocked && !tab.is_private {
                vault.list(Some(&origin))
            } else {
                Vec::new()
            };
            (locked_now, st, list)
        }) else {
            return;
        };
        if auto_locked {
            if let Some(p) = self.pending_password_prompt.take() {
                zeroize_pending_prompt(p);
                self.emit("event:vault-password-prompt", Value::Null);
            }
            self.emit("event:vault-status", json!(status));
        }

        // Security invariant: never fill credentials passively without explicit user gesture.
        if self.active_tab_id.as_deref() == Some(tab_id.as_str()) {
            let show_picker = should_auto_show_autofill_picker(
                focused,
                tab.is_private,
                status.unlocked,
                entries.len(),
            );
            self.emit(
                "event:vault-autofill-state",
                json!({
                    "tabId": tab_id,
                    "origin": origin,
                    "hasForm": true,
                    "locked": !status.unlocked,
                    "initialized": status.initialized,
                    "hasAnyEntries": status.entry_count > 0,
                    "entries": entries,
                    "autoFilled": false,
                    "showPicker": show_picker,
                }),
            );
        }
    }

    pub fn on_password_form_submitted(
        &mut self,
        tab_id: String,
        origin: String,
        title: String,
        username: String,
        mut password: String,
    ) {
        if password.is_empty() {
            return;
        }
        let Some(tab) = self.tabs.iter().find(|t| t.id == tab_id).cloned() else {
            aether_vault::zeroize_string(&mut password);
            return;
        };
        if tab.is_private {
            aether_vault::zeroize_string(&mut password);
            return;
        }
        let Some(tab_origin) = extract_origin_strict(&tab.url) else {
            aether_vault::zeroize_string(&mut password);
            return;
        };
        if tab_origin != origin && !aether_vault::origins_match(&origin, &tab_origin) {
            aether_vault::zeroize_string(&mut password);
            return;
        }

        let (auto_locked, status, mut existing) = {
            let mut vault = self.vault_lock();
            let locked_now = vault.check_auto_lock_monotonic();
            let st = vault.status();
            let pairs: Vec<(String, String, String)> = if st.unlocked {
                vault
                    .list(Some(&origin))
                    .into_iter()
                    .filter_map(|sum| {
                        vault.get(&sum.id).map(|mut e| {
                            let id = e.id.clone();
                            let u = e.username.clone();
                            let p = e.password.clone();
                            zeroize_vault_entry(&mut e);
                            (id, u, p)
                        })
                    })
                    .collect()
            } else {
                Vec::new()
            };
            (locked_now, st, pairs)
        };
        if auto_locked {
            if let Some(p) = self.pending_password_prompt.take() {
                zeroize_pending_prompt(p);
                self.emit("event:vault-password-prompt", Value::Null);
            }
            self.emit("event:vault-status", json!(status));
        }

        let (mode, existing_id) = if status.unlocked {
            let classified = classify_password_prompt(&existing, &username, &password);
            zeroize_existing_pairs(&mut existing);
            let Some((m, ex_id)) = classified else {
                aether_vault::zeroize_string(&mut password);
                return;
            };
            (m, ex_id)
        } else {
            zeroize_existing_pairs(&mut existing);
            ("save".to_string(), None)
        };

        let clean_title = if !title.trim().is_empty() {
            title.trim().to_string()
        } else if !tab.title.trim().is_empty() {
            tab.title.clone()
        } else {
            origin.clone()
        };
        let pass_len = password.chars().count();
        let prompt_id = Uuid::new_v4().to_string();

        if let Some(prev) = self.pending_password_prompt.take() {
            zeroize_pending_prompt(prev);
        }
        self.pending_password_prompt = Some(PendingPasswordPrompt {
            id: prompt_id.clone(),
            tab_id: tab_id.clone(),
            origin: origin.clone(),
            title: clean_title.clone(),
            username: username.clone(),
            password,
        });

        self.emit(
            "event:vault-password-prompt",
            json!({
                "id": prompt_id,
                "tabId": tab_id,
                "origin": origin,
                "title": clean_title,
                "username": username,
                "passwordLength": pass_len,
                "mode": mode,
                "existingId": existing_id,
                "vaultInitialized": status.initialized,
                "vaultUnlocked": status.unlocked,
            }),
        );
    }

    pub(super) fn handle_ipc_vault_deferred(&mut self, msg: &IpcMessage) -> Option<IpcReply> {
        match msg.channel.as_str() {
            "vault:setup" => {
                let mut pw = arg_str(&msg.args, 0);
                let vault = self.runtime.vault.clone();
                let kdf_lock = self.runtime.vault_kdf_lock.clone();
                let write_gen = self.runtime.vault_write_gen.clone();
                let proxy = self.proxy.clone();
                let ipc_id = msg.id.clone();
                std::thread::spawn(move || {
                    let _kdf_guard = kdf_lock.lock().unwrap_or_else(|e| e.into_inner());
                    let (vault_path, auto_lock_min, start_gen, already_status) = {
                        let guard = vault.lock().unwrap_or_else(|e| e.into_inner());
                        let st = guard.status();
                        (
                            guard.vault_file_path().to_path_buf(),
                            guard.auto_lock_minutes(),
                            write_gen.load(Ordering::Acquire),
                            st,
                        )
                    };
                    if already_status.initialized {
                        aether_vault::zeroize_string(&mut pw);
                        let _ = proxy.send_event(UserEvent::ResolveIpc {
                            id: ipc_id,
                            ok: false,
                            payload: json!(
                                "Vault is already initialized. Unlock it or call reset_vault() explicitly."
                            ),
                        });
                        return;
                    }
                    let mut staged = aether_vault::PasswordVault::new(vault_path);
                    staged.set_auto_lock_minutes(auto_lock_min);
                    let res = staged.setup(&pw);
                    aether_vault::zeroize_string(&mut pw);
                    let status = {
                        let mut guard = vault.lock().unwrap_or_else(|e| e.into_inner());
                        if matches!(res, Ok(true)) && write_gen.load(Ordering::Acquire) == start_gen
                        {
                            staged.set_auto_lock_minutes(guard.auto_lock_minutes());
                            *guard = staged;
                        }
                        let profile_dir = vault_profile_dir(guard.vault_file_path());
                        enriched_vault_status(&profile_dir, &guard)
                    };
                    match res {
                        Ok(ok) => {
                            if ok {
                                let _ = proxy.send_event(UserEvent::VaultStatusUpdated(status));
                            }
                            let _ = proxy.send_event(UserEvent::ResolveIpc {
                                id: ipc_id,
                                ok: true,
                                payload: json!(ok),
                            });
                        }
                        Err(err) => {
                            let _ = proxy.send_event(UserEvent::ResolveIpc {
                                id: ipc_id,
                                ok: false,
                                payload: json!(err),
                            });
                        }
                    }
                });
                Some(IpcReply::Deferred)
            }
            "vault:unlock" => {
                let mut pw = arg_str(&msg.args, 0);
                let vault = self.runtime.vault.clone();
                let kdf_lock = self.runtime.vault_kdf_lock.clone();
                let write_gen = self.runtime.vault_write_gen.clone();
                let proxy = self.proxy.clone();
                let ipc_id = msg.id.clone();
                std::thread::spawn(move || {
                    let _kdf_guard = kdf_lock.lock().unwrap_or_else(|e| e.into_inner());
                    let (vault_path, auto_lock_min, start_gen, prev_salt) = {
                        let guard = vault.lock().unwrap_or_else(|e| e.into_inner());
                        (
                            guard.vault_file_path().to_path_buf(),
                            guard.auto_lock_minutes(),
                            write_gen.load(Ordering::Acquire),
                            guard.kdf_salt(),
                        )
                    };
                    let mut staged = aether_vault::PasswordVault::new(vault_path);
                    staged.set_auto_lock_minutes(auto_lock_min);
                    let res = staged.unlock(&pw);
                    aether_vault::zeroize_string(&mut pw);
                    let status = {
                        let mut guard = vault.lock().unwrap_or_else(|e| e.into_inner());
                        let same_gen = write_gen.load(Ordering::Acquire) == start_gen;
                        let profile_dir = vault_profile_dir(guard.vault_file_path());
                        if should_apply_staged_unlock(guard.status().unlocked, &res, same_gen) {
                            if matches!(res, Ok(true))
                                && prev_salt.is_some()
                                && prev_salt != staged.kdf_salt()
                            {
                                wipe_vault_hello_state(&profile_dir);
                            }
                            staged.set_auto_lock_minutes(guard.auto_lock_minutes());
                            *guard = staged;
                        }
                        enriched_vault_status(&profile_dir, &guard)
                    };
                    let _ = proxy.send_event(UserEvent::VaultStatusUpdated(status));
                    match res {
                        Ok(ok) => {
                            let _ = proxy.send_event(UserEvent::ResolveIpc {
                                id: ipc_id,
                                ok: true,
                                payload: json!(ok),
                            });
                        }
                        Err(err) => {
                            let _ = proxy.send_event(UserEvent::ResolveIpc {
                                id: ipc_id,
                                ok: false,
                                payload: json!(err),
                            });
                        }
                    }
                });
                Some(IpcReply::Deferred)
            }
            "vault:change-master-password" => {
                let mut cur = arg_str(&msg.args, 0);
                let mut next = arg_str(&msg.args, 1);
                let vault = self.runtime.vault.clone();
                let kdf_lock = self.runtime.vault_kdf_lock.clone();
                let write_gen = self.runtime.vault_write_gen.clone();
                let proxy = self.proxy.clone();
                let ipc_id = msg.id.clone();
                std::thread::spawn(move || {
                    let _kdf_guard = kdf_lock.lock().unwrap_or_else(|e| e.into_inner());
                    let (vault_path, auto_lock_min, start_gen, was_unlocked) = {
                        let guard = vault.lock().unwrap_or_else(|e| e.into_inner());
                        (
                            guard.vault_file_path().to_path_buf(),
                            guard.auto_lock_minutes(),
                            write_gen.load(Ordering::Acquire),
                            guard.is_unlocked(),
                        )
                    };
                    let mut staged = aether_vault::PasswordVault::new(vault_path.clone());
                    staged.set_auto_lock_minutes(auto_lock_min);
                    let mut res = staged.change_master_password(&cur, &next);
                    let profile_dir = vault_profile_dir(&vault_path);
                    let status = {
                        let mut guard = vault.lock().unwrap_or_else(|e| e.into_inner());
                        if write_gen.load(Ordering::Acquire) == start_gen {
                            if res.is_ok() && was_unlocked {
                                let _ = staged.unlock(&next);
                            }
                            if res.is_ok() || !guard.is_unlocked() {
                                staged.set_auto_lock_minutes(guard.auto_lock_minutes());
                                *guard = staged;
                            }
                        } else if res.is_ok() {
                            res = guard.change_master_password(&cur, &next);
                        }
                        if res.is_ok() {
                            wipe_vault_hello_state(&profile_dir);
                        }
                        enriched_vault_status(&profile_dir, &guard)
                    };
                    aether_vault::zeroize_string(&mut cur);
                    aether_vault::zeroize_string(&mut next);
                    let _ = proxy.send_event(UserEvent::VaultStatusUpdated(status));
                    let payload = match res {
                        Ok(()) => json!({ "ok": true }),
                        Err(err) => json!({ "ok": false, "error": err }),
                    };
                    let _ = proxy.send_event(UserEvent::ResolveIpc {
                        id: ipc_id,
                        ok: true,
                        payload,
                    });
                });
                Some(IpcReply::Deferred)
            }
            "vault:hello-status" => {
                let vault = self.runtime.vault.clone();
                let proxy = self.proxy.clone();
                let ipc_id = msg.id.clone();
                std::thread::spawn(move || {
                    let (profile_dir, initialized, is_v2, salt, locked_out) = {
                        let guard = vault.lock().unwrap_or_else(|e| e.into_inner());
                        let st = guard.status();
                        let locked = st.locked_until.is_some_and(|u| u > now_millis());
                        (
                            vault_profile_dir(guard.vault_file_path()),
                            st.initialized,
                            guard.is_v2_vault(),
                            guard.kdf_salt(),
                            locked,
                        )
                    };
                    let os = crate::vault_hello::refresh_os_availability();
                    let hello_status = crate::vault_hello::build_hello_status(
                        &profile_dir,
                        initialized,
                        is_v2,
                        salt.as_deref(),
                        locked_out,
                        &os,
                    );
                    let _ = proxy.send_event(UserEvent::ResolveIpc {
                        id: ipc_id,
                        ok: true,
                        payload: enrich_hello_status_json(&hello_status, &profile_dir),
                    });
                });
                Some(IpcReply::Deferred)
            }
            "vault:hello-enable" => {
                let (mut master_password, clear_on_lock) =
                    if let Some(obj) = msg.args.first().and_then(|v| v.as_object()) {
                        (
                            obj.get("masterPassword")
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .to_string(),
                            obj.get("clearOnLock")
                                .and_then(|v| v.as_bool())
                                .unwrap_or(false),
                        )
                    } else {
                        (
                            arg_str(&msg.args, 0),
                            msg.args.get(1).and_then(|v| v.as_bool()).unwrap_or(false),
                        )
                    };
                let vault = self.runtime.vault.clone();
                let kdf_lock = self.runtime.vault_kdf_lock.clone();
                let write_gen = self.runtime.vault_write_gen.clone();
                let proxy = self.proxy.clone();
                let ipc_id = msg.id.clone();
                std::thread::spawn(move || {
                    let _kdf_guard = kdf_lock.lock().unwrap_or_else(|e| e.into_inner());
                    let os = crate::vault_hello::refresh_os_availability();
                    if !os.available {
                        aether_vault::zeroize_string(&mut master_password);
                        let _ = proxy.send_event(UserEvent::ResolveIpc {
                            id: ipc_id,
                            ok: false,
                            payload: json!("Windows Hello is unavailable on this device."),
                        });
                        return;
                    }

                    let (
                        vault_path,
                        auto_lock_min,
                        start_gen,
                        initialized,
                        is_v2,
                        mut salt,
                        existing_key,
                    ) = {
                        let guard = vault.lock().unwrap_or_else(|e| e.into_inner());
                        let st = guard.status();
                        (
                            guard.vault_file_path().to_path_buf(),
                            guard.auto_lock_minutes(),
                            write_gen.load(Ordering::Acquire),
                            st.initialized,
                            guard.is_v2_vault(),
                            guard.kdf_salt(),
                            guard.derived_key_for_hello(),
                        )
                    };
                    let profile_dir = vault_profile_dir(&vault_path);

                    if !initialized {
                        aether_vault::zeroize_string(&mut master_password);
                        let _ = proxy.send_event(UserEvent::ResolveIpc {
                            id: ipc_id,
                            ok: false,
                            payload: json!("Vault is not initialized."),
                        });
                        return;
                    }
                    if !is_v2 {
                        aether_vault::zeroize_string(&mut master_password);
                        let _ = proxy.send_event(UserEvent::ResolveIpc {
                            id: ipc_id,
                            ok: false,
                            payload: json!(
                                "Vault v1 migration required: unlock with Master Password first."
                            ),
                        });
                        return;
                    }

                    let active_key = if let Some(k) = existing_key {
                        aether_vault::zeroize_string(&mut master_password);
                        k
                    } else if !master_password.is_empty() {
                        let mut staged = aether_vault::PasswordVault::new(vault_path.clone());
                        staged.set_auto_lock_minutes(auto_lock_min);
                        let res = staged.unlock(&master_password);
                        aether_vault::zeroize_string(&mut master_password);
                        let derived = staged.derived_key_for_hello();
                        let updated_salt = staged.kdf_salt();
                        let status = {
                            let mut guard = vault.lock().unwrap_or_else(|e| e.into_inner());
                            let same_gen = write_gen.load(Ordering::Acquire) == start_gen;
                            if should_apply_staged_unlock(guard.status().unlocked, &res, same_gen) {
                                if matches!(res, Ok(true)) && salt.is_some() && salt != updated_salt
                                {
                                    wipe_vault_hello_state(&profile_dir);
                                }
                                staged.set_auto_lock_minutes(guard.auto_lock_minutes());
                                *guard = staged;
                            }
                            enriched_vault_status(&profile_dir, &guard)
                        };
                        match res {
                            Ok(true) => match derived {
                                Some(k) => {
                                    salt = updated_salt;
                                    k
                                }
                                None => {
                                    let _ = proxy.send_event(UserEvent::VaultStatusUpdated(status));
                                    let _ = proxy.send_event(UserEvent::ResolveIpc {
                                        id: ipc_id,
                                        ok: false,
                                        payload: json!(
                                            "Unable to access vault key for Windows Hello."
                                        ),
                                    });
                                    return;
                                }
                            },
                            Ok(false) => {
                                let _ = proxy.send_event(UserEvent::VaultStatusUpdated(status));
                                let _ = proxy.send_event(UserEvent::ResolveIpc {
                                    id: ipc_id,
                                    ok: false,
                                    payload: json!("Invalid master password."),
                                });
                                return;
                            }
                            Err(err) => {
                                let _ = proxy.send_event(UserEvent::VaultStatusUpdated(status));
                                let _ = proxy.send_event(UserEvent::ResolveIpc {
                                    id: ipc_id,
                                    ok: false,
                                    payload: json!(err),
                                });
                                return;
                            }
                        }
                    } else {
                        aether_vault::zeroize_string(&mut master_password);
                        let _ = proxy.send_event(UserEvent::ResolveIpc {
                            id: ipc_id,
                            ok: false,
                            payload: json!("Password vault is locked."),
                        });
                        return;
                    };

                    let Some(salt_bytes) = salt else {
                        let _ = proxy.send_event(UserEvent::ResolveIpc {
                            id: ipc_id,
                            ok: false,
                            payload: json!("Vault KDF salt is missing."),
                        });
                        return;
                    };

                    let prompt_msg = crate::vault_hello::localized_hello_prompt_message();
                    match crate::vault_hello::request_os_verification(prompt_msg) {
                        crate::vault_hello::HelloVerificationOutcome::Verified => {
                            if let Err(err) = crate::vault_hello::seal_hello_key(
                                &profile_dir,
                                &salt_bytes,
                                &active_key,
                                clear_on_lock,
                            ) {
                                let _ = proxy.send_event(UserEvent::ResolveIpc {
                                    id: ipc_id,
                                    ok: false,
                                    payload: json!(err),
                                });
                                return;
                            }
                            let (vault_status, hello_status) = {
                                let guard = vault.lock().unwrap_or_else(|e| e.into_inner());
                                let st = enriched_vault_status(&profile_dir, &guard);
                                let locked_out = st.locked_until.is_some_and(|u| u > now_millis());
                                let hs = crate::vault_hello::build_hello_status(
                                    &profile_dir,
                                    st.initialized,
                                    guard.is_v2_vault(),
                                    Some(&salt_bytes),
                                    locked_out,
                                    &os,
                                );
                                (st, hs)
                            };
                            let _ = proxy.send_event(UserEvent::VaultStatusUpdated(vault_status));
                            let _ = proxy.send_event(UserEvent::ResolveIpc {
                                id: ipc_id,
                                ok: true,
                                payload: enrich_hello_status_json(&hello_status, &profile_dir),
                            });
                        }
                        crate::vault_hello::HelloVerificationOutcome::Canceled => {
                            let hello_status = {
                                let guard = vault.lock().unwrap_or_else(|e| e.into_inner());
                                let st = guard.status();
                                let locked_out = st.locked_until.is_some_and(|u| u > now_millis());
                                crate::vault_hello::build_hello_status(
                                    &profile_dir,
                                    st.initialized,
                                    guard.is_v2_vault(),
                                    Some(&salt_bytes),
                                    locked_out,
                                    &os,
                                )
                            };
                            let _ = proxy.send_event(UserEvent::ResolveIpc {
                                id: ipc_id,
                                ok: true,
                                payload: enrich_hello_status_json(&hello_status, &profile_dir),
                            });
                        }
                        crate::vault_hello::HelloVerificationOutcome::AuthError
                        | crate::vault_hello::HelloVerificationOutcome::Unavailable => {
                            let _ = proxy.send_event(UserEvent::ResolveIpc {
                                id: ipc_id,
                                ok: false,
                                payload: json!("Windows Hello verification failed."),
                            });
                        }
                    }
                });
                Some(IpcReply::Deferred)
            }
            "vault:unlock-hello" | "vault:unlock-with-hello" => {
                let vault = self.runtime.vault.clone();
                let kdf_lock = self.runtime.vault_kdf_lock.clone();
                let write_gen = self.runtime.vault_write_gen.clone();
                let proxy = self.proxy.clone();
                let ipc_id = msg.id.clone();
                std::thread::spawn(move || {
                    let _kdf_guard = kdf_lock.lock().unwrap_or_else(|e| e.into_inner());
                    let (vault_path, auto_lock_min, start_gen) = {
                        let guard = vault.lock().unwrap_or_else(|e| e.into_inner());
                        (
                            guard.vault_file_path().to_path_buf(),
                            guard.auto_lock_minutes(),
                            write_gen.load(Ordering::Acquire),
                        )
                    };
                    let profile_dir = vault_profile_dir(&vault_path);
                    let mut staged = aether_vault::PasswordVault::new(vault_path);
                    staged.set_auto_lock_minutes(auto_lock_min);

                    // Enforce 5-attempt lockout BEFORE showing any OS Windows Hello prompt.
                    if let Err(lockout_err) = staged.check_lockout_now() {
                        let status = {
                            let guard = vault.lock().unwrap_or_else(|e| e.into_inner());
                            enriched_vault_status(&profile_dir, &guard)
                        };
                        let _ = proxy.send_event(UserEvent::VaultStatusUpdated(status));
                        let _ = proxy.send_event(UserEvent::ResolveIpc {
                            id: ipc_id,
                            ok: false,
                            payload: json!(lockout_err),
                        });
                        return;
                    }

                    if !staged.status().initialized {
                        let _ = proxy.send_event(UserEvent::ResolveIpc {
                            id: ipc_id,
                            ok: true,
                            payload: json!(false),
                        });
                        return;
                    }
                    if !staged.is_v2_vault() {
                        let _ = proxy.send_event(UserEvent::ResolveIpc {
                            id: ipc_id,
                            ok: false,
                            payload: json!(
                                "Vault v1 migration required: unlock with Master Password first."
                            ),
                        });
                        return;
                    }

                    let Some(salt_bytes) = staged.kdf_salt() else {
                        let _ = proxy.send_event(UserEvent::ResolveIpc {
                            id: ipc_id,
                            ok: true,
                            payload: json!(false),
                        });
                        return;
                    };
                    if !crate::vault_hello::is_hello_enrolled(&profile_dir, Some(&salt_bytes)) {
                        let _ = proxy.send_event(UserEvent::ResolveIpc {
                            id: ipc_id,
                            ok: true,
                            payload: json!(false),
                        });
                        return;
                    }

                    let prompt_msg = crate::vault_hello::localized_hello_prompt_message();
                    let outcome = crate::vault_hello::request_os_verification(prompt_msg);
                    let res: Result<bool, String> = match outcome {
                        crate::vault_hello::HelloVerificationOutcome::Canceled
                        | crate::vault_hello::HelloVerificationOutcome::Unavailable => Ok(false),
                        crate::vault_hello::HelloVerificationOutcome::AuthError => {
                            staged.record_external_failed_attempt();
                            Ok(false)
                        }
                        crate::vault_hello::HelloVerificationOutcome::Verified => {
                            match crate::vault_hello::unseal_hello_key(&profile_dir, &salt_bytes) {
                                Ok(key) => {
                                    let unlock_res = staged.unlock_with_derived_key(&key.0);
                                    drop(key);
                                    if matches!(unlock_res, Ok(false)) {
                                        wipe_vault_hello_state(&profile_dir);
                                    }
                                    unlock_res
                                }
                                Err(_) => {
                                    wipe_vault_hello_state(&profile_dir);
                                    staged.record_external_failed_attempt();
                                    Ok(false)
                                }
                            }
                        }
                    };

                    let status = {
                        let mut guard = vault.lock().unwrap_or_else(|e| e.into_inner());
                        let same_gen = write_gen.load(Ordering::Acquire) == start_gen;
                        if should_apply_staged_unlock(guard.status().unlocked, &res, same_gen) {
                            staged.set_auto_lock_minutes(guard.auto_lock_minutes());
                            *guard = staged;
                        }
                        enriched_vault_status(&profile_dir, &guard)
                    };
                    let _ = proxy.send_event(UserEvent::VaultStatusUpdated(status));
                    match res {
                        Ok(ok) => {
                            let _ = proxy.send_event(UserEvent::ResolveIpc {
                                id: ipc_id,
                                ok: true,
                                payload: json!(ok),
                            });
                        }
                        Err(err) => {
                            let _ = proxy.send_event(UserEvent::ResolveIpc {
                                id: ipc_id,
                                ok: false,
                                payload: json!(err),
                            });
                        }
                    }
                });
                Some(IpcReply::Deferred)
            }
            "vault:check-breaches" => {
                self.check_vault_auto_lock();
                let hashes_res = {
                    let mut vault = self.vault_lock();
                    vault.touch(now_millis());
                    vault.entry_password_sha1_hashes()
                };

                let hashes: Vec<(String, String, String)> = match hashes_res {
                    Ok(h) => h,
                    Err(err) => {
                        let report = VaultBreachReport {
                            checked_count: 0,
                            breached_entries: Vec::new(),
                            checked_at: now_millis(),
                            error: Some(err),
                        };
                        return Some(IpcReply::Immediate(msg.id.clone(), true, json!(report)));
                    }
                };

                if hashes.is_empty() {
                    let report = VaultBreachReport {
                        checked_count: 0,
                        breached_entries: Vec::new(),
                        checked_at: now_millis(),
                        error: None,
                    };
                    return Some(IpcReply::Immediate(msg.id.clone(), true, json!(report)));
                }

                let proxy_url = self.runtime.active_http_proxy_url();
                let proxy = self.proxy.clone();
                let ipc_id = msg.id.clone();
                std::thread::spawn(move || {
                    let agent =
                        crate::translator::build_proxy_ureq_agent(proxy_url.as_deref(), 10, 0);
                    let report =
                        run_hibp_breach_check_bounded(hashes, MAX_HIBP_CONCURRENCY, |prefix| {
                            fetch_hibp_range(&agent, prefix)
                        });
                    let _ = proxy.send_event(UserEvent::ResolveIpc {
                        id: ipc_id,
                        ok: true,
                        payload: json!(report),
                    });
                });
                Some(IpcReply::Deferred)
            }
            _ => None,
        }
    }

    pub(super) fn handle_ipc_vault(
        &mut self,
        channel: &str,
        args: &[Value],
    ) -> Option<Result<Value, String>> {
        let res = match channel {
            "vault:get-status" => {
                self.check_vault_auto_lock();
                let profile_dir = self.runtime.data_dir.clone();
                let vault = self.vault_lock();
                Ok(json!(enriched_vault_status(&profile_dir, &vault)))
            }
            "vault:hello-disable" => {
                let profile_dir = self.runtime.data_dir.clone();
                wipe_vault_hello_state(&profile_dir);
                let (status, hello_status) = {
                    let vault = self.vault_lock();
                    let st = enriched_vault_status(&profile_dir, &vault);
                    let locked_out = st.locked_until.is_some_and(|u| u > now_millis());
                    let os = crate::vault_hello::cached_os_availability().unwrap_or(
                        crate::vault_hello::HelloAvailability {
                            available: cfg!(windows),
                            biometric_type: if cfg!(windows) {
                                "windows-hello"
                            } else {
                                "none"
                            },
                            unavailable_reason: if cfg!(windows) {
                                None
                            } else {
                                Some("unsupported-os")
                            },
                        },
                    );
                    let hs = crate::vault_hello::build_hello_status(
                        &profile_dir,
                        st.initialized,
                        vault.is_v2_vault(),
                        vault.kdf_salt().as_deref(),
                        locked_out,
                        &os,
                    );
                    (st, hs)
                };
                self.emit("event:vault-status", json!(status));
                Ok(enrich_hello_status_json(&hello_status, &profile_dir))
            }
            "vault:lock" => {
                self.runtime.vault_write_gen.fetch_add(1, Ordering::AcqRel);
                let profile_dir = self.runtime.data_dir.clone();
                if crate::vault_hello::should_clear_on_lock(&profile_dir) {
                    wipe_vault_hello_state(&profile_dir);
                }
                let status = {
                    let mut vault = self.vault_lock();
                    vault.lock();
                    enriched_vault_status(&profile_dir, &vault)
                };
                if let Some(p) = self.pending_password_prompt.take() {
                    zeroize_pending_prompt(p);
                    self.emit("event:vault-password-prompt", Value::Null);
                }
                self.emit("event:vault-status", json!(status));
                self.emit_autofill_state_for_active_tab(false);
                Ok(Value::Null)
            }
            "vault:set-auto-lock" => {
                let raw_minutes = args
                    .first()
                    .and_then(|v| {
                        v.as_u64()
                            .or_else(|| v.get("minutes").and_then(|m| m.as_u64()))
                    })
                    .ok_or_else(|| "Invalid auto-lock minutes payload".to_string());
                match raw_minutes {
                    Ok(m) => {
                        let minutes = u32::try_from(m).unwrap_or(u32::MAX);
                        self.vault_lock().set_auto_lock_minutes(minutes);
                        let next_settings = {
                            let storage = self.storage_lock();
                            let mut s = storage.settings();
                            if s.vault_auto_lock_minutes != minutes {
                                s.vault_auto_lock_minutes = minutes;
                                Some(s)
                            } else {
                                None
                            }
                        };
                        if let Some(s) = next_settings {
                            self.save_and_emit_settings(s);
                        }
                        let locked = self.check_vault_auto_lock();
                        let profile_dir = self.runtime.data_dir.clone();
                        let status = enriched_vault_status(&profile_dir, &self.vault_lock());
                        if !locked {
                            self.emit("event:vault-status", json!(status));
                        }
                        Ok(json!(status))
                    }
                    Err(e) => Err(e),
                }
            }
            "vault:list" => {
                self.check_vault_auto_lock();
                let origin = args.first().and_then(|v| v.as_str());
                let mut vault = self.vault_lock();
                vault.touch(now_millis());
                Ok(json!(vault.list(origin)))
            }
            "vault:get" => {
                self.check_vault_auto_lock();
                let id = arg_str(args, 0);
                let mut vault = self.vault_lock();
                vault.touch(now_millis());
                Ok(json!(vault.get(&id)))
            }
            "vault:save" | "vault:update" => {
                self.check_vault_auto_lock();
                let obj = args.first().cloned().unwrap_or(json!({}));
                let now = now_millis();
                let req_id = obj
                    .get("id")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(String::from);
                let new_password = obj
                    .get("password")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();

                let save_res = {
                    self.runtime.vault_write_gen.fetch_add(1, Ordering::AcqRel);
                    let mut vault = self.vault_lock();
                    let mut existing = req_id.as_deref().and_then(|id| vault.get(id));
                    let (created_at, last_used_at, password_updated_at) =
                        if let Some(ref ex) = existing {
                            let pw_changed = ex.password != new_password;
                            (
                                ex.created_at,
                                ex.last_used_at,
                                if pw_changed {
                                    now
                                } else {
                                    ex.password_updated_at
                                },
                            )
                        } else {
                            (now, None, now)
                        };
                    if let Some(ref mut ex) = existing {
                        zeroize_vault_entry(ex);
                    }

                    let entry = VaultEntry {
                        id: req_id.unwrap_or_else(|| Uuid::new_v4().to_string()),
                        title: obj
                            .get("title")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .into(),
                        origin: obj
                            .get("origin")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .into(),
                        username: obj
                            .get("username")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .into(),
                        password: new_password,
                        notes: obj.get("notes").and_then(|v| v.as_str()).map(String::from),
                        created_at,
                        updated_at: now,
                        last_used_at,
                        totp_secret: obj
                            .get("totpSecret")
                            .and_then(|v| v.as_str())
                            .filter(|s| !s.trim().is_empty())
                            .map(String::from),
                        password_updated_at,
                    };
                    vault.save(entry)
                };

                save_res.map(|saved| {
                    self.emit_autofill_state_for_active_tab(false);
                    json!(saved)
                })
            }
            "vault:delete" => {
                self.check_vault_auto_lock();
                let id = arg_str(args, 0);
                self.runtime.vault_write_gen.fetch_add(1, Ordering::AcqRel);
                let del_res = self.vault_lock().delete(&id);
                del_res.map(|res| {
                    self.emit_autofill_state_for_active_tab(false);
                    json!(res)
                })
            }
            "vault:commit-prompt" => self.commit_password_prompt(args),
            "vault:dismiss-prompt" => {
                if let Some(p) = self.pending_password_prompt.take() {
                    zeroize_pending_prompt(p);
                }
                self.emit("event:vault-password-prompt", Value::Null);
                Ok(Value::Null)
            }
            "vault:fill-tab" | "vault:fill" => Ok(self.fill_vault_tab(args)),
            "vault:autofill-state" => {
                let tab_id = args
                    .first()
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty());
                Ok(self.build_autofill_state_payload(tab_id))
            }
            "vault:totp" => {
                self.check_vault_auto_lock();
                let id = arg_str(args, 0);
                let now_secs = now_millis() / 1000;
                let mut vault = self.vault_lock();
                vault.touch(now_millis());
                match vault.entry_totp(&id, now_secs) {
                    Ok(code) => Ok(json!(code)),
                    Err(_) => Ok(Value::Null),
                }
            }
            "vault:health" => {
                self.check_vault_auto_lock();
                let report = {
                    let mut vault = self.vault_lock();
                    vault.touch(now_millis());
                    vault.analyze_health()
                };
                Ok(json!(report))
            }
            "vault:generate-password" => {
                let len = args.first().and_then(|v| v.as_u64()).unwrap_or(20) as usize;
                let opts = args.get(1).cloned().unwrap_or(json!({}));
                let symbols = opts
                    .get("symbols")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);
                let numbers = opts
                    .get("numbers")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);
                let upper = opts
                    .get("uppercase")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);
                let lower = opts
                    .get("lowercase")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);
                let exclude_ambiguous = opts
                    .get("excludeAmbiguous")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                Ok(json!(self.vault_lock().generate_password_with_options(
                    len,
                    upper,
                    lower,
                    numbers,
                    symbols,
                    exclude_ambiguous
                )))
            }
            "vault:get-cards"
            | "vault:get-card"
            | "vault:save-card"
            | "vault:delete-card"
            | "vault:get-addresses"
            | "vault:save-address"
            | "vault:delete-address" => self.handle_card_address_vault_ipc(channel, args),
            "vault:autofill-inline" => Ok(self.handle_autofill_inline(args)),
            "vault:passkeys-list" => {
                let rp_id = args
                    .first()
                    .and_then(|v| {
                        v.as_str()
                            .or_else(|| v.get("rpId").and_then(|r| r.as_str()))
                    })
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                let passkeys = self.vault_lock().list_passkeys(rp_id);
                Ok(json!(passkeys))
            }
            "vault:ssh-list" => {
                let ws_id = args
                    .first()
                    .and_then(|v| {
                        v.as_str()
                            .or_else(|| v.get("workspaceId").and_then(|w| w.as_str()))
                    })
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                let keys = self.vault_lock().list_ssh_keys(ws_id);
                Ok(json!(keys))
            }
            _ => return None,
        };
        Some(res)
    }

    fn handle_card_address_vault_ipc(
        &mut self,
        channel: &str,
        args: &[Value],
    ) -> Result<Value, String> {
        match channel {
            "vault:get-cards" => {
                self.check_vault_auto_lock();
                let mut vault = self.vault_lock();
                vault.touch(now_millis());
                Ok(json!(vault.list_cards()))
            }
            "vault:get-card" => {
                self.check_vault_auto_lock();
                let id = args
                    .first()
                    .and_then(|v| v.as_str().or_else(|| v.get("id").and_then(|s| s.as_str())))
                    .unwrap_or_default()
                    .trim()
                    .to_string();
                let mut vault = self.vault_lock();
                vault.touch(now_millis());
                Ok(json!(vault.get_card(&id)))
            }
            "vault:save-card" => {
                self.check_vault_auto_lock();
                let raw = args.first().cloned().unwrap_or(json!({}));
                let card: VaultCard = serde_json::from_value(raw)
                    .map_err(|e| format!("Invalid VaultCard payload: {e}"))?;
                self.runtime.vault_write_gen.fetch_add(1, Ordering::AcqRel);
                let saved = self.vault_lock().save_card(card)?;
                let cards = self.vault_lock().list_cards();
                self.emit("event:vault-cards-updated", json!(cards));
                Ok(json!(saved))
            }
            "vault:delete-card" => {
                self.check_vault_auto_lock();
                let id = args
                    .first()
                    .and_then(|v| v.as_str().or_else(|| v.get("id").and_then(|s| s.as_str())))
                    .unwrap_or_default()
                    .trim()
                    .to_string();
                self.runtime.vault_write_gen.fetch_add(1, Ordering::AcqRel);
                let deleted = self.vault_lock().delete_card(&id)?;
                let cards = self.vault_lock().list_cards();
                self.emit("event:vault-cards-updated", json!(cards));
                Ok(json!(deleted))
            }
            "vault:get-addresses" => {
                self.check_vault_auto_lock();
                let mut vault = self.vault_lock();
                vault.touch(now_millis());
                Ok(json!(vault.list_addresses()))
            }
            "vault:save-address" => {
                self.check_vault_auto_lock();
                let raw = args.first().cloned().unwrap_or(json!({}));
                let addr: VaultAddress = serde_json::from_value(raw)
                    .map_err(|e| format!("Invalid VaultAddress payload: {e}"))?;
                self.runtime.vault_write_gen.fetch_add(1, Ordering::AcqRel);
                let saved = self.vault_lock().save_address(addr)?;
                let addrs = self.vault_lock().list_addresses();
                self.emit("event:vault-addresses-updated", json!(addrs));
                Ok(json!(saved))
            }
            "vault:delete-address" => {
                self.check_vault_auto_lock();
                let id = args
                    .first()
                    .and_then(|v| v.as_str().or_else(|| v.get("id").and_then(|s| s.as_str())))
                    .unwrap_or_default()
                    .trim()
                    .to_string();
                self.runtime.vault_write_gen.fetch_add(1, Ordering::AcqRel);
                let deleted = self.vault_lock().delete_address(&id)?;
                let addrs = self.vault_lock().list_addresses();
                self.emit("event:vault-addresses-updated", json!(addrs));
                Ok(json!(deleted))
            }
            _ => Err(format!("Unsupported card/address vault channel: {channel}")),
        }
    }

    fn commit_password_prompt(&mut self, args: &[Value]) -> Result<Value, String> {
        self.check_vault_auto_lock();
        if !self.vault_lock().is_unlocked() {
            return Err("Password vault is locked".to_string());
        }
        let prompt_id = arg_str(args, 0);
        let Some(mut prompt) = self.pending_password_prompt.take() else {
            return Ok(json!({ "ok": false, "action": "missing" }));
        };
        if !prompt_id.is_empty() && prompt.id != prompt_id {
            self.pending_password_prompt = Some(prompt);
            return Ok(json!({ "ok": false, "action": "mismatch" }));
        }
        let final_username = args
            .get(1)
            .and_then(|v| v.as_str())
            .map(str::trim)
            .map(String::from)
            .unwrap_or_else(|| prompt.username.clone());
        let final_title = args
            .get(2)
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from)
            .unwrap_or_else(|| prompt.title.clone());

        let (classification, mut existing_target) = {
            let vault = self.vault_lock();
            let mut existing_pairs: Vec<(String, String, String)> = vault
                .list(Some(&prompt.origin))
                .into_iter()
                .filter_map(|s| {
                    vault.get(&s.id).map(|mut e| {
                        let tuple = (e.id.clone(), e.username.clone(), e.password.clone());
                        zeroize_vault_entry(&mut e);
                        tuple
                    })
                })
                .collect();

            let cls = classify_password_prompt(&existing_pairs, &final_username, &prompt.password);
            zeroize_existing_pairs(&mut existing_pairs);
            let target = cls
                .as_ref()
                .filter(|(action, _)| action == "update")
                .and_then(|(_, id)| id.as_deref().and_then(|eid| vault.get(eid)));
            (cls, target)
        };

        let Some((action, _)) = classification else {
            zeroize_pending_prompt(prompt);
            self.emit("event:vault-password-prompt", Value::Null);
            return Ok(json!({ "ok": true, "action": "unchanged" }));
        };

        let now = now_millis();
        let entry = if action == "update" {
            if let Some(ref mut ex) = existing_target {
                let out = VaultEntry {
                    id: ex.id.clone(),
                    title: if final_title.is_empty() {
                        ex.title.clone()
                    } else {
                        final_title
                    },
                    origin: ex.origin.clone(),
                    username: if final_username.is_empty() {
                        ex.username.clone()
                    } else {
                        final_username
                    },
                    password: std::mem::take(&mut prompt.password),
                    notes: ex.notes.take(),
                    created_at: ex.created_at,
                    updated_at: now,
                    last_used_at: ex.last_used_at,
                    totp_secret: ex.totp_secret.take(),
                    password_updated_at: now,
                };
                zeroize_vault_entry(ex);
                out
            } else {
                VaultEntry {
                    id: Uuid::new_v4().to_string(),
                    title: final_title,
                    origin: prompt.origin.clone(),
                    username: final_username,
                    password: std::mem::take(&mut prompt.password),
                    notes: None,
                    created_at: now,
                    updated_at: now,
                    last_used_at: None,
                    totp_secret: None,
                    password_updated_at: now,
                }
            }
        } else {
            VaultEntry {
                id: Uuid::new_v4().to_string(),
                title: final_title,
                origin: prompt.origin.clone(),
                username: final_username,
                password: std::mem::take(&mut prompt.password),
                notes: None,
                created_at: now,
                updated_at: now,
                last_used_at: None,
                totp_secret: None,
                password_updated_at: now,
            }
        };
        zeroize_pending_prompt(prompt);

        self.runtime.vault_write_gen.fetch_add(1, Ordering::AcqRel);
        let saved = self.vault_lock().save(entry)?;
        self.emit("event:vault-password-prompt", Value::Null);
        self.emit_autofill_state_for_active_tab(false);
        Ok(json!({
            "ok": true,
            "action": if action == "update" { "updated" } else { "saved" },
            "entry": saved,
        }))
    }

    fn fill_vault_tab(&mut self, args: &[Value]) -> Value {
        self.check_vault_auto_lock();
        let (raw_tab_id, entry_id) = if let Some(obj) = args.first().and_then(|v| v.as_object()) {
            (
                obj.get("tabId")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
                obj.get("entryId")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
            )
        } else {
            (arg_str(args, 0), arg_str(args, 1))
        };

        let target_tab_id = if raw_tab_id.is_empty() {
            self.active_tab_id.clone().unwrap_or_default()
        } else {
            raw_tab_id
        };
        let Some(tab) = self.tabs.iter().find(|t| t.id == target_tab_id).cloned() else {
            return json!({ "ok": false });
        };
        if tab.is_private {
            return json!({ "ok": false });
        }
        let Some(tab_origin) = extract_origin_strict(&tab.url) else {
            return json!({ "ok": false });
        };

        let mut entry = {
            let mut vault = self.vault_lock();
            vault.touch(now_millis());
            if !vault.is_unlocked() {
                return json!({ "ok": false });
            }
            let Some(e) = vault.get(&entry_id) else {
                return json!({ "ok": false });
            };
            e
        };
        if !aether_vault::origins_match(&entry.origin, &tab_origin) {
            zeroize_vault_entry(&mut entry);
            return json!({ "ok": false });
        }
        if let Some(wv) = self.tab_webviews.get(&target_tab_id) {
            let mut resumed = false;
            if tab.is_suspended {
                webview2_hooks::resume_webview(wv);
                if let Some(t) = self.tabs.iter_mut().find(|t| t.id == target_tab_id) {
                    t.is_suspended = false;
                }
                self.pending_suspend_tabs.remove(&target_tab_id);
                resumed = true;
            }
            webview2_hooks::fill_credentials_in_tab(wv, &entry.username, &entry.password);
            zeroize_vault_entry(&mut entry);
            let _ = self.vault_lock().touch_last_used(&entry_id, now_millis());
            if resumed {
                self.emit_tabs_throttled();
            }
            return json!({ "ok": true });
        }
        zeroize_vault_entry(&mut entry);
        json!({ "ok": false })
    }

    pub fn on_inline_autofill_requested(&mut self, tab_id: &str, origin: &str, kind: &str) {
        self.check_vault_auto_lock();
        let Some(tab) = self.tabs.iter().find(|t| t.id == tab_id).cloned() else {
            return;
        };
        let tor_eph = self.is_tor_ephemeral_private_active();
        let Some(verified_origin) = validate_inline_autofill_request_context(
            &tab.url,
            tab.is_private,
            tor_eph,
            origin,
            kind,
        ) else {
            return;
        };

        if kind == "password" {
            self.on_password_form_detected(tab_id.to_string(), verified_origin.clone(), true);
        }

        let (unlocked, payload) = {
            let mut vault = self.vault_lock();
            let unlocked = vault.is_unlocked();
            if !unlocked {
                (
                    false,
                    json!({
                        "tabId": tab_id,
                        "origin": verified_origin,
                        "kind": kind,
                        "locked": true,
                        "entries": [],
                        "cards": [],
                        "addresses": [],
                    }),
                )
            } else {
                vault.touch(now_millis());
                match kind {
                    "password" => {
                        let entries = vault.list(Some(&verified_origin));
                        (
                            true,
                            json!({
                                "tabId": tab_id,
                                "origin": verified_origin,
                                "kind": kind,
                                "locked": false,
                                "entries": entries,
                            }),
                        )
                    }
                    "card" => {
                        let cards = vault.list_cards();
                        (
                            true,
                            json!({
                                "tabId": tab_id,
                                "origin": verified_origin,
                                "kind": kind,
                                "locked": false,
                                "cards": cards,
                            }),
                        )
                    }
                    "address" => {
                        let addresses = vault.list_addresses();
                        (
                            true,
                            json!({
                                "tabId": tab_id,
                                "origin": verified_origin,
                                "kind": kind,
                                "locked": false,
                                "addresses": addresses,
                            }),
                        )
                    }
                    _ => return,
                }
            }
        };
        let _ = unlocked;
        self.emit("event:inline-autofill-requested", payload);
    }

    fn handle_autofill_inline(&mut self, args: &[Value]) -> Value {
        self.check_vault_auto_lock();
        let first = args.first();
        let raw_tab_id = first
            .and_then(|v| v.get("tabId").and_then(|s| s.as_str()))
            .unwrap_or("");
        let kind = first
            .and_then(|v| v.get("kind").and_then(|s| s.as_str()))
            .unwrap_or("");
        let item_id = first
            .and_then(|v| {
                v.get("itemId")
                    .or_else(|| v.get("entryId"))
                    .and_then(|s| s.as_str())
            })
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from);

        let target_tab_id = if raw_tab_id.is_empty() {
            self.active_tab_id.clone().unwrap_or_default()
        } else {
            raw_tab_id.to_string()
        };
        let Some(tab) = self.tabs.iter().find(|t| t.id == target_tab_id).cloned() else {
            return json!({ "ok": false, "reason": "tab-not-found" });
        };
        let tor_eph = self.is_tor_ephemeral_private_active();
        let Some(tab_origin) = validate_inline_autofill_request_context(
            &tab.url,
            tab.is_private,
            tor_eph,
            &tab.url,
            kind,
        ) else {
            return json!({ "ok": false, "reason": "disallowed-context" });
        };
        let Some(wv) = self.tab_webviews.get(&target_tab_id) else {
            return json!({ "ok": false, "reason": "webview-unmounted" });
        };

        let unlocked = {
            let mut vault = self.vault_lock();
            if !vault.is_unlocked() {
                false
            } else {
                vault.touch(now_millis());
                true
            }
        };
        if !unlocked {
            return json!({ "ok": false, "reason": "vault-locked" });
        }

        match kind {
            "password" => {
                let mut entry = {
                    let vault = self.vault_lock();
                    if let Some(ref eid) = item_id {
                        vault.get(eid)
                    } else {
                        vault
                            .list(Some(&tab_origin))
                            .into_iter()
                            .next()
                            .and_then(|s| vault.get(&s.id))
                    }
                };
                let Some(ref mut ent) = entry else {
                    return json!({ "ok": false, "reason": "entry-not-found" });
                };
                if !aether_vault::origins_match(&ent.origin, &tab_origin) {
                    zeroize_vault_entry(ent);
                    return json!({ "ok": false, "reason": "origin-mismatch" });
                }
                webview2_hooks::fill_credentials_in_tab(wv, &ent.username, &ent.password);
                let used_id = ent.id.clone();
                zeroize_vault_entry(ent);
                let _ = self.vault_lock().touch_last_used(&used_id, now_millis());
                json!({ "ok": true, "kind": "password" })
            }
            "card" => {
                let card = {
                    let vault = self.vault_lock();
                    if let Some(ref cid) = item_id {
                        vault.get_card(cid)
                    } else {
                        vault
                            .list_cards()
                            .into_iter()
                            .next()
                            .and_then(|s| vault.get_card(&s.id))
                    }
                };
                let Some(c) = card else {
                    return json!({ "ok": false, "reason": "card-not-found" });
                };
                fill_card_in_tab(wv, &c);
                json!({ "ok": true, "kind": "card" })
            }
            "address" => {
                let addr = {
                    let vault = self.vault_lock();
                    if let Some(ref aid) = item_id {
                        vault.get_address(aid)
                    } else {
                        vault.list_addresses().into_iter().next()
                    }
                };
                let Some(a) = addr else {
                    return json!({ "ok": false, "reason": "address-not-found" });
                };
                fill_address_in_tab(wv, &a);
                json!({ "ok": true, "kind": "address" })
            }
            _ => json!({ "ok": false, "reason": "invalid-kind" }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn hibp_bounded_concurrency_deduplicates_prefixes_and_caps_workers() {
        let hashes = vec![
            (
                "1".into(),
                "A".into(),
                "5BAA61E4C9B93F3F0682250B6CF8331B7EE68FD8".into(),
            ),
            (
                "2".into(),
                "B".into(),
                "5BAA6AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA".into(),
            ),
            (
                "3".into(),
                "C".into(),
                "11111BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB".into(),
            ),
            (
                "4".into(),
                "D".into(),
                "22222CCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCC".into(),
            ),
            (
                "5".into(),
                "E".into(),
                "33333DDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDD".into(),
            ),
            (
                "6".into(),
                "F".into(),
                "44444EEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEE".into(),
            ),
        ];
        let active = AtomicUsize::new(0);
        let max_seen = AtomicUsize::new(0);
        let calls = AtomicUsize::new(0);

        let report = run_hibp_breach_check_bounded(hashes, 4, |prefix| {
            let cur = active.fetch_add(1, Ordering::SeqCst) + 1;
            max_seen.fetch_max(cur, Ordering::SeqCst);
            calls.fetch_add(1, Ordering::SeqCst);
            std::thread::sleep(std::time::Duration::from_millis(10));
            active.fetch_sub(1, Ordering::SeqCst);
            if prefix == "5BAA6" {
                Ok("1E4C9B93F3F0682250B6CF8331B7EE68FD8:42\n".into())
            } else {
                Ok("00000000000000000000000000000000000:0\n".into())
            }
        });

        assert_eq!(calls.load(Ordering::SeqCst), 5);
        assert!(max_seen.load(Ordering::SeqCst) <= 4);
        assert_eq!(report.checked_count, 6);
        assert_eq!(report.breached_entries.len(), 1);
        assert_eq!(report.breached_entries[0].id, "1");
        assert_eq!(report.breached_entries[0].count, 42);
    }

    #[test]
    fn vault_unlock_never_clobbers_already_unlocked_vault_on_error_or_wrong_password() {
        use super::should_apply_staged_unlock;

        assert!(!should_apply_staged_unlock(true, &Ok(false), true));
        assert!(!should_apply_staged_unlock(
            true,
            &Err("IO error".into()),
            true
        ));
        assert!(should_apply_staged_unlock(true, &Ok(true), true));
        assert!(!should_apply_staged_unlock(true, &Ok(true), false));

        // When locked, failed unlock updates lockout counters if generation matches
        assert!(should_apply_staged_unlock(false, &Ok(false), true));
        assert!(should_apply_staged_unlock(
            false,
            &Err("Too many failed attempts".into()),
            true
        ));
        assert!(!should_apply_staged_unlock(false, &Ok(false), false));
    }

    #[test]
    fn hello_status_json_includes_hardware_backed_metadata() {
        let dir = std::env::temp_dir().join(format!("aether-hello-meta-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let status = aether_core::models::VaultHelloStatus {
            available: true,
            enabled: false,
            biometric_type: Some("windows-hello".into()),
            unavailable_reason: None,
            clear_on_lock: Some(false),
        };

        let absent_json = super::enrich_hello_status_json(&status, &dir);
        assert_eq!(absent_json["hardwareBacked"], json!(false));
        assert_eq!(absent_json["available"], json!(true));
        assert_eq!(absent_json["enabled"], json!(false));

        std::fs::write(
            dir.join(crate::vault_hello::VAULT_HELLO_FILE),
            r#"{"version":2,"vaultSaltSha256":"abc","sealedKey":"tpm-cng:v2:xyz","createdAt":100,"clearOnLock":false,"protection":"tpm-cng"}"#,
        )
        .unwrap();
        let tpm_json = super::enrich_hello_status_json(&status, &dir);
        assert_eq!(tpm_json["hardwareBacked"], json!(true));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn inline_autofill_context_validation_enforces_origin_and_privacy() {
        use super::validate_inline_autofill_request_context;

        assert_eq!(
            validate_inline_autofill_request_context(
                "https://shop.example.com/checkout",
                false,
                false,
                "https://shop.example.com",
                "card"
            ),
            Some("https://shop.example.com".to_string())
        );
        assert_eq!(
            validate_inline_autofill_request_context(
                "https://shop.example.com/checkout",
                false,
                false,
                "https://evil.example.net",
                "card"
            ),
            None
        );
        assert_eq!(
            validate_inline_autofill_request_context(
                "https://shop.example.com/checkout",
                true,
                false,
                "https://shop.example.com",
                "password"
            ),
            None
        );
        assert_eq!(
            validate_inline_autofill_request_context(
                "https://shop.example.com/checkout",
                false,
                true,
                "https://shop.example.com",
                "address"
            ),
            None
        );
        assert_eq!(
            validate_inline_autofill_request_context(
                "https://shop.example.com/checkout",
                false,
                false,
                "https://shop.example.com",
                "unknown"
            ),
            None
        );
    }
}
